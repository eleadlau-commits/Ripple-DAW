//! Free device chains: any device kind, any number of times, in any order, on a track, a
//! return or the master, and Racks (parallel chains summed, with macros).
//!
//! A track holds a fixed pool of device slots ([`SLOTS`]), each empty or holding
//! one [`Instance`]: a device of some kind with its settings as a list of numbers (its *float
//! layout*). The order the top level runs in is an [`Order`] of slot numbers (and VST3 insert
//! slots); a Rack is an instance whose [`RackLayout`] lists, per parallel chain, the slots that
//! chain runs. Everything is made on the control side ([`make`]) and handed over by command;
//! what the engine lets go of goes back to be freed. The audio thread only moves boxes and
//! runs them.
//!
//! **Adding a kind.** Write a type that implements [`Unit`] (`set` reads the kind's numbers,
//! `process` runs a block), give it a code and a float count in [`KINDS`], and add the same
//! code, layout and a UI card on the page (core/lite.js `DEVICE_KINDS`, app/web/lite/devices.js).
//! Nothing else in the engine changes: automation, macros, racks, ordering, presets and the
//! desktop's messages all address a device by slot and float index.

use crate::devices::{Curve, Gate, GateSettings, Saturator, SaturatorSettings};
use crate::devices::{Utility, UtilitySettings};
use crate::effects::{self, AutoFilter, Chorus, DelayFx, Effect, Multiband, Phaser, ReverbFx};
use crate::fx::{CompSettings, Compressor, Eq, EqSettings};
use crate::fx2;
use crate::fx3;
use crate::fx4;
use crate::inserts::{Eq8, Glue, InsertLimiter, Redux};
use crate::midifx::{FxClock, MidiFx, MidiFxSettings};
use crate::modulators;
pub use crate::routing::SIDECHAINS;
use crate::{dsp, Envelope, NoteEvent, Plugin, Transport};
use std::sync::Arc;

/// Device slots per track, return and the master (made with the engine; a rack's devices take
/// slots too).
pub const SLOTS: usize = 64;
/// The most numbers a device's settings take.
pub const FLOATS: usize = 96;
/// The most entries one order (the top level, or one of a rack's chains) holds.
pub const ORDER: usize = 32;
/// An entry at or past this in an [`Order`] is VST3 insert slot `entry - INSERT_BASE`.
pub const INSERT_BASE: u16 = 0x8000;
/// A rack's parallel chains, macros and macro mappings.
pub const RACK_CHAINS: usize = 8;
pub const MACROS: usize = 8;
pub const MACRO_MAPS: usize = 32;
/// The numbers of a rack: its macros (0..1), then per chain volume (a gain), pan, mute, solo.
pub const RACK_FLOATS: usize = MACROS + 4 * RACK_CHAINS;
/// How many device parameters one owner can automate at once.
pub const UNIT_AUTOS: usize = 64;
/// How deep racks nest (a rack in a rack's chain counts one more).
pub const DEPTH: usize = 4;
/// The compressor's and the gate's last number: the track sidechain it hears, `1 +` its index
/// (below [`SIDECHAINS`]), or 0 for its own sound.
pub const KEY_FLOAT: usize = 7;

/// The sidechain a compressor's or gate's numbers name, if any.
pub fn key_of(v: &[f32]) -> Option<usize> {
    key_at(v, KEY_FLOAT)
}

/// The sidechain number `i` of a device's numbers names (`1 +` its index; 0, or anything
/// past the sidechains, names none). A Vocoder names its carrier this way too
/// ([`crate::fx2::VocoderUnit`]).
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
    /// An Instrument Rack or a Drum Rack ([`crate::racks`]): plays the track's notes in place
    /// of its instrument; its chains' instruments are the track's.
    Instrument,
    /// A MIDI Effect Rack: parallel chains of MIDI effects, merged.
    MidiRack,
    /// A built-in instrument's parameters ([`crate::instparams`]): it runs nothing; the owner
    /// lays its numbers over the instrument it stands for. It lives in the slots past the
    /// devices' ([`FreeChain::params_slot`]).
    Params,
}

/// What a block gives the devices.
#[derive(Clone, Copy)]
pub struct Ctx<'a> {
    pub clock: effects::Clock,
    /// What each of the track's sidechains hears this block (`None`: no sources); a
    /// compressor or gate names the one it hears in its number [`KEY_FLOAT`], a Vocoder its
    /// carrier in its last number.
    pub keys: [Option<(&'a [f32], &'a [f32])>; SIDECHAINS],
    /// Whether the limiters may look ahead this block.
    pub lookahead: bool,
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
    /// Takes buffers made for it on the control side ([`crate::fx2::memory`]), giving back the
    /// ones they replace; buffers that aren't its kind's come straight back.
    fn give(&mut self, m: Box<dyn std::any::Any + Send>) -> Option<Box<dyn std::any::Any + Send>> {
        Some(m)
    }
    /// A modulator ([`crate::modulators`]): its value now, 0..1, which its mappings carry to
    /// parameters as a rack's macro 0 carries its own.
    fn modulation(&self) -> Option<f32> {
        None
    }
}

/// What [`make`] needs to know.
#[derive(Debug, Clone, Copy)]
pub struct MakeCtx {
    pub max_block: usize,
    /// Whether limiters may look ahead (the engine compensates their latency).
    pub lookahead: bool,
}

/// One kind of device: its code (saved by the page), name, how many numbers its settings
/// take, its role, and how to make one.
pub struct KindInfo {
    pub code: u16,
    pub name: &'static str,
    pub floats: usize,
    pub role: Role,
    pub make: fn(&MakeCtx) -> Box<dyn Unit>,
}

impl std::fmt::Debug for KindInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.code)
    }
}

