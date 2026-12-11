//! A built-in instrument: the one an instrument track plays, or one in a chain of an
//! Instrument Rack or a Drum Rack ([`crate::racks`]). It holds every built-in kind, made up front
//! (on the control side), and plays the one chosen by `kind`; switching kinds lets go of what
//! the old one held. Nothing here allocates, frees, locks or blocks once made.

use crate::sampler::{DrumRack, Kind, Sampler};
use crate::wavetable::{Wavetable, WavetableSynth};
use crate::{analog, drift, electric, fm, synth, EventKind, NoteEvent};
use std::sync::Arc;

/// Every built-in instrument kind, and which one plays.
pub struct Builtin {
    pub kind: Kind,
    pub synth: synth::Synth,
    /// The Sampler, the Drum Rack and the rest are boxed: big, and only one of them runs.
    pub sampler: Box<Sampler>,
    pub drums: Box<DrumRack>,
    pub wavetable: Box<WavetableSynth>,
    pub drift: Box<drift::Drift>,
    pub fm: Box<fm::Fm>,
    pub analog: Box<analog::Analog>,
    pub electric: Box<electric::Electric>,
}

/// Room for the settings [`Builtin::set_synth3`] reads (the largest of the kinds it serves).
pub const SYNTH3_FLOATS: usize = crate::sampler::SIMPLER_FLOATS;
const _: () =
    assert!(SYNTH3_FLOATS >= analog::ANALOG_FLOATS && SYNTH3_FLOATS >= electric::ELECTRIC_FLOATS);

impl Builtin {
    /// Made on the control side: `voices` per polyphonic kind, the Wavetable synth starting on
    /// `table` in both oscillators.
    pub fn new(voices: usize, table: Option<Arc<Wavetable>>) -> Self {
        Self {
            kind: Kind::Synth,
            synth: synth::Synth::default(),
            sampler: Box::default(),
            drums: Box::default(),
            wavetable: Box::new(WavetableSynth::with_tables(voices, [table.clone(), table])),
            drift: Box::new(drift::Drift::new(voices)),
            fm: Box::new(fm::Fm::new(voices)),
            analog: Box::new(analog::Analog::new(voices)),
            electric: Box::new(electric::Electric::new(voices)),
        }
    }

    /// Settings given as numbers ([`crate::Command::SetSynth3`]): `kind` 1 the Sampler's mode
    /// ([`crate::sampler::SimplerSettings`]), 6 the Analog synth's, 7 the Electric piano's.
    /// False for any other kind.
    pub fn set_synth3(&mut self, kind: u8, v: &[f32]) -> bool {
        match kind {
            1 => self
                .sampler
                .set_simpler(&crate::sampler::SimplerSettings::from_floats(v)),
            6 => self.analog.set(&analog::AnalogSettings::from_floats(v)),
            7 => self
                .electric
                .set(&electric::ElectricSettings::from_floats(v)),
            _ => return false,
        }
        true
    }

    /// Plays `kind` from now on; what the one it leaves held is let go of.
    pub fn set_kind(&mut self, kind: Kind) {
        if self.kind != kind {
            self.release_all();
            self.kind = kind;
        }
    }

    /// Whether it still sounds.
    pub fn active(&self) -> bool {
        match self.kind {
            Kind::Synth => self.synth.active(),
            Kind::Sampler => self.sampler.active(),
            Kind::Drums => self.drums.active(),
            Kind::Wavetable => self.wavetable.active(),
            Kind::Drift => self.drift.active(),
            Kind::Fm => self.fm.active(),
            Kind::Analog => self.analog.active(),
            Kind::Electric => self.electric.active(),
        }
    }

