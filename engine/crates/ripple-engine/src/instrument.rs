//! A built-in instrument: the one an instrument track plays, or one in a chain of an
//! Instrument Rack or a Drum Rack ([`crate::racks`]). It holds every built-in kind, made up front
//! (on the control side), and plays the one chosen by `kind`; switching kinds lets go of what
//! the old one held. Nothing here allocates, frees, locks or blocks once made.
//!
//! **Adding an instrument.** Implement [`Instrument`] (notes in, sound out) in a file of its own
//! under `src/kinds/`, give it an [`InstrumentInfo`] (its code across the engine's boundaries,
//! its name, how many numbers its settings take and how to make one), and list the file in the
//! device registry ([`crate::kinds`]). Every [`Builtin`] makes one of each registered instrument
//! up front; [`Kind::Unit`] plays one, through one call per stretch of a block. Its settings
//! arrive as numbers ([`crate::Command::SetSynth3`], the page's `rl_synth3`). This file doesn't
//! change. See `docs/devices.md`.

use crate::instparams as ip;
use crate::sampler::{DrumRack, Kind, PadSettings, Sampler, SamplerSettings};
use crate::wavetable::{Wavetable, WavetableSynth};
use crate::{drift, fm, synth, EventKind, NoteEvent};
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
    /// Whether it still sounds.
    fn active(&self) -> bool;
    /// Adds its sound for one stretch of a block; whether it made any.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool;
    /// An instrument that plays a sample (the Granulator) takes it here and gives back the one
    /// it held, to be freed off the audio thread ([`crate::Command::SetInstrumentSample`]).
    /// One that plays none gives the sample straight back.
    fn set_sample(&mut self, sample: Option<Arc<crate::Sample>>) -> Option<Arc<crate::Sample>> {
        sample
    }
}

/// One registered instrument: its code (the page's `rl_instrument_kind` and `rl_synth3` kind,
/// saved nowhere: songs keep its name), its name (the page's instrument kind), how many numbers
/// its settings take (at most [`SYNTH3_FLOATS`]) and how to make one with `voices` voices.
pub struct InstrumentInfo {
    pub code: u8,
    pub name: &'static str,
    pub floats: usize,
    pub make: fn(voices: usize) -> Box<dyn Instrument>,
}

impl std::fmt::Debug for InstrumentInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

/// Every registered instrument, in the order [`Kind::Unit`] counts them.
pub fn instruments() -> impl Iterator<Item = &'static InstrumentInfo> {
    crate::kinds::INSTRUMENTS.iter().flat_map(|k| k.iter())
}

/// Where the registered instrument with this code is in [`instruments`].
pub fn instrument_index(code: u8) -> Option<u8> {
    instruments().position(|i| i.code == code).map(|i| i as u8)
}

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
    /// One of each registered instrument ([`instruments`]), in their order.
    pub units: Box<[Box<dyn Instrument>]>,
    /// The settings each kind was last given, before its parameters ([`Builtin::set_params`])
    /// are laid over them.
    base: Box<Bases>,
    /// The parameters automation, macros and clip envelopes move ([`crate::instparams`]):
    /// the holder's kind code and numbers, or code 0 for none.
    params: (u16, [f32; ip::MOST]),
}

/// See [`Builtin::base`].
struct Bases {
    synth: synth::SynthSettings,
    sampler: SamplerSettings,
    wavetable: crate::wavetable::WavetableSettings,
    drift: drift::DriftSettings,
    fm: fm::FmSettings,
    /// The first pad's (a Drum Sampler is pad 0 of its chain's Drum Rack).
    pad: PadSettings,
}