/// Every kind, by code. Codes 1..15 are the built-in devices' [`crate::devices::Device`] codes;
/// 16..21 are effects round two ([`crate::fx2`]), 22..29 effects round three ([`crate::fx3`]),
/// 30 and 31 are free for new audio effects,
/// 32..47 are MIDI effects, 64 the Audio Effect Rack, 65..67 the racks of chains; 68..77 are
/// kept for instrument parameter kinds, 78..83 are effects round four ([`crate::fx4`]) and
/// 84..86 the modulators ([`crate::modulators`]).
pub const KINDS: &[KindInfo] = &[
    KindInfo {
        code: 1,
        name: "eq",
        floats: 9,
        role: Role::Audio,
        make: |_| Box::<EqUnit>::default(),
    },
    KindInfo {
        code: 2,
        name: "comp",
        floats: 8,
        role: Role::Audio,
        make: |_| Box::<CompUnit>::default(),
    },
    KindInfo {
        code: 3,
        name: "saturator",
        floats: 7,
        role: Role::Audio,
        make: |_| Box::<SatUnit>::default(),
    },
    KindInfo {
        code: 4,
        name: "gate",
        floats: 8,
        role: Role::Audio,
        make: |_| Box::<GateUnit>::default(),
    },
    KindInfo {
        code: 5,
        name: "utility",
        floats: 8,
        role: Role::Audio,
        make: |_| Box::<UtilUnit>::default(),
    },
    KindInfo {
        code: 6,
        name: "reverb",
        floats: 6,
        role: Role::Audio,
        make: |_| Box::new(reverb()),
    },
    KindInfo {
        code: 7,
        name: "delay",
        floats: 8,
        role: Role::Audio,
        make: |_| Box::new(delay()),
    },
    KindInfo {
        code: 8,
        name: "autoFilter",
        floats: 15,
        role: Role::Audio,
        make: |_| Box::<FxUnit<AutoFilter>>::default(),
    },
    KindInfo {
        code: 9,
        name: "chorus",
        floats: 6,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Chorus>>::default(),
    },
    KindInfo {
        code: 10,
        name: "phaser",
        floats: 9,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Phaser>>::default(),
    },
    KindInfo {
        code: 11,
        name: "multiband",
        floats: 26,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Multiband>>::default(),
    },
    KindInfo {
        code: 12,
        name: "glue",
        floats: 9,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Glue>>::default(),
    },
    KindInfo {
        code: 13,
        name: "limiter",
        floats: 4,
        role: Role::Audio,
        make: |m| {
            Box::new(LimiterUnit {
                lim: InsertLimiter {
                    lookahead: m.lookahead,
                    ..Default::default()
                },
            })
        },
    },
    KindInfo {
        code: 14,
        name: "eq8",
        floats: 42,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Eq8>>::default(),
    },
    KindInfo {
        code: 15,
        name: "redux",
        floats: 4,
        role: Role::Audio,
        make: |_| Box::<FxUnit<Redux>>::default(),
    },
    // Effects round two (crate::fx2).
    KindInfo {
        code: fx2::ECHO,
        name: "echo",
        floats: fx2::ECHO_N,
        role: Role::Audio,
        make: |_| fx2::echo_unit(),
    },
    KindInfo {
        code: fx2::DRUM_BUSS,
        name: "drumBuss",
        floats: fx2::DRUM_BUSS_N,
        role: Role::Audio,
        make: |_| Box::<fx2::DrumBussUnit>::default(),
    },
    KindInfo {
        code: fx2::ROAR,
        name: "roar",
        floats: fx2::ROAR_N,
        role: Role::Audio,
        make: |_| fx2::roar_unit(),
    },
    KindInfo {
        code: fx2::SHIFTER,
        name: "shifter",
        floats: fx2::SHIFTER_N,
        role: Role::Audio,
        make: |_| fx2::shifter_unit(),
    },
    KindInfo {
        code: fx2::VOCODER,
        name: "vocoder",
        floats: fx2::VOCODER_N,
        role: Role::Audio,
        make: |_| Box::<fx2::VocoderUnit>::default(),
    },
    KindInfo {
        code: fx2::HYBRID,
        name: "hybrid",
        floats: fx2::HYBRID_N,
        role: Role::Audio,
        make: |_| Box::<fx2::HybridUnit>::default(),
    },
    // Effects round three (crate::fx3), codes 22..29.
    KindInfo {
        code: fx3::AUTO_PAN,
        name: "autoPan",
        floats: fx3::AUTO_PAN_N,
        role: Role::Audio,
        make: |_| Box::<fx3::AutoPanUnit>::default(),
    },
    KindInfo {
        code: fx3::BEAT_REPEAT,
        name: "beatRepeat",
        floats: fx3::BEAT_REPEAT_N,
        role: Role::Audio,
        make: |_| fx3::beat_repeat_unit(),
    },
    KindInfo {
        code: fx3::GRAIN_DELAY,
        name: "grainDelay",
        floats: fx3::GRAIN_DELAY_N,
        role: Role::Audio,
        make: |_| fx3::grain_delay_unit(),
    },
    KindInfo {
        code: fx3::AMP,
        name: "amp",
        floats: fx3::AMP_N,
        role: Role::Audio,
        make: |_| Box::<fx3::AmpUnit>::default(),
    },
    KindInfo {
        code: fx3::CABINET,
        name: "cabinet",
        floats: fx3::CABINET_N,
        role: Role::Audio,
        make: |_| Box::<fx3::CabinetUnit>::default(),
    },
    KindInfo {
        code: fx3::CORPUS,
        name: "corpus",
        floats: fx3::CORPUS_N,
        role: Role::Audio,
        make: |_| Box::<fx3::CorpusUnit>::default(),
    },
    KindInfo {
        code: fx3::SPECTRAL_RESONATOR,
        name: "spectralResonator",
        floats: fx3::SPECTRAL_RESONATOR_N,
        role: Role::Audio,
        make: |_| fx3::spectral_resonator_unit(),
    },
    KindInfo {
        code: fx3::SPECTRAL_TIME,
        name: "spectralTime",
        floats: fx3::SPECTRAL_TIME_N,
        role: Role::Audio,
        make: |_| fx3::spectral_time_unit(),
    },
    // Effects round four (crate::fx4), codes 78..83.
    KindInfo {
        code: fx4::PEDAL,
        name: "pedal",
        floats: fx4::PEDAL_N,
        role: Role::Audio,
        make: |_| Box::<fx4::PedalUnit>::default(),
    },
    KindInfo {
        code: fx4::EROSION,
        name: "erosion",
        floats: fx4::EROSION_N,
        role: Role::Audio,
        make: |_| Box::<fx4::ErosionUnit>::default(),
    },
    KindInfo {
        code: fx4::VINYL,
        name: "vinyl",
        floats: fx4::VINYL_N,
        role: Role::Audio,
        make: |_| Box::<fx4::VinylUnit>::default(),
    },
    KindInfo {
        code: fx4::RESONATORS,
        name: "resonators",
        floats: fx4::RESONATORS_N,
        role: Role::Audio,
        make: |_| fx4::resonators_unit(),
    },
    KindInfo {
        code: fx4::SPECTRUM,
        name: "spectrum",
        floats: fx4::PROBE_N,
        role: Role::Audio,
        make: |_| Box::<fx4::ProbeUnit>::default(),
    },
    KindInfo {
        code: fx4::TUNER,
        name: "tuner",
        floats: fx4::PROBE_N,
        role: Role::Audio,
        make: |_| Box::<fx4::ProbeUnit>::default(),
    },
    // Modulators (crate::modulators), codes 84..86.
    KindInfo {
        code: modulators::LFO,
        name: "lfo",
        floats: modulators::LFO_N,
        role: Role::Audio,
        make: |_| Box::<modulators::LfoUnit>::default(),
    },
    KindInfo {
        code: modulators::FOLLOWER,
        name: "envFollower",
        floats: modulators::FOLLOWER_N,
        role: Role::Audio,
        make: |_| Box::<modulators::FollowerUnit>::default(),
    },
    KindInfo {
        code: modulators::SHAPER,
        name: "shaper",
        floats: modulators::SHAPER_N,
        role: Role::Audio,
        make: |_| Box::<modulators::ShaperUnit>::default(),
    },
    KindInfo {
        code: 32,
        name: "midiArp",
        floats: 6,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(0)),
    },
    KindInfo {
        code: 33,
        name: "midiChord",
        floats: 7,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(1)),
    },
    KindInfo {
        code: 34,
        name: "midiScale",
        floats: 3,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(2)),
    },
    KindInfo {
        code: 35,
        name: "midiLength",
        floats: 2,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(3)),
    },
    KindInfo {
        code: 36,
        name: "midiRandom",
        floats: 5,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(4)),
    },
    KindInfo {
        code: 37,
        name: "midiVelocity",
        floats: 5,
        role: Role::Midi,
        make: |_| Box::new(MidiUnit::new(5)),
    },
    KindInfo {
        code: RACK,
        name: "rack",
        floats: RACK_FLOATS,
        role: Role::Rack,
        make: |_| Box::new(Passthrough),
    },
    KindInfo {
        code: INSTRUMENT_RACK,
        name: "instrumentRack",
        floats: CHAIN_RACK_FLOATS,
        role: Role::Instrument,
        make: |_| Box::new(Passthrough),
    },
    KindInfo {
        code: DRUM_RACK,
        name: "drumRack",
        floats: CHAIN_RACK_FLOATS,
        role: Role::Instrument,
        make: |_| Box::new(Passthrough),
    },
    KindInfo {
        code: MIDI_RACK,
        name: "midiRack",
        floats: CHAIN_RACK_FLOATS,
        role: Role::MidiRack,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::SYNTH,
        name: "synthParams",
        floats: crate::instparams::SYNTH_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::SAMPLER,
        name: "samplerParams",
        floats: crate::instparams::SAMPLER_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::WAVETABLE,
        name: "wavetableParams",
        floats: crate::instparams::WAVETABLE_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::DRIFT,
        name: "driftParams",
        floats: crate::instparams::DRIFT_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::FM,
        name: "fmParams",
        floats: crate::instparams::FM_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
    // A built-in instrument's parameters (M19).
    KindInfo {
        code: crate::instparams::DRUM_SAMPLER,
        name: "drumSamplerParams",
        floats: crate::instparams::DRUM_SAMPLER_FIELDS.len(),
        role: Role::Params,
        make: |_| Box::new(Passthrough),
    },
];

/// The Instrument Rack's, the Drum Rack's and the MIDI Effect Rack's codes.
pub const INSTRUMENT_RACK: u16 = 65;
pub const DRUM_RACK: u16 = 66;
pub const MIDI_RACK: u16 = 67;
/// Their numbers: the macros (0..1), then the chain selector (0..127).
pub const CHAIN_RACK_FLOATS: usize = MACROS + 1;
/// Where the chain selector is in their numbers.
pub const SELECTOR: usize = MACROS;

/// The Audio Effect Rack's code.
pub const RACK: u16 = 64;

/// The kind with this code.
pub fn kind(code: u16) -> Option<&'static KindInfo> {
    KINDS.iter().find(|k| k.code == code)
}

