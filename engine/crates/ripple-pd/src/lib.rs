//! Pure Data patches as Ripple devices: libpd (vendored, BSD-3) built as a multi-instance
//! library, each patch in a Pd instance of its own.
//!
//! - **Control side** (may allocate and lock): [`register`] keeps a patch's text by its number
//!   ([`patch::hash`]); [`Loaded::load`] takes an instance from the pool, loads the patch into it
//!   (parsing, `[array]` sizes, building its DSP) and finds its parameters' receivers. Dropping
//!   a [`Loaded`] closes the patch and puts the instance back, also on the control side (the
//!   engine hands it back as garbage). [`console::reports`] reads what each patch printed.
//! - **Audio side** (nothing allocates, frees, locks or blocks): [`Loaded::tick`] runs 64 frames,
//!   [`Loaded::set_param`] keeps a parameter's new value for the next tick (the preallocated
//!   "ring" of messages is one slot per parameter: only the latest value matters),
//!   [`Loaded::midi_in`] and [`Loaded::midi_out`] carry MIDI. [`Stream`] and [`Voice`] fit Pd's
//!   64-frame ticks to blocks of any size. What a patch prints goes to its console, and a tick
//!   in which the patch made Pd allocate (a message-rate object such as `[list]` or `[pipe]`,
//!   which Ripple can't prevent) is counted there, so its card can warn.
//!
//! Patches are single files: their audio comes in through `[adc~ 1 2]` and goes out through
//! `[dac~ 1 2]`, their parameters are `[r param-NAME]` (see [`patch`]), MIDI comes in through
//! `[notein]`, `[ctlin]`, `[bendin]`, `[touchin]` and `[polytouchin]` and goes out through their
//! `*out` objects. A patch has no folder of its own, so it loads no externals; its abstractions
//! travel with it ([`patch::split`]: the song carries them, and on the desktop the song's
//! Patches folder is where Pd edits them), and Pd finds `[foo]` in the `foo.pd` its patch
//! carries, before any folder (csrc/ripple_pd.c `carried_loader`).
//!
//! The desktop links libpd; the browser's engine reaches libpd built for `wasm32-wasi` as a
//! second module (scripts/build-pd-wasm.sh, app/web/lite/pd-bridge.js), loaded when a song
//! first needs a patch. Both run the same Pd, so a patch sounds the same in both ([`probe`]).

pub mod console;
pub mod patch;
mod pool;
pub mod remote;

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Arc, Mutex, OnceLock};

pub use console::Console;
pub use patch::{Param, MAX_PARAMS};
pub use pool::{counts as pool_counts, GROW, LOW};

/// Frames in one Pd tick.
pub const BLOCK: usize = 64;

mod ffi {
    use super::*;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Event {
        pub kind: c_int,
        pub channel: c_int,
        pub a: c_int,
        pub b: c_int,
    }

    pub const EVENTS: usize = 256;
    /// Bytes of Pd's log an instance keeps (csrc/ripple_pd.h RPD_LOG).
    pub const LOG: usize = 2048;

    #[repr(C)]
    pub struct Instance {
        _private: [u8; 0],
    }

