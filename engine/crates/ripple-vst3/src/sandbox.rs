//! Plug-in crash isolation: a VST3 plug-in run in a child process of its own (a sandbox), so a
//! plug-in that crashes takes only itself down. The host keeps playing; the plug-in falls
//! silent and says so ([`SandboxControl::crashed`]), and it can be loaded again with its last
//! state.
//!
//! How a block gets there and back, inside the block (no extra latency):
//! - The host and the child share one block of memory ([`shm`]): a header of atomics, the
//!   block's audio (in place), its notes and its parameter points.
//! - The audio half in the host ([`Sandboxed`], an engine plug-in) writes the block, bumps the
//!   header's job number and wakes the child if it sleeps (a futex on Linux, an event on
//!   Windows: one system call, no lock), then spins until the child has written the block back
//!   and bumped its answer, or until a limit ([`wait_limit`]). Its own limit is the block's
//!   length plus a millisecond. Inside an audio callback (marked by [`begin_callback`] and
//!   [`end_callback`]) it is also no later than the callback's share, the same for every
//!   sandboxed plug-in in it (70% of the block's length from its start), so one stuck child, or
//!   several slow ones in series, can't make the callback late. The limit is asked again as the
//!   wait goes on, so a track rendered ahead on a worker between callbacks (M24 referee:
//!   sandboxed plug-ins no longer keep their track live) waits its own time, and no longer than
//!   the next callback's share once that starts. Past a short spin ([`YIELD_AFTER_NS`]) the
//!   waiting thread yields its core at each check, so a child always finds one.
//! - A block that gets no answer in time is stood in for (M26, [`conceal`]; the child's answer,
//!   if it comes later, is dropped): the plug-in's own last sound, mirrored from its last
//!   frame, so there is no step; after 10 ms it fades to what the plug-in's absence sounds
//!   like (an effect's input, dry; an instrument's silence), and the plug-in's next answer is
//!   crossfaded back in. Until M26 an effect was bypassed through the block and an instrument
//!   was silent: a step at each end, which a gain, an EQ or a held note clicked with.
//! - Rendered ahead, the next block waits for that late answer once, within its own limit,
//!   before it goes; a child late again is stuck, and its blocks are stood in for at once until
//!   it answers. Inside a callback (M26) a child still on its last block is never waited for:
//!   its block is stood in for at once. A wait begun ahead that the next callback finds still
//!   going gives up [`AHEAD_GRACE`] of the block into it (that callback waits for the worker),
//!   and while a callback waits for it the worker no longer yields its core. Every block is
//!   stood in for once the child is gone (then bypassed, or silent).
//! - The child's loop is an audio thread as the host's are ([`audio_thread`]: MMCSS on
//!   Windows, denormals flushed). It spins briefly after each block for the next
//!   ([`CHILD_SPIN`]: blocks come back to back when catching up or exporting), then sleeps on
//!   the job number. The children of plug-ins on tracks playing live (waited for inside the
//!   last callback) are woken at each callback's start ([`begin_callback`]), so a chain of
//!   them doesn't pay a wake each, in series.
//!
//! - Sandboxed plug-ins next to each other in a chain (M25) go as a run, with one round trip
//!   for the block ([`Sandboxed::process_run`]): the host writes what each child needs, starts
//!   the first, and each child hands its result straight to the next one's memory ([`Head::next`]
//!   names it; the child's control side opens it) and wakes it; the host waits for the last.
//!
//! Everything else (parameters, their text, the state, the plug-in's own edits and latency
//! changes) goes over the child's standard input and output as lines of text, on the control
//! side. The child's output closing is how the host hears a crash.
//!
//! A sandboxed plug-in's own window opens in its sandbox ([`view`]): the child makes the
//! plug-in on a UI thread of its own, which pumps the window's messages and serves the control
//! lines. Plug-ins run in sandboxes by default (the desktop's setting, with a per-plug-in "run
//! in the app"); see the README for the cost measured.

use crate::{ClassInfo, Edit, Error, Gesture, Mode, Module, Param};
use ripple_engine::{EventKind, NoteEvent, Plugin, Transport, PLUGIN_OUTS};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Shared memory and the wake-up between two processes (also the desktop's isolated Pd
/// patches').
pub mod conceal;
pub mod shm;
pub mod view;
pub mod wake;

/// The most notes and parameter points one block carries across.
pub const EVENTS: usize = 512;
pub const POINTS: usize = 256;
const MAGIC: u32 = 0x5258_5342; // "RXSB"

/// The share of a block's length (from the callback's start) that sandboxed plug-ins may take
/// in all, waiting for their children: the rest is the engine's and the driver's.
pub const CALLBACK_SHARE: f64 = 0.7;

/// How long past a callback's start (a share of its block's length) a wait that began before
/// it, on a worker rendering ahead, may still go on (M26): the callback waits for that worker
/// ([`ripple_engine::pool::Pool::pause`]), and the wait has had the gap between callbacks
/// already, so the block is stood in for ([`conceal`]) rather than the callback kept waiting.
pub const AHEAD_GRACE: f64 = 0.1;

/// The audio callback now running: its start and its block's length (ns since [`epoch`]).
static CALLBACK_START: AtomicU64 = AtomicU64::new(0);
static CALLBACK_PERIOD: AtomicU64 = AtomicU64::new(0);
/// When it ended ([`end_callback`]; before its start while it runs).
static CALLBACK_END: AtomicU64 = AtomicU64::new(0);

/// The clock the deadlines are on.
fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn now_ns() -> u64 {
    epoch().elapsed().as_nanos() as u64
}

/// Marks the start of an audio callback of `frames` frames, so every sandboxed plug-in in it
/// waits only up to one deadline for all of them ([`CALLBACK_SHARE`] of the block). Call it
/// first thing in the callback; real-time safe (two atomic stores and a clock read).
pub fn begin_callback(frames: usize) {
    let period = frames as u64 * 1_000_000_000 / ripple_engine::SAMPLE_RATE as u64;
    CALLBACK_PERIOD.store(period, Ordering::Relaxed);
    CALLBACK_START.store(now_ns().max(1), Ordering::Release);
    prewake(false);
}

/// The sandboxes made, for [`prewake`]: each slot holds one strong count of its [`Shared`]
/// (`Arc::into_raw`), set and cleared on the control side ([`register`], [`unregister`]).
const SLOTS: usize = 256;
static SANDBOXES: [AtomicPtr<Shared>; SLOTS] =
    [const { AtomicPtr::new(std::ptr::null_mut()) }; SLOTS];
/// Audio threads inside [`prewake`]'s loop (an unregistered slot is freed once none is).
static PREWAKING: AtomicU32 = AtomicU32::new(0);

/// Wakes, at a callback's start, the children of the sandboxed plug-ins whose last block was
/// waited for inside a callback (tracks playing live: armed, monitoring, touched) and that are
/// asleep: each then spins for its block ([`wait_for_job`]) instead of being woken when the
/// block comes, which a chain of plug-ins on one track pays in series (M24 referee). One
/// system call for each such child; nothing for the tracks rendered ahead. Real-time safe.
///
/// With `leads`, only the first plug-ins of runs played live ([`Sandboxed::process_run`]),
/// at the end of a callback: their children spin from there for the next block, so a live
/// chain's block finds its first child awake (the others are woken as it starts).
fn prewake(leads: bool) {
    // How long the child spins for its block (µs): within this callback, or (a run's first,
    // at its end) until a millisecond past the next one's start.
    let spin = match leads {
        false => PREWAKE_SPIN.as_micros() as u32,
        true => (CALLBACK_PERIOD.load(Ordering::Relaxed) / 1000 + 1000).min(25_000) as u32,
    };
    PREWAKING.fetch_add(1, Ordering::SeqCst);
    for slot in &SANDBOXES {
        let p = slot.load(Ordering::SeqCst);
        if p.is_null() {
            continue;
        }
        // SAFETY: a registered `Shared` stays alive until it is unregistered and no audio
        // thread is in this loop (`unregister` waits for `PREWAKING` to fall to zero after
        // clearing the slot; SeqCst on both sides).
        let sh = unsafe { &*p };
        if !sh.live.load(Ordering::Relaxed) || (leads && !sh.lead.load(Ordering::Relaxed)) {
            continue;
        }
        let h = sh.head();
        if h.sleeping.load(Ordering::SeqCst) != 0 {
            h.prewake.store(spin, Ordering::SeqCst);
            sh.wake.wake(&h.job);
        }
    }
    PREWAKING.fetch_sub(1, Ordering::SeqCst);
}

/// Lists a sandbox for [`prewake`] (control side): its slot, if one was free.
fn register(shared: &Arc<Shared>) -> Option<usize> {
    let p = Arc::into_raw(shared.clone()) as *mut Shared;
    for (i, slot) in SANDBOXES.iter().enumerate() {
        if slot
            .compare_exchange(std::ptr::null_mut(), p, Ordering::SeqCst, Ordering::Relaxed)
            .is_ok()
        {
            return Some(i);
        }
    }
    // SAFETY: the count `into_raw` took, given back.
    drop(unsafe { Arc::from_raw(p) });
    None
}

/// Takes a sandbox off the list (control side), once no audio thread can be reading it.
fn unregister(i: usize) {
    let p = SANDBOXES[i].swap(std::ptr::null_mut(), Ordering::SeqCst);
    if p.is_null() {
        return;
    }
    while PREWAKING.load(Ordering::SeqCst) != 0 {
        std::thread::yield_now();
    }
    // SAFETY: the count `register` took; no audio thread holds the pointer any longer.
    drop(unsafe { Arc::from_raw(p as *const Shared) });
}

/// Marks the end of the audio callback [`begin_callback`] marked, so a wait that begins after
/// it (a worker rendering a sandboxed track ahead, between callbacks) has its own limit rather
/// than what is left of the callback's share. Call it last thing in the callback; real-time
/// safe (an atomic store and a clock read). Without it a callback counts as running for two
/// of its blocks after its start.
pub fn end_callback() {
    CALLBACK_END.store(now_ns().max(1), Ordering::Release);
    prewake(true);
}

/// The share's end of the callback marked at `start` (and, if it has ended, at `end`), `period`
/// ns long, if one runs at `now`: a callback is running from its start until its end is
/// marked, or for two of its blocks if it never is.
fn running_share(now: u64, start: u64, end: u64, period: u64) -> Option<u64> {
    let running = start != 0
        && period != 0
        && end < start
        && now < start.saturating_add(period.saturating_mul(2));
    running.then(|| start + (period as f64 * CALLBACK_SHARE) as u64)
}

/// When a wait that would give up at `own` on its own (ns since [`epoch`]) gives up, asked at
/// `now`: at `own`, or sooner at the share's end of a callback running at `now` (marked at
/// `start`, ended at `end`, `period` ns long). Asked again while the wait goes on, so a wait
/// that began between callbacks (rendering ahead) keeps its own limit until the next callback
/// starts, and then no longer than that callback's share: the callback waits for the jobs under
/// way ([`ripple_engine::pool::Pool::pause`]), so this bounds what it waits for them too.
pub fn wait_limit_at(now: u64, own: u64, start: u64, end: u64, period: u64) -> u64 {
    match running_share(now, start, end, period) {
        Some(share) => own.min(share),
        None => own,
    }
}

/// [`wait_limit_at`] for a wait that began at `began` (M26): one that began before the running
/// callback's start (on a worker, rendering ahead) gives up no later than [`AHEAD_GRACE`] of
/// the block past that start, since the callback waits for it.
pub fn wait_limit_from(now: u64, began: u64, own: u64, start: u64, end: u64, period: u64) -> u64 {
    match running_share(now, start, end, period) {
        Some(share) if began < start => own
            .min(share)
            .min(start + (period as f64 * AHEAD_GRACE) as u64),
        Some(share) => own.min(share),
        None => own,
    }
}

/// [`wait_limit_from`] now, for the callback marked last.
fn limit_from(now: u64, began: u64, own: u64) -> u64 {
    wait_limit_from(
        now,
        began,
        own,
        CALLBACK_START.load(Ordering::Acquire),
        CALLBACK_END.load(Ordering::Acquire),
        CALLBACK_PERIOD.load(Ordering::Relaxed),
    )
}

/// Whether a callback runs now and began after `began`: it waits for this thread.
fn callback_waits(now: u64, began: u64) -> bool {
    let start = CALLBACK_START.load(Ordering::Acquire);
    began < start
        && running_share(
            now,
            start,
            CALLBACK_END.load(Ordering::Acquire),
            CALLBACK_PERIOD.load(Ordering::Relaxed),
        )
        .is_some()
}

/// [`wait_limit_at`] now, for the callback marked last.
pub fn wait_limit(now: u64, own: u64) -> u64 {
    wait_limit_at(
        now,
        own,
        CALLBACK_START.load(Ordering::Acquire),
        CALLBACK_END.load(Ordering::Acquire),
        CALLBACK_PERIOD.load(Ordering::Relaxed),
    )
}

/// How long a call to another process (an isolated Pd patch's tick) that began at `began` (ns
/// since [`epoch`]), and would take at most `own` ns on its own, may wait, asked at `now`:
/// [`wait_limit_at`] of its own limit; and when no callback has been marked for 100 ms
/// (nothing plays live: an export, a test), up to two seconds, as a sandboxed plug-in's export
/// waits. Asked again while it waits.
pub fn call_limit_at(now: u64, began: u64, own: u64, start: u64, end: u64, period: u64) -> u64 {
    const IDLE: u64 = 100_000_000;
    const PATIENT: u64 = 2_000_000_000;
    if start == 0 || period == 0 || began >= start.saturating_add(IDLE) {
        return began.saturating_add(PATIENT);
    }
    wait_limit_at(now, began.saturating_add(own), start, end, period)
}

/// [`call_limit_at`] now, for the callback marked last.
pub fn call_limit(began: u64, own: u64) -> u64 {
    call_limit_at(
        now_ns(),
        began,
        own,
        CALLBACK_START.load(Ordering::Acquire),
        CALLBACK_END.load(Ordering::Acquire),
        CALLBACK_PERIOD.load(Ordering::Relaxed),
    )
}

/// The clock [`call_limit`] is on, in ns.
pub fn clock_ns() -> u64 {
    now_ns()
}

/// The shared header. Every field is an atomic: two processes read and write it.
#[repr(C)]
struct Head {
    magic: AtomicU32,
    max_block: AtomicU32,
    /// The host's job number (bumped per block) and the child's answer (the job it finished).
    job: AtomicU32,
    done: AtomicU32,
    /// The child is asleep on `job` (the host then wakes it).
    sleeping: AtomicU32,
    frames: AtomicU32,
    events: AtomicU32,
    points: AtomicU32,
    /// Notes held are to be let go of at the block's start.
    release: AtomicU32,
    /// What the child's plug-in says: its delay and whether it still sounds.
    latency: AtomicU32,
    sounding: AtomicU32,
    /// The child has its plug-in and waits for blocks.
    ready: AtomicU32,
    /// The transport: playing, beats (the unit in its top 16 bits), then position, offset, anchor frame (u64s) and bpm,
    /// anchor beat, bar_from (f64 bits).
    playing: AtomicU32,
    beats: AtomicU32,
    t64: [AtomicU64; 6],
    /// The host woke the child ahead of its job ([`begin_callback`], [`end_callback`]): it
    /// spins for it this long (µs).
    prewake: AtomicU32,
    /// A run of sandboxes in a chain ([`Sandboxed::process_run`], M25): the sandbox this
    /// child is to hand its blocks to (its number + 1; 0 none), which the host asks for, and
    /// the one it has opened, which the child says.
    next: AtomicU32,
    linked: AtomicU32,
    /// This job's hand-off: the next sandbox's number + 1 (0: answer the host only), and the
    /// job number to give it. The child takes it (swapping it to 0) before it hands on; a
    /// host that gives up on the run takes it back first, and then the block isn't handed on.
    forward: AtomicU32,
    fwd_job: AtomicU32,
    /// W1: this block's sidechain key is in the key part (else the plug-in hears silence), and
    /// how many extra outputs the child's plug-in has (written once it is made), each in the
    /// outputs part after its answer.
    keyed: AtomicU32,
    outs: AtomicU32,
}

/// One note or controller of a block, as it crosses.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawEvent {
    at: u32,
    on: u32,
    pitch: u32,
    kind: u32,
    velocity: f32,
}