/// The kind with this name (the page's `kind`).
pub fn kind_named(name: &str) -> Option<&'static KindInfo> {
    KINDS.iter().find(|k| k.name == name)
}

/// A device of `code`'s kind with these settings, on or bypassed, made on the control side
/// with everything it will need (a rack its buffers). `None` for a code that isn't a kind.
pub fn make(code: u16, on: bool, v: &[f32], m: &MakeCtx) -> Option<Box<Instance>> {
    let info = kind(code)?;
    let mut floats = [0.0; FLOATS];
    let n = v.len().min(FLOATS);
    floats[..n].copy_from_slice(&v[..n]);
    if info.role == Role::Rack {
        // A rack that was given no numbers starts with its chains at unity, centred.
        if n == 0 {
            rack_defaults(&mut floats);
        }
    }
    let chained = matches!(info.role, Role::Instrument | Role::MidiRack);
    let modulator = modulators::is_modulator(code);
    let mut unit = (info.make)(m);
    unit.set(&floats);
    // Buffers that follow its settings (a Hybrid Reverb's impulse response) come with it.
    if let Some(mem) = crate::fx2::memory(code, &floats) {
        drop(unit.give(mem));
    }
    Some(Box::new(Instance {
        kind: code,
        role: info.role,
        on,
        base: floats,
        eff: floats,
        over: [f32::NAN; FLOATS],
        driven: false,
        fresh: info.role == Role::Params,
        unit,
        // Racks of every kind map macros (a rack of chains keeps no audio in its RackState).
        rack: match info.role {
            Role::Rack => Some(Box::new(RackState::new(m.max_block))),
            // A modulator maps its value as a rack maps a macro.
            _ if chained || modulator => Some(Box::new(RackState::new(0))),
            _ => None,
        },
        modulator,
        chains: chained.then(|| Box::new(crate::racks::RackChains::new(m.max_block))),
    }))
}

/// A rack's numbers at rest: macros at 0, every chain at unity gain, centred, playing.
pub fn rack_defaults(v: &mut [f32]) {
    for c in 0..RACK_CHAINS {
        if let Some(x) = v.get_mut(MACROS + 4 * c) {
            *x = 1.0;
        }
    }
}

/// One device on a track: its kind, whether it runs, its settings as set and as last given
/// to it (with automation and macros), and what runs it.
pub struct Instance {
    pub kind: u16,
    pub role: Role,
    on: bool,
    base: [f32; FLOATS],
    eff: [f32; FLOATS],
    /// This block's automation and macro values (NaN where none).
    over: [f32; FLOATS],
    /// Automation or a macro moves it: its settings are worked out each block.
    driven: bool,
    /// An instrument's parameters ([`Role::Params`]) that changed since the owner last took
    /// them ([`FreeChain::take_params`]).
    fresh: bool,
    unit: Box<dyn Unit>,
    rack: Option<Box<RackState>>,
    /// An Instrument, Drum or MIDI Effect Rack's chains.
    chains: Option<Box<crate::racks::RackChains>>,
    /// A modulator: runs as a device, and its value drives its mappings ([`Unit::modulation`]).
    modulator: bool,
}

impl std::fmt::Debug for Instance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Instance({}, on {})", self.kind, self.on)
    }
}

impl Instance {
    pub fn on(&self) -> bool {
        self.on
    }

    /// The settings as given to it now (with automation and macros).
    pub fn values(&self) -> &[f32] {
        &self.eff
    }

    pub fn reduction(&self) -> f32 {
        if self.on {
            self.unit.reduction()
        } else {
            0.0
        }
    }

    /// A MIDI effect: runs the events, if it is on and has anything to do.
    pub(crate) fn run_midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        if self.role == Role::Midi && self.on && self.unit.midi_active() {
            self.unit.midi(events, spare, scratch, clock);
        }
    }

    /// A MIDI effect that may still make notes with nothing coming in.
    pub(crate) fn midi_busy(&self) -> bool {
        self.role == Role::Midi && self.on && self.unit.midi_busy()
    }

    /// The chain selector of a rack of chains (0..127).
    pub fn selector(&self) -> f32 {
        self.eff[SELECTOR]
    }
}

/// New settings for a device ([`crate::Command::SetDeviceParams`]; boxed, and given back).
#[derive(Debug, Clone)]
pub struct DeviceParams {
    pub on: bool,
    pub floats: [f32; FLOATS],
}

impl DeviceParams {
    pub fn new(on: bool, v: &[f32]) -> Self {
        let mut floats = [0.0; FLOATS];
        let n = v.len().min(FLOATS);
        floats[..n].copy_from_slice(&v[..n]);
        Self { on, floats }
    }
}

/// The slots one level runs, in order: slot numbers, or [`INSERT_BASE`] + a VST3 insert slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    list: [u16; ORDER],
    len: u8,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            list: [0; ORDER],
            len: 0,
        }
    }
}

impl Order {
    /// The first [`ORDER`] of these entries.
    pub fn new(entries: &[u16]) -> Self {
        let mut o = Self::default();
        let n = entries.len().min(ORDER);
        o.list[..n].copy_from_slice(&entries[..n]);
        o.len = n as u8;
        o
    }

    pub fn entries(&self) -> &[u16] {
        &self.list[..self.len as usize]
    }
}

/// What a macro moves: a parameter of a device in a slot, or of a VST3 plug-in in an insert
/// slot (normalised 0..1, by its id).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacroMap {
    pub macro_index: u8,
    /// A device slot, or [`INSERT_BASE`] + an insert slot.
    pub target: u16,
    /// The float index in the device's layout, or the plug-in parameter's id.
    pub param: u32,
    /// Where the macro's 0 and 1 put the parameter, in its own unit; `log` goes between them
    /// on a log scale (frequencies, times).
    pub min: f32,
    pub max: f32,
    pub log: bool,
}

impl Default for MacroMap {
    fn default() -> Self {
        Self {
            macro_index: 0,
            target: 0,
            param: 0,
            min: 0.0,
            max: 1.0,
            log: false,
        }
    }
}

/// The value of a mapping at macro position `m` (0..1).
pub fn macro_value(map: &MacroMap, m: f32) -> f32 {
    let m = if m.is_finite() {
        m.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if map.log && map.min > 0.0 && map.max > 0.0 {
        map.min * (map.max / map.min).powf(m)
    } else {
        map.min + (map.max - map.min) * m
    }
}

/// A rack's structure: its chains (the slots each runs), and its macros' mappings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RackLayout {
    pub chains: [Order; RACK_CHAINS],
    pub count: u8,
    pub maps: [MacroMap; MACRO_MAPS],
    pub map_count: u8,
}

impl Default for RackLayout {
    fn default() -> Self {
        Self {
            chains: [Order::default(); RACK_CHAINS],
            count: 0,
            maps: [MacroMap::default(); MACRO_MAPS],
            map_count: 0,
        }
    }
}

impl RackLayout {
    pub fn chains(&self) -> &[Order] {
        &self.chains[..(self.count as usize).min(RACK_CHAINS)]
    }

    pub fn maps(&self) -> &[MacroMap] {
        &self.maps[..(self.map_count as usize).min(MACRO_MAPS)]
    }
}

/// A chain's volume and pan as left and right gains.
pub fn chain_gains(v: &[f32], c: usize) -> [f32; 2] {
    let at = MACROS + 4 * c;
    dsp::pan_gains(v[at].max(0.0), v[at + 1])
}

/// Which of a rack's `count` chains are heard: those not muted, or only the soloed ones when
/// any is.
pub fn chains_heard(v: &[f32], count: usize) -> u8 {
    let count = count.min(RACK_CHAINS);
    let flag = |c: usize, k: usize| v[MACROS + 4 * c + k] != 0.0;
    let solo = (0..count).any(|c| flag(c, 3));
    (0..count).fold(0, |m, c| {
        let heard = if solo { flag(c, 3) } else { !flag(c, 2) };
        m | ((heard as u8) << c)
    })
}

/// What a rack holds while it runs: its layout, and buffers made with it.
pub struct RackState {
    layout: Box<RackLayout>,
    input: [Vec<f32>; 2],
    work: [Vec<f32>; 2],
    sum: [Vec<f32>; 2],
    /// Each chain's gains at the end of the last block.
    current: [[f32; 2]; RACK_CHAINS],
    /// The delay compensation between its chains ([`crate::racks::Pdc`]).
    pdc: crate::racks::Pdc,
}