    // The desktop links libpd (build.rs); the browser's engine imports these from the page,
    // which forwards them to libpd built as a module of its own (app/web/lite/pd-bridge.js,
    // copying what the pointers point at between the two modules' memories). Until the page
    // has loaded that module they answer "none": `rpd_init` 0, `rpd_new` null.
    #[cfg_attr(target_arch = "wasm32", link(wasm_import_module = "env"))]
    extern "C" {
        pub fn rpd_init() -> c_int;
        pub fn rpd_new() -> *mut Instance;
        pub fn rpd_open(
            x: *mut Instance,
            text: *const c_char,
            len: usize,
            name: *const c_char,
            dir: *const c_char,
        ) -> *mut c_void;
        pub fn rpd_close(x: *mut Instance, canvas: *mut c_void);
        pub fn rpd_symbol(x: *mut Instance, name: *const c_char) -> *mut c_void;
        pub fn rpd_clear_log(x: *mut Instance);
        pub fn rpd_log_take(x: *mut Instance, buf: *mut c_char, max: usize) -> usize;
        pub fn rpd_tick(x: *mut Instance, input: *const f32, output: *mut f32);
        pub fn rpd_float(x: *mut Instance, sym: *mut c_void, v: f32) -> c_int;
        pub fn rpd_midi_in(x: *mut Instance, kind: c_int, channel: c_int, a: c_int, b: c_int);
        pub fn rpd_midi_out(x: *mut Instance, out: *mut Event, max: c_int) -> c_int;
        pub fn rpd_allocations() -> usize;
        pub fn rpd_defer_frees(on: c_int);
        pub fn rpd_free_deferred();
    }
}

/// Whether Pd can run here now: on the desktop always; in the browser once the page has
/// loaded the Pd module (control side: sets Pd up the first time it can).
pub fn available() -> bool {
    let mut g = pool::control();
    match pool::take(&mut g) {
        Some(x) => {
            pool::give(&mut g, x);
            true
        }
        None => false,
    }
}

/// Patches loaded now, in every engine of this process ([`Loaded`]s alive).
static LOADED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many patches are loaded now ([`Loaded`]s alive, wherever they are). In the browser Pd
/// lives on the page's audio thread alone, so the engine keeps a song with a patch there
/// (`ripple_engine`'s `pd_on_caller`). Real-time safe (one atomic load).
pub fn loaded() -> usize {
    LOADED.load(std::sync::atomic::Ordering::Acquire)
}

/// Pd's allocator calls made on this thread so far (the real-time tests check none happen
/// while the engine processes; a tick that makes some is counted on its patch's console).
pub fn allocations() -> usize {
    // SAFETY: reads a thread-local counter.
    unsafe { ffi::rpd_allocations() }
}

// ---- The patches the engine knows, by number ----

fn store() -> &'static Mutex<HashMap<u64, Arc<str>>> {
    static S: OnceLock<Mutex<HashMap<u64, Arc<str>>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Keeps a patch's text for the devices that name it by its number; returns the number.
pub fn register(text: &str) -> u64 {
    let h = patch::hash(text);
    store()
        .lock()
        .unwrap()
        .entry(h)
        .or_insert_with(|| Arc::from(text));
    h
}

/// The text of the patch with this number, if it was registered.
pub fn text_of(hash: u64) -> Option<Arc<str>> {
    store().lock().unwrap().get(&hash).cloned()
}

// ---- A loaded patch ----

/// One MIDI message to or from a patch. `channel` 0..15.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Midi {
    /// Velocity 0 lets the note go.
    Note {
        channel: u8,
        pitch: u8,
        velocity: u8,
    },
    Cc {
        channel: u8,
        number: u8,
        value: u8,
    },
    /// -8192..8191.
    Bend {
        channel: u8,
        value: i16,
    },
    Pressure {
        channel: u8,
        value: u8,
    },
    PolyPressure {
        channel: u8,
        pitch: u8,
        value: u8,
    },
}

/// A patch loaded into a Pd instance of its own. Made and dropped on the control side; run on
/// the audio thread. The instance is in this process, or in a process of its own when patches
/// are isolated ([`remote`]); the control side can move it between the two (or restart a
/// crashed one) while it plays, through its [`remote::Cell`].
pub struct Loaded {
    run: Box<Run>,
    cell: Arc<remote::Cell>,
    hash: u64,
    params: Vec<Param>,
    /// Each parameter's position 0..1 as last set, and as last sent to the patch.
    want: [f32; MAX_PARAMS],
    sent: [f32; MAX_PARAMS],
    errors: String,
    out: Box<[ffi::Event; ffi::EVENTS]>,
    console: Arc<Console>,
    /// Where what the patch printed is read into on the audio side.
    printed: Box<[u8; console::CHUNK]>,
    /// What a patch in another process sent, until [`Loaded::midi_out`] takes it.
    heard: Box<[Midi; ffi::EVENTS]>,
    nheard: usize,
}

