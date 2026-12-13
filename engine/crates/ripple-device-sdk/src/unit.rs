//! A device's processing ([`Unit`]), what each block gives it ([`Ctx`]), and its entry in a
//! registry ([`KindInfo`]): code, name, how many numbers its settings take, its role and how
//! to make one.

use crate::external::Io;
use crate::{Clock, FxClock, NoteEvent};
use std::sync::atomic::AtomicU64;

/// The sidechains a track's devices can hear (a compressor's key, a Vocoder's carrier).
pub const SIDECHAINS: usize = 4;
/// The most numbers a device's settings take.
pub const FLOATS: usize = 96;

/// The compressor's and the gate's last number: the track sidechain it hears, `1 +` its index
/// (below [`SIDECHAINS`]), or 0 for its own sound.
pub const KEY_FLOAT: usize = 7;

/// The sidechain a compressor's or gate's numbers name, if any.
pub fn key_of(v: &[f32]) -> Option<usize> {
    key_at(v, KEY_FLOAT)
}

/// The sidechain number `i` of a device's numbers names (`1 +` its index; 0, or anything
/// past the sidechains, names none). A Vocoder names its carrier this way too
/// (`ripple_engine::kinds::vocoder::VocoderUnit`).
pub fn key_at(v: &[f32], i: usize) -> Option<usize> {
    let k = f(v, i);
    (k >= 1.0 && k < SIDECHAINS as f32 + 1.0).then(|| k as usize - 1)
}

impl Ctx<'_> {
    /// What sidechain `key` hears this block.
    pub fn key(&self, key: Option<usize>) -> Option<(&[f32], &[f32])> {
        key.and_then(|k| self.keys.get(k).copied().flatten())
    }
}

/// What a kind of device does with sound and notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Changes the sound passing through (after the instrument).
    Audio,
    /// Changes notes on their way to the instrument.
    Midi,
    /// An Audio Effect Rack: parallel chains of audio devices, summed.
    Rack,
    /// An Instrument Rack or a Drum Rack (`ripple_engine::racks`): plays the track's notes in place
    /// of its instrument; its chains' instruments are the track's.
    Instrument,
    /// A MIDI Effect Rack: parallel chains of MIDI effects, merged.
    MidiRack,
    /// A built-in instrument's parameters (`ripple_engine::instparams`): it runs nothing; the owner
    /// lays its numbers over the instrument it stands for. It lives in the slots past the
    /// devices' (`ripple_engine::chain::FreeChain::params_slot`).
    Params,
}

/// What a block gives the devices.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub clock: Clock,
    /// What each of the track's sidechains hears this block (`None`: no sources); a
    /// compressor or gate names the one it hears in its number [`KEY_FLOAT`], a Vocoder its
    /// carrier in its last number.
    pub keys: [Option<(&'a [f32], &'a [f32])>; SIDECHAINS],
    /// Whether the limiters may look ahead this block.
    pub lookahead: bool,
    /// The owner's row of CPU totals (`ripple_engine::cpu::ROW`), where each device's time adds up;
    /// `None` times nothing (offline renders).
    pub cpu: Option<&'a [AtomicU64]>,
    /// Where the block falls on the audio interface's clock, for the devices that send to its
    /// outputs or hear its inputs ([`crate::external`]); [`Io::NONE`] off one.
    pub io: Io,
    /// The sample rate the block runs at, Hz (Ripple's own engine: always
    /// [`crate::STANDARD_RATE`]; a plug-in host's may differ). Devices read the rate here,
    /// never from a constant.
    pub sample_rate: f32,
}