impl RackState {
    fn new(max_block: usize) -> Self {
        let buf = || [vec![0.0; max_block], vec![0.0; max_block]];
        Self {
            layout: Box::default(),
            input: buf(),
            work: buf(),
            sum: buf(),
            current: [[0.0; 2]; RACK_CHAINS],
            pdc: crate::racks::Pdc::new(max_block),
        }
    }
}

/// One automated device parameter.
#[derive(Debug, Default, Clone)]
struct UnitAuto {
    slot: u16,
    index: u16,
    envelope: Option<Arc<Envelope>>,
}

/// What a change hands back to be freed.
pub enum Freed {
    Instance(Box<Instance>),
    Params(Box<DeviceParams>),
    Layout(Box<RackLayout>),
    Envelope(Arc<Envelope>),
}

/// A track's (a return's, the master's) devices: the slots, the order the top level runs in,
/// and the automation of their parameters.
pub struct FreeChain {
    /// The owner runs this chain in place of its fixed devices (set by the first order).
    pub on: bool,
    pool: Box<[Option<Box<Instance>>]>,
    order: Order,
    autos: Box<[UnitAuto]>,
    auto_count: usize,
    /// Any rack maps a macro.
    macros: bool,
    /// Settings must be worked out again at the next block (automation was taken off).
    dirty: bool,
    /// Where the instruments' parameter slots start (the devices' count).
    params_at: usize,
    /// Some instrument's parameters changed ([`FreeChain::take_params`]).
    params_fresh: bool,
}

/// The instruments' parameter slots past the devices': the owner's instrument, then each of
/// its rack's chains' ([`crate::racks::CHAINS`]).
pub const PARAM_SLOTS: usize = 1 + crate::racks::CHAINS;

impl FreeChain {
    /// `slots` device slots, then [`PARAM_SLOTS`] for instruments' parameters.
    pub fn new(slots: usize) -> Self {
        Self {
            on: false,
            params_at: slots,
            params_fresh: false,
            pool: (0..slots + PARAM_SLOTS).map(|_| None).collect(),
            order: Order::default(),
            autos: vec![UnitAuto::default(); UNIT_AUTOS].into_boxed_slice(),
            auto_count: 0,
            macros: false,
            dirty: false,
        }
    }

    /// The device slots (the instruments' parameter slots come after).
    pub fn slots(&self) -> usize {
        self.params_at
    }

    /// The slot of the parameters of the owner's instrument (`None`) or of its rack's chain
    /// `Some(c)`'s.
    pub fn params_slot(&self, chain: Option<usize>) -> usize {
        self.params_at + chain.map_or(0, |c| c + 1)
    }

    /// Each instrument's parameters that changed since the last call: `f(None, ..)` for the
    /// owner's instrument, `f(Some(c), ..)` for its rack's chain `c`'s, with the holder's kind
    /// and its numbers as automation and macros leave them, and as set. Cheap when none did.
    pub fn take_params(&mut self, mut f: impl FnMut(Option<usize>, u16, &[f32], &[f32])) {
        if !std::mem::take(&mut self.params_fresh) {
            return;
        }
        let at = self.params_at;
        for (i, s) in self.pool[at..].iter_mut().enumerate() {
            if let Some(inst) = s.as_deref_mut().filter(|x| x.fresh) {
                inst.fresh = false;
                f(i.checked_sub(1), inst.kind, &inst.eff, &inst.base);
            }
        }
    }

    pub fn order(&self) -> &Order {
        &self.order
    }

    pub fn get(&self, slot: usize) -> Option<&Instance> {
        self.pool.get(slot).and_then(|s| s.as_deref())
    }

    /// Puts a device in a slot (or empties it). What was there, and the automation of that
    /// slot (it belonged to the device that was there), go to `free`; a device for a slot past
    /// the pool goes there too, and false says so.
    pub fn set(
        &mut self,
        slot: usize,
        device: Option<Box<Instance>>,
        mut free: impl FnMut(Freed),
    ) -> bool {
        // Instruments' parameters go past the devices' slots, devices before them.
        let fits = device
            .as_deref()
            .is_none_or(|d| (d.role == Role::Params) == (slot >= self.params_at));
        let Some(place) = self.pool.get_mut(slot).filter(|_| fits) else {
            if let Some(d) = device {
                free(Freed::Instance(d));
            }
            return false;
        };
        if device.as_deref().is_some_and(|d| d.role == Role::Params) {
            self.params_fresh = true;
        }
        if let Some(old) = std::mem::replace(place, device) {
            free(Freed::Instance(old));
        }
        let mut i = 0;
        while i < self.auto_count {
            if self.autos[i].slot as usize == slot {
                if let Some(e) = self.autos[i].envelope.take() {
                    free(Freed::Envelope(e));
                }
                self.auto_count -= 1;
                self.autos.swap(i, self.auto_count);
            } else {
                i += 1;
            }
        }
        self.refresh();
        true
    }

    /// New settings for the device in a slot; the box comes back to be freed. False if the
    /// slot is empty.
    pub fn set_params(&mut self, slot: usize, p: &DeviceParams) -> bool {
        let Some(inst) = self.pool.get_mut(slot).and_then(|s| s.as_deref_mut()) else {
            return false;
        };
        inst.on = p.on;
        inst.base = p.floats;
        if !inst.driven {
            inst.eff = p.floats;
            inst.unit.set(&inst.eff);
            if inst.role == Role::Params {
                inst.fresh = true;
                self.params_fresh = true;
            }
        } else {
            self.dirty = true;
        }
        true
    }

    /// New buffers for the device in a slot; the ones they replace come back (or, from a
    /// device that doesn't take them, the same ones). `Err` gives them back when the slot is
    /// empty.
    #[allow(clippy::type_complexity)]
    pub fn give(
        &mut self,
        slot: usize,
        m: Box<dyn std::any::Any + Send>,
    ) -> Result<Option<Box<dyn std::any::Any + Send>>, Box<dyn std::any::Any + Send>> {
        match self.pool.get_mut(slot).and_then(|s| s.as_deref_mut()) {
            Some(inst) => Ok(inst.unit.give(m)),
            None => Err(m),
        }
    }

    /// A rack's new layout; the old one comes back. `Err` gives the new one back when the slot
    /// holds no rack.
    pub fn set_layout(
        &mut self,
        slot: usize,
        layout: Box<RackLayout>,
    ) -> Result<Box<RackLayout>, Box<RackLayout>> {
        let Some(rack) = self
            .pool
            .get_mut(slot)
            .and_then(|s| s.as_deref_mut())
            .and_then(|i| i.rack.as_deref_mut())
        else {
            return Err(layout);
        };
        let old = std::mem::replace(&mut rack.layout, layout);
        self.refresh();
        Ok(old)
    }

    /// A rack of chains' new layout ([`crate::racks::ChainLayout`]); the old one comes back.
    /// `Err` gives the new one back when the slot holds no such rack.
    #[allow(clippy::type_complexity)]
    pub fn set_chain_layout(
        &mut self,
        slot: usize,
        layout: Box<crate::racks::ChainLayout>,
    ) -> Result<Box<crate::racks::ChainLayout>, Box<crate::racks::ChainLayout>> {
        match self
            .pool
            .get_mut(slot)
            .and_then(|s| s.as_deref_mut())
            .and_then(|i| i.chains.as_deref_mut())
        {
            Some(c) => Ok(c.set_layout(layout)),
            None => Err(layout),
        }
    }

    /// The slot of the Instrument or Drum Rack that plays the owner's notes: the first at the
    /// top of the order.
    pub fn instrument_rack(&self) -> Option<usize> {
        self.order.entries().iter().copied().find_map(|e| {
            let i = self.pool.get(e as usize)?.as_deref()?;
            (i.role == Role::Instrument).then_some(e as usize)
        })
    }

    /// Plays the Instrument or Drum Rack in `slot` over a block ([`crate::racks::play`]): its
    /// chains' instruments are `insts`. Whether it made any sound.
    #[allow(clippy::too_many_arguments)]
    pub fn play_rack(
        &mut self,
        slot: usize,
        insts: &mut [Option<Box<crate::instrument::Builtin>>],
        events: &[NoteEvent],
        play: &mut crate::racks::Play,
        left: &mut [f32],
        right: &mut [f32],
    ) -> bool {
        let Some(mut inst) = self.pool.get_mut(slot).and_then(Option::take) else {
            return false;
        };
        let selector = inst.selector();
        let on = inst.on;
        let made = match inst.chains.as_deref_mut() {
            Some(st) if on => crate::racks::play(
                st,
                selector,
                &mut self.pool,
                insts,
                events,
                play,
                left,
                right,
            ),
            _ => false,
        };
        self.pool[slot] = Some(inst);
        made
    }