/// Where a patch runs: a Pd instance in this process, or one in another ([`remote::Remote`]).
pub(crate) enum Run {
    Local(Local),
    Remote(Box<dyn remote::Remote>),
}

/// A patch open in an instance of this process's Pd.
pub(crate) struct Local {
    inst: *mut ffi::Instance,
    canvas: *mut c_void,
    syms: [*mut c_void; MAX_PARAMS],
}

// SAFETY: an instance is only ever used by the one thread that holds its `Local`.
unsafe impl Send for Local {}

impl Drop for Local {
    fn drop(&mut self) {
        let mut g = pool::control();
        // SAFETY: the engine gave this instance back (or never had it); no other thread uses
        // it.
        unsafe {
            ffi::rpd_close(self.inst, self.canvas);
            let mut scratch = [ffi::Event::default(); ffi::EVENTS];
            ffi::rpd_midi_out(self.inst, scratch.as_mut_ptr(), ffi::EVENTS as c_int);
        }
        pool::give(&mut g, self.inst);
    }
}

/// Opens a patch in an instance of this process (control side: allocates): the instance, and
/// what Pd printed while it loaded. `None` if Pd can't run here (yet) or the patch won't open.
pub(crate) fn open_local(text: &str, params: &[Param]) -> Option<(Local, String)> {
    // The first use of an abstraction makes a class of it, which Pd shares between its
    // instances: done while others tick, as the pool grows (src/pool.rs).
    let carries = text.contains('\0');
    let mut g = pool::control();
    let inst = pool::take(&mut g)?;
    let name = CString::new("patch.pd").unwrap();
    let dir = CString::new(NO_FOLDER).unwrap();
    // SAFETY: an instance from the pool, which no other thread uses; held under the control
    // lock.
    let (canvas, errors, syms) = unsafe {
        ffi::rpd_clear_log(inst);
        if carries {
            ffi::rpd_defer_frees(1);
        }
        let canvas = ffi::rpd_open(
            inst,
            text.as_ptr() as *const c_char,
            text.len(),
            name.as_ptr(),
            dir.as_ptr(),
        );
        if carries {
            ffi::rpd_defer_frees(0);
            pool::settle();
        }
        let mut log = vec![0u8; ffi::LOG];
        let n = ffi::rpd_log_take(inst, log.as_mut_ptr() as *mut c_char, log.len());
        let errors = String::from_utf8_lossy(&log[..n.min(log.len())]).into_owned();
        let mut syms = [std::ptr::null_mut(); MAX_PARAMS];
        for (s, p) in syms.iter_mut().zip(params) {
            if let Ok(n) = CString::new(format!("param-{}", p.name)) {
                *s = ffi::rpd_symbol(inst, n.as_ptr());
            }
        }
        // Drop whatever MIDI it sent while loading (a loadbang's).
        let mut scratch = [ffi::Event::default(); ffi::EVENTS];
        ffi::rpd_midi_out(inst, scratch.as_mut_ptr(), ffi::EVENTS as c_int);
        (canvas, errors, syms)
    };
    if canvas.is_null() {
        pool::give(&mut g, inst);
        return None;
    }
    Some((Local { inst, canvas, syms }, errors))
}

impl std::fmt::Debug for Loaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Loaded({:016x}, {} params)",
            self.hash,
            self.params.len()
        )
    }
}

/// Where a patch is opened from: no folder (so it finds no externals, and only the
/// abstractions it carries).
const NO_FOLDER: &str = "<no folder>";

const NO_MIDI: Midi = Midi::Note {
    channel: 0,
    pitch: 0,
    velocity: 0,
};

impl Loaded {
    /// The registered patch with this number, loaded (allocates; control side only). `None` if
    /// no patch has that number or Pd can't run here (yet).
    pub fn load(hash: u64) -> Option<Loaded> {
        Self::load_text(&text_of(hash)?)
    }