    /// A note on (velocity above 0) or off.
    pub fn note(&mut self, on: bool, pitch: u8, velocity: f32) {
        match (self.kind, on) {
            (Kind::Synth, true) => self.synth.note_on(pitch, velocity),
            (Kind::Synth, false) => self.synth.note_off(pitch),
            (Kind::Sampler, true) => self.sampler.note_on(pitch, velocity),
            (Kind::Sampler, false) => self.sampler.note_off(pitch),
            (Kind::Drums, true) => self.drums.note_on(pitch, velocity),
            (Kind::Drums, false) => self.drums.note_off(pitch),
            (Kind::Wavetable, true) => self.wavetable.note_on(pitch, velocity),
            (Kind::Wavetable, false) => self.wavetable.note_off(pitch),
            (Kind::Drift, true) => self.drift.note_on(pitch, velocity),
            (Kind::Drift, false) => self.drift.note_off(pitch),
            (Kind::Fm, true) => self.fm.note_on(pitch, velocity),
            (Kind::Fm, false) => self.fm.note_off(pitch),
            (Kind::Analog, true) => self.analog.note_on(pitch, velocity),
            (Kind::Analog, false) => self.analog.note_off(pitch),
            (Kind::Electric, true) => self.electric.note_on(pitch, velocity),
            (Kind::Electric, false) => self.electric.note_off(pitch),
        }
    }

    /// A controller (the Drum Rack takes none).
    pub fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        match self.kind {
            Kind::Synth => self.synth.control(kind, number, value),
            Kind::Sampler => self.sampler.control(kind, number, value),
            Kind::Drums => {}
            Kind::Wavetable => self.wavetable.control(kind, number, value),
            Kind::Drift => self.drift.control(kind, number, value),
            Kind::Fm => self.fm.control(kind, number, value),
            Kind::Analog => self.analog.control(kind, number, value),
            Kind::Electric => self.electric.control(kind, number, value),
        }
    }

    /// One event.
    pub fn event(&mut self, e: &NoteEvent) {
        if e.is_note() {
            self.note(e.on, e.pitch, e.velocity);
        } else {
            self.control(e.kind, e.pitch, e.velocity);
        }
    }

    /// Pitch bend, mod wheel and pedal back to rest, on every kind that takes them.
    pub fn reset_controls(&mut self) {
        self.synth.reset_controls();
        self.sampler.reset_controls();
        self.wavetable.reset_controls();
        self.drift.reset_controls();
        self.fm.reset_controls();
        self.analog.reset_controls();
        self.electric.reset_controls();
    }

    /// Lets every held note go (one-shot pads play on).
    pub fn release_all(&mut self) {
        match self.kind {
            Kind::Synth => self.synth.release_all(),
            Kind::Sampler => self.sampler.release_all(),
            Kind::Drums => self.drums.release_all(),
            Kind::Wavetable => self.wavetable.release_all(),
            Kind::Drift => self.drift.release_all(),
            Kind::Fm => self.fm.release_all(),
            Kind::Analog => self.analog.release_all(),
            Kind::Electric => self.electric.release_all(),
        }
    }

    /// Another pad of its choke group was hit: a pad's sound is cut off quickly (as the Drum
    /// Rack's pads cut each other), any other kind lets its notes go.
    pub fn choke(&mut self) {
        match self.kind {
            Kind::Drums => self.drums.choke_all(),
            _ => self.release_all(),
        }
    }

    /// Adds its sound for one stretch of a block; whether it made any.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        match self.kind {
            Kind::Synth => self.synth.process(left, right),
            Kind::Sampler => self.sampler.process(left, right),
            Kind::Drums => self.drums.process(left, right),
            Kind::Wavetable => self.wavetable.process(left, right),
            Kind::Drift => self.drift.process(left, right),
            Kind::Fm => self.fm.process(left, right),
            Kind::Analog => self.analog.process(left, right),
            Kind::Electric => self.electric.process(left, right),
        }
    }

    /// The Drum Rack's pads hit since the last call (bit 0 the first pad); 0 for other kinds.
    pub fn take_hits(&mut self) -> u32 {
        if self.kind == Kind::Drums {
            self.drums.take_hits()
        } else {
            0
        }
    }
}

impl std::fmt::Debug for Builtin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Builtin({:?})", self.kind)
    }
}