/// Room for the settings [`Builtin::set_synth3`] reads (the largest of the kinds it serves:
/// registered instruments are checked against it by `kinds::tests`).
pub const SYNTH3_FLOATS: usize = crate::sampler::SIMPLER_FLOATS;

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
            units: instruments().map(|i| (i.make)(voices)).collect(),
            base: Box::new(Bases {
                synth: Default::default(),
                sampler: Default::default(),
                wavetable: Default::default(),
                drift: Default::default(),
                fm: Default::default(),
                pad: Default::default(),
            }),
            params: (0, [0.0; ip::MOST]),
        }
    }

    // ---- Settings, with the parameters laid over them (M19, crate::instparams) ----

    pub fn set_synth(&mut self, s: &synth::SynthSettings) {
        self.base.synth = *s;
        self.apply(ip::SYNTH);
    }

    pub fn set_sampler(&mut self, s: &SamplerSettings) {
        self.base.sampler = *s;
        self.apply(ip::SAMPLER);
    }

    pub fn set_wavetable(&mut self, s: &crate::wavetable::WavetableSettings) {
        self.base.wavetable = *s;
        self.apply(ip::WAVETABLE);
    }

    pub fn set_drift(&mut self, s: &drift::DriftSettings) {
        self.base.drift = *s;
        self.apply(ip::DRIFT);
    }

    pub fn set_fm(&mut self, s: &fm::FmSettings) {
        self.base.fm = *s;
        self.apply(ip::FM);
    }

    /// A Drum Rack pad's settings; false if there is no such pad.
    pub fn set_pad(&mut self, pad: usize, s: &PadSettings) -> bool {
        if pad == 0 {
            self.base.pad = *s;
            self.apply(ip::DRUM_SAMPLER);
            true
        } else {
            self.drums.set_pad(pad, s)
        }
    }

    /// The parameters of a holder of kind `code` ([`crate::instparams`]), laid over that kind's
    /// settings from now on (and over what it is given later); another code's go.
    pub fn set_params(&mut self, code: u16, v: &[f32]) {
        let n = ip::count(code);
        if n == 0 || v.len() < n {
            return;
        }
        let old = self.params.0;
        self.params.0 = code;
        self.params.1[..n].copy_from_slice(&v[..n]);
        if old != code && old != 0 {
            self.apply(old);
        }
        self.apply(code);
    }

    /// No parameters laid over the settings any more (the holder went).
    pub fn clear_params(&mut self) {
        let old = std::mem::replace(&mut self.params.0, 0);
        if old != 0 {
            self.apply(old);
        }
    }

    /// Gives the kind of `code` its settings with the parameters over them, if they are its.
    fn apply(&mut self, code: u16) {
        let (pc, v) = (self.params.0, &self.params.1);
        let over = pc == code;
        let b = &*self.base;
        match code {
            ip::SYNTH => {
                let mut s = b.synth;
                if over {
                    ip::apply_synth(&mut s, v);
                }
                self.synth.set(&s);
            }
            ip::SAMPLER => {
                let mut s = b.sampler;
                if over {
                    ip::apply_sampler(&mut s, v);
                }
                self.sampler.set(&s);
            }
            ip::WAVETABLE => {
                let mut s = b.wavetable;
                if over {
                    ip::apply_wavetable(&mut s, v);
                }
                self.wavetable.set(&s);
            }
            ip::DRIFT => {
                let mut s = b.drift;
                if over {
                    ip::apply_drift(&mut s, v);
                }
                self.drift.set(&s);
            }
            ip::FM => {
                let mut s = b.fm;
                if over {
                    ip::apply_fm(&mut s, v);
                }
                self.fm.set(&s);
            }
            ip::DRUM_SAMPLER => {
                let mut s = b.pad;
                if over {
                    ip::apply_pad(&mut s, v);
                }
                self.drums.set_pad(0, &s);
            }
            _ => {}
        }
    }

    /// Settings given as numbers ([`crate::Command::SetSynth3`]): `kind` 1 the Sampler's mode
    /// ([`crate::sampler::SimplerSettings`]), or a registered instrument's code (6 the Analog
    /// synth's, 7 the Electric piano's). False for any other kind.
    pub fn set_synth3(&mut self, kind: u8, v: &[f32]) -> bool {
        if kind == 1 {
            self.sampler
                .set_simpler(&crate::sampler::SimplerSettings::from_floats(v));
            return true;
        }
        match instrument_index(kind).and_then(|i| self.units.get_mut(i as usize)) {
            Some(u) => {
                u.set(v);
                true
            }
            None => false,
        }
    }

    /// A sample for the registered instrument with this code: Ok with the sample it let go of
    /// (or the one given, if it plays none), Err with the one given when no instrument has the
    /// code.
    #[allow(clippy::type_complexity)]
    pub fn set_unit_sample(
        &mut self,
        code: u8,
        sample: Option<Arc<crate::Sample>>,
    ) -> Result<Option<Arc<crate::Sample>>, Option<Arc<crate::Sample>>> {
        match instrument_index(code).and_then(|i| self.units.get_mut(i as usize)) {
            Some(u) => Ok(u.set_sample(sample)),
            None => Err(sample),
        }
    }

    /// The registered instrument [`Kind::Unit`] `i` plays.
    fn unit(&mut self, i: u8) -> Option<&mut Box<dyn Instrument>> {
        self.units.get_mut(i as usize)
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
            Kind::Unit(i) => self.units.get(i as usize).is_some_and(|u| u.active()),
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
            (Kind::Unit(i), true) => {
                if let Some(u) = self.unit(i) {
                    u.note_on(pitch, velocity);
                }
            }
            (Kind::Unit(i), false) => {
                if let Some(u) = self.unit(i) {
                    u.note_off(pitch);
                }
            }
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
            Kind::Unit(i) => {
                if let Some(u) = self.unit(i) {
                    u.control(kind, number, value);
                }
            }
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
        for u in self.units.iter_mut() {
            u.reset_controls();
        }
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
            Kind::Unit(i) => {
                if let Some(u) = self.unit(i) {
                    u.release_all();
                }
            }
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
            Kind::Unit(i) => self.unit(i).is_some_and(|u| u.process(left, right)),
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