    /// Whether the rack in `slot`'s chains still sound or ring.
    pub fn rack_ringing(
        &self,
        slot: usize,
        insts: &[Option<Box<crate::instrument::Builtin>>],
    ) -> bool {
        self.get(slot)
            .and_then(|i| i.chains.as_deref())
            .is_some_and(|c| c.ringing(insts))
    }

    /// Every rack of chains forgets which notes its chains hold (all were let go).
    pub fn forget_notes(&mut self) {
        for inst in self.pool.iter_mut().flatten() {
            if let Some(c) = inst.chains.as_deref_mut() {
                c.forget_notes();
            }
        }
    }

    pub fn set_order(&mut self, order: Order) {
        self.order = order;
        self.on = true;
    }

    /// Automates float `index` of the device in `slot`, or stops (`None`); the old envelope
    /// comes back. `Err` gives the new one back when every automation place is taken.
    pub fn set_auto(
        &mut self,
        slot: u16,
        index: u16,
        envelope: Option<Arc<Envelope>>,
    ) -> Result<Option<Arc<Envelope>>, Option<Arc<Envelope>>> {
        let at = self.autos[..self.auto_count]
            .iter()
            .position(|a| a.slot == slot && a.index == index);
        let old = match (at, envelope) {
            (Some(i), Some(e)) => self.autos[i].envelope.replace(e),
            (Some(i), None) => {
                let old = self.autos[i].envelope.take();
                self.auto_count -= 1;
                self.autos.swap(i, self.auto_count);
                old
            }
            (None, Some(e)) => {
                if self.auto_count >= self.autos.len() || index as usize >= FLOATS {
                    return Err(Some(e));
                }
                self.autos[self.auto_count] = UnitAuto {
                    slot,
                    index,
                    envelope: Some(e),
                };
                self.auto_count += 1;
                None
            }
            (None, None) => None,
        };
        self.refresh();
        Ok(old)
    }

    /// Works out which devices automation and macros move.
    fn refresh(&mut self) {
        for inst in self.pool.iter_mut().flatten() {
            inst.driven = false;
        }
        let mut macros = false;
        for a in &self.autos[..self.auto_count] {
            if let Some(inst) = self
                .pool
                .get_mut(a.slot as usize)
                .and_then(|s| s.as_deref_mut())
            {
                inst.driven = true;
            }
        }
        for i in 0..self.pool.len() {
            let mut targets = [u16::MAX; MACRO_MAPS];
            if let Some(rack) = self.pool[i].as_deref().and_then(|x| x.rack.as_deref()) {
                for (t, m) in targets.iter_mut().zip(rack.layout.maps()) {
                    *t = m.target;
                    macros = true;
                }
            }
            for t in targets {
                if let Some(inst) = self.pool.get_mut(t as usize).and_then(|s| s.as_deref_mut()) {
                    inst.driven = true;
                }
            }
        }
        self.macros = macros;
        self.dirty = true;
    }

    /// Whether the devices' settings are worked out each block.
    pub fn moving(&self) -> bool {
        self.auto_count > 0 || self.macros || self.dirty
    }

    /// Automation and macros at frame `end` (the block's end): each moved device gets its set
    /// values with the moved ones in their place, when they changed. Macros mapped to plug-in
    /// parameters set them on `inserts`.
    pub fn drive(&mut self, end: u64, inserts: &mut [Option<Box<dyn Plugin>>]) {
        self.drive_over(end, inserts, &[]);
    }

    /// Settings must be worked out again at the next block, from the set values (a session
    /// clip's envelopes started or stopped moving them).
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    /// [`FreeChain::drive`], with `extra` values (slot, float index, value) over the
    /// automation's: a playing session clip's envelopes. They feed a rack's macros as
    /// automation does. While there are any, every device is worked out again; call
    /// [`FreeChain::touch`] each block they play and once when they stop.
    pub fn drive_over(
        &mut self,
        end: u64,
        inserts: &mut [Option<Box<dyn Plugin>>],
        extra: &[(u16, u16, f32)],
    ) {
        let over_all = !extra.is_empty();
        for inst in self.pool.iter_mut().flatten() {
            if inst.driven || over_all {
                inst.over = [f32::NAN; FLOATS];
            }
        }
        for a in &self.autos[..self.auto_count] {
            let v = a.envelope.as_ref().and_then(|e| e.at(end));
            if let (Some(v), Some(inst)) = (
                v,
                self.pool
                    .get_mut(a.slot as usize)
                    .and_then(|s| s.as_deref_mut()),
            ) {
                inst.over[a.index as usize] = v;
            }
        }
        // The clip's envelopes win over the track's automation.
        for &(slot, index, v) in extra {
            if let Some(inst) = self
                .pool
                .get_mut(slot as usize)
                .and_then(|s| s.as_deref_mut())
            {
                if (index as usize) < FLOATS {
                    inst.over[index as usize] = v;
                }
            }
        }
        if self.macros {
            for i in 0..self.pool.len() {
                let Some(inst) = self.pool[i].as_deref() else {
                    continue;
                };
                let Some(rack) = inst.rack.as_deref() else {
                    continue;
                };
                let mut macro_at = [0.0f32; MACROS];
                if inst.modulator {
                    // A modulator's value is its every macro; switched off, it moves nothing.
                    match inst.unit.modulation() {
                        Some(v) if inst.on => macro_at = [v; MACROS],
                        _ => continue,
                    }
                } else {
                    for (k, m) in macro_at.iter_mut().enumerate() {
                        let o = inst.over[k];
                        *m = if o.is_nan() { inst.base[k] } else { o };
                    }
                }
                let maps = *rack.layout;
                for map in maps.maps() {
                    let v = macro_value(map, macro_at[(map.macro_index as usize).min(MACROS - 1)]);
                    if map.target >= INSERT_BASE {
                        let slot = (map.target - INSERT_BASE) as usize;
                        if let Some(p) = inserts.get_mut(slot).and_then(Option::as_mut) {
                            p.set_param_at(map.param, 0, v.clamp(0.0, 1.0) as f64);
                        }
                    } else if let Some(t) = self
                        .pool
                        .get_mut(map.target as usize)
                        .and_then(|s| s.as_deref_mut())
                    {
                        if (map.param as usize) < FLOATS {
                            t.over[map.param as usize] = v;
                        }
                    }
                }
            }
        }
        let all = std::mem::take(&mut self.dirty);
        for inst in self.pool.iter_mut().flatten() {
            if !inst.driven && !all && !over_all {
                continue;
            }
            let mut next = inst.base;
            if inst.driven || over_all {
                for (n, o) in next.iter_mut().zip(inst.over.iter()) {
                    if !o.is_nan() {
                        *n = *o;
                    }
                }
            }
            if next != inst.eff {
                inst.eff = next;
                inst.unit.set(&inst.eff);
                if inst.role == Role::Params {
                    inst.fresh = true;
                    self.params_fresh = true;
                }
            }
        }
    }

    /// Runs the top level's audio devices (and plug-ins) over a block.
    pub fn process(
        &mut self,
        inserts: &mut [Option<Box<dyn Plugin>>],
        transport: &Transport,
        left: &mut [f32],
        right: &mut [f32],
        ctx: &Ctx,
    ) {
        let order = self.order;
        run_list(
            &mut self.pool,
            inserts,
            transport,
            order.entries(),
            left,
            right,
            ctx,
            0,
        );
    }

