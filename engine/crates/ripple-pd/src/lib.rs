//! Pure Data patches as Ripple devices: libpd (vendored, BSD-3) built as a multi-instance
//! library, each patch in a Pd instance of its own.
//!
//! - **Control side** (may allocate and lock): [`register`] keeps a patch's text by its number
//!   ([`patch::hash`]); [`Loaded::load`] takes an instance from the pool, loads the patch into it
//!   (parsing, `[array]` sizes, building its DSP) and finds its parameters' receivers. Dropping
//!   a [`Loaded`] closes the patch and puts the instance back, also on the control side (the
//!   engine hands it back as garbage).
//! - **Audio side** (nothing allocates, frees, locks or blocks): [`Loaded::tick`] runs 64 frames,
//!   [`Loaded::set_param`] keeps a parameter's new value for the next tick (the preallocated
//!   "ring" of messages is one slot per parameter: only the latest value matters),
//!   [`Loaded::midi_in`] and [`Loaded::midi_out`] carry MIDI. [`Stream`] and [`Voice`] fit Pd's
//!   64-frame ticks to blocks of any size.
//!
//! Patches are single files: their audio comes in through `[adc~ 1 2]` and goes out through
//! `[dac~ 1 2]`, their parameters are `[r param-NAME]` (see [`patch`]), MIDI comes in through
//! `[notein]`, `[ctlin]`, `[bendin]`, `[touchin]` and `[polytouchin]` and goes out through their
//! `*out` objects. They can't load abstractions or externals: a patch has no folder of its own.

pub mod patch;
mod pool;

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CString};
use std::sync::{Arc, Mutex, OnceLock};