/// One device's processing. Made on the control side, run on the audio thread: nothing here
/// may allocate, free, lock or block.
pub trait Unit: Send {
    /// New settings, as the kind's numbers (at least as many as [`KindInfo::floats`]; values are
    /// held to their ranges here).
    fn set(&mut self, v: &[f32]);
    /// Runs one block in place.
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32], _ctx: &Ctx) {}
    /// Frames it rings on once its input stops, at this tempo.
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        0
    }
    /// Frames it makes the sound late (for delay compensation).
    fn latency(&self) -> usize {
        0
    }
    /// It hears the audio interface's inputs ([`crate::external`]), so its track must run
    /// inside the callback, never a block ahead (`ripple_engine::ahead`).
    fn live_only(&self) -> bool {
        false
    }
    /// It sends to the interface whether or not the track sounds (a CV device's levels,
    /// `kinds/cv_*.rs`): its track runs every block, silent or not.
    fn always(&self) -> bool {
        false
    }
    /// Its gain reduction now, dB (0 or below), for the meters.
    fn reduction(&self) -> f32 {
        0.0
    }
    /// A MIDI effect: runs the block's events in place (in time order; `spare` and `scratch`
    /// have their capacity).
    fn midi(
        &mut self,
        _events: &mut Vec<NoteEvent>,
        _spare: &mut Vec<NoteEvent>,
        _scratch: &mut [NoteEvent],
        _clock: &FxClock,
    ) {
    }
    /// A MIDI effect that has anything to do this block.
    fn midi_active(&self) -> bool {
        false
    }
    /// A MIDI effect that may still make notes with nothing coming in.
    fn midi_busy(&self) -> bool {
        false
    }
    /// Forgets held notes (the transport stopped or jumped).
    fn midi_reset(&mut self) {}
    /// Back to silence, as just made with its current settings: delay lines, filter states,
    /// envelopes and held notes cleared (a host's stop or reset, a plug-in's
    /// `setProcessing(false)`). Never allocates. The default does nothing, which suits a
    /// device that holds no sound (a utility, a pan); a MIDI effect's forgets its held notes.
    fn reset(&mut self) {
        self.midi_reset();
    }
    /// Takes buffers made for it on the control side (`ripple_engine::chain::memory`), giving back the
    /// ones they replace; buffers that aren't its kind's come straight back.
    fn give(&mut self, m: Box<dyn std::any::Any + Send>) -> Option<Box<dyn std::any::Any + Send>> {
        Some(m)
    }
    /// A modulator (`ripple_engine::modulators`): its value now, 0..1, which its mappings carry to
    /// parameters as a rack's macro 0 carries its own.
    fn modulation(&self) -> Option<f32> {
        None
    }
    /// An audio effect that follows notes ([`KindInfo::notes`]: Auto Shift's MIDI sidechain):
    /// the block's notes on its track, before its `process` (in time order, frames inside the
    /// block). Called only for kinds marked so.
    fn notes(&mut self, _events: &[NoteEvent]) {}
}

/// What a kind's `make` needs to know (the engine's `ripple_engine::chain::make` fills it in).
#[derive(Debug, Clone, Copy)]
pub struct MakeCtx {
    pub max_block: usize,
    /// Whether limiters may look ahead (the engine compensates their latency).
    pub lookahead: bool,
    /// The sample rate the unit will run at, Hz (the same as every [`Ctx::sample_rate`] it
    /// is given), for what it sizes or works out once.
    pub sample_rate: f32,
}

/// One kind of device: its code (saved by the page), name, how many numbers its settings
/// take, its role, and how to make one. Used on the control side only: the audio thread runs
/// the [`Unit`] it makes, through the one call per block it always had.
pub struct KindInfo {
    pub code: u16,
    pub name: &'static str,
    pub floats: usize,
    pub role: Role,
    pub make: fn(&MakeCtx) -> Box<dyn Unit>,
    /// A modulator: its unit's value drives its mappings ([`Unit::modulation`]).
    pub modulator: bool,
    /// Buffers that follow its settings, made on the control side (`ripple_engine::chain::memory`).
    pub memory: Option<Memory>,
    /// Its row in the bench and the speed gate: what it is doing, and its numbers
    /// (`ripple_engine::bench::device_rows`; a registered instrument's parameters' holder:
    /// `ripple_engine::bench::instrument_rows`).
    pub bench: Option<BenchRow>,
    /// A registered instrument's parameters' holder ([`KindInfo::instrument_params`]): that
    /// instrument's code.
    pub params_for: Option<u8>,
    /// An audio effect that hears its track's notes ([`Unit::notes`]).
    pub notes: bool,
    /// A registered instrument's parameters' holder: buffers its instrument needs that follow
    /// its settings (a Patch Instrument's loaded patch; [`instrument_memory`]). The holder
    /// itself never gets them.
    pub instrument_memory: Option<Memory>,
    /// Its data, written once ([`crate::Manifest`]): the page's module and the plug-in's
    /// fields come from it. `None` for a kind that has none yet.
    pub manifest: Option<&'static crate::Manifest>,
}