/// One parameter point of a block: (id, frame, value).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawPoint {
    id: u32,
    at: u32,
    value: f64,
}

/// Where each part sits in the shared memory.
struct Layout {
    audio: usize,
    /// W1: the sidechain key (two channels), then the extra outputs (two channels each, up to
    /// [`PLUGIN_OUTS`]).
    key: usize,
    outs: usize,
    events: usize,
    points: usize,
    len: usize,
}

fn layout(max_block: usize) -> Layout {
    let align = |x: usize| x.div_ceil(64) * 64;
    let audio = align(std::mem::size_of::<Head>());
    let key = align(audio + 2 * max_block * 4);
    let outs = align(key + 2 * max_block * 4);
    let events = align(outs + 2 * PLUGIN_OUTS * max_block * 4);
    let points = align(events + EVENTS * std::mem::size_of::<RawEvent>());
    let len = align(points + POINTS * std::mem::size_of::<RawPoint>());
    Layout {
        audio,
        key,
        outs,
        events,
        points,
        len,
    }
}

fn kind_code(k: EventKind) -> u32 {
    match k {
        EventKind::Note => 0,
        EventKind::Cc => 1,
        EventKind::Bend => 2,
        EventKind::Pressure => 3,
        EventKind::NoteBend => 4,
        EventKind::NoteSlide => 5,
        EventKind::NotePressure => 6,
    }
}

fn kind_of(c: u32) -> EventKind {
    match c {
        1 => EventKind::Cc,
        2 => EventKind::Bend,
        3 => EventKind::Pressure,
        4 => EventKind::NoteBend,
        5 => EventKind::NoteSlide,
        6 => EventKind::NotePressure,
        _ => EventKind::Note,
    }
}

/// The shared block, mapped in this process, with its parts.
struct Shared {
    map: shm::Mapping,
    lay: Layout,
    max_block: usize,
    wake: wake::Waker,
    /// (Host side.) Its last block was waited for inside an audio callback: a track playing
    /// live, whose child [`begin_callback`] wakes ahead of the block.
    live: AtomicBool,
    /// (Host side.) It led a run played live in its last block ([`prewake`] at a callback's
    /// end).
    lead: AtomicBool,
    /// Its number (the last part of its name).
    id: u32,
    /// (Child side.) The next sandbox of a run, opened ([`Head::linked`]): kept until the child
    /// ends, so the audio loop may hold it while the control thread links another.
    link: AtomicPtr<Shared>,
}

// SAFETY: everything in the mapping both sides touch at once is an atomic; the audio, notes and
// points are written by one side only while the other waits for the job number (see the
// module's notes).
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn head(&self) -> &Head {
        // SAFETY: the mapping is at least `lay.len` bytes, aligned to a page, and Head is all
        // atomics (any bit pattern is valid).
        unsafe { &*(self.map.ptr() as *const Head) }
    }

    /// The block's left and right audio.
    #[allow(clippy::mut_from_ref)]
    unsafe fn audio(&self, n: usize) -> (&mut [f32], &mut [f32]) {
        let n = n.min(self.max_block);
        let p = self.map.ptr().add(self.lay.audio) as *mut f32;
        (
            std::slice::from_raw_parts_mut(p, n),
            std::slice::from_raw_parts_mut(p.add(self.max_block), n),
        )
    }

    /// The block's sidechain key, left and right (W1).
    #[allow(clippy::mut_from_ref)]
    unsafe fn key(&self, n: usize) -> (&mut [f32], &mut [f32]) {
        let n = n.min(self.max_block);
        let p = self.map.ptr().add(self.lay.key) as *mut f32;
        (
            std::slice::from_raw_parts_mut(p, n),
            std::slice::from_raw_parts_mut(p.add(self.max_block), n),
        )
    }

    /// Extra output `k`'s left and right (W1; `k` below [`PLUGIN_OUTS`]).
    #[allow(clippy::mut_from_ref)]
    unsafe fn out(&self, k: usize, n: usize) -> (&mut [f32], &mut [f32]) {
        let n = n.min(self.max_block);
        let k = k.min(PLUGIN_OUTS - 1);
        let p = (self.map.ptr().add(self.lay.outs) as *mut f32).add(k * 2 * self.max_block);
        (
            std::slice::from_raw_parts_mut(p, n),
            std::slice::from_raw_parts_mut(p.add(self.max_block), n),
        )
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn events(&self) -> &mut [RawEvent] {
        let p = self.map.ptr().add(self.lay.events) as *mut RawEvent;
        std::slice::from_raw_parts_mut(p, EVENTS)
    }

    #[allow(clippy::mut_from_ref)]
    unsafe fn points(&self) -> &mut [RawPoint] {
        let p = self.map.ptr().add(self.lay.points) as *mut RawPoint;
        std::slice::from_raw_parts_mut(p, POINTS)
    }

    fn set_transport(&self, t: &Transport) {
        let h = self.head();
        h.playing.store(t.playing as u32, Ordering::Relaxed);
        h.beats
            .store(t.beats & 0xffff | t.unit << 16, Ordering::Relaxed);
        let v = [
            t.position,
            t.offset,
            t.anchor.0,
            t.bpm.to_bits(),
            t.anchor.1.to_bits(),
            t.bar_from.to_bits(),
        ];
        for (slot, x) in h.t64.iter().zip(v) {
            slot.store(x, Ordering::Relaxed);
        }
    }

    fn transport(&self) -> Transport {
        let h = self.head();
        let v: [u64; 6] = std::array::from_fn(|i| h.t64[i].load(Ordering::Relaxed));
        let beats = h.beats.load(Ordering::Relaxed);
        Transport {
            playing: h.playing.load(Ordering::Relaxed) != 0,
            position: v[0],
            bpm: f64::from_bits(v[3]),
            beats: beats & 0xffff,
            unit: ripple_engine::meter_unit(beats >> 16),
            offset: v[1],
            anchor: (v[2], f64::from_bits(v[4])),
            bar_from: f64::from_bits(v[5]),
        }
    }
}