pub use patch::{Param, MAX_PARAMS};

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

    #[repr(C)]
    pub struct Instance {
        _private: [u8; 0],
    }

    #[cfg(not(target_arch = "wasm32"))]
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
        pub fn rpd_log(x: *mut Instance) -> *const c_char;
        pub fn rpd_clear_log(x: *mut Instance);
        pub fn rpd_tick(x: *mut Instance, input: *const f32, output: *mut f32);
        pub fn rpd_float(x: *mut Instance, sym: *mut c_void, v: f32) -> c_int;
        pub fn rpd_midi_in(x: *mut Instance, kind: c_int, channel: c_int, a: c_int, b: c_int);
        pub fn rpd_midi_out(x: *mut Instance, out: *mut Event, max: c_int) -> c_int;
        pub fn rpd_allocations() -> usize;
    }

    // The browser build has no libpd: no instance is ever made, so a patch never loads (its
    // device passes its sound through) and nothing below is reached with one.
    #[cfg(target_arch = "wasm32")]
    mod none {
        use super::*;
        pub unsafe fn rpd_init() -> c_int {
            0
        }
        pub unsafe fn rpd_new() -> *mut Instance {
            std::ptr::null_mut()
        }
        pub unsafe fn rpd_open(
            _: *mut Instance,
            _: *const c_char,
            _: usize,
            _: *const c_char,
            _: *const c_char,
        ) -> *mut c_void {
            std::ptr::null_mut()
        }
        pub unsafe fn rpd_close(_: *mut Instance, _: *mut c_void) {}
        pub unsafe fn rpd_symbol(_: *mut Instance, _: *const c_char) -> *mut c_void {
            std::ptr::null_mut()
        }
        pub unsafe fn rpd_log(_: *mut Instance) -> *const c_char {
            c"".as_ptr()
        }
        pub unsafe fn rpd_clear_log(_: *mut Instance) {}
        pub unsafe fn rpd_tick(_: *mut Instance, _: *const f32, _: *mut f32) {}
        pub unsafe fn rpd_float(_: *mut Instance, _: *mut c_void, _: f32) -> c_int {
            0
        }
        pub unsafe fn rpd_midi_in(_: *mut Instance, _: c_int, _: c_int, _: c_int, _: c_int) {}
        pub unsafe fn rpd_midi_out(_: *mut Instance, _: *mut Event, _: c_int) -> c_int {
            0
        }
        pub unsafe fn rpd_allocations() -> usize {
            0
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub use none::*;
}

/// Whether this build plays patches (the desktop's; the browser's has no libpd).
pub const AVAILABLE: bool = cfg!(not(target_arch = "wasm32"));

/// Pd's allocator calls made on this thread so far (the real-time tests check none happen
/// while the engine processes).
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
/// the audio thread.
pub struct Loaded {
    inst: *mut ffi::Instance,
    canvas: *mut c_void,
    hash: u64,
    params: Vec<Param>,
    syms: [*mut c_void; MAX_PARAMS],
    /// Each parameter's position 0..1 as last set, and as last sent to the patch.
    want: [f32; MAX_PARAMS],
    sent: [f32; MAX_PARAMS],
    errors: String,
    out: Box<[ffi::Event; ffi::EVENTS]>,
}

// SAFETY: an instance is only ever used by the one thread that holds its `Loaded`.
unsafe impl Send for Loaded {}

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

/// Where a patch is opened from: no folder (so it finds no abstractions or externals).
const NO_FOLDER: &str = "<no folder>";

impl Loaded {
    /// The registered patch with this number, loaded (allocates; control side only). `None` if
    /// no patch has that number or the pool can't grow.
    pub fn load(hash: u64) -> Option<Loaded> {
        Self::load_text(&text_of(hash)?)
    }

    /// A patch from its text, loaded (allocates; control side only).
    pub fn load_text(text: &str) -> Option<Loaded> {
        let hash = patch::hash(text);
        let params = patch::params(text);
        let mut g = pool::control();
        let inst = pool::take(&mut g)?;
        let name = CString::new("patch.pd").unwrap();
        let dir = CString::new(NO_FOLDER).unwrap();
        // SAFETY: an instance from the pool, which no other thread uses; held under the
        // control lock.
        let (canvas, errors, syms) = unsafe {
            ffi::rpd_clear_log(inst);
            let canvas = ffi::rpd_open(
                inst,
                text.as_ptr() as *const c_char,
                text.len(),
                name.as_ptr(),
                dir.as_ptr(),
            );
            let errors = std::ffi::CStr::from_ptr(ffi::rpd_log(inst))
                .to_string_lossy()
                .into_owned();
            let mut syms = [std::ptr::null_mut(); MAX_PARAMS];
            for (s, p) in syms.iter_mut().zip(&params) {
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
        let mut want = [f32::NAN; MAX_PARAMS];
        for (w, p) in want.iter_mut().zip(&params) {
            let span = p.max - p.min;
            *w = if span != 0.0 {
                (p.default - p.min) / span
            } else {
                0.0
            };
        }
        Some(Loaded {
            inst,
            canvas,
            hash,
            params,
            syms,
            want,
            sent: [f32::NAN; MAX_PARAMS],
            errors,
            out: Box::new([ffi::Event::default(); ffi::EVENTS]),
        })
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

    /// Delivers the parameters that changed. Audio side; inside [`pool::enter`].
    fn send_params(&mut self) {
        for i in 0..self.params.len() {
            let w = self.want[i];
            if w.to_bits() != self.sent[i].to_bits() && !w.is_nan() {
                self.sent[i] = w;
                let v = self.params[i].value(w);
                // SAFETY: this instance is ours; the symbol is one of its own.
                unsafe {
                    ffi::rpd_float(self.inst, self.syms[i], v);
                }
            }
        }
    }

    /// Runs one tick: `input` and `output` are two planar channels of [`BLOCK`] frames. False
    /// (and silence) while the pool grows. Audio side.
    pub fn tick(&mut self, input: &[f32; 2 * BLOCK], output: &mut [f32; 2 * BLOCK]) -> bool {
        if !pool::enter() {
            output.fill(0.0);
            return false;
        }
        self.send_params();
        // SAFETY: as above; the buffers are the sizes rpd_tick reads and writes.
        unsafe { ffi::rpd_tick(self.inst, input.as_ptr(), output.as_mut_ptr()) };
        pool::leave();
        true
    }

    /// Plays a MIDI message into the patch now. Audio side.
    pub fn midi_in(&mut self, m: Midi) {
        let (kind, ch, a, b) = match m {
            Midi::Note {
                channel,
                pitch,
                velocity,
            } => (0, channel, pitch as i32, velocity as i32),
            Midi::Cc {
                channel,
                number,
                value,
            } => (1, channel, number as i32, value as i32),
            Midi::Bend { channel, value } => (2, channel, value as i32, 0),
            Midi::Pressure { channel, value } => (3, channel, value as i32, 0),
            Midi::PolyPressure {
                channel,
                pitch,
                value,
            } => (4, channel, pitch as i32, value as i32),
        };
        if !pool::enter() {
            return;
        }
        self.send_params();
        // SAFETY: as above.
        unsafe { ffi::rpd_midi_in(self.inst, kind, ch as i32, a, b) };
        pool::leave();
    }

    /// The MIDI the patch sent since the last call, in order. Audio side.
    pub fn midi_out(&mut self, mut f: impl FnMut(Midi)) {
        // SAFETY: as above; `out` holds EVENTS.
        let n = unsafe { ffi::rpd_midi_out(self.inst, self.out.as_mut_ptr(), ffi::EVENTS as c_int) }
            as usize;
        for e in &self.out[..n.min(ffi::EVENTS)] {
            let channel = e.channel.clamp(0, 15) as u8;
            let b7 = |v: c_int| v.clamp(0, 127) as u8;
            f(match e.kind {
                0 => Midi::Note {
                    channel,
                    pitch: b7(e.a),
                    velocity: b7(e.b),
                },
                1 => Midi::Cc {
                    channel,
                    number: b7(e.a),
                    value: b7(e.b),
                },
                2 => Midi::Bend {
                    channel,
                    value: e.a.clamp(-8192, 8191) as i16,
                },
                3 => Midi::Pressure {
                    channel,
                    value: b7(e.a),
                },
                _ => Midi::PolyPressure {
                    channel,
                    pitch: b7(e.a),
                    value: b7(e.b),
                },
            });
        }
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        let mut g = pool::control();
        // SAFETY: the engine gave this instance back; no other thread uses it.
        unsafe {
            ffi::rpd_close(self.inst, self.canvas);
            let mut scratch = [ffi::Event::default(); ffi::EVENTS];
            ffi::rpd_midi_out(self.inst, scratch.as_mut_ptr(), ffi::EVENTS as c_int);
        }
        pool::give(&mut g, self.inst);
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

#[cfg(test)]
mod tests;
