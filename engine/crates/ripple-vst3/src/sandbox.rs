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
//!   and bumped its answer, or until a deadline. Inside an audio callback that marked itself
//!   ([`begin_callback`]) the deadline is the callback's own, shared by every sandboxed
//!   plug-in in it (70% of the block's length from its start), so one stuck child, or several
//!   slow ones in series, can't make the callback late; elsewhere it is the block's length plus
//!   a millisecond. A block that times out is skipped (the child's answer, if it comes later,
//!   is dropped), and so is every block once the child is gone. An effect is bypassed through
//!   such a block (its input passes on, dry), an instrument is silent.
//! - The child spins briefly after each block for the next (the next block comes within
//!   milliseconds), then sleeps on the job number.
//!
//! Everything else (parameters, their text, the state, the plug-in's own edits and latency
//! changes) goes over the child's standard input and output as lines of text, on the control
//! side. The child's output closing is how the host hears a crash.
//!
//! Plug-in windows stay with plug-ins run in the app itself: a sandboxed plug-in shows its
//! parameters as knobs only. Plug-ins run in sandboxes by default (the desktop's setting, with
//! a per-plug-in "run in the app"); see the README for the cost measured.

use crate::{ClassInfo, Edit, Error, Gesture, Mode, Module, Param};
use ripple_engine::{EventKind, NoteEvent, Plugin, Transport};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Shared memory and the wake-up between two processes (also the desktop's isolated Pd
/// patches').
pub mod shm;
pub mod wake;

/// The most notes and parameter points one block carries across.
pub const EVENTS: usize = 512;
pub const POINTS: usize = 256;
const MAGIC: u32 = 0x5258_5342; // "RXSB"

/// The share of a block's length (from the callback's start) that sandboxed plug-ins may take
/// in all, waiting for their children: the rest is the engine's and the driver's.
pub const CALLBACK_SHARE: f64 = 0.7;

/// The audio callback now running: its start and its block's length (ns since [`epoch`]).
static CALLBACK_START: AtomicU64 = AtomicU64::new(0);
static CALLBACK_PERIOD: AtomicU64 = AtomicU64::new(0);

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
}

/// When a sandboxed plug-in that began waiting at `now` (ns) gives up: at `own` ns after it
/// (its own limit), or sooner at the deadline of the callback that started at `start` with a
/// block `period` ns long, if `now` is within that callback (a callback marked long ago means
/// none is marked now: rendering off the audio thread, a test).
pub fn wait_deadline(now: u64, own: u64, start: u64, period: u64) -> u64 {
    let mine = now.saturating_add(own);
    if start == 0 || period == 0 || now >= start.saturating_add(period.saturating_mul(2)) {
        return mine;
    }
    mine.min(start + (period as f64 * CALLBACK_SHARE) as u64)
}

/// How long one more call to another process (an isolated Pd patch's tick) may wait, if it
/// starts now (ns since [`epoch`]) and would take at most `own` ns on its own: inside a marked
/// callback's share, no later than that share's end; between callbacks (rendering ahead on a
/// worker), its own limit; and when no callback has been marked for 100 ms (nothing plays
/// live: an export, a test), up to two seconds, as a sandboxed plug-in's export waits.
pub fn call_deadline(own: u64) -> u64 {
    let now = now_ns();
    let (start, period) = (
        CALLBACK_START.load(Ordering::Acquire),
        CALLBACK_PERIOD.load(Ordering::Relaxed),
    );
    call_deadline_at(now, own, start, period)
}

/// [`call_deadline`] at `now` for a callback marked at `start`, `period` ns long.
pub fn call_deadline_at(now: u64, own: u64, start: u64, period: u64) -> u64 {
    const IDLE: u64 = 100_000_000;
    const PATIENT: u64 = 2_000_000_000;
    if start == 0 || period == 0 || now >= start.saturating_add(IDLE) {
        return now.saturating_add(PATIENT);
    }
    let share = start + (period as f64 * CALLBACK_SHARE) as u64;
    if now < share {
        now.saturating_add(own).min(share)
    } else {
        now.saturating_add(own)
    }
}