    /// A patch from its text, loaded (allocates; control side only): in a process of its own
    /// while patches are isolated ([`remote::set_isolation`]), else (or if that fails, which its
    /// console says) in this one.
    pub fn load_text(text: &str) -> Option<Loaded> {
        let params = patch::params(text);
        let (run, errors, crashed) = match remote::spawn(text) {
            Some(Ok(s)) => (Run::Remote(s.remote), s.errors, Some(s.crashed)),
            other => {
                let (l, errors) = open_local(text, &params)?;
                let errors = match other {
                    Some(Err(e)) => {
                        format!("couldn't isolate the patch ({e}): it runs in the app\n{errors}")
                    }
                    _ => errors,
                };
                (Run::Local(l), errors, None)
            }
        };
        Some(Self::made(text, params, run, errors, crashed, true))
    }

    /// A patch from its text, loaded in this process whatever the isolation setting, and kept
    /// there (the isolated patch's own process uses it).
    pub fn load_here(text: &str) -> Option<Loaded> {
        let params = patch::params(text);
        let (l, errors) = open_local(text, &params)?;
        Some(Self::made(text, params, Run::Local(l), errors, None, false))
    }

    fn made(
        text: &str,
        params: Vec<Param>,
        run: Run,
        errors: String,
        crashed: Option<Arc<std::sync::atomic::AtomicBool>>,
        follows: bool,
    ) -> Loaded {
        let hash = patch::hash(text);
        let mut want = [f32::NAN; MAX_PARAMS];
        for (w, p) in want.iter_mut().zip(&params) {
            let span = p.max - p.min;
            *w = if span != 0.0 {
                (p.default - p.min) / span
            } else {
                0.0
            };
        }
        let console = Console::new(hash, errors.clone());
        console::keep(&console);
        LOADED.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        Loaded {
            cell: remote::Cell::new(hash, text, crashed, follows),
            run: Box::new(run),
            hash,
            params,
            want,
            sent: [f32::NAN; MAX_PARAMS],
            errors,
            out: Box::new([ffi::Event::default(); ffi::EVENTS]),
            console,
            printed: Box::new([0; console::CHUNK]),
            heard: Box::new([NO_MIDI; ffi::EVENTS]),
            nheard: 0,
        }
    }

    /// The patch's number ([`patch::hash`] of its text).
    pub fn hash(&self) -> u64 {
        self.hash
    }

    pub fn params(&self) -> &[Param] {
        &self.params
    }

    /// What Pd printed while the patch loaded (objects it couldn't create, ...).
    pub fn errors(&self) -> &str {
        &self.errors
    }

    /// The patch's console (what it printed while it played; ticks that allocated).
    pub fn console(&self) -> &Arc<Console> {
        &self.console
    }

    /// Whether it runs in a process of its own now (audio side, or the thread holding it).
    pub fn isolated(&self) -> bool {
        matches!(*self.run, Run::Remote(_))
    }