// ---- The host's side ----

/// What the app runs to make a sandbox: its own executable with `--plughost` first (the
/// desktop app's `main` hands that to [`child_main`]), unless set otherwise (tests use the
/// `ripple-plughost` binary).
type Program = (PathBuf, Vec<String>);
static HOST_EXE: OnceLock<Mutex<Option<Program>>> = OnceLock::new();

/// Sets the program (and the arguments before the sandbox's own) a sandbox runs.
pub fn set_host_exe(exe: PathBuf, args: Vec<String>) {
    *HOST_EXE.get_or_init(Default::default).lock().unwrap() = Some((exe, args));
}

fn host_exe() -> Result<Program, Error> {
    if let Some(x) = HOST_EXE.get().and_then(|m| m.lock().unwrap().clone()) {
        return Ok(x);
    }
    let exe = std::env::current_exe().map_err(|e| Error(e.to_string()))?;
    Ok((exe, vec!["--plughost".into()]))
}

/// The audio half of a sandboxed plug-in, for the engine (`Command::SetPlugin`). Real-time
/// safe: it writes the block into the shared memory, wakes the child and spins (bounded) for
/// the answer; nothing allocates, locks or blocks.
pub struct Sandboxed {
    shared: Arc<Shared>,
    crashed: Arc<AtomicBool>,
    /// Blocks that got no answer in time (stood in for), for the status; and every block.
    late: Arc<AtomicU64>,
    blocks: Arc<AtomicU64>,
    /// What plays for a block without an answer, and the way back (M26).
    conceal: conceal::Conceal,
    job: u32,
    /// Blocks in a row without an answer.
    missed: u32,
    /// Rendering an export: it waits as long as the plug-in takes (up to two seconds a block).
    offline: bool,
    /// The machine has one core: the wait gives the child the core now and then.
    share_core: bool,
    /// An instrument: silent through a block without an answer (an effect passes its input).
    instrument: bool,
    /// Parameter points set before this block's `process`.
    points: [RawPoint; POINTS],
    npoints: usize,
    release: bool,
    /// W1: the key for the next block ([`Plugin::set_key`]), written into the shared memory
    /// as the block goes; and whether the last block's extra outputs are there to read (it
    /// answered), and how many frames.
    key: [Vec<f32>; 2],
    keyed: bool,
    outs_ok: bool,
    outs_n: usize,
}

impl Sandboxed {
    /// Writes the key set for this block into the shared memory (the child is idle), or says
    /// there is none; the next block hears none unless set again.
    fn stage_key(&mut self, n: usize) {
        let sh = &*self.shared;
        let keyed = std::mem::take(&mut self.keyed);
        if keyed {
            // SAFETY: the child has answered its last job and waits for the next.
            let (l, r) = unsafe { sh.key(n) };
            l.copy_from_slice(&self.key[0][..l.len()]);
            r.copy_from_slice(&self.key[1][..r.len()]);
        }
        sh.head().keyed.store(keyed as u32, Ordering::Relaxed);
    }

    /// Spins until the child has answered job `self.job`, from `start` until its own limit
    /// `own` (or the callback's share, or soon after a callback's start if it began before:
    /// [`wait_limit_from`]); whether it did. Past [`YIELD_AFTER_NS`] it yields its core at each
    /// check, unless a callback waits for it.
    fn answer(&self, start: u64, own: u64) -> bool {
        let h = self.shared.head();
        let mut spins = 0u32;
        loop {
            if h.done.load(Ordering::Acquire) == self.job {
                return true;
            }
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if spins.is_multiple_of(256) {
                let now = now_ns();
                let limit = if self.offline {
                    own
                } else {
                    limit_from(now, start, own)
                };
                if now > limit || self.crashed.load(Ordering::Relaxed) {
                    return false;
                }
                // Past a short spin, give the core to a thread ready on it: the child, when
                // every core runs a host thread waiting for one (a yield with none ready
                // returns at once; it neither blocks nor locks). Not while a callback waits
                // for this worker (M26): under load a yield can lose the core for a while.
                if self.share_core || (now - start > YIELD_AFTER_NS && !callback_waits(now, start))
                {
                    std::thread::yield_now();
                }
            }
        }
    }

    /// Whether it can join a run this block: answered its last job, not crashed, in the same
    /// mode as the run's first, the block fits.
    fn ready_for_run(&self, n: usize, offline: bool) -> bool {
        self.offline == offline
            && self.missed == 0
            && n <= self.shared.max_block
            && !self.crashed.load(Ordering::Relaxed)
            && self.shared.head().done.load(Ordering::Acquire) == self.job
    }

    /// Whether its child hands its blocks to `next`'s: asks for it if not (the child's control
    /// side links it within a few tens of ms; until then the run goes one by one).
    fn linked_to(&self, next: &Sandboxed) -> bool {
        let h = self.shared.head();
        let want = next.shared.id.wrapping_add(1);
        if h.next.load(Ordering::Relaxed) != want {
            h.next.store(want, Ordering::Release);
        }
        h.linked.load(Ordering::Acquire) == want
    }

    /// Writes this block's parameter points, notes (none: inserts), length, release and
    /// transport, and its hand-off (`forward`, `fwd_job`), but not its audio or job number:
    /// the child is idle.
    fn stage(&mut self, n: usize, transport: &Transport, forward: u32, fwd_job: u32) {
        let sh = &*self.shared;
        let h = sh.head();
        // SAFETY: the child has answered its last job and waits for the next.
        unsafe {
            sh.points()[..self.npoints].copy_from_slice(&self.points[..self.npoints]);
        }
        h.events.store(0, Ordering::Relaxed);
        h.points.store(self.npoints as u32, Ordering::Relaxed);
        self.npoints = 0;
        h.frames.store(n as u32, Ordering::Relaxed);
        h.release
            .store(std::mem::take(&mut self.release) as u32, Ordering::Relaxed);
        sh.set_transport(transport);
        h.fwd_job.store(fwd_job, Ordering::Relaxed);
        h.forward.store(forward, Ordering::Relaxed);
        self.outs_ok = false;
        self.stage_key(n);
    }

    /// A block without the plug-in's answer (M26): its stand-in ([`conceal`]), the plug-in's
    /// own last sound mirrored, fading after a while to its input (an effect, whose input is
    /// still in `left` and `right`) or to silence (an instrument).
    fn stand_in(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.keyed = false;
        let effect = !self.instrument;
        self.conceal.stand_in(left, right, effect);
    }

    /// A block the plug-in answered (its output in `left` and `right`): kept for a stand-in,
    /// and after one crossfaded back in.
    fn heard(&mut self, left: &mut [f32], right: &mut [f32]) {
        let effect = !self.instrument;
        self.conceal.answered(left, right, effect);
    }

    /// A block it missed: counted, and the depth told if it was rendered ahead.
    fn missed_one(&mut self, ahead: bool) {
        self.missed = self.missed.saturating_add(1);
        self.late.fetch_add(1, Ordering::Relaxed);
        if ahead {
            ripple_engine::ahead::note_late();
        }
    }
}