/// The clock [`call_deadline`] is on, in ns.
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
    events: usize,
    points: usize,
    len: usize,
}

fn layout(max_block: usize) -> Layout {
    let align = |x: usize| x.div_ceil(64) * 64;
    let audio = align(std::mem::size_of::<Head>());
    let events = align(audio + 2 * max_block * 4);
    let points = align(events + EVENTS * std::mem::size_of::<RawEvent>());
    let len = align(points + POINTS * std::mem::size_of::<RawPoint>());
    Layout {
        audio,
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
    /// Blocks that got no answer in time (bypassed, or silent), for the status.
    late: Arc<AtomicU64>,
    job: u32,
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
}

impl Sandboxed {
    /// A block without the plug-in's answer: an effect is bypassed (its input passes on, still
    /// in `left` and `right`), an instrument is silent.
    fn silence(&self, left: &mut [f32], right: &mut [f32]) {
        if self.instrument {
            left.fill(0.0);
            right.fill(0.0);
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
        let sh = &*self.shared;
        let h = sh.head();
        if self.crashed.load(Ordering::Relaxed) || n > sh.max_block {
            self.npoints = 0;
            return self.silence(left, right);
        }
        // The last block's answer never came: the child is still on it (or stuck).
        if h.done.load(Ordering::Acquire) != self.job {
            self.npoints = 0;
            self.late.fetch_add(1, Ordering::Relaxed);
            return self.silence(left, right);
        }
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
        h.points.store(self.npoints as u32, Ordering::Relaxed);
        self.npoints = 0;
        h.frames.store(n as u32, Ordering::Relaxed);
        h.release
            .store(std::mem::take(&mut self.release) as u32, Ordering::Relaxed);
        sh.set_transport(transport);
        self.job = self.job.wrapping_add(1);
        h.job.store(self.job, Ordering::SeqCst);
        if h.sleeping.load(Ordering::SeqCst) != 0 {
            sh.wake.wake(&h.job);
        }
        // The callback's deadline, or the block's length and a millisecond: a plug-in slower
        // than that is late anyway. An export waits up to two seconds.
        let now = now_ns();
        let deadline = if self.offline {
            now + 2_000_000_000
        } else {
            wait_deadline(
                now,
                1_000_000 + n as u64 * 1_000_000_000 / 48_000,
                CALLBACK_START.load(Ordering::Acquire),
                CALLBACK_PERIOD.load(Ordering::Relaxed),
            )
        };
        let mut spins = 0u32;
        loop {
            if h.done.load(Ordering::Acquire) == self.job {
                // SAFETY: the child has answered this job and waits for the next.
                let (l, r) = unsafe { sh.audio(n) };
                left[..n].copy_from_slice(l);
                right[..n].copy_from_slice(r);
                return;
            }
            std::hint::spin_loop();
            spins = spins.wrapping_add(1);
            if spins.is_multiple_of(256) {
                if now_ns() > deadline || self.crashed.load(Ordering::Relaxed) {
                    self.late.fetch_add(1, Ordering::Relaxed);
                    return self.silence(left, right);
                }
                // Let the child have the core if the two share one (a single-core machine:
                // with more, the child runs on another core and a system call only costs).
                if self.share_core && spins.is_multiple_of(4096) {
                    std::thread::yield_now();
                }
            }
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

    fn sounding(&self) -> bool {
        !self.crashed.load(Ordering::Relaxed)
            && self.shared.head().sounding.load(Ordering::Relaxed) != 0
    }

    fn live_only(&self) -> bool {
        // Its waits are timed against the audio callback (`begin_callback`).
        true
    }

    fn latency(&self) -> u32 {
        self.shared.head().latency.load(Ordering::Relaxed)
    }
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
    /// The last state read from (or given to) the plug-in: what a reload brings back.
    last_state: Mutex<Vec<u8>>,
}

/// How long a control request waits for the child's answer.
const ASK: Duration = Duration::from_secs(5);

impl SandboxControl {
    /// Whether the child is gone (crashed, or killed): the plug-in is silent until reloaded.
    pub fn crashed(&self) -> bool {
        self.crashed.load(Ordering::Relaxed)
    }

    /// Blocks the audio half bypassed (or left silent) because no answer came in time.
    pub fn late(&self) -> u64 {
        self.late.load(Ordering::Relaxed)
    }

    /// The child's process id.
    pub fn pid(&self) -> u32 {
        self.child.lock().map(|c| c.id()).unwrap_or(0)
    }

    fn ask(&self, line: &str) -> Option<String> {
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
        rx.recv_timeout(ASK).ok()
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
    let name = format!(
        "ripple-sbx-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let map =
        shm::Mapping::create(&name, lay.len).map_err(|e| Error(format!("shared memory: {e}")))?;
    let wake = wake::Waker::create(&name).map_err(|e| Error(format!("signal: {e}")))?;
    let shared = Arc::new(Shared {
        map,
        lay,
        max_block,
        wake,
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
        last_state: Mutex::new(Vec::new()),
    };
    // It says it is ready once its plug-in is made (or why it couldn't be).
    match ctl.ask("hello").as_deref() {
        Some("ready") => {}
        Some(e) => return Err(Error(e.to_string())),
        None => return Err(Error("the plug-in's sandbox didn't start".into())),
    }
    epoch(); // the deadlines' clock starts here, not on the audio thread
    let proc = Sandboxed {
        shared,
        crashed,
        late: ctl.late.clone(),
        job: 0,
        offline: mode == Mode::Offline,
        share_core: std::thread::available_parallelism().map_or(true, |n| n.get() < 2),
        instrument: ctl.info.is_instrument(),
        points: [RawPoint::default(); POINTS],
        npoints: 0,
        release: false,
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
    let fail = |msg: String| -> ! {
        // The host's first request is "hello": answer it with why, then go.
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        say(&format!("= {}", msg.replace('\n', " ")));
        std::process::exit(2)
    };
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
    });
    if shared.head().magic.load(Ordering::Acquire) != MAGIC {
        fail("the shared memory isn't the host's".into());
    }
    let module = match Module::load(Path::new(path)) {
        Ok(m) => m,
        Err(e) => fail(e.to_string()),
    };
    let (ctl, mut proc) = match module.instantiate_in(&cid, max_block, mode) {
        Ok(x) => x,
        Err(e) => fail(e.to_string()),
    };
    shared
        .head()
        .latency
        .store(proc.latency(), Ordering::Relaxed);
    shared.head().ready.store(1, Ordering::Release);

    // The control side: requests on standard input, one a line; the plug-in's own edits and
    // latency changes polled between them.
    {
        let say = say.clone();
        let shared = shared.clone();
        std::thread::Builder::new()
            .name("ripple-sandbox-control".into())
            .spawn(move || control(ctl, shared, say))
            .expect("a thread");
    }

    // The audio side: blocks as they come.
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
            let (l, r) = shared.audio(n);
            proc.process(&t, &events, l, r);
        }
        h.sounding.store(proc.sounding() as u32, Ordering::Relaxed);
        h.latency.store(proc.latency(), Ordering::Relaxed);
        h.done.store(job, Ordering::Release);
    }
}

/// Waits for a job after `last`: spinning for a little while (the next block is close), then
/// asleep until the host wakes it.
fn wait_job(shared: &Shared, last: u32) -> u32 {
    let h = shared.head();
    let start = Instant::now();
    let mut spins = 0u32;
    loop {
        let job = h.job.load(Ordering::Acquire);
        if job != last {
            return job;
        }
        spins = spins.wrapping_add(1);
        std::hint::spin_loop();
        if !spins.is_multiple_of(128) || start.elapsed() < Duration::from_micros(300) {
            continue;
        }
        h.sleeping.store(1, Ordering::SeqCst);
        if h.job.load(Ordering::SeqCst) == last {
            shared.wake.wait(&h.job, last, Duration::from_millis(50));
        }
        h.sleeping.store(0, Ordering::SeqCst);
    }
}

fn control(ctl: crate::Vst3, shared: Arc<Shared>, say: impl Fn(&str)) {
    let (tx, rx) = mpsc::channel::<Option<String>>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            match line {
                Ok(l) => {
                    if tx.send(Some(l)).is_err() {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(None);
    });
    loop {
        // The plug-in's own edits and latency changes, every 20 ms.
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
        let line = match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(Some(l)) => l,
            Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => std::process::exit(0),
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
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
            "quit" => std::process::exit(0),
            _ => "unknown".into(),
        };
        if answer.is_empty() {
            say("=");
        } else {
            say(&format!("= {answer}"));
        }
    }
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
        let own = ms + period;
        // No callback marked: each plug-in's own limit.
        assert_eq!(wait_deadline(5 * ms, own, 0, 0), 5 * ms + own);
        // In a callback that began at 10 ms: 70% of its block, for the first plug-in...
        let end = 10 * ms + (period as f64 * CALLBACK_SHARE) as u64;
        assert_eq!(wait_deadline(10 * ms, own, 10 * ms, period), end);
        // ...and for one after a stuck one used it up: no more waiting, not another block.
        assert_eq!(wait_deadline(end + 1, own, 10 * ms, period), end);
        assert!(end - 10 * ms < period, "the callback stays on time");
        // A callback marked long ago: none is running (a render off the audio thread).
        assert_eq!(wait_deadline(30 * ms, own, 10 * ms, period), 30 * ms + own);
        // A short own limit still wins.
        assert_eq!(wait_deadline(10 * ms, 100, 10 * ms, period), 10 * ms + 100);
    }

    #[test]
    fn a_call_waits_within_the_callback_its_own_time_between_and_long_offline() {
        let ms = 1_000_000;
        let period = 64 * 1_000_000_000 / 48_000; // 1.33 ms
        let share = 10 * ms + (period as f64 * CALLBACK_SHARE) as u64;
        // Inside the callback: no later than its share.
        assert_eq!(call_deadline_at(10 * ms, 5 * ms, 10 * ms, period), share);
        assert_eq!(
            call_deadline_at(10 * ms, 100, 10 * ms, period),
            10 * ms + 100
        );
        // After its share (a worker rendering ahead): its own limit.
        assert_eq!(
            call_deadline_at(share + 1, ms, 10 * ms, period),
            share + 1 + ms
        );
        // Nothing marked lately, or ever: patient (an export).
        assert_eq!(call_deadline_at(500 * ms, ms, 10 * ms, period), 2500 * ms);
        assert_eq!(call_deadline_at(5 * ms, ms, 0, 0), 2005 * ms);
    }

    #[test]
    fn begin_callback_marks_a_deadline_inside_the_block() {
        begin_callback(256);
        let (start, period) = (
            CALLBACK_START.load(Ordering::Acquire),
            CALLBACK_PERIOD.load(Ordering::Relaxed),
        );
        assert_eq!(period, 256 * 1_000_000_000 / 48_000);
        let d = wait_deadline(now_ns(), 10 * period, start, period);
        assert!(d <= start + period, "within the callback's block");
    }

    #[test]
    fn the_parts_fit_and_line_up() {
        let l = layout(1024);
        assert!(l.audio >= std::mem::size_of::<Head>());
        assert!(l.events >= l.audio + 2 * 1024 * 4);
        assert!(l.len >= l.points + POINTS * std::mem::size_of::<RawPoint>());
        assert_eq!(l.audio % 64, 0);
    }
}