    /// Sets parameter `i` to a position 0..1 along its range; the patch hears it at the next
    /// tick (and only if it changed).
    pub fn set_param(&mut self, i: usize, share: f32) {
        if let Some(w) = self.want.get_mut(i) {
            *w = if share.is_finite() {
                share.clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }

    /// Takes the instance the control side moved this patch to (isolated, back in the app, or
    /// restarted), handing the old one back to it. Audio side: no allocation, no waiting.
    fn follow(&mut self) {
        if let Some(next) = self.cell.take_next() {
            let old = std::mem::replace(&mut self.run, next);
            self.cell.retire(old);
            // The new instance starts from the patch's defaults: every parameter goes again.
            self.sent = [f32::NAN; MAX_PARAMS];
            self.nheard = 0;
        }
    }

    /// Delivers the parameters that changed. Audio side; inside [`Self::inside`].
    fn send_params(&mut self) {
        let Run::Local(l) = &*self.run else { return };
        for i in 0..self.params.len() {
            let w = self.want[i];
            if w.to_bits() != self.sent[i].to_bits() && !w.is_nan() {
                self.sent[i] = w;
                let v = self.params[i].value(w);
                // SAFETY: this instance is ours; the symbol is one of its own.
                unsafe {
                    ffi::rpd_float(l.inst, l.syms[i], v);
                }
            }
        }
    }

    /// The instance in this process, if it runs here.
    fn inst(&self) -> Option<*mut ffi::Instance> {
        match &*self.run {
            Run::Local(l) => Some(l.inst),
            Run::Remote(_) => None,
        }
    }

    /// Runs `f` as an audio-side call into Pd: counted for the pool, its parameters delivered
    /// first, and afterwards what it printed moved to the console and any allocation it made
    /// Pd do counted there.
    fn inside(&mut self, inst: *mut ffi::Instance, f: impl FnOnce()) {
        pool::enter();
        let before = allocations();
        self.send_params();
        f();
        // SAFETY: as above; `printed` holds CHUNK bytes.
        let n = unsafe {
            ffi::rpd_log_take(
                inst,
                self.printed.as_mut_ptr() as *mut c_char,
                console::CHUNK,
            )
        };
        if n > 0 {
            self.console.print(&self.printed[..n.min(console::CHUNK)]);
        }
        if allocations() != before {
            self.console.allocated();
        }
        pool::leave();
    }

    /// One call into a patch in another process: the parameters that changed, then `midi`, then
    /// a tick of `audio`. False if it didn't answer in time (or is gone): nothing happened.
    fn call_remote(&mut self, midi: Option<Midi>, audio: Option<remote::Audio<'_>>) -> bool {
        let mut changed = [(0u8, 0f32); MAX_PARAMS];
        let mut n = 0;
        for i in 0..self.params.len() {
            let w = self.want[i];
            if w.to_bits() != self.sent[i].to_bits() && !w.is_nan() {
                changed[n] = (i as u8, w);
                n += 1;
            }
        }
        let Run::Remote(r) = &mut *self.run else {
            return false;
        };
        let (console, heard, nheard) = (&self.console, &mut self.heard, &mut self.nheard);
        let ok = r.call(&changed[..n], midi, audio, &mut |reply| match reply {
            remote::Reply::Midi(m) => {
                if *nheard < heard.len() {
                    heard[*nheard] = m;
                    *nheard += 1;
                }
            }
            remote::Reply::Printed(b) => console.print(b),
            remote::Reply::Allocated => console.allocated(),
        });
        if ok {
            for &(i, w) in &changed[..n] {
                self.sent[i as usize] = w;
            }
        }
        ok
    }

    /// Runs one tick: `input` and `output` are two planar channels of [`BLOCK`] frames. Audio
    /// side. A patch in another process that doesn't answer in time (or has crashed) is
    /// bypassed: its input comes out. (Always true: the pool no longer stops the patches while
    /// it grows.)
    pub fn tick(&mut self, input: &[f32; 2 * BLOCK], output: &mut [f32; 2 * BLOCK]) -> bool {
        self.follow();
        match self.inst() {
            Some(inst) => self.inside(inst, || {
                // SAFETY: as above; the buffers are the sizes rpd_tick reads and writes.
                unsafe { ffi::rpd_tick(inst, input.as_ptr(), output.as_mut_ptr()) };
            }),
            None => {
                if !self.call_remote(None, Some((input, &mut *output))) {
                    output.copy_from_slice(input);
                }
            }
        }
        true
    }

    /// Plays a MIDI message into the patch now. Audio side.
    pub fn midi_in(&mut self, m: Midi) {
        self.follow();
        let Some(inst) = self.inst() else {
            self.call_remote(Some(m), None);
            return;
        };
        let (kind, ch, a, b) = m.raw();
        self.inside(inst, || {
            // SAFETY: as above.
            unsafe { ffi::rpd_midi_in(inst, kind, ch, a, b) };
        });
    }

    /// The MIDI the patch sent since the last call, in order. Audio side.
    pub fn midi_out(&mut self, mut f: impl FnMut(Midi)) {
        let Some(inst) = self.inst() else {
            for m in &self.heard[..self.nheard] {
                f(*m);
            }
            self.nheard = 0;
            return;
        };
        // SAFETY: as above; `out` holds EVENTS.
        let n = unsafe { ffi::rpd_midi_out(inst, self.out.as_mut_ptr(), ffi::EVENTS as c_int) }
            as usize;
        for e in &self.out[..n.min(ffi::EVENTS)] {
            f(Midi::from_raw(e.kind, e.channel, e.a, e.b));
        }
    }
}

impl Midi {
    /// As libpd's numbers: (kind, channel, a, b).
    pub fn raw(self) -> (c_int, c_int, c_int, c_int) {
        match self {
            Midi::Note {
                channel,
                pitch,
                velocity,
            } => (0, channel as c_int, pitch as c_int, velocity as c_int),
            Midi::Cc {
                channel,
                number,
                value,
            } => (1, channel as c_int, number as c_int, value as c_int),
            Midi::Bend { channel, value } => (2, channel as c_int, value as c_int, 0),
            Midi::Pressure { channel, value } => (3, channel as c_int, value as c_int, 0),
            Midi::PolyPressure {
                channel,
                pitch,
                value,
            } => (4, channel as c_int, pitch as c_int, value as c_int),
        }
    }

    /// From libpd's numbers, clamped to MIDI's ranges.
    pub fn from_raw(kind: c_int, channel: c_int, a: c_int, b: c_int) -> Midi {
        let channel = channel.clamp(0, 15) as u8;
        let b7 = |v: c_int| v.clamp(0, 127) as u8;
        match kind {
            0 => Midi::Note {
                channel,
                pitch: b7(a),
                velocity: b7(b),
            },
            1 => Midi::Cc {
                channel,
                number: b7(a),
                value: b7(b),
            },
            2 => Midi::Bend {
                channel,
                value: a.clamp(-8192, 8191) as i16,
            },
            3 => Midi::Pressure {
                channel,
                value: b7(a),
            },
            _ => Midi::PolyPressure {
                channel,
                pitch: b7(a),
                value: b7(b),
            },
        }
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // Its instance (`run`) closes as it drops; one the control side was moving it to, or
        // one it moved from, goes with the cell.
        LOADED.fetch_sub(1, std::sync::atomic::Ordering::AcqRel);
    }
}

// ---- Fitting ticks to blocks ----

/// An effect's sound through a patch in blocks of any size: 64 frames late (its latency, for
/// delay compensation), whatever the blocks. Without a patch the sound passes through, as late.
#[derive(Clone)]
pub struct Stream {
    input: [f32; 2 * BLOCK],
    output: [f32; 2 * BLOCK],
    fill: usize,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            input: [0.0; 2 * BLOCK],
            output: [0.0; 2 * BLOCK],
            fill: 0,
        }
    }
}