impl Plugin for Sandboxed {
    fn process(
        &mut self,
        transport: &Transport,
        events: &[NoteEvent],
        left: &mut [f32],
        right: &mut [f32],
    ) {
        let n = left.len().min(right.len());
        let (left, right) = (&mut left[..n], &mut right[..n]);
        self.blocks.fetch_add(1, Ordering::Relaxed);
        self.outs_ok = false;
        let shared = self.shared.clone();
        let sh = &*shared;
        let h = sh.head();
        if self.crashed.load(Ordering::Relaxed) || n > sh.max_block {
            self.npoints = 0;
            return self.stand_in(left, right);
        }
        // Its own limit: the block's length and a millisecond (a plug-in slower than that is
        // late anyway), two seconds in an export. Inside an audio callback, no later than the
        // callback's share (asked again as it waits: a wait begun ahead, between callbacks,
        // tightens to it when the next callback starts and waits for it).
        let start = now_ns();
        // Waited for inside a callback (its track plays live): woken ahead of its next block.
        let live = !self.offline && wait_limit(start, u64::MAX) != u64::MAX;
        sh.live.store(live, Ordering::Relaxed);
        sh.lead.store(false, Ordering::Relaxed);
        // Rendered ahead and late: the engine renders deeper for a while (M25).
        let ahead = !live && !self.offline;
        let own = if self.offline {
            start + 2_000_000_000
        } else {
            start + 1_000_000 + n as u64 * 1_000_000_000 / ripple_engine::SAMPLE_RATE as u64
        };
        // The last block's answer never came: the child is still on it, or stuck. Rendered
        // ahead, once (the block after one that was late), wait for it within this block's
        // limit: it is usually just late, and this block then needn't be lost too. Inside a
        // callback (M26), or a child late again (stuck), stand in at once: the callback
        // doesn't wait for a child that is behind.
        if h.done.load(Ordering::Acquire) != self.job
            && (live || self.missed > 1 || !self.answer(start, own))
        {
            self.npoints = 0;
            self.missed_one(ahead);
            return self.stand_in(left, right);
        }
        self.conceal.keep_input(left, right);
        // SAFETY: the child doesn't touch the block between its answer and the next job.
        unsafe {
            let (l, r) = sh.audio(n);
            l.copy_from_slice(&left[..n]);
            r.copy_from_slice(&right[..n]);
            let ev = sh.events();
            let ne = events.len().min(EVENTS);
            for (slot, e) in ev.iter_mut().zip(&events[..ne]) {
                *slot = RawEvent {
                    at: e.at,
                    on: e.on as u32,
                    pitch: e.pitch as u32,
                    // The MPE channel rides above the kind (the block's layout is unchanged).
                    kind: kind_code(e.kind) | (e.channel as u32) << 8,
                    velocity: e.velocity,
                };
            }
            sh.points()[..self.npoints].copy_from_slice(&self.points[..self.npoints]);
            h.events.store(ne as u32, Ordering::Relaxed);
        }
        self.stage_key(n);
        h.points.store(self.npoints as u32, Ordering::Relaxed);
        self.npoints = 0;
        h.frames.store(n as u32, Ordering::Relaxed);
        h.release
            .store(std::mem::take(&mut self.release) as u32, Ordering::Relaxed);
        sh.set_transport(transport);
        h.forward.store(0, Ordering::Relaxed);
        self.job = self.job.wrapping_add(1);
        h.job.store(self.job, Ordering::SeqCst);
        if h.sleeping.load(Ordering::SeqCst) != 0 {
            sh.wake.wake(&h.job);
        }
        if self.answer(start, own) {
            self.missed = 0;
            // SAFETY: the child has answered this job and waits for the next.
            let (l, r) = unsafe { sh.audio(n) };
            left.copy_from_slice(l);
            right.copy_from_slice(r);
            self.heard(left, right);
            self.outs_ok = true;
            self.outs_n = n;
        } else {
            self.missed_one(ahead);
            self.stand_in(left, right);
        }
    }

    fn set_param(&mut self, id: u32, value: f64) {
        self.set_param_at(id, 0, value);
    }

    fn set_param_at(&mut self, id: u32, offset: u32, value: f64) {
        if self.npoints < POINTS {
            self.points[self.npoints] = RawPoint {
                id,
                at: offset,
                value: value.clamp(0.0, 1.0),
            };
            self.npoints += 1;
        }
    }

    fn release_all(&mut self) {
        self.release = true;
    }

    fn set_key(&mut self, key: Option<(&[f32], &[f32])>) {
        self.keyed = key.is_some();
        if let Some((l, r)) = key {
            let n = l.len().min(r.len()).min(self.shared.max_block);
            self.key[0][..n].copy_from_slice(&l[..n]);
            self.key[1][..n].copy_from_slice(&r[..n]);
            self.key[0][n..].fill(0.0);
            self.key[1][n..].fill(0.0);
        }
    }

    fn extra_outs(&self) -> usize {
        (self.shared.head().outs.load(Ordering::Relaxed) as usize).min(PLUGIN_OUTS)
    }

    fn extra_out(&self, k: usize, n: usize) -> Option<(&[f32], &[f32])> {
        if !self.outs_ok || k >= self.extra_outs() {
            return None;
        }
        // SAFETY: the child answered the last block and doesn't touch the memory until the
        // next job; the engine reads this right after `process`.
        let (l, r) = unsafe { self.shared.out(k, n.min(self.outs_n)) };
        Some((&*l, &*r))
    }

    fn sounding(&self) -> bool {
        !self.crashed.load(Ordering::Relaxed)
            && self.shared.head().sounding.load(Ordering::Relaxed) != 0
    }