    /// Runs the top level's MIDI effects over the block's events, in order.
    pub fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        let order = self.order;
        for &e in order.entries() {
            let Some(place) = self.pool.get_mut(e as usize) else {
                continue;
            };
            match place.as_deref_mut() {
                Some(inst) if inst.role == Role::MidiRack => {
                    if !inst.on {
                        continue;
                    }
                    // It steps out of the pool while its chains run the slots around it.
                    let mut inst = place.take().expect("a MIDI Effect Rack");
                    let selector = inst.selector();
                    if let Some(st) = inst.chains.as_deref_mut() {
                        crate::racks::midi(
                            st,
                            selector,
                            &mut self.pool,
                            events,
                            spare,
                            scratch,
                            clock,
                        );
                    }
                    self.pool[e as usize] = Some(inst);
                }
                Some(inst) => inst.run_midi(events, spare, scratch, clock),
                None => {}
            }
        }
    }

    fn top(&self) -> impl Iterator<Item = &Instance> + '_ {
        self.order
            .entries()
            .iter()
            .filter_map(|&e| self.pool.get(e as usize).and_then(|s| s.as_deref()))
    }

    /// Whether any MIDI effect at the top has anything to do.
    pub fn midi_active(&self) -> bool {
        self.top().any(|i| {
            (i.role == Role::Midi && i.on && i.unit.midi_active())
                || (i.role == Role::MidiRack
                    && i.on
                    && i.chains.as_deref().is_some_and(|c| c.layout.count > 0))
        })
    }

    pub fn midi_busy(&self) -> bool {
        self.top().any(|i| match i.role {
            Role::Midi => i.midi_busy(),
            Role::MidiRack => {
                i.on && i
                    .chains
                    .as_deref()
                    .is_some_and(|c| crate::racks::midi_busy(c, &self.pool))
            }
            _ => false,
        })
    }

    pub fn midi_reset(&mut self) {
        for inst in self.pool.iter_mut().flatten() {
            inst.unit.midi_reset();
        }
    }

    /// Whether the top level runs any VST3 insert.
    pub fn has_inserts(&self) -> bool {
        self.order.entries().iter().any(|&e| e >= INSERT_BASE)
    }

    /// Whether any audio device it runs is on.
    pub fn any_on(&self) -> bool {
        self.top()
            .any(|i| i.on && matches!(i.role, Role::Audio | Role::Rack))
    }

    /// How long what it runs rings on once its input stops.
    pub fn tail(&self, frames_per_beat: f64) -> u64 {
        tail_of(&self.pool, self.order.entries(), frames_per_beat, 0)
    }

    /// The frames its devices (not its plug-ins) make the sound late: in series they add up,
    /// a rack's chains take the longest.
    pub fn latency(&self) -> usize {
        latency_of(&self.pool, self.order.entries(), 0)
    }

    /// The deepest gain reduction among its devices now, dB (0 or below); `limiters` picks
    /// the limiters' alone, otherwise every other device's.
    pub fn reduction(&self, limiters: bool) -> f32 {
        self.pool
            .iter()
            .flatten()
            .filter(|i| (i.kind == LIMITER) == limiters)
            .map(|i| i.reduction())
            .fold(0.0, f32::min)
    }

    /// Empties every slot, the order and the automation, handing back what it held.
    pub fn clear(&mut self, mut free: impl FnMut(Freed)) {
        for s in self.pool.iter_mut() {
            if let Some(i) = s.take() {
                free(Freed::Instance(i));
            }
        }
        for a in self.autos[..self.auto_count].iter_mut() {
            if let Some(e) = a.envelope.take() {
                free(Freed::Envelope(e));
            }
        }
        self.auto_count = 0;
        self.order = Order::default();
        self.on = false;
        self.refresh();
    }
}