impl Stream {
    /// Frames the sound comes out late.
    pub const LATENCY: usize = BLOCK;

    /// Runs a block in place through `patch` (or straight through, 64 frames late).
    pub fn process(&mut self, mut patch: Option<&mut Loaded>, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut at = 0;
        while at < n {
            let k = (BLOCK - self.fill).min(n - at);
            let (f, e) = (self.fill, self.fill + k);
            self.input[f..e].copy_from_slice(&left[at..at + k]);
            self.input[BLOCK + f..BLOCK + e].copy_from_slice(&right[at..at + k]);
            left[at..at + k].copy_from_slice(&self.output[f..e]);
            right[at..at + k].copy_from_slice(&self.output[BLOCK + f..BLOCK + e]);
            self.fill = e;
            at += k;
            if self.fill == BLOCK {
                self.fill = 0;
                let ran = match patch.as_deref_mut() {
                    Some(p) => p.tick(&self.input, &mut self.output),
                    None => false,
                };
                if !ran && patch.is_none() {
                    self.output = self.input;
                }
            }
        }
    }

    /// Forgets the sound in flight.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// An instrument's sound from a patch in stretches of any size: each tick's 64 frames are
/// played out before the next tick runs, so a note given between stretches sounds from the
/// next tick on (Pd's own timing).
#[derive(Clone)]
pub struct Voice {
    output: [f32; 2 * BLOCK],
    at: usize,
    /// The largest sample of the last ticks, to tell when it has gone quiet.
    pub level: f32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            output: [0.0; 2 * BLOCK],
            at: BLOCK,
            level: 0.0,
        }
    }
}