    fn run_member(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    /// A run of sandboxed plug-ins in a chain, with one round trip for the block (M25): the
    /// host writes the block to the first child and what each of the others needs to theirs,
    /// and each child hands its result straight to the next one's memory and wakes it
    /// ([`hand_on`]); the host waits for the last. Bit for bit what one after another makes.
    /// If the run doesn't answer in time, the host takes back the hand-off where it has got
    /// to: the plug-ins that answered are heard, the rest are bypassed (or silent) for the
    /// block, as each would be alone. A run whose members aren't all ready (one late, crashed,
    /// or not yet linked to the next) goes one by one.
    fn process_run(
        &mut self,
        rest: &mut [Option<&mut (dyn Plugin + 'static)>],
        transport: &Transport,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        const RUN: usize = 8;
        let n = left.len().min(right.len());
        let offline = self.offline;
        if rest.is_empty() || rest.len() >= RUN {
            return false;
        }
        let mut m: [Option<&mut Sandboxed>; RUN] = Default::default();
        let k = rest.len() + 1;
        m[0] = Some(self);
        for (slot, p) in m[1..].iter_mut().zip(rest.iter_mut()) {
            let Some(s) = p
                .as_deref_mut()
                .and_then(|p| p.run_member())
                .and_then(|a| a.downcast_mut::<Sandboxed>())
            else {
                return false;
            };
            *slot = Some(s);
        }
        let m = &mut m[..k];
        // Every member ready, each linked to the next (asking for the links it lacks).
        let mut ok = true;
        for i in 0..k {
            let s = m[i].as_deref().expect("a member");
            ok &= s.ready_for_run(n, offline);
            if i + 1 < k {
                ok &= s.linked_to(m[i + 1].as_deref().expect("a member"));
            }
        }
        if !ok {
            return false;
        }
        let start = now_ns();
        let live = !offline && wait_limit(start, u64::MAX) != u64::MAX;
        // Its own limit: each member's, end to end, as one after another would have.
        let each = if offline {
            2_000_000_000
        } else {
            1_000_000 + n as u64 * 1_000_000_000 / ripple_engine::SAMPLE_RATE as u64
        };
        let own = start + each * k as u64;
        // Stage each (the last answers the host), the first last of all: its job starts the run.
        for i in (0..k).rev() {
            let (forward, fwd_job) = match m.get(i + 1).and_then(|x| x.as_deref()) {
                Some(next) => (next.shared.id.wrapping_add(1), next.job),
                None => (0, 0),
            };
            let s = m[i].as_deref_mut().expect("a member");
            s.shared.live.store(live, Ordering::Relaxed);
            s.shared.lead.store(live && i == 0, Ordering::Relaxed);
            s.stage(n, transport, forward, fwd_job);
            s.job = s.job.wrapping_add(1);
        }
        {
            let first = m[0].as_deref().expect("a member");
            let sh = &*first.shared;
            // SAFETY: the child is idle (ready_for_run).
            unsafe {
                let (l, r) = sh.audio(n);
                l.copy_from_slice(&left[..n]);
                r.copy_from_slice(&right[..n]);
            }
            let h = sh.head();
            h.job.store(first.job, Ordering::SeqCst);
            if h.sleeping.load(Ordering::SeqCst) != 0 {
                sh.wake.wake(&h.job);
            }
        }
        // Wait for the last.
        let share_core = m[0].as_deref().is_some_and(|s| s.share_core);
        let answered = {
            let last = m[k - 1].as_deref().expect("a member");
            let lh = last.shared.head();
            let mut spins = 0u32;
            loop {
                if lh.done.load(Ordering::Acquire) == last.job {
                    break true;
                }
                std::hint::spin_loop();
                spins = spins.wrapping_add(1);
                if spins.is_multiple_of(256) {
                    let now = now_ns();
                    let limit = if offline {
                        own
                    } else {
                        limit_from(now, start, own)
                    };
                    if now > limit
                        || m.iter()
                            .flatten()
                            .any(|s| s.crashed.load(Ordering::Relaxed))
                    {
                        break false;
                    }
                    if share_core || (now - start > YIELD_AFTER_NS && !callback_waits(now, start)) {
                        std::thread::yield_now();
                    }
                }
            }
        };
        for s in m.iter().flatten() {
            s.blocks.fetch_add(1, Ordering::Relaxed);
        }
        if answered {
            RUNS.fetch_add(1, Ordering::Relaxed);
            // Each member's result is in its own memory (each hands on a copy): kept for its
            // stand-in. Every member was playing (`ready_for_run`), so none crossfades back.
            for s in m.iter_mut().flatten() {
                s.missed = 0;
                let sh = s.shared.clone();
                // SAFETY: the run has answered: every child waits for its next job.
                let (l, r) = unsafe { sh.audio(n) };
                s.conceal.keep(l, r);
            }
            let last = m[k - 1].as_deref().expect("a member");
            // SAFETY: the last child has answered and waits for its next job.
            let (l, r) = unsafe { last.shared.audio(n) };
            left[..n].copy_from_slice(l);
            right[..n].copy_from_slice(r);
            return true;
        }
        // Too late: walk the run from the first. The members that answered are heard (the
        // last of them's result is in its own memory). From the first that hasn't, each is
        // late; at each, take back its hand-off if its child hasn't taken it yet: then the
        // ones after it never get this block (their job numbers go back), else go on to the
        // next, which has it or will (late too). Each late one stands in with its own last
        // sound, so the run's last plays the run's last block's sound, mirrored (M26).
        let mut late = false;
        let mut cut = false;
        for s in m.iter_mut().flatten() {
            let h = s.shared.head();
            if cut {
                s.job = s.job.wrapping_sub(1);
            } else if !late && h.done.load(Ordering::Acquire) == s.job {
                s.missed = 0;
                // SAFETY: it answered; its memory holds its result until its next job.
                let (l, r) = unsafe { s.shared.audio(n) };
                left[..n].copy_from_slice(l);
                right[..n].copy_from_slice(r);
                s.heard(&mut left[..n], &mut right[..n]);
                continue;
            } else {
                late = true;
                s.missed = s.missed.saturating_add(1);
                cut = h.forward.swap(0, Ordering::AcqRel) != 0;
            }
            s.late.fetch_add(1, Ordering::Relaxed);
            s.stand_in(&mut left[..n], &mut right[..n]);
        }
        if !live && !offline {
            ripple_engine::ahead::note_late();
        }
        true
    }

    // Not `live_only` (M24 referee): its track may be rendered ahead on a worker between
    // callbacks, where the wait for the child is off the audio callback; a wait the next
    // callback catches is held to that callback's share (`wait_limit`).

    fn latency(&self) -> u32 {
        self.shared.head().latency.load(Ordering::Relaxed)
    }
}

/// Blocks a run of sandboxes played with one round trip ([`Sandboxed::process_run`]).
static RUNS: AtomicU64 = AtomicU64::new(0);

/// How many blocks runs of sandboxed plug-ins have played handing the block on child to child
/// (in this process, so far): for tests and the isolate bench.
pub fn runs() -> u64 {
    RUNS.load(Ordering::Relaxed)
}

/// The control half of a sandboxed plug-in, on the UI thread: as [`crate::Vst3`]'s methods,
/// answered by the child over its standard input and output.
pub struct SandboxControl {
    pub info: ClassInfo,
    child: Mutex<Child>,
    input: Mutex<ChildStdin>,
    answers: Mutex<mpsc::Receiver<String>>,
    edits: Arc<Mutex<Vec<Edit>>>,
    latency_changed: Arc<AtomicBool>,
    shared: Arc<Shared>,
    crashed: Arc<AtomicBool>,
    late: Arc<AtomicU64>,
    blocks: Arc<AtomicU64>,
    /// The last state read from (or given to) the plug-in: what a reload brings back.
    last_state: Mutex<Vec<u8>>,
    /// Its slot in the list [`prewake`] reads.
    slot: Option<usize>,
}

/// How long a control request waits for the child's answer.
const ASK: Duration = Duration::from_secs(5);
/// How long opening the plug-in's window may take.
const EDITOR_ASK: Duration = Duration::from_secs(30);

impl SandboxControl {
    /// Whether the child is gone (crashed, or killed): the plug-in is silent until reloaded.
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::Relaxed)
    }

    /// Blocks the audio half stood in for ([`conceal`]) because no answer came in time.
    pub fn late(&self) -> u64 {
        self.late.load(Ordering::Relaxed)
    }

    /// Blocks the audio half has played (answered or not), for the share that came late.
    pub fn blocks(&self) -> u64 {
        self.blocks.load(Ordering::Relaxed)
    }

    /// The child's process id.
    pub fn pid(&self) -> u32 {
        self.child.lock().map(|c| c.id()).unwrap_or(0)
    }

    fn ask(&self, line: &str) -> Option<String> {
        self.ask_for(line, ASK)
    }

    fn ask_for(&self, line: &str, wait: Duration) -> Option<String> {
        if self.crashed() {
            return None;
        }
        let rx = self.answers.lock().ok()?;
        while rx.try_recv().is_ok() {} // answers to requests that timed out
        {
            let mut w = self.input.lock().ok()?;
            writeln!(w, "{line}").ok()?;
            w.flush().ok()?;
        }
        rx.recv_timeout(wait).ok()
    }

    pub fn params(&self) -> Vec<Param> {
        let Some(a) = self.ask("params") else {
            return Vec::new();
        };
        a.split('\u{1e}')
            .filter(|r| !r.is_empty())
            .filter_map(|r| {
                let f: Vec<&str> = r.split('\u{1f}').collect();
                Some(Param {
                    id: f.first()?.parse().ok()?,
                    steps: f.get(1)?.parse().ok()?,
                    default: f.get(2)?.parse().ok()?,
                    value: f.get(3)?.parse().ok()?,
                    name: f.get(4)?.to_string(),
                    units: f.get(5).unwrap_or(&"").to_string(),
                })
            })
            .collect()
    }

    pub fn param_text(&self, id: u32, value: f64) -> String {
        self.ask(&format!("text {id} {value}"))
            .unwrap_or_else(|| format!("{value:.2}"))
    }

    pub fn set_param(&self, id: u32, value: f64) {
        let _ = self.ask(&format!("set {id} {value}"));
    }

    pub fn show_param(&self, id: u32, value: f64) {
        let _ = self.ask(&format!("show {id} {value}"));
    }

    pub fn take_edits(&self) -> Vec<Edit> {
        self.edits
            .lock()
            .map(|mut e| std::mem::take(&mut *e))
            .unwrap_or_default()
    }

    pub fn refresh_latency(&self) -> Option<u32> {
        self.latency_changed
            .swap(false, Ordering::AcqRel)
            .then(|| self.shared.head().latency.load(Ordering::Relaxed))
    }

    /// The delay it adds, frames, as its sandbox last read it.
    pub fn latency(&self) -> u32 {
        self.shared.head().latency.load(Ordering::Relaxed)
    }

    /// The plug-in's state; after a crash, the last one read (or given).
    pub fn state(&self) -> Vec<u8> {
        match self.ask("state").and_then(|h| from_hex(&h)) {
            Some(s) => {
                if let Ok(mut l) = self.last_state.lock() {
                    l.clone_from(&s);
                }
                s
            }
            None => self
                .last_state
                .lock()
                .map(|l| l.clone())
                .unwrap_or_default(),
        }
    }

    /// Its sidechain input and extra outputs (W1), as its sandbox read them.
    pub fn buses(&self) -> crate::Buses {
        self.ask("buses")
            .map(|a| decode_buses(&a))
            .unwrap_or_default()
    }

    /// Whether the plug-in has a window of its own that its sandbox can show (on Windows;
    /// elsewhere only the test plug-in's headless one).
    pub fn has_editor(&self) -> bool {
        self.ask("haseditor").as_deref() == Some("1")
    }

    /// Opens the plug-in's window in its sandbox, owned by `owner` (the app's main window, an
    /// HWND; 0: none) and placed over it, the `cascade`th opened; or brings it to the front if
    /// open. Gives its size (client area, physical pixels).
    pub fn open_editor(&self, owner: isize, cascade: u32) -> Result<(i32, i32), Error> {
        view::allow_foreground(self.pid());
        // A big plug-in's window can take a while to build.
        match self.ask_for(&format!("editor {owner} {cascade}"), EDITOR_ASK) {
            Some(a) => match a.strip_prefix("open ").and_then(view::parse_size) {
                Some(s) => Ok(s),
                None => Err(Error(a)),
            },
            None => Err(Error("the plug-in's sandbox didn't answer".into())),
        }
    }

    /// The window's size while it is open.
    pub fn editor_size(&self) -> Option<(i32, i32)> {
        self.ask("editor?").as_deref().and_then(view::parse_size)
    }

    /// Resizes the open window as a person dragging its edge would; gives the size the
    /// plug-in settled on.
    pub fn drag_editor(&self, width: i32, height: i32) -> Option<(i32, i32)> {
        self.ask(&format!("editorsize {width} {height}"))
            .as_deref()
            .and_then(view::parse_size)
    }

    /// Closes the window, if open.
    pub fn close_editor(&self) {
        let _ = self.ask("close");
    }

    pub fn set_state(&self, bytes: &[u8]) -> Result<(), Error> {
        if let Ok(mut l) = self.last_state.lock() {
            *l = bytes.to_vec();
        }
        match self.ask(&format!("setstate {}", to_hex(bytes))).as_deref() {
            Some("ok") => Ok(()),
            Some(e) => Err(Error(e.to_string())),
            None => Err(Error("the plug-in's sandbox didn't answer".into())),
        }
    }
}

impl Drop for SandboxControl {
    fn drop(&mut self) {
        if let Some(i) = self.slot {
            unregister(i);
        }
        if let Ok(mut w) = self.input.lock() {
            let _ = writeln!(w, "quit");
            let _ = w.flush();
        }
        if let Ok(mut c) = self.child.lock() {
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until {
                if let Ok(Some(_)) = c.try_wait() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

static NEXT: AtomicU32 = AtomicU32::new(0);

/// Makes plug-in `cid` of the module at `path` in a sandbox of its own, ready for blocks of up
/// to `max_block` frames: its control half and its audio half (for the engine).
pub fn spawn(
    path: &Path,
    info: ClassInfo,
    max_block: usize,
    mode: Mode,
) -> Result<(SandboxControl, Sandboxed), Error> {
    let lay = layout(max_block);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("ripple-sbx-{}-{id}", std::process::id());
    let map =
        shm::Mapping::create(&name, lay.len).map_err(|e| Error(format!("shared memory: {e}")))?;
    let wake = wake::Waker::create(&name).map_err(|e| Error(format!("signal: {e}")))?;
    let shared = Arc::new(Shared {
        map,
        lay,
        max_block,
        wake,
        live: AtomicBool::new(false),
        lead: AtomicBool::new(false),
        id,
        link: AtomicPtr::new(std::ptr::null_mut()),
    });
    let h = shared.head();
    h.max_block.store(max_block as u32, Ordering::Relaxed);
    h.magic.store(MAGIC, Ordering::Release);
    let (exe, pre) = host_exe()?;
    let mut child = Command::new(exe)
        .args(pre)
        .arg(&name)
        .arg(path)
        .arg(to_hex(&info.cid))
        .arg(max_block.to_string())
        .arg(if mode == Mode::Offline {
            "offline"
        } else {
            "realtime"
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| Error(format!("couldn't start the plug-in's sandbox: {e}")))?;
    let input = child.stdin.take().ok_or(Error("no pipe".into()))?;
    let output = child.stdout.take().ok_or(Error("no pipe".into()))?;
    let (tx, rx) = mpsc::channel();
    let edits = Arc::new(Mutex::new(Vec::new()));
    let latency_changed = Arc::new(AtomicBool::new(false));
    let crashed = Arc::new(AtomicBool::new(false));
    {
        let (edits, latency_changed, crashed) =
            (edits.clone(), latency_changed.clone(), crashed.clone());
        std::thread::Builder::new()
            .name("ripple-sandbox-reader".into())
            .spawn(move || {
                for line in BufReader::new(output).lines() {
                    let Ok(line) = line else { break };
                    if let Some(rest) = line.strip_prefix("edit ") {
                        let f: Vec<&str> = rest.split(' ').collect();
                        let (Some(id), Some(value), Some(g)) = (
                            f.first().and_then(|x| x.parse().ok()),
                            f.get(1).and_then(|x| x.parse().ok()),
                            f.get(2),
                        ) else {
                            continue;
                        };
                        let gesture = match *g {
                            "begin" => Gesture::Begin,
                            "end" => Gesture::End,
                            _ => Gesture::Move,
                        };
                        if let Ok(mut e) = edits.lock() {
                            if e.len() < 4096 {
                                e.push(Edit { id, value, gesture });
                            }
                        }
                    } else if line == "latency" {
                        latency_changed.store(true, Ordering::Release);
                    } else if let Some(a) = line.strip_prefix("= ") {
                        let _ = tx.send(a.to_string());
                    } else if line == "=" {
                        let _ = tx.send(String::new());
                    }
                }
                // Its output closed: it ended (a crash, unless the host closed it).
                crashed.store(true, Ordering::SeqCst);
            })
            .map_err(|e| Error(e.to_string()))?;
    }
    let ctl = SandboxControl {
        info,
        child: Mutex::new(child),
        input: Mutex::new(input),
        answers: Mutex::new(rx),
        edits,
        latency_changed,
        shared: shared.clone(),
        crashed: crashed.clone(),
        late: Arc::new(AtomicU64::new(0)),
        blocks: Arc::new(AtomicU64::new(0)),
        last_state: Mutex::new(Vec::new()),
        slot: None,
    };
    // It says it is ready once its plug-in is made (or why it couldn't be).
    match ctl.ask("hello").as_deref() {
        Some("ready") => {}
        Some(e) => return Err(Error(e.to_string())),
        None => return Err(Error("the plug-in's sandbox didn't start".into())),
    }
    epoch(); // the deadlines' clock starts here, not on the audio thread
    let mut ctl = ctl;
    ctl.slot = register(&ctl.shared);
    let proc = Sandboxed {
        shared,
        crashed,
        late: ctl.late.clone(),
        blocks: ctl.blocks.clone(),
        // The last 5.3 ms at least (a block, if longer) to mirror.
        conceal: conceal::Conceal::new(max_block.max(256)),
        job: 0,
        missed: 0,
        offline: mode == Mode::Offline,
        share_core: std::thread::available_parallelism().map_or(true, |n| n.get() < 2),
        instrument: ctl.info.is_instrument(),
        points: [RawPoint::default(); POINTS],
        npoints: 0,
        release: false,
        key: [vec![0.0; max_block], vec![0.0; max_block]],
        keyed: false,
        outs_ok: false,
        outs_n: 0,
    };
    Ok((ctl, proc))
}

// ---- The child's side ----

/// The sandbox's program: `args` are what [`spawn`] passed (the shared memory's name, the
/// module's path, the class id in hex, the largest block, the mode). Loads the plug-in,
/// answers control requests on standard input, and runs blocks as they come. Never returns.
pub fn child_main(args: &[String]) -> ! {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = {
        let out = out.clone();
        move |line: &str| {
            if let Ok(mut o) = out.lock() {
                let _ = writeln!(o, "{line}");
                let _ = o.flush();
            }
        }
    };
    let fail = |msg: String| -> ! { fail_with(&say, msg) };
    let [name, path, cid, max_block, mode] = args else {
        fail("bad arguments".into())
    };
    let max_block: usize = max_block.parse().unwrap_or(0);
    let Some(cid) = from_hex(cid).and_then(|c| <[u8; 16]>::try_from(c).ok()) else {
        fail("bad class id".into())
    };
    let mode = if mode == "offline" {
        Mode::Offline
    } else {
        Mode::Realtime
    };
    let lay = layout(max_block);
    let map = match shm::Mapping::open(name, lay.len) {
        Ok(m) => m,
        Err(e) => fail(format!("shared memory: {e}")),
    };
    let wake = match wake::Waker::open(name) {
        Ok(w) => w,
        Err(e) => fail(format!("signal: {e}")),
    };
    let shared = Arc::new(Shared {
        map,
        lay,
        max_block,
        wake,
        live: AtomicBool::new(false),
        lead: AtomicBool::new(false),
        id: id_of(name).unwrap_or(u32::MAX),
        link: AtomicPtr::new(std::ptr::null_mut()),
    });
    if shared.head().magic.load(Ordering::Acquire) != MAGIC {
        fail("the shared memory isn't the host's".into());
    }
    // The plug-in is made on its UI thread, which then serves the control side (requests on
    // standard input, one a line; the plug-in's own edits and latency changes polled between
    // them) and pumps its window's messages ([`view`]). Its audio half comes back here.
    let (made, proc) = mpsc::sync_channel(1);
    {
        let say = say.clone();
        let shared = shared.clone();
        let path = PathBuf::from(path);
        let name = name.clone();
        std::thread::Builder::new()
            .name("ripple-sandbox-ui".into())
            .spawn(move || {
                view::ui_thread();
                let module = match Module::load(&path) {
                    Ok(m) => m,
                    Err(e) => fail_with(&say, e.to_string()),
                };
                let (ctl, proc) = match module.instantiate_in(&cid, max_block, mode) {
                    Ok(x) => x,
                    Err(e) => fail_with(&say, e.to_string()),
                };
                shared
                    .head()
                    .latency
                    .store(proc.latency(), Ordering::Relaxed);
                shared
                    .head()
                    .outs
                    .store(proc.extra_outs().min(PLUGIN_OUTS) as u32, Ordering::Relaxed);
                let _ = made.send(proc);
                // The module stays loaded: this never returns.
                control(module, ctl, shared, name, say)
            })
            .expect("a thread");
    }
    // (If the plug-in can't be made, its UI thread ends the process with why.)
    let Ok(mut proc) = proc.recv() else {
        loop {
            std::thread::park();
        }
    };
    shared.head().ready.store(1, Ordering::Release);

    // The audio side: blocks as they come, on a thread raised as the host's audio thread is.
    audio_thread();
    let mut events: Vec<NoteEvent> = Vec::with_capacity(EVENTS);
    // The last job answered: the host's first comes after it, perhaps already (once the control
    // thread has said hello, before this line runs), so it isn't missed.
    let mut last = shared.head().done.load(Ordering::Acquire);
    loop {
        let h = shared.head();
        let job = wait_job(&shared, last);
        last = job;
        let n = (h.frames.load(Ordering::Relaxed) as usize).min(max_block);
        // SAFETY: the host wrote this job's block and waits for the answer.
        unsafe {
            events.clear();
            let ne = (h.events.load(Ordering::Relaxed) as usize).min(EVENTS);
            for e in &shared.events()[..ne] {
                events.push(NoteEvent {
                    at: e.at,
                    on: e.on != 0,
                    pitch: e.pitch.min(127) as u8,
                    velocity: e.velocity,
                    kind: kind_of(e.kind & 0xff),
                    channel: (e.kind >> 8) as u8,
                });
            }
            let np = (h.points.load(Ordering::Relaxed) as usize).min(POINTS);
            for p in &shared.points()[..np] {
                proc.set_param_at(p.id, p.at, p.value);
            }
            if h.release.load(Ordering::Relaxed) != 0 {
                proc.release_all();
            }
            let t = shared.transport();
            if h.keyed.load(Ordering::Relaxed) != 0 {
                let (kl, kr) = shared.key(n);
                proc.set_key(Some((kl, kr)));
            }
            let (l, r) = shared.audio(n);
            proc.process(&t, &events, l, r);
            // Its extra outputs, for the host to hand on (W1).
            let outs = (h.outs.load(Ordering::Relaxed) as usize).min(PLUGIN_OUTS);
            for k in 0..outs {
                if let Some((xl, xr)) = proc.extra_out(k, n) {
                    let (ol, or) = shared.out(k, xl.len().min(xr.len()));
                    ol.copy_from_slice(&xl[..ol.len()]);
                    or.copy_from_slice(&xr[..or.len()]);
                }
            }
        }
        h.sounding.store(proc.sounding() as u32, Ordering::Relaxed);
        h.latency.store(proc.latency(), Ordering::Relaxed);
        // A run: hand the block straight to the next sandbox, unless the host took the
        // hand-off back (it gave up on the run) or the link isn't the one it names. Its block
        // is written before this one answers, and started after: the host, once it sees an
        // answer, may write this memory again, and a run's last answer comes after every
        // other's.
        let to = h.forward.load(Ordering::Acquire);
        let next = if to != 0 && h.forward.swap(0, Ordering::AcqRel) == to {
            let next = shared.link.load(Ordering::Acquire);
            // SAFETY: a linked sandbox stays mapped until this process ends (`control`).
            unsafe { next.as_ref() }.filter(|x| x.id.wrapping_add(1) == to)
        } else {
            None
        };
        let fwd_job = h.fwd_job.load(Ordering::Relaxed);
        if let Some(next) = next {
            pass_on(&shared, next, n);
        }
        h.done.store(job, Ordering::Release);
        if let Some(next) = next {
            start(next, fwd_job);
        }
    }
}

/// Copies the block in `from` (`n` frames, processed) into the sandbox `to`, whose notes,
/// points and transport the host has already written.
fn pass_on(from: &Shared, to: &Shared, n: usize) {
    let n = n.min(to.max_block);
    // SAFETY: the host wrote `to`'s block but its audio, and waits: nothing else touches it.
    unsafe {
        let (l, r) = from.audio(n);
        let (tl, tr) = to.audio(n);
        tl.copy_from_slice(l);
        tr.copy_from_slice(r);
    }
}

/// Gives the sandbox `to` its job `job` (its block written), waking its child if it sleeps.
fn start(to: &Shared, job: u32) {
    let h = to.head();
    h.job.store(job, Ordering::SeqCst);
    if h.sleeping.load(Ordering::SeqCst) != 0 {
        to.wake.wake(&h.job);
    }
}

/// A sandbox's number, the last part of its name.
fn id_of(name: &str) -> Option<u32> {
    name.rsplit_once('-')?.1.parse().ok()
}

/// The name of sandbox `id` made by the same host as the one named `name`.
fn sibling(name: &str, id: u32) -> Option<String> {
    Some(format!("{}-{id}", name.rsplit_once('-')?.0))
}

/// The most sandboxes a child links to in its life (each stays mapped until it ends).
const LINKS: usize = 64;

/// On the child's control thread: opens the sandbox the host asks this one to hand its blocks
/// on to ([`Head::next`]), if it isn't the one linked, and says so ([`Head::linked`]).
fn relink(shared: &Shared, name: &str, kept: &mut Vec<Arc<Shared>>) {
    let h = shared.head();
    let want = h.next.load(Ordering::Acquire);
    if want == h.linked.load(Ordering::Acquire) {
        return;
    }
    let opened = (want != 0 && kept.len() < LINKS)
        .then(|| sibling(name, want - 1))
        .flatten()
        .and_then(|other| {
            let lay = layout(shared.max_block);
            let map = shm::Mapping::open(&other, lay.len).ok()?;
            let wake = wake::Waker::open(&other).ok()?;
            let next = Arc::new(Shared {
                map,
                lay,
                max_block: shared.max_block,
                wake,
                live: AtomicBool::new(false),
                lead: AtomicBool::new(false),
                id: want - 1,
                link: AtomicPtr::new(std::ptr::null_mut()),
            });
            (next.head().magic.load(Ordering::Acquire) == MAGIC
                && next.head().max_block.load(Ordering::Relaxed) as usize == shared.max_block)
                .then_some(next)
        });
    match opened {
        Some(next) => {
            shared
                .link
                .store(Arc::as_ptr(&next) as *mut Shared, Ordering::Release);
            kept.push(next);
            h.linked.store(want, Ordering::Release);
        }
        None => {
            shared.link.store(std::ptr::null_mut(), Ordering::Release);
            h.linked.store(0, Ordering::Release);
        }
    }
}

/// How long a thread of the host spins for a child's answer before it yields its core at each
/// check: the child may need that core. The child usually answers sooner (it spins, or
/// wakes in tens of µs).
pub const YIELD_AFTER_NS: u64 = 20_000;

/// How long a child spins for its next job before it sleeps (M24 referee: it was 300 µs).
/// Jobs come once a block (1.3 ms at 64 frames), so a spin only catches the next one when
/// they come back to back (blocks rendered ahead to catch up, an export, a Pd patch's several
/// ticks in a block); a long one burned 300 µs a block in every child, 7 cores' worth for 32
/// sandboxed plug-ins at 64 frames, which the children and the engine's workers then fought
/// for. A raised child ([`audio_thread`]) wakes in a few µs.
pub const CHILD_SPIN: Duration = Duration::from_micros(40);

/// How long a child the host woke ahead of its job at a callback's start ([`begin_callback`])
/// spins for it: the job comes within the callback, before its share's end. (A run's first,
/// woken at a callback's end, spins until a millisecond past the next one's start.)
pub const PREWAKE_SPIN: Duration = Duration::from_millis(2);

/// Waits for a job after `last` on `job`: spinning for [`CHILD_SPIN`] (the next may come at
/// once), then asleep (`sleeping` set) until the host wakes it through `wake`. Woken ahead of
/// its job (`prewake` set by the host to a time in µs), it spins that long before sleeping again.
pub fn wait_for_job(
    job: &AtomicU32,
    sleeping: &AtomicU32,
    prewake: Option<&AtomicU32>,
    wake: &wake::Waker,
    last: u32,
) -> u32 {
    let mut start = Instant::now();
    let mut spin = CHILD_SPIN;
    let mut spins = 0u32;
    loop {
        let j = job.load(Ordering::Acquire);
        if j != last {
            return j;
        }
        spins = spins.wrapping_add(1);
        std::hint::spin_loop();
        if !spins.is_multiple_of(64) {
            continue;
        }
        if start.elapsed() < spin {
            // The host's thread may wait for something on this core (another child's
            // answer, or its own turn): at the same priority, let it.
            std::thread::yield_now();
            continue;
        }
        sleeping.store(1, Ordering::SeqCst);
        if job.load(Ordering::SeqCst) == last {
            wake.wait(job, last, Duration::from_millis(50));
        }
        sleeping.store(0, Ordering::SeqCst);
        (start, spin) = match prewake.map(|p| p.swap(0, Ordering::SeqCst)) {
            Some(us @ 1..) => (Instant::now(), Duration::from_micros(us as u64)),
            _ => (start, CHILD_SPIN),
        };
    }
}

fn wait_job(shared: &Shared, last: u32) -> u32 {
    let h = shared.head();
    wait_for_job(&h.job, &h.sleeping, Some(&h.prewake), &shared.wake, last)
}

/// Makes this thread (a child's audio loop) an audio thread, as the host's workers are: on
/// Windows it joins MMCSS's "Pro Audio" task (or, failing that, takes the time-critical
/// priority); on macOS the user-interactive class. On Linux the host's threads aren't raised,
/// so neither is the child, unless `RIPPLE_CHILD_FIFO` names a `SCHED_FIFO` priority (the
/// isolate bench's real-time mode, which raises its own threads to the same). At the same
/// priority as the threads that wait for it, which yield their core while they wait
/// ([`YIELD_AFTER_NS`]), it gets a core however busy the host's threads are: below them it
/// starved whenever they all spun for their children. Denormals are flushed to zero as on the
/// host's audio thread, so a plug-in's tail costs what it does in the app.
pub fn audio_thread() {
    #[cfg(target_arch = "x86_64")]
    #[allow(deprecated)]
    // SAFETY: sets only FTZ (bit 15) and DAZ (bit 6) of this thread's MXCSR.
    unsafe {
        use std::arch::x86_64::{_mm_getcsr, _mm_setcsr};
        _mm_setcsr(_mm_getcsr() | 0x8040);
    }
    #[cfg(windows)]
    {
        #[link(name = "avrt")]
        extern "system" {
            fn AvSetMmThreadCharacteristicsW(task: *const u16, index: *mut u32) -> isize;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_TIME_CRITICAL: i32 = 15;
        let task: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
        let mut index = 0u32;
        // SAFETY: a NUL-terminated task name and a valid out-pointer; the calls only change
        // this thread's scheduling.
        unsafe {
            if AvSetMmThreadCharacteristicsW(task.as_ptr(), &mut index) == 0 {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            }
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(priority) = std::env::var("RIPPLE_CHILD_FIFO")
        .ok()
        .and_then(|p| p.parse::<i32>().ok())
    {
        set_fifo(priority);
    }
    #[cfg(target_os = "macos")]
    {
        extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
        // SAFETY: changes only this thread's class.
        unsafe {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
        }
    }
}

/// Puts this thread in `SCHED_FIFO` at `priority` (Linux; quietly refused without the
/// capability or an rtkit limit). Whether it took.
#[cfg(target_os = "linux")]
pub fn set_fifo(priority: i32) -> bool {
    #[repr(C)]
    struct SchedParam {
        priority: i32,
    }
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_setschedparam(t: usize, policy: i32, p: *const SchedParam) -> i32;
    }
    const SCHED_FIFO: i32 = 1;
    let p = SchedParam { priority };
    // SAFETY: this thread's own handle and a valid parameter block.
    unsafe { pthread_setschedparam(pthread_self(), SCHED_FIFO, &p) == 0 }
}

/// Says why the child couldn't start, as the answer to the host's first request ("hello"),
/// then ends.
fn fail_with(say: &dyn Fn(&str), msg: String) -> ! {
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    say(&format!("= {}", msg.replace('\n', " ")));
    std::process::exit(2)
}

/// The child's UI thread, for ever: the control lines (and the window's messages) as they
/// come, and the plug-in's own edits and latency changes every 20 ms.
fn control(
    _module: Arc<Module>,
    ctl: crate::Vst3,
    shared: Arc<Shared>,
    name: String,
    say: impl Fn(&str) + 'static,
) -> ! {
    let pump = view::Pump::new();
    let mut kept = Vec::new();
    let (tx, rx) = mpsc::channel::<Option<String>>();
    let nudge = pump.nudger();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        return;
                    }
                    nudge.nudge();
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
        nudge.nudge();
    });
    pump.run(move || serve(&ctl, &shared, &say, &rx, &name, &mut kept))
}

/// One turn of the UI thread's service: the plug-in's own edits and latency changes, then
/// every control line waiting.
fn serve(
    ctl: &crate::Vst3,
    shared: &Shared,
    say: &impl Fn(&str),
    rx: &mpsc::Receiver<Option<String>>,
    name: &str,
    kept: &mut Vec<Arc<Shared>>,
) {
    for e in ctl.take_edits() {
        let g = match e.gesture {
            Gesture::Begin => "begin",
            Gesture::Move => "move",
            Gesture::End => "end",
        };
        say(&format!("edit {} {} {g}", e.id, e.value));
    }
    if let Some(l) = ctl.refresh_latency() {
        shared.head().latency.store(l, Ordering::Relaxed);
        say("latency");
    }
    relink(shared, name, kept);
    loop {
        let line = match rx.try_recv() {
            Ok(Some(l)) => l,
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => std::process::exit(0),
            Err(mpsc::TryRecvError::Empty) => return,
        };
        let mut f = line.splitn(3, ' ');
        let cmd = f.next().unwrap_or("");
        let a = f.next().unwrap_or("");
        let b = f.next().unwrap_or("");
        let num = |s: &str| s.parse::<f64>().unwrap_or(0.0);
        let answer = match cmd {
            "hello" => "ready".to_string(),
            "params" => ctl
                .params()
                .iter()
                .map(|p| {
                    let clean = |s: &str| s.replace(['\u{1e}', '\u{1f}', '\n', '\r'], " ");
                    format!(
                        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1e}",
                        p.id,
                        p.steps,
                        p.default,
                        p.value,
                        clean(&p.name),
                        clean(&p.units)
                    )
                })
                .collect(),
            "text" => ctl
                .param_text(a.parse().unwrap_or(0), num(b))
                .replace('\n', " "),
            "set" => {
                ctl.set_param(a.parse().unwrap_or(0), num(b));
                String::new()
            }
            "show" => {
                ctl.show_param(a.parse().unwrap_or(0), num(b));
                String::new()
            }
            "state" => to_hex(&ctl.state()),
            "setstate" => match from_hex(a).map(|s| ctl.set_state(&s)) {
                Some(Ok(())) => "ok".into(),
                Some(Err(e)) => e.to_string(),
                None => "bad state".into(),
            },
            "haseditor" => if ctl.has_editor() { "1" } else { "0" }.into(),
            "buses" => encode_buses(&ctl.buses()),
            // The plug-in's window: "open W H", or why not.
            "editor" => match view::open(ctl, a.parse().unwrap_or(0), b.parse().unwrap_or(0)) {
                Ok((w, h)) => format!("open {w} {h}"),
                Err(e) => e.replace('\n', " "),
            },
            "editor?" => view::size().map_or(String::new(), |(w, h)| format!("{w} {h}")),
            "editorsize" => {
                let (w, h) = view::parse_size(&format!("{a} {b}")).unwrap_or((0, 0));
                view::drag_to(w, h).map_or(String::new(), |(w, h)| format!("{w} {h}"))
            }
            "close" => {
                view::close();
                String::new()
            }
            "quit" => {
                view::close();
                std::process::exit(0)
            }
            _ => "unknown".into(),
        };
        if answer.is_empty() {
            say("=");
        } else {
            say(&format!("= {answer}"));
        }
    }
}

/// A plug-in's buses as a control line's answer: records split by 0x1e, fields by 0x1f; `k`
/// and its sidechain's name, then `o`, name, channels and first channel per extra output.
fn encode_buses(b: &crate::Buses) -> String {
    let clean = |s: &str| s.replace(['\u{1e}', '\u{1f}', '\n', '\r'], " ");
    let mut out = String::new();
    if let Some(k) = &b.key {
        out += &format!("k\u{1f}{}\u{1e}", clean(k));
    }
    for o in &b.outs {
        out += &format!(
            "o\u{1f}{}\u{1f}{}\u{1f}{}\u{1e}",
            clean(&o.name),
            o.channels,
            o.first
        );
    }
    out
}

fn decode_buses(a: &str) -> crate::Buses {
    let mut b = crate::Buses::default();
    for r in a.split('\u{1e}').filter(|r| !r.is_empty()) {
        let f: Vec<&str> = r.split('\u{1f}').collect();
        match f.first() {
            Some(&"k") => b.key = Some(f.get(1).unwrap_or(&"").to_string()),
            Some(&"o") => b.outs.push(crate::OutBus {
                name: f.get(1).unwrap_or(&"").to_string(),
                channels: f.get(2).and_then(|x| x.parse().ok()).unwrap_or(2),
                first: f.get(3).and_then(|x| x.parse().ok()).unwrap_or(3),
            }),
            _ => {}
        }
    }
    b
}

/// Bytes as hex digits (the control lines carry states and patches so).
pub fn to_hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(2 * b.len());
    for &x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 15) as usize] as char);
    }
    s
}

