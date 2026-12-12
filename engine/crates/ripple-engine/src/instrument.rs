//! A built-in instrument: the one an instrument track plays, or one in a chain of an
//! Instrument Rack or a Drum Rack ([`crate::racks`]). It holds every built-in kind, made up front
//! (on the control side), and plays the one chosen by `kind`; switching kinds lets go of what
//! the old one held. Nothing here allocates, frees, locks or blocks once made.
//!
//! **Adding an instrument.** Implement [`Instrument`] (notes in, sound out) in a file of its own
//! under `src/kinds/`, give it an [`InstrumentInfo`] (its code across the engine's boundaries,
//! its name, how many numbers its settings take and how to make one), and list the file in the
//! device registry ([`crate::kinds`]). A [`Builtin`] holds a place for each registered
//! instrument, filled on the control side the first time a track asks for it
//! ([`crate::Command::SetUnitInstrument`], sent by the [`crate::Controller`] on its own; M20: a
//! Tension alone is about 250 KB, and 512 tracks each holding one of every kind took 146 MB);
//! [`Kind::Unit`] plays one, through one call per stretch of a block. Its settings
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
    /// The MPE channel (plus one; 0: none) of the notes and per-note expression that follow,
    /// until it is set again: with the pitch, which note they are (M21 referee bug 3: two
    /// fingers on one pitch are two notes). True if it keys its voices by it; one that doesn't
    /// keeps one voice a pitch, and [`Builtin`] holds that voice until the last finger lifts.
    fn set_channel(&mut self, _ch: u8) -> bool {
        false
    }
    /// A block starts at this place on the audio interface's clock ([`crate::external`]):
    /// called before the block's first stretch, for an instrument that plays through the
    /// interface (the External Instrument).
    fn block(&mut self, _io: crate::external::Io) {}
    /// Frames it makes its sound late (for delay compensation).
    fn latency(&self) -> usize {
        0
    }
    /// It hears the interface's inputs, so its track must run inside the callback.
    fn live_only(&self) -> bool {
        false
    }
    /// It sends to the interface's outputs (CV, M23): its track goes no more than one block
    /// ahead ([`crate::ahead`]), so what it sent for a block that is never heard (a seek) is
    /// as little as it is for the CV effects.
    fn sends_io(&self) -> bool {
        false
    }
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
    /// Takes buffers made for it on the control side that follow its settings (a Patch
    /// Instrument's loaded patch: [`crate::Command::SetInstrumentMemory`]), giving back the ones
    /// they replace; buffers that aren't its kind's come straight back.
    fn give(
        &mut self,
        memory: Box<dyn std::any::Any + Send>,
    ) -> Option<Box<dyn std::any::Any + Send>> {
        Some(memory)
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

impl std::fmt::Debug for dyn Instrument {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Instrument")
    }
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
    /// A place for each registered instrument ([`instruments`]), in their order: empty until
    /// the control side makes the one asked for ([`Builtin::put_unit`]).
    units: Box<[Option<Box<dyn Instrument>>]>,
    /// Which registered instruments were given settings ([`Builtin::set_synth3`]) or
    /// parameters, so one made later starts from them.
    unit_given: Box<[bool]>,
    /// Each registered instrument's settings as last given, before its parameters are laid
    /// over them, and its parameters' holder's code (0: none;
    /// [`crate::chain::KindInfo::instrument_params`]).
    unit_base: Box<[([f32; SYNTH3_FLOATS], u16)]>,
    /// The settings each kind was last given, before its parameters ([`Builtin::set_params`])
    /// are laid over them.
    base: Box<Bases>,
    /// The parameters automation, macros and clip envelopes move ([`crate::instparams`]):
    /// the holder's kind code and numbers, or code 0 for none.
    params: (u16, [f32; ip::MOST]),
    /// The MPE channels (bit `ch - 1`) holding each pitch, for a kind that keeps one voice a
    /// pitch: its note-off waits for the last of them ([`Instrument::set_channel`]).
    fingers: [u16; 128],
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
            units: instruments().map(|_| None).collect(),
            unit_given: instruments().map(|_| false).collect(),
            unit_base: instruments()
                .map(|i| {
                    let holder = crate::chain::kinds().find(|k| k.params_for == Some(i.code));
                    ([0.0; SYNTH3_FLOATS], holder.map_or(0, |k| k.code))
                })
                .collect(),
            base: Box::new(Bases {
                synth: Default::default(),
                sampler: Default::default(),
                wavetable: Default::default(),
                drift: Default::default(),
                fm: Default::default(),
                pad: Default::default(),
            }),
            params: (0, [0.0; ip::MOST]),
            fingers: [0; 128],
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
        let n = self.params_count(code);
        if n == 0 || v.len() < n {
            return;
        }
        let old = self.params.0;
        self.params.0 = code;
        self.params.1 = [f32::NAN; ip::MOST];
        self.params.1[..n].copy_from_slice(&v[..n]);
        if old != code && old != 0 {
            self.apply(old);
        }
        self.apply(code);
    }

    /// How many numbers a holder of `code` takes: a fixed kind's ([`ip::count`]) or a
    /// registered instrument's (its settings', at most [`ip::MOST`]); 0 for neither.
    fn params_count(&self, code: u16) -> usize {
        match ip::count(code) {
            0 => self.unit_of(code).map_or(0, |i| {
                instruments().nth(i).map_or(0, |k| k.floats.min(ip::MOST))
            }),
            n => n,
        }
    }

    /// The registered instrument whose parameters' holder has this code, by its place.
    fn unit_of(&self, code: u16) -> Option<usize> {
        if code == 0 {
            return None;
        }
        self.unit_base.iter().position(|b| b.1 == code)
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
            _ => {
                if let Some(i) = self.unit_of(code) {
                    self.apply_unit(i);
                }
            }
        }
    }

    /// Gives registered instrument `i` its settings, with its holder's numbers laid over
    /// them where automation or a macro moved them (NaN elsewhere).
    fn apply_unit(&mut self, i: usize) {
        let Some((base, holder)) = self.unit_base.get(i) else {
            return;
        };
        let mut v = *base;
        if *holder != 0 && self.params.0 == *holder {
            for (x, p) in v.iter_mut().zip(self.params.1.iter()) {
                if p.is_finite() {
                    *x = *p;
                }
            }
        }
        if let Some(g) = self.unit_given.get_mut(i) {
            *g = true;
        }
        if let Some(u) = self.units.get_mut(i).and_then(|u| u.as_deref_mut()) {
            u.set(&v);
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
        let Some(i) = instrument_index(kind).map(usize::from) else {
            return false;
        };
        let Some(b) = self.unit_base.get_mut(i) else {
            return false;
        };
        let n = v.len().min(SYNTH3_FLOATS);
        b.0 = [0.0; SYNTH3_FLOATS];
        b.0[..n].copy_from_slice(&v[..n]);
        if b.1 != 0 && b.1 == self.params.0 {
            self.apply_unit(i);
        } else {
            self.unit_given[i] = true;
            if let Some(u) = self.units[i].as_deref_mut() {
                u.set(v);
            }
        }
        true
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
        match instrument_index(code).and_then(|i| self.units.get_mut(i as usize)?.as_deref_mut()) {
            Some(u) => Ok(u.set_sample(sample)),
            None => Err(sample),
        }
    }

    /// Gives registered instrument `code` its buffers ([`Instrument::give`]): what it held, or
    /// the buffers back when it isn't made here.
    #[allow(clippy::type_complexity)]
    pub fn give_unit(
        &mut self,
        code: u8,
        memory: Box<dyn std::any::Any + Send>,
    ) -> Result<Option<Box<dyn std::any::Any + Send>>, Box<dyn std::any::Any + Send>> {
        match instrument_index(code).and_then(|i| self.units.get_mut(i as usize)?.as_deref_mut()) {
            Some(u) => Ok(u.give(memory)),
            None => Err(memory),
        }
    }

    /// Whether registered instrument `i` ([`instruments`]) has been made here.
    pub fn has_unit(&self, i: u8) -> bool {
        self.units.get(i as usize).is_some_and(Option::is_some)
    }

    /// Makes registered instrument `i` here if it isn't yet: control side only (it allocates).
    pub fn make_unit(&mut self, i: u8, voices: usize) {
        if let Some(info) = instruments().nth(i as usize) {
            if !self.has_unit(i) {
                let _ = self.put_unit(i, (info.make)(voices));
            }
        }
    }

    /// Puts registered instrument `i`, made on the control side, in its place, with the
    /// settings and parameters it was given so far. Gives it back (to be freed off the audio
    /// thread) if the place is taken or there is none. Real-time safe.
    pub fn put_unit(&mut self, i: u8, unit: Box<dyn Instrument>) -> Option<Box<dyn Instrument>> {
        let i = i as usize;
        match self.units.get_mut(i) {
            Some(place @ None) => {
                *place = Some(unit);
                if self.unit_given[i] {
                    self.apply_unit(i);
                }
                None
            }
            _ => Some(unit),
        }
    }

    /// The registered instrument [`Kind::Unit`] `i` plays, once made.
    fn unit(&mut self, i: u8) -> Option<&mut (dyn Instrument + 'static)> {
        self.units.get_mut(i as usize)?.as_deref_mut()
    }

    /// A block starts at this place on the interface's clock ([`Instrument::block`]).
    pub fn block(&mut self, io: crate::external::Io) {
        if let Kind::Unit(i) = self.kind {
            if let Some(u) = self.unit(i) {
                u.block(io);
            }
        }
    }

    /// The registered instrument it plays, if any.
    fn unit_ref(&self) -> Option<&(dyn Instrument + 'static)> {
        match self.kind {
            Kind::Unit(i) => self.units.get(i as usize)?.as_deref(),
            _ => None,
        }
    }

    /// Frames its instrument makes the sound late ([`Instrument::latency`]).
    pub fn latency(&self) -> usize {
        self.unit_ref().map_or(0, |u| u.latency())
    }

    /// Whether its instrument must run inside the callback ([`Instrument::live_only`]).
    pub fn live_only(&self) -> bool {
        self.unit_ref().is_some_and(|u| u.live_only())
    }

    /// Whether its instrument sends to the interface ([`Instrument::sends_io`]).
    pub fn sends_io(&self) -> bool {
        self.unit_ref().is_some_and(|u| u.sends_io())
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
            Kind::Unit(i) => self
                .units
                .get(i as usize)
                .and_then(|u| u.as_deref())
                .is_some_and(|u| u.active()),
        }
    }

    /// A note on (velocity above 0) or off.
    pub fn note(&mut self, on: bool, pitch: u8, velocity: f32) {
        self.note_on_channel(on, pitch, velocity, 0);
    }

    /// Sets the playing kind's channel ([`Instrument::set_channel`]): whether it keys its
    /// voices by it.
    fn set_channel(&mut self, ch: u8) -> bool {
        match self.kind {
            Kind::Synth => self.synth.ch = ch,
            Kind::Wavetable => self.wavetable.ch = ch,
            Kind::Drift => self.drift.ch = ch,
            Kind::Fm => self.fm.ch = ch,
            Kind::Sampler | Kind::Drums => return false,
            Kind::Unit(i) => return self.unit(i).is_some_and(|u| u.set_channel(ch)),
        }
        true
    }

    /// A note on or off played on MPE channel `ch` (plus one; 0: none): two on one pitch on
    /// two channels are two notes, each ended by its own note-off. A kind that keeps one voice
    /// a pitch holds it until the last of them lets go.
    pub fn note_on_channel(&mut self, on: bool, pitch: u8, velocity: f32, ch: u8) {
        if ch == 0 {
            return self.note_plain(on, pitch, velocity);
        }
        let keyed = self.set_channel(ch);
        let p = pitch as usize & 127;
        let bit = 1u16 << ((ch - 1) & 15);
        let play = if keyed {
            true
        } else if on && velocity > 0.0 {
            self.fingers[p] |= bit;
            true
        } else {
            // The last finger lifts (or a note-off for a note it never saw).
            self.fingers[p] &= !bit;
            self.fingers[p] == 0
        };
        if play {
            self.note_plain(on, pitch, velocity);
        }
        if keyed {
            self.set_channel(0);
        }
    }

    fn note_plain(&mut self, on: bool, pitch: u8, velocity: f32) {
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
        self.control_on_channel(kind, number, value, 0);
    }

    /// A controller from MPE channel `ch` (plus one; 0: none): a per-note one moves the note
    /// played on that channel.
    pub fn control_on_channel(&mut self, kind: EventKind, number: u8, value: f32, ch: u8) {
        let keyed = ch > 0 && crate::mpe::per_note(kind) && self.set_channel(ch);
        self.control_plain(kind, number, value);
        if keyed {
            self.set_channel(0);
        }
    }

    fn control_plain(&mut self, kind: EventKind, number: u8, value: f32) {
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
            self.note_on_channel(e.on, e.pitch, e.velocity, e.channel);
        } else {
            self.control_on_channel(e.kind, e.pitch, e.velocity, e.channel);
        }
    }

    /// Pitch bend, mod wheel and pedal back to rest, on every kind that takes them.
    pub fn reset_controls(&mut self) {
        self.synth.reset_controls();
        self.sampler.reset_controls();
        self.wavetable.reset_controls();
        self.drift.reset_controls();
        self.fm.reset_controls();
        for u in self.units.iter_mut().flatten() {
            u.reset_controls();
        }
    }

    /// Lets every held note go (one-shot pads play on).
    pub fn release_all(&mut self) {
        self.fingers = [0; 128];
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::drum_synth::{DrumSettings, CODE, PARAMS};

    /// The loudest sample of one hit on a fresh voice.
    fn hit(b: &mut Builtin) -> f32 {
        b.note(true, 60, 1.0);
        let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
        b.process(&mut l, &mut r);
        b.note(false, 60, 0.0);
        // Let it ring out.
        let (mut tl, mut tr) = (vec![0.0f32; 48_000], vec![0.0f32; 48_000]);
        b.process(&mut tl, &mut tr);
        l.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    /// One played for a while: its first channel's samples, as bits.
    fn played(b: &mut Builtin) -> Vec<u32> {
        let (mut l, mut r) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
        b.note(true, 57, 0.8);
        b.note(true, 64, 0.6);
        b.process(&mut l[..1000], &mut r[..1000]);
        b.note(false, 57, 0.0);
        b.process(&mut l[1000..], &mut r[1000..]);
        l.iter().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn an_instrument_made_when_first_asked_for_sounds_as_one_made_up_front() {
        for (i, info) in instruments().enumerate() {
            let i = i as u8;
            let mut v = [0.0f32; SYNTH3_FLOATS];
            for (k, x) in v.iter_mut().enumerate().take(info.floats) {
                *x = 0.3 + 0.05 * (k % 7) as f32;
            }
            let holder = crate::chain::kinds().find(|k| k.params_for == Some(info.code));
            let mut moved = [f32::NAN; ip::MOST];
            moved[0] = v[0] + 0.1;
            // Made first, then given its settings and parameters (as when made up front)...
            let mut early = Builtin::new(4, None);
            early.make_unit(i, 4);
            early.set_synth3(info.code, &v);
            if let Some(h) = holder {
                early.set_params(h.code, &moved);
            }
            early.set_kind(Kind::Unit(i));
            // ...and given them first, made later.
            let mut late = Builtin::new(4, None);
            late.set_synth3(info.code, &v);
            if let Some(h) = holder {
                late.set_params(h.code, &moved);
            }
            assert!(!late.has_unit(i));
            late.make_unit(i, 4);
            late.set_kind(Kind::Unit(i));
            let heard = played(&mut early);
            assert!(heard == played(&mut late), "{info:?}");
            // Every one sounds but the Granulator and Looplet, which have no sample here, the
            // Patch Instrument, which has no patch, and the External Instrument, CV Instrument
            // and CV Triggers, which play through an interface (none here).
            let loud = heard.iter().any(|&x| f32::from_bits(x).abs() > 1e-6);
            assert!(
                loud || [
                    "granulator",
                    "looplet",
                    "pdInstrument",
                    "externalInstrument",
                    "cvInstrument",
                    "cvTriggers"
                ]
                .contains(&info.name),
                "{info:?} was silent"
            );
            // One never given settings starts as made.
            let mut fresh = Builtin::new(4, None);
            fresh.make_unit(i, 4);
            fresh.set_kind(Kind::Unit(i));
            let mut plain = (info.make)(4);
            let (mut l, mut r) = (vec![0.0f32; 3000], vec![0.0f32; 3000]);
            plain.note_on(57, 0.8);
            plain.note_on(64, 0.6);
            plain.process(&mut l[..1000], &mut r[..1000]);
            plain.note_off(57);
            plain.process(&mut l[1000..], &mut r[1000..]);
            let plain: Vec<u32> = l.iter().map(|x| x.to_bits()).collect();
            assert!(played(&mut fresh) == plain, "{info:?}");
        }
    }

    #[test]
    fn nothing_is_made_until_asked_for() {
        let mut b = Builtin::new(4, None);
        let i = instrument_index(CODE).unwrap();
        assert!(instruments().enumerate().all(|(k, _)| !b.has_unit(k as u8)));
        // Unmade: it plays nothing, and a sample for it is handed straight back as refused.
        b.set_kind(Kind::Unit(i));
        let (mut l, mut r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        b.note(true, 60, 1.0);
        assert!(!b.process(&mut l, &mut r));
        assert!(!b.active());
        assert!(b.set_unit_sample(CODE, None).is_err());
        b.make_unit(i, 4);
        assert!(b.has_unit(i));
        // A second one for a taken place goes back.
        assert!(b
            .put_unit(i, (instruments().nth(i as usize).unwrap().make)(4))
            .is_some());
        assert!(b
            .put_unit(250, (instruments().nth(i as usize).unwrap().make)(4))
            .is_some());
    }

    #[test]
    fn a_registered_instruments_parameters_lie_over_its_settings() {
        let mut b = Builtin::new(4, None);
        b.make_unit(instrument_index(CODE).unwrap(), 4);
        b.set_kind(Kind::Unit(instrument_index(CODE).unwrap()));
        let quiet = DrumSettings {
            gain_db: -40.0,
            ..DrumSettings::default()
        };
        assert!(b.set_synth3(CODE, &quiet.to_floats()));
        let soft = hit(&mut b);
        assert!(soft > 0.0);
        // Automation moved the gain (index 10) only: NaN leaves the rest as set.
        let mut v = [f32::NAN; ip::MOST];
        v[10] = 0.0;
        b.set_params(PARAMS, &v);
        let loud = hit(&mut b);
        assert!(loud > soft * 30.0, "{soft} -> {loud}");
        // New settings from the page keep the moved gain over them.
        assert!(b.set_synth3(CODE, &quiet.to_floats()));
        assert!(hit(&mut b) > soft * 30.0);
        // The holder went: the settings as set again.
        b.clear_params();
        let again = hit(&mut b);
        assert!((again - soft).abs() < soft * 0.5, "{soft} vs {again}");
    }
}