impl Voice {
    /// Adds the patch's sound for one stretch; whether any of it was above silence.
    pub fn process(&mut self, patch: &mut Loaded, left: &mut [f32], right: &mut [f32]) -> bool {
        const ZERO: [f32; 2 * BLOCK] = [0.0; 2 * BLOCK];
        let n = left.len().min(right.len());
        let mut at = 0;
        let mut loud = false;
        while at < n {
            if self.at == BLOCK {
                patch.tick(&ZERO, &mut self.output);
                self.at = 0;
                let peak = self.output.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                // Remembered for a few ticks, so a quiet tick between notes doesn't stop it.
                self.level = peak.max(self.level * 0.5);
            }
            let k = (BLOCK - self.at).min(n - at);
            let (f, e) = (self.at, self.at + k);
            for (o, x) in left[at..at + k].iter_mut().zip(&self.output[f..e]) {
                *o += x;
            }
            for (o, x) in right[at..at + k]
                .iter_mut()
                .zip(&self.output[BLOCK + f..BLOCK + e])
            {
                *o += x;
            }
            loud |= self.output[f..e]
                .iter()
                .chain(&self.output[BLOCK + f..BLOCK + e])
                .any(|x| x.abs() > 1e-6);
            self.at = e;
            at += k;
        }
        loud
    }
}

// ---- The same patch in both builds ----

/// A patch played through a fixed program, the same on the desktop and in the browser (the
/// browser's `rl_pd_probe`), so the two builds of Pd can be compared sample for sample:
/// `ticks` ticks of a stereo input made by plain arithmetic (two saws, nothing a maths
/// library could round differently), its parameters at their defaults, middle C played at
/// velocity 100 from the first tick, let go at the middle and G above played, and a CC 1 at 64
/// a quarter of the way in. The output's two planar channels, tick after tick; `None` if the
/// patch doesn't load.
pub fn probe(text: &str, ticks: usize) -> Option<Vec<f32>> {
    let mut p = Loaded::load_here(text)?;
    let mut out = Vec::with_capacity(ticks * 2 * BLOCK);
    let mut input = [0.0f32; 2 * BLOCK];
    let mut output = [0.0f32; 2 * BLOCK];
    let note = |pitch, velocity| Midi::Note {
        channel: 0,
        pitch,
        velocity,
    };
    for t in 0..ticks {
        for (i, x) in input.iter_mut().enumerate() {
            let n = t * BLOCK + i % BLOCK;
            *x = if i < BLOCK {
                ((n % 109) as f32 / 54.5 - 1.0) * 0.5
            } else {
                ((n % 173) as f32 / 86.5 - 1.0) * 0.25
            };
        }
        if t == 0 {
            p.midi_in(note(60, 100));
        }
        if t == ticks / 4 {
            p.midi_in(Midi::Cc {
                channel: 0,
                number: 1,
                value: 64,
            });
        }
        if t == ticks / 2 {
            p.midi_in(note(60, 0));
            p.midi_in(note(67, 100));
        }
        p.tick(&input, &mut output);
        p.midi_out(|_| {});
        out.extend_from_slice(&output);
    }
    Some(out)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod edit_tests;