/// Hex digits as bytes; `None` if they aren't.
pub fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buses_cross_the_control_line() {
        let b = crate::Buses {
            key: Some("Side\u{1f}chain".into()),
            outs: vec![
                crate::OutBus {
                    name: "Drums".into(),
                    channels: 2,
                    first: 3,
                },
                crate::OutBus {
                    name: "Click".into(),
                    channels: 1,
                    first: 5,
                },
            ],
        };
        let back = decode_buses(&encode_buses(&b));
        assert_eq!(back.key.as_deref(), Some("Side chain"));
        assert_eq!(back.outs, b.outs);
        assert_eq!(back.outs[1].label(), "5");
        assert_eq!(decode_buses(""), crate::Buses::default());
    }

    #[test]
    fn hex_goes_both_ways() {
        let b = [0u8, 1, 0x7f, 0x80, 0xff];
        assert_eq!(to_hex(&b), "00017f80ff");
        assert_eq!(from_hex("00017f80ff").unwrap(), b);
        assert!(from_hex("0").is_none());
        assert!(from_hex("zz").is_none());
    }

    #[test]
    fn one_deadline_for_the_whole_callback() {
        let ms = 1_000_000;
        let period = 128 * 1_000_000_000 / 48_000; // 2.67 ms
        let own = |now: u64| now + ms + period;
        // No callback marked: each plug-in's own limit.
        assert_eq!(wait_limit_at(5 * ms, own(5 * ms), 0, 0, 0), own(5 * ms));
        // In a callback that began at 10 ms: 70% of its block, for the first plug-in...
        let share = 10 * ms + (period as f64 * CALLBACK_SHARE) as u64;
        assert_eq!(
            wait_limit_at(10 * ms, own(10 * ms), 10 * ms, 0, period),
            share
        );
        // ...and for one after a stuck one used it up: no more waiting, not another block.
        assert_eq!(
            wait_limit_at(share + 1, own(share), 10 * ms, 0, period),
            share
        );
        assert!(share - 10 * ms < period, "the callback stays on time");
        // A callback marked long ago and never ended: none is running.
        assert_eq!(
            wait_limit_at(30 * ms, own(30 * ms), 10 * ms, 0, period),
            own(30 * ms)
        );
        // A short own limit still wins.
        assert_eq!(
            wait_limit_at(10 * ms, 10 * ms + 100, 10 * ms, 0, period),
            10 * ms + 100
        );
    }

    #[test]
    fn a_wait_ahead_keeps_its_own_limit_until_the_next_callback_starts() {
        let ms = 1_000_000;
        let period = 64 * 1_000_000_000 / 48_000; // 1.33 ms
                                                  // The callback began at 10 ms and ended 0.2 ms later; a worker renders ahead.
        let (start, end) = (10 * ms, 10 * ms + ms / 5);
        let began = end + ms / 10;
        let own = began + ms + period;
        assert_eq!(wait_limit_at(began, own, start, end, period), own);
        // Still waiting when the next callback starts: no later than that one's share.
        let next = start + period;
        let share = next + (period as f64 * CALLBACK_SHARE) as u64;
        assert_eq!(
            wait_limit_at(next + 1, own, next, end, period),
            share.min(own)
        );
        assert!(share < own, "the callback isn't held past its share");
        // Its end marked: its own limit again.
        assert_eq!(
            wait_limit_at(next + ms / 2, own, next, next + ms / 4, period),
            own
        );
    }

    /// M26: a wait begun ahead (on a worker) that the next callback finds still going gives
    /// up soon after that callback's start, which waits for it; one begun inside the callback
    /// keeps the share.
    #[test]
    fn a_wait_begun_ahead_gives_up_soon_after_the_next_callback_starts() {
        let ms = 1_000_000;
        let period = 64 * 1_000_000_000 / 48_000; // 1.33 ms
        let (start, end) = (10 * ms, 10 * ms + ms / 5);
        let began = end + ms / 10;
        let own = began + ms + period;
        // Between callbacks: its own limit.
        assert_eq!(wait_limit_from(began, began, own, start, end, period), own);
        let next = start + period;
        let grace = next + (period as f64 * AHEAD_GRACE) as u64;
        let share = next + (period as f64 * CALLBACK_SHARE) as u64;
        assert_eq!(
            wait_limit_from(next + 1, began, own, next, end, period),
            grace
        );
        assert!(grace < share);
        // Begun inside the callback: the share, as before.
        assert_eq!(
            wait_limit_from(next + 1, next + 1, own, next, end, period),
            share.min(own)
        );
        // Its end marked: its own limit again.
        assert_eq!(
            wait_limit_from(next + ms / 2, began, own, next, next + ms / 4, period),
            own
        );
    }

    #[test]
    fn a_call_waits_within_the_callback_its_own_time_between_and_long_offline() {
        let ms = 1_000_000;
        let period = 64 * 1_000_000_000 / 48_000; // 1.33 ms
        let share = 10 * ms + (period as f64 * CALLBACK_SHARE) as u64;
        // Inside the callback (begun at 10 ms, running): no later than its share.
        assert_eq!(
            call_limit_at(10 * ms, 10 * ms, 5 * ms, 10 * ms, 0, period),
            share
        );
        assert_eq!(
            call_limit_at(10 * ms, 10 * ms, 100, 10 * ms, 0, period),
            10 * ms + 100
        );
        // After the callback's end (a worker rendering ahead): its own limit.
        let end = 10 * ms + ms / 5;
        assert_eq!(
            call_limit_at(end + 1, end + 1, ms, 10 * ms, end, period),
            end + 1 + ms
        );
        // Nothing marked lately, or ever: patient (an export).
        assert_eq!(
            call_limit_at(500 * ms, 500 * ms, ms, 10 * ms, end, period),
            2500 * ms
        );
        assert_eq!(call_limit_at(5 * ms, 5 * ms, ms, 0, 0, 0), 2005 * ms);
    }

    #[test]
    fn begin_callback_marks_a_deadline_inside_the_block() {
        begin_callback(256);
        let period = CALLBACK_PERIOD.load(Ordering::Relaxed);
        let start = CALLBACK_START.load(Ordering::Acquire);
        assert_eq!(period, 256 * 1_000_000_000 / 48_000);
        let now = now_ns();
        let d = wait_limit(now, now + 10 * period);
        assert!(d <= start + period, "within the callback's block");
        end_callback();
        let now = now_ns();
        assert_eq!(wait_limit(now, now + 10 * period), now + 10 * period);
    }

    #[test]
    fn a_live_sleeping_child_is_woken_at_the_callbacks_start_and_its_slot_freed() {
        let name = format!("ripple-sbx-test-{}", std::process::id());
        let lay = layout(64);
        let shared = Arc::new(Shared {
            map: shm::Mapping::create(&name, lay.len).unwrap(),
            lay,
            max_block: 64,
            wake: wake::Waker::create(&name).unwrap(),
            live: AtomicBool::new(false),
            lead: AtomicBool::new(false),
            id: 0,
            link: AtomicPtr::new(std::ptr::null_mut()),
        });
        let slot = register(&shared).expect("a free slot");
        assert_eq!(Arc::strong_count(&shared), 2);
        let h = shared.head();
        h.sleeping.store(1, Ordering::SeqCst);
        // Not live (rendered ahead): left asleep.
        prewake(false);
        assert_eq!(h.prewake.load(Ordering::SeqCst), 0);
        // Live but no run's first: left asleep at a callback's end.
        shared.live.store(true, Ordering::Relaxed);
        prewake(true);
        assert_eq!(h.prewake.load(Ordering::SeqCst), 0);
        // Live: woken at its start, told why.
        prewake(false);
        assert_eq!(
            h.prewake.load(Ordering::SeqCst) as u128,
            PREWAKE_SPIN.as_micros()
        );
        // A child that spun for it sees the flag once and spins the longer time.
        let job = AtomicU32::new(7);
        let (sleeping, flag) = (AtomicU32::new(0), AtomicU32::new(1));
        let t = Instant::now();
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(Duration::from_millis(1));
                job.store(8, Ordering::SeqCst);
                shared.wake.wake(&job);
            });
            assert_eq!(
                wait_for_job(&job, &sleeping, Some(&flag), &shared.wake, 7),
                8
            );
        });
        assert!(t.elapsed() < Duration::from_millis(60));
        unregister(slot);
        assert_eq!(Arc::strong_count(&shared), 1, "the list's count given back");
    }

    #[test]
    fn the_parts_fit_and_line_up() {
        let l = layout(1024);
        assert!(l.audio >= std::mem::size_of::<Head>());
        assert!(l.key >= l.audio + 2 * 1024 * 4);
        assert!(l.outs >= l.key + 2 * 1024 * 4);
        assert!(l.events >= l.outs + 2 * PLUGIN_OUTS * 1024 * 4);
        assert_eq!((l.key % 64, l.outs % 64), (0, 0));
        assert!(l.len >= l.points + POINTS * std::mem::size_of::<RawPoint>());
        assert_eq!(l.audio % 64, 0);
    }
}