/// A kind's bench row: what it is doing, and how to make its numbers.
pub type BenchRow = (&'static str, fn() -> Vec<f32>);

/// Buffers a kind needs that follow its settings (a Hybrid Reverb's impulse response): `key`
/// says when new settings need new buffers (`None`: none needed), `make` makes them
/// (allocates; control side only). The unit takes them in [`Unit::give`].
#[derive(Clone, Copy)]
pub struct Memory {
    pub key: fn(&[f32]) -> Option<u64>,
    pub make: fn(&[f32]) -> Option<Box<dyn std::any::Any + Send>>,
}

impl KindInfo {
    /// A kind with nothing special: neither a modulator nor holding buffers of its settings.
    pub const fn new(
        code: u16,
        name: &'static str,
        floats: usize,
        role: Role,
        make: fn(&MakeCtx) -> Box<dyn Unit>,
    ) -> Self {
        Self {
            code,
            name,
            floats,
            role,
            make,
            modulator: false,
            memory: None,
            bench: None,
            params_for: None,
            notes: false,
            instrument_memory: None,
            manifest: None,
        }
    }

    /// The parameters' holder of the registered instrument `instrument`
    /// (`ripple_engine::instrument::InstrumentInfo::code`): its numbers are the instrument's settings
    /// in `from_floats` order (`floats` of them, at most `ripple_engine::instparams::MOST`), and what
    /// automation, macros and clip envelopes move of them is laid over the settings the page
    /// sends (`ripple_engine::instrument::Builtin::set_params`). It runs nothing. A `.bench(..)` on it
    /// gives the instrument a row (64 tracks playing hits, `ripple_engine::bench::instrument_rows`).
    pub const fn instrument_params(
        code: u16,
        name: &'static str,
        instrument: u8,
        floats: usize,
    ) -> Self {
        Self {
            params_for: Some(instrument),
            ..Self::new(code, name, floats, Role::Params, |_| Box::new(Passthrough))
        }
    }

    /// This kind (an audio effect) hearing its track's notes ([`Unit::notes`]): those an
    /// instrument track plays, after its MIDI effects, or those another track sends an audio
    /// track (its MIDI From).
    pub const fn notes(self) -> Self {
        Self {
            notes: true,
            ..self
        }
    }

    /// A holder whose instrument takes buffers that follow its settings
    /// (`ripple_engine::instrument::Instrument::give`, sent by the controller ahead of its settings).
    pub const fn instrument_memory(self, memory: Memory) -> Self {
        Self {
            instrument_memory: Some(memory),
            ..self
        }
    }

    /// This kind's manifest (its code, name and role are the kind's; its fields are the
    /// numbers `set` reads, no more than `floats`).
    pub const fn manifest(self, manifest: &'static crate::Manifest) -> Self {
        Self {
            manifest: Some(manifest),
            ..self
        }
    }

    /// This kind as a modulator.
    pub const fn modulator(self) -> Self {
        Self {
            modulator: true,
            ..self
        }
    }

    /// This kind with a row in the bench and the speed gate (`examples/bench.rs`,
    /// `tests/benchmark.rs`): 64 tracks of it (16 in the gate) over noise, with these numbers.
    pub const fn bench(self, what: &'static str, floats: fn() -> Vec<f32>) -> Self {
        Self {
            bench: Some((what, floats)),
            ..self
        }
    }

    /// This kind with buffers that follow its settings.
    pub const fn memory(self, memory: Memory) -> Self {
        Self {
            memory: Some(memory),
            ..self
        }
    }
}

impl std::fmt::Debug for KindInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

/// Reads number `i` (0 when missing or not finite).
fn f(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0)
}

/// A kind's numbers, made finite (a missing or broken one reads 0): for [`Unit::set`].
pub fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

/// A rack's own unit: the rack runs its chains itself (and an instrument's parameters' holder,
/// which runs nothing).
pub struct Passthrough;

impl Unit for Passthrough {
    fn set(&mut self, _v: &[f32]) {}
}