/// The Limiter's code.
pub const LIMITER: u16 = 13;

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_list(
    pool: &mut [Option<Box<Instance>>],
    inserts: &mut [Option<Box<dyn Plugin>>],
    transport: &Transport,
    list: &[u16],
    left: &mut [f32],
    right: &mut [f32],
    ctx: &Ctx,
    depth: usize,
) {
    for &e in list {
        if e >= INSERT_BASE {
            if let Some(p) = inserts
                .get_mut((e - INSERT_BASE) as usize)
                .and_then(Option::as_mut)
            {
                p.process(transport, &[], left, right);
            }
            continue;
        }
        let Some(place) = pool.get_mut(e as usize) else {
            continue;
        };
        match place.as_deref_mut() {
            Some(inst) if !inst.on || !matches!(inst.role, Role::Audio | Role::Rack) => {}
            Some(inst) if inst.rack.is_none() || inst.modulator => {
                inst.unit.process(left, right, ctx)
            }
            Some(_) if depth < DEPTH => {
                // A rack runs its chains over the slots around it: it steps out of the pool
                // while it does (a move, no allocation), so a chain can't reach it.
                let mut inst = place.take().expect("a rack");
                run_rack(pool, inserts, transport, &mut inst, left, right, ctx, depth);
                pool[e as usize] = Some(inst);
            }
            _ => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_rack(
    pool: &mut [Option<Box<Instance>>],
    inserts: &mut [Option<Box<dyn Plugin>>],
    transport: &Transport,
    inst: &mut Instance,
    left: &mut [f32],
    right: &mut [f32],
    ctx: &Ctx,
    depth: usize,
) {
    let v = inst.eff;
    let Some(rack) = inst.rack.as_deref_mut() else {
        return;
    };
    let n = left.len().min(rack.input[0].len());
    let layout = *rack.layout;
    let count = layout.chains().len();
    if count == 0 || n == 0 {
        return; // an empty rack passes its sound on
    }
    let heard = chains_heard(&v, count);
    // Each chain's delay; the faster ones are held back to the slowest (racks::Pdc).
    let mut lat = [0usize; RACK_CHAINS];
    for (c, chain) in layout.chains().iter().enumerate() {
        if !chain.entries().is_empty() {
            lat[c] = crate::racks::order_latency(pool, inserts, chain.entries(), depth + 1);
        }
    }
    let most = lat.iter().copied().max().unwrap_or(0);
    rack.pdc.begin();
    let [il, ir] = &mut rack.input;
    il[..n].copy_from_slice(&left[..n]);
    ir[..n].copy_from_slice(&right[..n]);
    let [sl, sr] = &mut rack.sum;
    sl[..n].fill(0.0);
    sr[..n].fill(0.0);
    for (c, chain) in layout.chains().iter().enumerate() {
        let target = if heard & (1 << c) != 0 {
            chain_gains(&v, c)
        } else {
            [0.0, 0.0]
        };
        let from = rack.current[c];
        rack.current[c] = target;
        if from == [0.0, 0.0] && target == [0.0, 0.0] {
            continue;
        }
        let [wl, wr] = &mut rack.work;
        wl[..n].copy_from_slice(&il[..n]);
        wr[..n].copy_from_slice(&ir[..n]);
        run_list(
            pool,
            inserts,
            transport,
            chain.entries(),
            &mut wl[..n],
            &mut wr[..n],
            ctx,
            depth + 1,
        );
        match rack.pdc.bus(most - lat[c], n) {
            Some((bl, br)) => dsp::apply_ramp_add(&wl[..n], &wr[..n], from, target, bl, br),
            None => {
                dsp::apply_ramp_add(&wl[..n], &wr[..n], from, target, &mut sl[..n], &mut sr[..n])
            }
        };
    }
    rack.pdc.finish(&mut sl[..n], &mut sr[..n]);
    left[..n].copy_from_slice(&sl[..n]);
    right[..n].copy_from_slice(&sr[..n]);
}

pub(crate) fn tail_of(
    pool: &[Option<Box<Instance>>],
    list: &[u16],
    beat: f64,
    depth: usize,
) -> u64 {
    let mut t = 0u64;
    for &e in list {
        let Some(inst) = pool.get(e as usize).and_then(|s| s.as_deref()) else {
            continue;
        };
        if !inst.on {
            continue;
        }
        let own = match &inst.rack {
            Some(r) if depth < DEPTH => r
                .layout
                .chains()
                .iter()
                .map(|c| tail_of(pool, c.entries(), beat, depth + 1))
                .max()
                .unwrap_or(0),
            _ => inst.unit.tail(beat),
        };
        // In series the tails add up, at most: the longest is a fair measure.
        t = t.max(own);
    }
    t
}

pub(crate) fn latency_of(pool: &[Option<Box<Instance>>], list: &[u16], depth: usize) -> usize {
    let mut t = 0;
    for &e in list {
        let Some(inst) = pool.get(e as usize).and_then(|s| s.as_deref()) else {
            continue;
        };
        if !inst.on {
            continue;
        }
        if let Some(c) = inst.chains.as_deref() {
            if inst.role == Role::Instrument && depth < DEPTH {
                t += c.latency(pool, depth);
            }
            continue;
        }
        t += match &inst.rack {
            Some(r) if depth < DEPTH => r
                .layout
                .chains()
                .iter()
                .map(|c| latency_of(pool, c.entries(), depth + 1))
                .max()
                .unwrap_or(0),
            _ => inst.unit.latency(),
        };
    }
    t
}

// ---- The built-in kinds ----

/// Reads number `i` (0 when missing or not finite).
fn f(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0)
}

fn b(v: &[f32], i: usize) -> bool {
    f(v, i) != 0.0
}

/// A rack's own unit: the rack runs its chains itself.
struct Passthrough;

impl Unit for Passthrough {
    fn set(&mut self, _v: &[f32]) {}
}

/// EQ: on, low cut, low freq, low, mid freq, mid, mid Q, high freq, high.
#[derive(Default)]
struct EqUnit(Eq);

impl Unit for EqUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&EqSettings {
            on: b(v, 0),
            cut: f(v, 1).clamp(0.0, 1000.0),
            low_freq: f(v, 2).clamp(20.0, 1000.0),
            low_db: f(v, 3).clamp(-24.0, 24.0),
            mid_freq: f(v, 4).clamp(50.0, 18_000.0),
            mid_db: f(v, 5).clamp(-24.0, 24.0),
            mid_q: f(v, 6).clamp(0.1, 18.0),
            high_freq: f(v, 7).clamp(1000.0, 20_000.0),
            high_db: f(v, 8).clamp(-24.0, 24.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

/// Compressor: on, threshold, ratio, attack, release, knee, makeup, sidechain.
#[derive(Default)]
struct CompUnit {
    comp: Compressor,
    on: bool,
    key: Option<usize>,
}

impl Unit for CompUnit {
    fn set(&mut self, v: &[f32]) {
        self.on = b(v, 0);
        self.key = key_of(v);
        self.comp.set(&CompSettings {
            on: self.on,
            threshold_db: f(v, 1).clamp(-60.0, 0.0),
            ratio: f(v, 2).clamp(1.0, 100.0),
            attack_ms: f(v, 3).clamp(0.1, 300.0),
            release_ms: f(v, 4).clamp(5.0, 3000.0),
            knee_db: f(v, 5).clamp(0.0, 24.0),
            makeup_db: f(v, 6).clamp(-12.0, 36.0),
        });
        if !self.on {
            self.comp.reduction = 0.0;
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.comp.process_keyed(l, r, ctx.key(self.key));
    }
    fn reduction(&self) -> f32 {
        self.comp.reduction
    }
}

/// Saturator: on, curve, drive, tone, mix, output, oversample.
#[derive(Default)]
struct SatUnit(Saturator);

impl Unit for SatUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&SaturatorSettings {
            on: b(v, 0),
            curve: Curve::from_index(f(v, 1).max(0.0) as u32),
            drive_db: f(v, 2).clamp(0.0, 36.0),
            tone_db: f(v, 3).clamp(-12.0, 12.0),
            mix: f(v, 4).clamp(0.0, 1.0),
            output_db: f(v, 5).clamp(-24.0, 12.0),
            oversample: (f(v, 6).max(1.0) as u32).min(4),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

/// Gate: on, threshold, return, range, attack, hold, release, sidechain.
#[derive(Default)]
struct GateUnit(Gate, Option<usize>);

impl Unit for GateUnit {
    fn set(&mut self, v: &[f32]) {
        self.1 = key_of(v);
        self.0.set(&GateSettings {
            on: b(v, 0),
            threshold_db: f(v, 1).clamp(-80.0, 0.0),
            return_db: f(v, 2).clamp(0.0, 24.0),
            range_db: f(v, 3).clamp(-80.0, 0.0),
            attack_ms: f(v, 4).clamp(0.02, 100.0),
            hold_ms: f(v, 5).clamp(0.0, 1000.0),
            release_ms: f(v, 6).clamp(1.0, 3000.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, ctx.key(self.1));
    }
}

/// Utility: on, gain, width, bass mono (Hz), mono, invert left, invert right, DC.
#[derive(Default)]
struct UtilUnit(Utility);

impl Unit for UtilUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&UtilitySettings {
            on: b(v, 0),
            gain_db: f(v, 1).clamp(-36.0, 36.0),
            width: f(v, 2).clamp(0.0, 4.0),
            bass_mono_hz: f(v, 3).clamp(0.0, 500.0),
            mono: b(v, 4),
            invert_left: b(v, 5),
            invert_right: b(v, 6),
            dc: b(v, 7),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

/// One of the devices whose settings [`Effect::from_floats`] reads.
trait FxDevice: Default + Send {
    const DEVICE: crate::devices::Device;
    fn apply(&mut self, e: &Effect);
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx);
    fn tail(&self, _on: bool, _beat: f64) -> u64 {
        0
    }
    fn reduction(&self) -> f32 {
        0.0
    }
}

#[derive(Default)]
struct FxUnit<D: FxDevice> {
    dev: D,
    on: bool,
}

impl<D: FxDevice> Unit for FxUnit<D> {
    fn set(&mut self, v: &[f32]) {
        let mut padded = [0.0; FLOATS];
        let n = v.len().min(FLOATS);
        padded[..n].copy_from_slice(&v[..n]);
        for x in padded.iter_mut() {
            if !x.is_finite() {
                *x = 0.0;
            }
        }
        if let Some(e) = Effect::from_floats(D::DEVICE, &padded) {
            self.on = e.on();
            self.dev.apply(&e);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        if self.on {
            self.dev.run(l, r, ctx);
        }
    }
    fn tail(&self, beat: f64) -> u64 {
        self.dev.tail(self.on, beat)
    }
    fn reduction(&self) -> f32 {
        if self.on {
            self.dev.reduction()
        } else {
            0.0
        }
    }
}

/// The modulation effects ring a little after their input stops (as [`effects::Effects::tail`]).
const SHORT_TAIL: u64 = crate::SAMPLE_RATE as u64 / 5;

impl FxDevice for AutoFilter {
    const DEVICE: crate::devices::Device = crate::devices::Device::AutoFilter;
    fn apply(&mut self, e: &Effect) {
        if let Effect::AutoFilter(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.process(l, r, &ctx.clock);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Chorus {
    const DEVICE: crate::devices::Device = crate::devices::Device::Chorus;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Chorus(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Phaser {
    const DEVICE: crate::devices::Device = crate::devices::Device::Phaser;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Phaser(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.process(l, r, &ctx.clock);
    }
    fn tail(&self, on: bool, _beat: f64) -> u64 {
        if on {
            SHORT_TAIL
        } else {
            0
        }
    }
}

impl FxDevice for Multiband {
    const DEVICE: crate::devices::Device = crate::devices::Device::Multiband;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Multiband(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

impl FxDevice for Glue {
    const DEVICE: crate::devices::Device = crate::devices::Device::Glue;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Glue(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
    fn reduction(&self) -> f32 {
        self.reduction
    }
}

impl FxDevice for Eq8 {
    const DEVICE: crate::devices::Device = crate::devices::Device::Eq8;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Eq8(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

impl FxDevice for Redux {
    const DEVICE: crate::devices::Device = crate::devices::Device::Redux;
    fn apply(&mut self, e: &Effect) {
        if let Effect::Redux(s) = e {
            self.set(s);
        }
    }
    fn run(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.process(l, r);
    }
}

/// Reverb: on, size, damp, width, predelay, mix; its buffers made with it.
struct ReverbUnit(ReverbFx);

fn reverb() -> ReverbUnit {
    let mut r = ReverbFx::default();
    r.give(Box::default());
    ReverbUnit(r)
}

impl Unit for ReverbUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Reverb(s)) = Effect::from_floats(crate::devices::Device::Reverb, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _beat: f64) -> u64 {
        self.0.tail()
    }
}

/// Delay: on, sync, beats, ms, feedback, ping-pong, tone, mix; its buffers made with it.
struct DelayUnit(DelayFx);

fn delay() -> DelayUnit {
    let mut d = DelayFx::default();
    d.give(Box::default());
    DelayUnit(d)
}

impl Unit for DelayUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Delay(s)) = Effect::from_floats(crate::devices::Device::Delay, v) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        self.0.process(l, r, &ctx.clock);
    }
    fn tail(&self, beat: f64) -> u64 {
        self.0.tail(beat)
    }
}

/// Limiter: on, gain, ceiling, release. It looks ahead when made to and the block allows.
struct LimiterUnit {
    lim: InsertLimiter,
}

impl Unit for LimiterUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Limiter(s)) = Effect::from_floats(crate::devices::Device::Limiter, v) {
            self.lim.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], ctx: &Ctx) {
        let ahead = self.lim.lookahead && ctx.lookahead;
        self.lim.limiter.process(l, r, ahead);
    }
    fn latency(&self) -> usize {
        self.lim.latency()
    }
    fn reduction(&self) -> f32 {
        self.lim.limiter.reduction
    }
}

/// One MIDI effect: the MIDI effects stage with that device alone. Its numbers are the
/// device's part of [`MidiFxSettings::from_floats`]'s, from where that part starts.
struct MidiUnit {
    fx: Box<MidiFx>,
    kind: usize,
}

/// Where each MIDI effect's numbers start in [`MidiFxSettings::from_floats`]'s list.
const MIDI_AT: [usize; 6] = [8, 16, 24, 28, 32, 40];

impl MidiUnit {
    fn new(kind: usize) -> Self {
        Self {
            fx: Box::default(),
            kind,
        }
    }
}

impl Unit for MidiUnit {
    fn set(&mut self, v: &[f32]) {
        let mut all = [0.0f32; crate::midifx::MIDIFX_FLOATS];
        all[0] = 1.0;
        all[1] = self.kind as f32;
        let at = MIDI_AT[self.kind];
        let n = (all.len() - at).min(8).min(v.len());
        all[at..at + n].copy_from_slice(&v[..n]);
        self.fx.set(&MidiFxSettings::from_floats(&all));
    }
    fn midi(
        &mut self,
        events: &mut Vec<NoteEvent>,
        spare: &mut Vec<NoteEvent>,
        scratch: &mut [NoteEvent],
        clock: &FxClock,
    ) {
        self.fx.process(events, spare, scratch, clock);
    }
    fn midi_active(&self) -> bool {
        self.fx.active()
    }
    fn midi_busy(&self) -> bool {
        self.fx.busy()
    }
    fn midi_reset(&mut self) {
        self.fx.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: MakeCtx = MakeCtx {
        max_block: 256,
        lookahead: false,
    };

    fn ctx() -> Ctx<'static> {
        Ctx {
            clock: effects::Clock::STOPPED,
            keys: [None; SIDECHAINS],
            lookahead: false,
        }
    }

    fn transport() -> Transport {
        Transport {
            playing: false,
            position: 0,
            bpm: 120.0,
            beats: 4,
            offset: 0,
            anchor: (0, 0.0),
            bar_from: 0.0,
        }
    }

    fn run(ch: &mut FreeChain, l: &mut [f32], r: &mut [f32]) {
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.process(&mut inserts, &transport(), l, r, &ctx());
    }

    fn utility(gain_db: f32) -> Vec<f32> {
        vec![1.0, gain_db, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0]
    }

    #[test]
    fn every_kind_has_a_unique_code_and_name_and_makes() {
        for (i, k) in KINDS.iter().enumerate() {
            assert!(
                KINDS[..i]
                    .iter()
                    .all(|o| o.code != k.code && o.name != k.name),
                "{k:?}"
            );
            assert!(k.floats <= FLOATS);
            let inst = make(k.code, true, &[], &M).expect("makes");
            assert_eq!(inst.kind, k.code);
            assert_eq!(kind_named(k.name).map(|x| x.code), Some(k.code));
        }
        assert!(make(999, true, &[], &M).is_none());
    }

    #[test]
    fn two_utilities_in_series_add_up_and_bypass_skips() {
        let mut ch = FreeChain::new(8);
        assert!(ch.set(0, make(5, true, &utility(-6.0), &M), drop));
        assert!(ch.set(3, make(5, true, &utility(-6.0), &M), drop));
        ch.set_order(Order::new(&[3, 0]));
        let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
        run(&mut ch, &mut l, &mut r);
        // The utility glides its gain over a block: the end is where it lands.
        let want = 10f32.powf(-12.0 / 20.0);
        assert!((l[63] - want).abs() < 1e-3, "{}", l[63]);
        ch.set_params(3, &DeviceParams::new(false, &utility(-6.0)));
        let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
        for _ in 0..4 {
            l.fill(1.0);
            r.fill(1.0);
            run(&mut ch, &mut l, &mut r);
        }
        assert!((l[63] - 10f32.powf(-6.0 / 20.0)).abs() < 1e-3, "{}", l[63]);
    }

    #[test]
    fn a_rack_sums_its_chains_with_their_volumes() {
        let mut ch = FreeChain::new(8);
        let mut rv = [0.0; RACK_FLOATS];
        rack_defaults(&mut rv);
        rv[MACROS + 4] = 0.5; // chain 2 at half
        assert!(ch.set(0, make(RACK, true, &rv, &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(2, make(5, true, &utility(0.0), &M), drop));
        let mut layout = RackLayout {
            count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(&[1]);
        layout.chains[1] = Order::new(&[2]);
        ch.set_layout(0, Box::new(layout)).unwrap();
        ch.set_order(Order::new(&[0]));
        let mut out = 0.0;
        for _ in 0..3 {
            let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
            run(&mut ch, &mut l, &mut r);
            out = l[63];
        }
        // Centred chains: -3 dB each side (equal power), so (1 + 0.5) * 0.7071.
        assert!(
            (out - 1.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "{out}"
        );
        // Solo the second: only it is heard.
        rv[MACROS + 4 + 3] = 1.0;
        ch.set_params(0, &DeviceParams::new(true, &rv));
        for _ in 0..3 {
            let (mut l, mut r) = (vec![1.0; 64], vec![1.0; 64]);
            run(&mut ch, &mut l, &mut r);
            out = l[63];
        }
        assert!(
            (out - 0.5 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
            "{out}"
        );
    }

    #[test]
    fn a_macro_moves_two_params_between_min_and_max() {
        let mut ch = FreeChain::new(8);
        let mut rv = [0.0; RACK_FLOATS];
        rack_defaults(&mut rv);
        assert!(ch.set(0, make(RACK, true, &rv, &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(2, make(5, true, &utility(0.0), &M), drop));
        let mut layout = RackLayout {
            count: 1,
            map_count: 2,
            ..Default::default()
        };
        layout.chains[0] = Order::new(&[1, 2]);
        layout.maps[0] = MacroMap {
            macro_index: 0,
            target: 1,
            param: 1,
            min: 0.0,
            max: -12.0,
            log: false,
        };
        layout.maps[1] = MacroMap {
            macro_index: 0,
            target: 2,
            param: 2,
            min: 1.0,
            max: 0.0,
            log: false,
        };
        ch.set_layout(0, Box::new(layout)).unwrap();
        ch.set_order(Order::new(&[0]));
        assert!(ch.moving());
        rv[0] = 0.5;
        ch.set_params(0, &DeviceParams::new(true, &rv));
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.drive(0, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], -6.0);
        assert_eq!(ch.get(2).unwrap().values()[2], 0.5);
        assert_eq!(
            macro_value(
                &MacroMap {
                    min: 100.0,
                    max: 10_000.0,
                    log: true,
                    ..Default::default()
                },
                0.5
            ),
            1000.0
        );
    }

    #[test]
    fn automation_moves_one_instance_and_comes_back_off() {
        let mut ch = FreeChain::new(4);
        assert!(ch.set(0, make(5, true, &utility(0.0), &M), drop));
        assert!(ch.set(1, make(5, true, &utility(0.0), &M), drop));
        ch.set_order(Order::new(&[0, 1]));
        let env = Arc::new(Envelope::new(vec![(0, -10.0)]));
        assert!(ch.set_auto(1, 1, Some(env)).unwrap().is_none());
        let mut inserts: [Option<Box<dyn Plugin>>; 0] = [];
        ch.drive(64, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], -10.0);
        assert_eq!(ch.get(0).unwrap().values()[1], 0.0);
        assert!(ch.set_auto(1, 1, None).unwrap().is_some());
        ch.drive(64, &mut inserts);
        assert_eq!(ch.get(1).unwrap().values()[1], 0.0);
        assert!(!ch.moving());
    }

    #[test]
    fn chains_heard_follows_mute_and_solo() {
        let mut v = [0.0; RACK_FLOATS];
        rack_defaults(&mut v);
        assert_eq!(chains_heard(&v, 3), 0b111);
        v[MACROS + 4 + 2] = 1.0; // mute chain 2
        assert_eq!(chains_heard(&v, 3), 0b101);
        v[MACROS + 8 + 3] = 1.0; // solo chain 3
        assert_eq!(chains_heard(&v, 3), 0b100);
    }
}
