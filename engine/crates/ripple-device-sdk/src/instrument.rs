//! An instrument: notes in, sound out ([`Instrument`]), and its entry in a registry
//! ([`InstrumentInfo`]).

use crate::external::Io;
use crate::{EventKind, Sample};
use std::sync::Arc;

/// An instrument in the device registry: notes in, sound out. Made on the control side
/// ([`InstrumentInfo::make`]); nothing here may allocate, free, lock or block.
pub trait Instrument: Send {
    /// New settings, as its numbers (at least [`InstrumentInfo::floats`] of them; held to
    /// their ranges here).
    fn set(&mut self, v: &[f32]);
    fn note_on(&mut self, pitch: u8, velocity: f32);
    fn note_off(&mut self, pitch: u8);
    /// A controller: pitch bend, channel pressure, a CC ([`EventKind`]).
    fn control(&mut self, _kind: EventKind, _number: u8, _value: f32) {}
    /// Pitch bend, mod wheel and pedal back to rest.
    fn reset_controls(&mut self) {}
    /// Lets every held note go.
    fn release_all(&mut self);
    /// The MPE channel (plus one; 0: none) of the notes and per-note expression that follow,
    /// until it is set again: with the pitch, which note they are (M21 referee bug 3: two
    /// fingers on one pitch are two notes). True if it keys its voices by it; one that doesn't
    /// keeps one voice a pitch, and the engine's `Builtin` holds that voice until the last finger lifts.
    fn set_channel(&mut self, _ch: u8) -> bool {
        false
    }
    /// A block starts at this place on the audio interface's clock ([`crate::external`]):
    /// called before the block's first stretch, for an instrument that plays through the
    /// interface (the External Instrument).
    fn block(&mut self, _io: Io) {}
    /// Frames it makes its sound late (for delay compensation).
    fn latency(&self) -> usize {
        0
    }
    /// It hears the interface's inputs, so its track must run inside the callback.
    fn live_only(&self) -> bool {
        false
    }
    /// It sends to the interface's outputs (CV, M23): its track goes no more than one block
    /// ahead (`ripple_engine::ahead`), so what it sent for a block that is never heard (a seek) is
    /// as little as it is for the CV effects.
    fn sends_io(&self) -> bool {
        false
    }
    /// Whether it still sounds.
    fn active(&self) -> bool;
    /// Adds its sound for one stretch of a block; whether it made any.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool;
    /// An instrument that plays a sample (the Granulator) takes it here and gives back the one
    /// it held, to be freed off the audio thread (`ripple_engine::Command::SetInstrumentSample`).
    /// One that plays none gives the sample straight back.
    fn set_sample(&mut self, sample: Option<Arc<Sample>>) -> Option<Arc<Sample>> {
        sample
    }
    /// Takes buffers made for it on the control side that follow its settings (a Patch
    /// Instrument's loaded patch: `ripple_engine::Command::SetInstrumentMemory`), giving back the ones
    /// they replace; buffers that aren't its kind's come straight back.
    fn give(
        &mut self,
        memory: Box<dyn std::any::Any + Send>,
    ) -> Option<Box<dyn std::any::Any + Send>> {
        Some(memory)
    }
}

/// What an instrument's `make` needs to know.
#[derive(Debug, Clone, Copy)]
pub struct InstrumentCtx {
    /// Voices per polyphonic instrument (the engine's `Config::voices`).
    pub voices: usize,
    /// The sample rate it will run at, Hz. Instruments read the rate here, never from a
    /// constant.
    pub sample_rate: f32,
}

impl InstrumentCtx {
    /// `voices` voices at Ripple's standard rate ([`crate::STANDARD_RATE`]).
    pub const fn standard(voices: usize) -> Self {
        Self {
            voices,
            sample_rate: crate::STANDARD_RATE as f32,
        }
    }
}

/// One registered instrument: its code (the page's `rl_instrument_kind` and `rl_synth3` kind,
/// saved nowhere: songs keep its name), its name (the page's instrument kind), how many numbers
/// its settings take (at most the engine's `instrument::SYNTH3_FLOATS`) and how to make one ([`InstrumentCtx`]).
pub struct InstrumentInfo {
    pub code: u8,
    pub name: &'static str,
    pub floats: usize,
    pub make: fn(&InstrumentCtx) -> Box<dyn Instrument>,
    /// Its data, written once ([`crate::Manifest`]; its fields are its settings' numbers, the
    /// same as its parameters' holder's). `None` for one that has none yet.
    pub manifest: Option<&'static crate::Manifest>,
}

impl InstrumentInfo {
    /// An instrument with no manifest yet.
    pub const fn new(
        code: u8,
        name: &'static str,
        floats: usize,
        make: fn(&InstrumentCtx) -> Box<dyn Instrument>,
    ) -> Self {
        Self {
            code,
            name,
            floats,
            make,
            manifest: None,
        }
    }

    /// This instrument with its manifest.
    pub const fn manifest(self, manifest: &'static crate::Manifest) -> Self {
        Self {
            manifest: Some(manifest),
            ..self
        }
    }
}

impl std::fmt::Debug for InstrumentInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

impl std::fmt::Debug for dyn Instrument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Instrument")
    }
}
