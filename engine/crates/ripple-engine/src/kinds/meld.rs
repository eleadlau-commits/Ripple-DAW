//! Meld: two macro oscillators, each one of seventeen engines with two macro knobs, mixed into
//! a resonant low pass with its own envelope, with a modulation matrix that MPE drives and a
//! scale the oscillators keep to, after Live 12's Meld as Ableton's manual describes it (two
//! "macro oscillators" whose engines each have two macro controls, scale awareness, MPE as
//! modulation sources). Nothing is taken from Ableton beyond that public description.
//!
//! The macro-oscillator idea, and the ideas behind several engines (swarm, chord, formant,
//! string, modal, particle), are Mutable Instruments Plaits' (MIT licence, Copyright 2016 Emilie
//! Gillet; github.com/pichenettes/eurorack, `plaits/dsp/engine/`). The arithmetic here is
//! Ripple's own, written from these descriptions and the literature below; no Plaits code is
//! used in this file.
//!
//! The engines (each macro 0..1):
//! * **analog**: a band-limited saw morphing into a pulse (macro 1) of a width (macro 2), with
//!   polyBLEP corrections at every jump (V. Välimäki and A. Huovilainen, "Antialiasing
//!   oscillators in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007;
//!   [`crate::drift::poly_blep`]);
//! * **fm**: a sine phase-modulated by a second at a ratio (macro 1) and depth (macro 2)
//!   (J. Chowning, "The synthesis of complex audio spectra by means of frequency modulation",
//!   JAES 21(7), 1973);
//! * **fold**: a sine driven (macro 1) and offset (macro 2) through a sine wavefolder;
//! * **harmonic**: eight partials whose tilt (macro 1) and even partials' level (macro 2) shape
//!   the spectrum;
//! * **noise**: white noise through a band pass at the note's pitch, its spread (macro 1) and
//!   resonance (macro 2);
//! * **swarm**: five band-limited saws detuned (macro 1) around the note, the outer four's level
//!   macro 2;
//! * **sync**: a saw hard-synced to the note, its own pitch up to three octaves above (macro 1),
//!   faded over the cycle (macro 2) to soften the reset;
//! * **phase distortion**: a cosine read through a bent phase (macro 1, Casio's CZ idea:
//!   M. Ishibashi, US patent 4,658,691, 1987), morphing into the windowed "resonance" wave
//!   (macro 2);
//! * **formant**: a saw through two band passes at a vowel's first two formants (macro 1 moves
//!   a, e, i, o, u; G. Peterson and H. Barney, JASA 24(2), 1952), shifted by macro 2;
//! * **chord**: four saws and sines (macro 2 between them) playing a chord (macro 1). With the
//!   scale on, the chord is built from the scale's own steps on the note played;
//! * **string**: a plucked string (K. Karplus and A. Strong, "Digital synthesis of plucked-string
//!   and drum timbres", CMJ 7(2), 1983, with D. Jaffe and J. O. Smith's loop filter, CMJ 7(2)),
//!   its brightness macro 1 and its ring macro 2;
//! * **modal**: four struck partials going from harmonic to a bell's (macro 1), ringing for
//!   macro 2;
//! * **particle**: random impulses (density macro 1) ringing a band pass at the note (macro 2);
//! * **bit**: a triangle reduced in bits (macro 1) and in sample rate (macro 2);
//! * **ring**: a sine ring-modulated by a second at a ratio (macro 1), by an amount (macro 2);
//! * **sub**: a pulse of a width (macro 2) over a square an octave down (macro 1);
//! * **shapes**: sine, triangle, saw and square in turn (macro 1), skewed (macro 2).
//!
//! The modulation matrix: four slots, each a source (velocity, key, MPE pressure, slide and the
//! note's own bend, the mod wheel, an LFO, the filter envelope, a random value per note) moving
//! a target (either oscillator's macros, levels and pitch, the cutoff, the resonance, the
//! level) by an amount. The filter is the zero-delay-feedback state-variable filter of
//! [`crate::effects`] (Andrew Simper's). Every voice is a fixed-size struct, and the strings'
//! delay lines are made with the instrument: nothing allocates while it plays.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::KindInfo;
use crate::drift::{pick_voice, poly_blep};
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use ripple_dsp::svf::svf_g_at;
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::mpe::Expr;
use crate::synth::{Adsr, Controls, Env, Rates, Stage};
use crate::{EventKind, SAMPLE_RATE};

// ---- In the device registry ([`crate::kinds`]) ----

/// Its code (the page's `rl_instrument_kind` and `rl_synth3` kind; songs keep its name).
pub const CODE: u8 = 14;
/// Its parameters' holder's code ([`KindInfo::instrument_params`]): the page's `meld` kind code.
pub const PARAMS: u16 = 108;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/meld.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 108,
    key: "meld",
    name: "Meld",
    role: crate::chain::Role::Params,
    about: "Two macro oscillators, each one of seventeen sound engines with two macro knobs, into a resonant low pass with its own envelope. A scale keeps the oscillators in key. A four-slot matrix lets MPE pressure, slide and note bend, or LFOs and envelopes, move the sound.",
    tags: &["instrument", "meld", "synth", "macro", "oscillator", "fm", "fold", "wavefolder", "harmonic", "additive", "noise", "swarm", "supersaw", "sync", "phase", "distortion", "formant", "vowel", "chord", "string", "pluck", "modal", "bell", "particle", "bit", "crush", "ring", "sub", "shapes", "scale", "mpe", "matrix"],
    fields: &[
        Field::choice("a.engine", "Engine", &["analog", "fm", "fold", "harmonic", "noise", "swarm", "sync", "pd", "formant", "chord", "string", "modal", "particle", "bit", "ring", "sub", "shapes"], 0),
        Field::linear("a.macro1", "Osc 1 macro 1", 0.0, 1.0, 0.3, "%")
            .param("Meld osc 1 macro 1"),
        Field::linear("a.macro2", "Osc 1 macro 2", 0.0, 1.0, 0.5, "%")
            .param("Meld osc 1 macro 2"),
        Field::linear("a.tune", "Osc 1 tune", -24.0, 24.0, 0.0, "st")
            .param("Meld osc 1 tune"),
        Field::linear("a.fine", "Osc 1 fine", -100.0, 100.0, 0.0, "ct")
            .param("Meld osc 1 fine"),
        Field::linear("a.level", "Osc 1 level", 0.0, 1.0, 0.8, "%")
            .param("Meld osc 1 level"),
        Field::choice("b.engine", "Engine", &["analog", "fm", "fold", "harmonic", "noise", "swarm", "sync", "pd", "formant", "chord", "string", "modal", "particle", "bit", "ring", "sub", "shapes"], 3),
        Field::linear("b.macro1", "Osc 2 macro 1", 0.0, 1.0, 0.5, "%")
            .param("Meld osc 2 macro 1"),
        Field::linear("b.macro2", "Osc 2 macro 2", 0.0, 1.0, 0.3, "%")
            .param("Meld osc 2 macro 2"),
        Field::linear("b.tune", "Osc 2 tune", -24.0, 24.0, 12.0, "st")
            .param("Meld osc 2 tune"),
        Field::linear("b.fine", "Osc 2 fine", -100.0, 100.0, 4.0, "ct")
            .param("Meld osc 2 fine"),
        Field::linear("b.level", "Osc 2 level", 0.0, 1.0, 0.4, "%")
            .param("Meld osc 2 level"),
        Field::log("cutoff", "Cutoff", 20.0, 20000.0, 2500.0, "Hz")
            .param("Meld cutoff"),
        Field::linear("resonance", "Resonance", 0.0, 1.0, 0.2, "%")
            .param("Meld resonance"),
        Field::linear("filterEnv", "Filter envelope", -8.0, 8.0, 2.0, "oct")
            .param("Meld filter envelope"),
        Field::linear("key", "Key tracking", 0.0, 1.0, 0.5, "%")
            .param("Meld key tracking"),
        Field::log("attack", "Attack", 0.1, 20000.0, 5.0, "ms")
            .param("Meld attack"),
        Field::log("decay", "Decay", 1.0, 20000.0, 400.0, "ms")
            .param("Meld decay"),
        Field::linear("sustain", "Sustain", 0.0, 1.0, 0.7, "%")
            .param("Meld sustain"),
        Field::log("release", "Release", 1.0, 20000.0, 400.0, "ms")
            .param("Meld release"),
        Field::log("fAttack", "Filter attack", 0.1, 20000.0, 2.0, "ms")
            .param("Meld filter attack"),
        Field::log("fDecay", "Filter decay", 1.0, 20000.0, 400.0, "ms")
            .param("Meld filter decay"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.5, "%")
            .param("Meld velocity"),
        Field::linear("gain", "Volume", -60.0, 12.0, -12.0, "dB")
            .param("Meld volume"),
        Field::flag("scale.on", "On", false),
        Field::int("scale.root", "Root", 0.0, 11.0, 0.0),
        Field::choice("scale.mode", "Mode", &["major", "minor", "dorian", "phrygian", "lydian", "mixolydian", "locrian", "harmonic-minor", "melodic-minor", "major-pentatonic", "minor-pentatonic", "blues", "whole-tone", "diminished"], 0),
        Field::log("lfo.rate", "LFO rate", 0.01, 40.0, 4.0, "Hz")
            .param("Meld LFO rate"),
        Field::choice("lfo.shape", "Shape", &["sine", "triangle", "saw", "square", "random"], 0),
        Field::choice("mods.0.source", "Source", &["none", "velocity", "key", "pressure", "slide", "bend", "wheel", "lfo", "filterEnv", "random"], 4),
        Field::choice("mods.0.target", "Target", &["none", "a.macro1", "a.macro2", "b.macro1", "b.macro2", "a.level", "b.level", "cutoff", "resonance", "pitch", "b.pitch", "amp"], 7),
        Field::linear("mods.0.amount", "Mod 1 amount", -1.0, 1.0, 0.5, "")
            .param("Meld mod 1 amount"),
        Field::choice("mods.1.source", "Source", &["none", "velocity", "key", "pressure", "slide", "bend", "wheel", "lfo", "filterEnv", "random"], 3),
        Field::choice("mods.1.target", "Target", &["none", "a.macro1", "a.macro2", "b.macro1", "b.macro2", "a.level", "b.level", "cutoff", "resonance", "pitch", "b.pitch", "amp"], 2),
        Field::linear("mods.1.amount", "Mod 2 amount", -1.0, 1.0, 0.3, "")
            .param("Meld mod 2 amount"),
        Field::choice("mods.2.source", "Source", &["none", "velocity", "key", "pressure", "slide", "bend", "wheel", "lfo", "filterEnv", "random"], 0),
        Field::choice("mods.2.target", "Target", &["none", "a.macro1", "a.macro2", "b.macro1", "b.macro2", "a.level", "b.level", "cutoff", "resonance", "pitch", "b.pitch", "amp"], 0),
        Field::linear("mods.2.amount", "Mod 3 amount", -1.0, 1.0, 0.0, "")
            .param("Meld mod 3 amount"),
        Field::choice("mods.3.source", "Source", &["none", "velocity", "key", "pressure", "slide", "bend", "wheel", "lfo", "filterEnv", "random"], 0),
        Field::choice("mods.3.target", "Target", &["none", "a.macro1", "a.macro2", "b.macro1", "b.macro2", "a.level", "b.level", "cutoff", "resonance", "pitch", "b.pitch", "amp"], 0),
        Field::linear("mods.3.amount", "Mod 4 amount", -1.0, 1.0, 0.0, "")
            .param("Meld mod 4 amount"),
    ],
    round_trip: Some(|v| MeldSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[
    KindInfo::instrument_params(PARAMS, "meldParams", CODE, MELD_FLOATS)
.manifest(&MANIFEST).bench(
        "Meld (FM into harmonic, filter envelope, a hit every 1/16)",
        || {
            let mut s = MeldSettings::default();
            s.osc[0].engine = Engine::Fm;
            s.osc[1].engine = Engine::Harmonic;
            s.to_floats().to_vec()
        },
    ),
];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "meld",
    floats: MELD_FLOATS,
    make: |m| Box::new(Meld::at_rate(m.voices.min(VOICES), m.sample_rate)),
}];

impl Instrument for Meld {
    fn set(&mut self, v: &[f32]) {
        Meld::set(self, &MeldSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        Meld::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        Meld::note_off(self, pitch);
    }
    fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        Meld::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        Meld::reset_controls(self);
    }
    fn release_all(&mut self) {
        Meld::release_all(self);
    }
    fn active(&self) -> bool {
        Meld::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        Meld::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`MeldSettings::from_floats`] reads.
pub const MELD_FLOATS: usize = 41;
/// Voices made by [`Meld::default`].
pub const VOICES: usize = 8;
/// Frames between filter retunes and modulation steps.
const STEP: usize = 16;
/// The harmonic engine's partials.
const PARTIALS: usize = 8;
/// The matrix's slots.
pub const SLOTS: usize = 4;
/// A string's delay line, frames (its lowest note is about 23 Hz).
const LINE: usize = 2048;

/// An oscillator's engine. The page saves its name; the engine reads its index, so new ones go
/// at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Engine {
    #[default]
    Analog,
    Fm,
    Fold,
    Harmonic,
    Noise,
    Swarm,
    Sync,
    PhaseDist,
    Formant,
    Chord,
    String,
    Modal,
    Particle,
    Bit,
    Ring,
    Sub,
    Shapes,
}

impl Engine {
    pub const ALL: [Engine; 17] = [
        Engine::Analog,
        Engine::Fm,
        Engine::Fold,
        Engine::Harmonic,
        Engine::Noise,
        Engine::Swarm,
        Engine::Sync,
        Engine::PhaseDist,
        Engine::Formant,
        Engine::Chord,
        Engine::String,
        Engine::Modal,
        Engine::Particle,
        Engine::Bit,
        Engine::Ring,
        Engine::Sub,
        Engine::Shapes,
    ];
    pub fn from_index(i: usize) -> Engine {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// What a matrix slot listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    None,
    Velocity,
    /// The note against C3, -1 two octaves down .. 1 two up.
    Key,
    /// The note's own pressure (MPE, poly aftertouch) or the channel's, whichever is more.
    Pressure,
    /// The note's own slide (MPE) or CC 74, whichever is more.
    Slide,
    /// The note's own bend, -1..1 for ±12 semitones.
    Bend,
    ModWheel,
    Lfo,
    FilterEnv,
    /// A value drawn for each note, -1..1.
    Random,
}

impl Source {
    pub const ALL: [Source; 10] = [
        Source::None,
        Source::Velocity,
        Source::Key,
        Source::Pressure,
        Source::Slide,
        Source::Bend,
        Source::ModWheel,
        Source::Lfo,
        Source::FilterEnv,
        Source::Random,
    ];
    pub fn from_index(i: usize) -> Source {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// What a matrix slot moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    None,
    Macro1A,
    Macro2A,
    Macro1B,
    Macro2B,
    LevelA,
    LevelB,
    /// ±4 octaves at full amount.
    Cutoff,
    Resonance,
    /// Both oscillators, ±12 semitones at full amount.
    Pitch,
    /// Oscillator 2 alone, ±12 semitones.
    PitchB,
    /// The voice's level: a gain of 1 + amount x source.
    Amp,
}

impl Target {
    pub const ALL: [Target; 12] = [
        Target::None,
        Target::Macro1A,
        Target::Macro2A,
        Target::Macro1B,
        Target::Macro2B,
        Target::LevelA,
        Target::LevelB,
        Target::Cutoff,
        Target::Resonance,
        Target::Pitch,
        Target::PitchB,
        Target::Amp,
    ];
    pub fn from_index(i: usize) -> Target {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// One slot of the matrix.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mod {
    pub source: Source,
    pub target: Target,
    /// -1..1.
    pub amount: f32,
}

/// The LFO's waves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LfoShape {
    #[default]
    Sine,
    Triangle,
    Saw,
    Square,
    Random,
}

impl LfoShape {
    pub const ALL: [LfoShape; 5] = [
        LfoShape::Sine,
        LfoShape::Triangle,
        LfoShape::Saw,
        LfoShape::Square,
        LfoShape::Random,
    ];
    pub fn from_index(i: usize) -> LfoShape {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// The scales, in the page's order (core/devices/meld.js `MELD_SCALES`, the same steps as
/// core/lite.js `SCALES`): the notes of each above its root.
pub const SCALES: [&[u8]; 14] = [
    &[0, 2, 4, 5, 7, 9, 11],    // major
    &[0, 2, 3, 5, 7, 8, 10],    // minor
    &[0, 2, 3, 5, 7, 9, 10],    // dorian
    &[0, 1, 3, 5, 7, 8, 10],    // phrygian
    &[0, 2, 4, 6, 7, 9, 11],    // lydian
    &[0, 2, 4, 5, 7, 9, 10],    // mixolydian
    &[0, 1, 3, 5, 6, 8, 10],    // locrian
    &[0, 2, 3, 5, 7, 8, 11],    // harmonic minor
    &[0, 2, 3, 5, 7, 9, 11],    // melodic minor
    &[0, 2, 4, 7, 9],           // major pentatonic
    &[0, 3, 5, 7, 10],          // minor pentatonic
    &[0, 3, 5, 6, 7, 10],       // blues
    &[0, 2, 4, 6, 8, 10],       // whole tone
    &[0, 1, 3, 4, 6, 7, 9, 10], // diminished
];

/// A scale's notes as a 12-bit mask, bit 0 its root.
pub fn scale_mask(mode: usize) -> u16 {
    SCALES[mode.min(SCALES.len() - 1)]
        .iter()
        .fold(0, |m, &s| m | 1 << s)
}

/// The scale the oscillators keep to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Scale {
    pub on: bool,
    /// 0..11, C..B.
    pub root: u8,
    /// An index of [`SCALES`].
    pub mode: u8,
}

/// One macro oscillator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Osc {
    pub engine: Engine,
    /// The engine's two macro knobs, 0..1.
    pub macro1: f32,
    pub macro2: f32,
    /// Semitones (-24..24) and cents (-100..100) from the note.
    pub tune: f32,
    pub fine: f32,
    pub level: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeldSettings {
    pub osc: [Osc; 2],
    /// The low pass: cutoff Hz (20..20,000), resonance 0..1, its envelope's reach in octaves
    /// (-8..8), how far it follows the key 0..1.
    pub cutoff: f32,
    pub resonance: f32,
    pub filter_env: f32,
    pub key: f32,
    pub amp: Adsr,
    /// The filter envelope's attack and decay, ms.
    pub f_attack_ms: f32,
    pub f_decay_ms: f32,
    /// How much velocity sets the level, 0..1.
    pub velocity: f32,
    pub gain_db: f32,
    pub scale: Scale,
    /// The LFO (one per voice, started with the note): Hz 0.01..40.
    pub lfo_rate: f32,
    pub lfo_shape: LfoShape,
    pub mods: [Mod; SLOTS],
}

impl Default for MeldSettings {
    fn default() -> Self {
        MeldSettings {
            osc: [
                Osc {
                    engine: Engine::Analog,
                    macro1: 0.3,
                    macro2: 0.5,
                    tune: 0.0,
                    fine: 0.0,
                    level: 0.8,
                },
                Osc {
                    engine: Engine::Harmonic,
                    macro1: 0.5,
                    macro2: 0.3,
                    tune: 12.0,
                    fine: 4.0,
                    level: 0.4,
                },
            ],
            cutoff: 2500.0,
            resonance: 0.2,
            filter_env: 2.0,
            key: 0.5,
            amp: Adsr {
                attack_ms: 5.0,
                decay_ms: 400.0,
                sustain: 0.7,
                release_ms: 400.0,
            },
            f_attack_ms: 2.0,
            f_decay_ms: 400.0,
            velocity: 0.5,
            gain_db: -12.0,
            scale: Scale::default(),
            lfo_rate: 4.0,
            lfo_shape: LfoShape::Sine,
            mods: [
                Mod {
                    source: Source::Slide,
                    target: Target::Cutoff,
                    amount: 0.5,
                },
                Mod {
                    source: Source::Pressure,
                    target: Target::Macro2A,
                    amount: 0.3,
                },
                Mod::default(),
                Mod::default(),
            ],
        }
    }
}

impl MeldSettings {
    /// Per oscillator: engine, macro 1, macro 2, tune (st), fine (ct), level; then cutoff,
    /// resonance, filter envelope (oct), key, attack, decay (ms), sustain, release (ms), filter
    /// attack, filter decay (ms), velocity, gain (dB); then the scale (on, root, mode), the LFO
    /// (rate Hz, shape) and the matrix's four slots (source, target, amount).
    pub fn to_floats(&self) -> [f32; MELD_FLOATS] {
        let mut v = [0.0; MELD_FLOATS];
        for (k, o) in self.osc.iter().enumerate() {
            v[k * 6..k * 6 + 6].copy_from_slice(&[
                o.engine as u8 as f32,
                o.macro1,
                o.macro2,
                o.tune,
                o.fine,
                o.level,
            ]);
        }
        v[12..29].copy_from_slice(&[
            self.cutoff,
            self.resonance,
            self.filter_env,
            self.key,
            self.amp.attack_ms,
            self.amp.decay_ms,
            self.amp.sustain,
            self.amp.release_ms,
            self.f_attack_ms,
            self.f_decay_ms,
            self.velocity,
            self.gain_db,
            self.scale.on as u8 as f32,
            self.scale.root as f32,
            self.scale.mode as f32,
            self.lfo_rate,
            self.lfo_shape as u8 as f32,
        ]);
        for (k, m) in self.mods.iter().enumerate() {
            v[29 + 3 * k..32 + 3 * k].copy_from_slice(&[
                m.source as u8 as f32,
                m.target as u8 as f32,
                m.amount,
            ]);
        }
        v
    }

    /// Any numbers, each held to its range. An old song's 24 numbers (before the scale, the LFO
    /// and the matrix) read as those switched off.
    pub fn from_floats(v: &[f32]) -> MeldSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let index = |i: usize| at(i).round().max(0.0) as usize;
        let osc = |b: usize| Osc {
            engine: Engine::from_index(index(b)),
            macro1: u(b + 1),
            macro2: u(b + 2),
            tune: at(b + 3).clamp(-24.0, 24.0),
            fine: at(b + 4).clamp(-100.0, 100.0),
            level: u(b + 5),
        };
        let slot = |b: usize| Mod {
            source: Source::from_index(index(b)),
            target: Target::from_index(index(b + 1)),
            amount: at(b + 2).clamp(-1.0, 1.0),
        };
        MeldSettings {
            osc: [osc(0), osc(6)],
            cutoff: at(12).clamp(20.0, 20_000.0),
            resonance: u(13),
            filter_env: at(14).clamp(-8.0, 8.0),
            key: u(15),
            amp: Adsr {
                attack_ms: at(16).clamp(0.1, 20_000.0),
                decay_ms: at(17).clamp(1.0, 20_000.0),
                sustain: u(18),
                release_ms: at(19).clamp(1.0, 20_000.0),
            },
            f_attack_ms: at(20).clamp(0.1, 20_000.0),
            f_decay_ms: at(21).clamp(1.0, 20_000.0),
            velocity: u(22),
            gain_db: at(23).clamp(-60.0, 12.0),
            scale: Scale {
                on: at(24) >= 0.5,
                root: index(25).min(11) as u8,
                mode: index(26).min(SCALES.len() - 1) as u8,
            },
            lfo_rate: at(27).clamp(0.01, 40.0),
            lfo_shape: LfoShape::from_index(index(28)),
            mods: [slot(29), slot(32), slot(35), slot(38)],
        }
    }
}

// ---- The scale's arithmetic (pure) ----

/// Whether `note` is in the scale of `root` and `mask`.
#[inline]
pub fn in_scale(note: i32, root: u8, mask: u16) -> bool {
    mask & (1 << (note - root as i32).rem_euclid(12)) != 0
}

/// The scale's note nearest `note` (the lower of two as near); `note` itself if the mask is
/// empty.
pub fn snap(note: f32, root: u8, mask: u16) -> f32 {
    if mask & 0xfff == 0 {
        return note;
    }
    let base = note.round() as i32;
    let mut best = base;
    let mut far = f32::MAX;
    for d in -6..=6 {
        let n = base + d;
        let gap = (n as f32 - note).abs();
        if in_scale(n, root, mask) && gap < far - 1e-6 {
            far = gap;
            best = n;
        }
    }
    best as f32
}

/// The note `steps` steps of the scale above (or below) `note`, which is snapped first.
pub fn scale_step(note: i32, steps: i32, root: u8, mask: u16) -> i32 {
    if mask & 0xfff == 0 {
        return note + steps;
    }
    let mut n = snap(note as f32, root, mask) as i32;
    let dir = steps.signum();
    for _ in 0..steps.abs() {
        n += dir;
        while !in_scale(n, root, mask) {
            n += dir;
        }
    }
    n
}

/// The chord engine's chords without a scale (semitones above the note), macro 1 picking one.
const CHORDS: [[i32; 4]; 8] = [
    [0, 12, 19, 24], // octaves and fifth
    [0, 7, 12, 19],  // fifth
    [0, 4, 7, 12],   // major
    [0, 3, 7, 12],   // minor
    [0, 5, 7, 12],   // sus 4
    [0, 4, 7, 11],   // major 7
    [0, 3, 7, 10],   // minor 7
    [0, 4, 7, 10],   // dominant 7
];
/// With the scale on: the chords as steps of the scale.
const SCALE_CHORDS: [[i32; 4]; 8] = [
    [0, 4, 7, 11], // root, fifth, octave, twelfth (steps of a seven-note scale)
    [0, 2, 4, 7],  // triad and octave
    [0, 2, 4, 6],  // seventh
    [0, 2, 4, 8],  // add nine
    [0, 3, 4, 7],  // sus 4
    [0, 1, 4, 7],  // sus 2
    [0, 4, 9, 11], // spread triad
    [0, 2, 6, 8],  // ninth without the fifth
];

/// The chord engine's four notes above `note` in semitones, for macro 1: from [`CHORDS`], or
/// built from the scale's own steps when one is given (`root`, `mask`).
pub fn chord_notes(m1: f32, note: i32, scale: Option<(u8, u16)>) -> [i32; 4] {
    let k = ((m1 * 8.0) as usize).min(7);
    match scale {
        Some((root, mask)) if mask & 0xfff != 0 => {
            let base = snap(note as f32, root, mask) as i32;
            SCALE_CHORDS[k].map(|s| scale_step(base, s, root, mask) - note)
        }
        _ => CHORDS[k],
    }
}

// ---- The engines' arithmetic (pure) ----

/// sin(2 pi x) for x in turns, to about 0.1% (a parabola, then its square-law correction).
#[inline]
pub fn sin_turns(x: f32) -> f32 {
    let t = x - (x + 0.5).floor(); // -0.5..0.5
    let z = 2.0 * t; // -1..1: sin(pi z)
    let y = 4.0 * z * (1.0 - z.abs());
    0.225 * (y * y.abs() - y) + y
}

/// A band-limited saw at phase `p` (0..1) stepping `dt` a frame, -1..1.
#[inline]
fn saw(p: f32, dt: f32) -> f32 {
    2.0 * p - 1.0 - poly_blep(p, dt)
}

/// A band-limited square at phase `p`.
#[inline]
fn square(p: f32, dt: f32) -> f32 {
    let s = if p < 0.5 { 1.0 } else { -1.0 };
    let q = if p >= 0.5 { p - 0.5 } else { p + 0.5 };
    s + poly_blep(p, dt) - poly_blep(q, dt)
}

/// The analog engine: a saw (macro 1 at 0) morphing into a pulse (at 1) whose width macro 2
/// sets (0: 50%, 1: 5%).
#[inline]
pub fn analog(p: f32, dt: f32, m1: f32, m2: f32) -> f32 {
    let w = 0.5 - 0.45 * m2;
    let mut q = p + w;
    if q >= 1.0 {
        q -= 1.0;
    }
    let s = saw(p, dt);
    let pulse = 0.5 * (s - saw(q, dt));
    s + m1 * (pulse - s)
}

/// The fm engine's modulator ratio for macro 1 (0.5 .. 8, in half steps) and its depth for
/// macro 2 (0 .. 5 radians).
pub fn fm_ratio(m1: f32) -> f32 {
    (0.5 + 15.0 * m1).round() * 0.5
}

/// The fold engine: a sine driven by macro 1 (1x..9x) with an offset of macro 2, folded back
/// by a sine.
#[inline]
pub fn fold(p: f32, m1: f32, m2: f32) -> f32 {
    let x = sin_turns(p) * (1.0 + 8.0 * m1) + 2.0 * m2;
    sin_turns(0.25 * x)
}

/// The harmonic engine's partial levels: falling 1/k^(2 - 2 macro1) (macro 1 brightens), the
/// even ones scaled by 1 - macro 2; summing to one.
pub fn harmonic_levels(m1: f32, m2: f32) -> [f32; PARTIALS] {
    let mut a = [0.0; PARTIALS];
    let tilt = 2.0 - 2.0 * m1;
    for (k, x) in a.iter_mut().enumerate() {
        let n = (k + 1) as f32;
        *x = n.powf(-tilt) * if k % 2 == 1 { 1.0 - m2 } else { 1.0 };
    }
    let sum: f32 = a.iter().sum();
    for x in a.iter_mut() {
        *x /= sum.max(1e-6);
    }
    a
}

/// The harmonic engine at phase `p`: the partials `a` (each below Nyquist), by the recurrence
/// sin((n + 1) x) = 2 cos x sin(n x) - sin((n - 1) x), so one sine and one cosine a frame.
#[inline]
pub fn harmonic(a: &[f32; PARTIALS], p: f32, dt: f32) -> f32 {
    let s1 = sin_turns(p);
    let c2 = 2.0 * sin_turns(p + 0.25);
    let (mut prev, mut cur) = (0.0, s1);
    let mut y = 0.0;
    for (h, &l) in a.iter().enumerate() {
        if (h + 1) as f32 * dt >= 0.45 {
            break;
        }
        y += l * cur;
        let next = c2 * cur - prev;
        prev = cur;
        cur = next;
    }
    y
}

/// The swarm's four outer saws' pitch ratios for macro 1 (up to ±40 cents for the outer two).
pub fn swarm_ratios(m1: f32) -> [f32; 4] {
    let c = 40.0 * m1 * m1;
    [-c, -0.45 * c, 0.5 * c, c].map(|cents| (cents / 1200.0).exp2())
}

/// A phase bent at `knee` (0..1): the first part of the cycle squeezed into its first half.
#[inline]
pub fn bend_phase(p: f32, knee: f32) -> f32 {
    if p < knee {
        0.5 * p / knee
    } else {
        0.5 + 0.5 * (p - knee) / (1.0 - knee)
    }
}

/// The phase distortion engine at phase `p`: a cosine read through a phase bent by macro 1,
/// morphing (macro 2) into a cosine of 1 + 15 macro 1 cycles windowed by a falling ramp.
#[inline]
pub fn phase_dist(p: f32, dt: f32, m1: f32, m2: f32) -> f32 {
    let bent = -sin_turns(bend_phase(p, 0.5 - 0.48 * m1) + 0.25);
    let res = (1.0 - p) * sin_turns(p * (1.0 + 15.0 * m1) + 0.25) + 0.5 * poly_blep(p, dt) - 0.5;
    bent + m2 * (res - bent)
}

/// The formant engine's first two formants, Hz, for macro 1 sweeping a, e, i, o, u (Peterson
/// and Barney's averages for men's voices), shifted by macro 2 (an octave each way).
pub fn formants(m1: f32, m2: f32) -> (f32, f32) {
    const F1: [f32; 5] = [730.0, 530.0, 270.0, 570.0, 300.0];
    const F2: [f32; 5] = [1090.0, 1840.0, 2290.0, 840.0, 870.0];
    let x = m1.clamp(0.0, 1.0) * 4.0;
    let i = (x as usize).min(3);
    let t = x - i as f32;
    let shift = ((m2 - 0.5) * 2.0).exp2();
    (
        (F1[i] + t * (F1[i + 1] - F1[i])) * shift,
        (F2[i] + t * (F2[i + 1] - F2[i])) * shift,
    )
}

/// The modal engine's partial ratios for macro 1: from harmonic (1, 2, 3, 4) to a bell's
/// (1, 2.756, 5.404, 8.933, a free bar's).
pub fn modal_ratios(m1: f32) -> [f32; 4] {
    const BELL: [f32; 4] = [1.0, 2.756, 5.404, 8.933];
    let mut r = [0.0; 4];
    for (k, x) in r.iter_mut().enumerate() {
        let h = (k + 1) as f32;
        *x = h + m1 * (BELL[k] - h);
    }
    r
}

/// The bit engine: `x` (-1..1) kept to 2 + 14 (1 - macro 1) bits.
#[inline]
pub fn crush(x: f32, m1: f32) -> f32 {
    let levels = (2.0 + 14.0 * (1.0 - m1)).exp2() * 0.5;
    (x * levels).round() / levels
}

/// The shapes engine: sine, triangle, saw and square in turn as macro 1 rises, at phase `p`
/// bent by macro 2.
#[inline]
pub fn shapes(p: f32, dt: f32, m1: f32, m2: f32) -> f32 {
    let q = bend_phase(p, 0.5 - 0.4 * m2);
    let x = m1.clamp(0.0, 1.0) * 3.0;
    let (a, b, t) = match x {
        x if x < 1.0 => (0, 1, x),
        x if x < 2.0 => (1, 2, x - 1.0),
        x => (2, 3, x - 2.0),
    };
    let wave = |k: u8| match k {
        0 => sin_turns(q),
        1 => 1.0 - 4.0 * (q - 0.25 - (q - 0.25).floor() - 0.5).abs(),
        2 => saw(p, dt),
        _ => square(p, dt),
    };
    let wa = wave(a);
    wa + t * (wave(b) - wa)
}

/// One LFO value, -1..1, at phase `p`; `held` is the random wave's value for this cycle.
#[inline]
pub fn lfo_at(shape: LfoShape, p: f32, held: f32) -> f32 {
    match shape {
        LfoShape::Sine => sin_turns(p),
        LfoShape::Triangle => 1.0 - 4.0 * (p - 0.5).abs(),
        LfoShape::Saw => 2.0 * p - 1.0,
        LfoShape::Square => {
            if p < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        LfoShape::Random => held,
    }
}

/// What the matrix adds to each target, from the sources' values (indexed as [`Source::ALL`])
/// and the slots.
pub fn modulate(mods: &[Mod; SLOTS], sources: &[f32; 10]) -> [f32; 12] {
    let mut out = [0.0; 12];
    for m in mods {
        if m.source != Source::None && m.target != Target::None {
            out[m.target as usize] += m.amount * sources[m.source as usize];
        }
    }
    out
}

// ---- The instrument ----

#[derive(Debug, Clone, Copy, Default)]
struct OscState {
    phase: f32,
    modp: f32,
    bp: Svf,
    bp2: Svf,
    /// More phases: the swarm's saws, the chord's notes, the sync's slave, the sub, the modal
    /// partials.
    ph: [f32; 4],
    /// The modal partials' levels.
    env: [f32; 4],
    /// The bit engine's held sample and its clock; the string's loop filter.
    hold: f32,
    hold_t: f32,
    /// The string: where it writes, and how much of its pluck is still to come.
    at: usize,
    excite: u32,
}

/// What the oscillators' steps follow: the matrix's moves and the note's bend.
type StepKey = ([f32; 12], f32);

/// What an oscillator plays for one step of [`STEP`] frames: its macros and level as
/// modulated, its frequency, and what its engine worked out from them.
#[derive(Debug, Clone, Copy)]
struct Step {
    m1: f32,
    m2: f32,
    level: f32,
    dt: f32,
    a: SvfCoefs,
    b: SvfCoefs,
    x: f32,
    y: f32,
    r: [f32; 4],
    harm: [f32; PARTIALS],
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    note: u8,
    gate: bool,
    pedal: bool,
    age: u64,
    level: f32,
    velocity: f32,
    random: f32,
    amp: Env,
    /// The filter envelope: its level 0..1 and whether it is still rising.
    fenv: f32,
    rising: bool,
    lfo: f32,
    lfo_held: f32,
    expr: Expr,
    osc: [OscState; 2],
    lp: Svf,
}

impl Voice {
    fn idle() -> Voice {
        Voice {
            note: 0,
            gate: false,
            pedal: false,
            age: 0,
            level: 0.0,
            velocity: 0.0,
            random: 0.0,
            amp: Env::IDLE,
            fenv: 0.0,
            rising: false,
            lfo: 0.0,
            lfo_held: 0.0,
            expr: Expr::REST,
            osc: [OscState::default(); 2],
            lp: Svf::default(),
        }
    }

    fn active(&self) -> bool {
        self.amp.stage != Stage::Idle
    }

    fn release(&mut self) {
        self.gate = false;
        self.pedal = false;
        self.amp.stage = Stage::Release;
    }
}

/// What the settings come to, worked out when they change.
#[derive(Debug, Clone, Copy)]
struct Derived {
    amp: Rates,
    gain: f32,
    f_rise: f32,
    f_fall: f32,
    harmonics: [[f32; PARTIALS]; 2],
    mask: u16,
    /// The sample rate (kept here, as everything worked out from the settings uses it).
    fs: f32,
}

#[derive(Debug, Clone)]
pub struct Meld {
    s: MeldSettings,
    d: Derived,
    voices: Box<[Voice]>,
    /// Two delay lines of [`LINE`] frames a voice, for the string engine.
    lines: Box<[f32]>,
    clock: u64,
    noise: Noise,
    controls: Controls,
    /// Channel pressure and CC 74, 0..1.
    pressure: f32,
    slide: f32,
}

impl Default for Meld {
    fn default() -> Self {
        Self::new(VOICES)
    }
}

impl Meld {
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Meld with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let voices = voices.max(1);
        let mut m = Meld {
            s: MeldSettings::default(),
            d: Derived {
                amp: Rates::default(),
                gain: 0.0,
                f_rise: 0.0,
                f_fall: 0.0,
                harmonics: [[0.0; PARTIALS]; 2],
                mask: 0,
                fs,
            },
            voices: vec![Voice::idle(); voices].into_boxed_slice(),
            lines: vec![0.0; voices * 2 * LINE].into_boxed_slice(),
            clock: 0,
            noise: Noise(0x1357_9bdf),
            controls: Controls::default(),
            pressure: 0.0,
            slide: 0.0,
        };
        m.set(&MeldSettings::default());
        m
    }

    pub fn set(&mut self, s: &MeldSettings) {
        self.s = *s;
        let fs = self.d.fs;
        self.d = Derived {
            amp: Rates::at(&s.amp, fs),
            gain: crate::fx::db_to_gain(s.gain_db),
            f_rise: 1.0 / (s.f_attack_ms.max(0.1) * 0.001 * fs),
            f_fall: (-6.9 / (s.f_decay_ms.max(1.0) * 0.001 * fs)).exp(),
            harmonics: [
                harmonic_levels(s.osc[0].macro1, s.osc[0].macro2),
                harmonic_levels(s.osc[1].macro1, s.osc[1].macro2),
            ],
            mask: if s.scale.on {
                scale_mask(s.scale.mode as usize)
            } else {
                0
            },
            fs,
        };
    }

    pub fn settings(&self) -> &MeldSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return self.note_off(note);
        }
        let vs = &self.voices;
        let i = pick_voice(
            vs.len(),
            |i| vs[i].active(),
            |i| vs[i].note == note,
            |i| vs[i].gate,
            |i| vs[i].amp.level,
            |i| vs[i].age,
        );
        self.clock += 1;
        let vel = velocity.clamp(0.0, 1.0);
        let random = self.noise.sample();
        let s = self.s;
        let v = &mut self.voices[i];
        if !(v.active() && v.note == note) {
            *v = Voice::idle();
        }
        v.note = note;
        v.gate = true;
        v.pedal = false;
        v.age = self.clock;
        v.velocity = vel;
        v.random = random;
        v.level = 1.0 - s.velocity * (1.0 - vel * vel);
        v.amp.stage = Stage::Attack;
        v.rising = true;
        v.lfo = 0.0;
        v.expr = Expr::REST;
        // Strike what is struck: the modal partials and the strings.
        for k in 0..2 {
            let st = &mut v.osc[k];
            match s.osc[k].engine {
                Engine::Modal => st.env = [1.0, 0.5, 0.35, 0.25].map(|e| e * (0.4 + 0.6 * vel)),
                Engine::String => {
                    st.excite = LINE as u32;
                    st.hold = 0.0;
                    self.lines[(i * 2 + k) * LINE..][..LINE].fill(0.0);
                }
                _ => {}
            }
        }
    }

    pub fn note_off(&mut self, note: u8) {
        let held = self.controls.sustain;
        for v in self.voices.iter_mut().filter(|v| v.gate && v.note == note) {
            if held {
                v.pedal = true;
            } else {
                v.release();
            }
        }
    }

    /// Pitch bend, the mod wheel, the sustain pedal, channel pressure, CC 74 (slide), and each
    /// note's own bend, slide and pressure (MPE).
    pub fn control(&mut self, kind: EventKind, number: u8, value: f32) {
        if crate::mpe::per_note(kind) {
            for v in self.voices.iter_mut().filter(|v| v.active() && v.note == number) {
                v.expr.set(kind, value);
            }
            return;
        }
        match kind {
            EventKind::Pressure => self.pressure = value.clamp(0.0, 1.0),
            EventKind::Cc if number == 74 => self.slide = value.clamp(0.0, 1.0),
            EventKind::Cc if number == 121 => {
                self.pressure = 0.0;
                self.slide = 0.0;
            }
            _ => {}
        }
        if self.controls.set(kind, number, value) {
            for v in self.voices.iter_mut().filter(|v| v.gate && v.pedal) {
                v.release();
            }
        }
    }

    pub fn reset_controls(&mut self) {
        self.control(EventKind::Bend, 0, 0.0);
        self.control(EventKind::Cc, 1, 0.0);
        self.control(EventKind::Cc, 64, 0.0);
        self.pressure = 0.0;
        self.slide = 0.0;
        for v in self.voices.iter_mut() {
            v.expr = Expr::REST;
        }
    }

    pub fn release_all(&mut self) {
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            v.release();
        }
    }

    /// One oscillator's step: its macros, level and pitch as modulated (`m`, indexed as
    /// [`Target::ALL`]), and what its engine needs.
    #[allow(clippy::too_many_arguments)]
    fn step(
        s: &MeldSettings,
        d: &Derived,
        k: usize,
        m: &[f32; 12],
        note: f32,
        bend: f32,
    ) -> Step {
        let o = &s.osc[k];
        let (t1, t2, tl) = if k == 0 {
            (Target::Macro1A, Target::Macro2A, Target::LevelA)
        } else {
            (Target::Macro1B, Target::Macro2B, Target::LevelB)
        };
        let m1 = (o.macro1 + m[t1 as usize]).clamp(0.0, 1.0);
        let m2 = (o.macro2 + m[t2 as usize]).clamp(0.0, 1.0);
        let level = (o.level + m[tl as usize]).clamp(0.0, 1.0);
        let mut pitch = note + o.tune + 12.0 * m[Target::Pitch as usize];
        if k == 1 {
            pitch += 12.0 * m[Target::PitchB as usize];
        }
        if d.mask != 0 {
            pitch = snap(pitch, s.scale.root, d.mask);
        }
        let f = crate::fx2::note_hz(pitch + bend + 0.01 * o.fine);
        let fs = d.fs;
        let dt = (f / fs).min(0.45);
        let bp = |hz: f32, res: f32| SvfCoefs::new(svf_g_at(hz, fs), svf_k(res));
        let mut st = Step {
            m1,
            m2,
            level,
            dt,
            a: SvfCoefs::new(svf_g_at(1000.0, fs), 1.0),
            b: SvfCoefs::new(svf_g_at(1000.0, fs), 1.0),
            x: 0.0,
            y: 0.0,
            r: [1.0; 4],
            harm: d.harmonics[k],
        };
        match o.engine {
            Engine::Fm => st.x = fm_ratio(m1),
            Engine::Harmonic => {
                if m1 != o.macro1 || m2 != o.macro2 {
                    st.harm = harmonic_levels(m1, m2);
                }
            }
            Engine::Noise => st.a = bp(f * 0.25 * 16f32.powf(m1), 0.3 + 0.69 * m2),
            Engine::Swarm => st.r = swarm_ratios(m1),
            Engine::Sync => st.x = 1.0 + 7.0 * m1 * m1,
            Engine::Formant => {
                let (f1, f2) = formants(m1, m2);
                st.a = bp(f1, 0.94);
                st.b = bp(f2, 0.94);
            }
            Engine::Chord => {
                let scale = (d.mask != 0).then_some((s.scale.root, d.mask));
                let notes = chord_notes(m1, pitch.round() as i32, scale);
                st.r = notes.map(|n| (n as f32 / 12.0).exp2());
            }
            Engine::String => {
                // The loop's delay in frames, its low pass, and its gain a frame for a ring of
                // 0.2 s (macro 2 at 0) to 10 s (at 1).
                st.x = (fs / f).clamp(2.0, (LINE - 2) as f32);
                st.r[0] = 0.15 + 0.84 * m1;
                let ring = 0.2 * 50f32.powf(m2);
                st.y = 0.001f32.powf(1.0 / (f * ring));
            }
            Engine::Modal => {
                st.r = modal_ratios(m1);
                let ring = 0.08 * 60f32.powf(m2);
                for j in 0..4 {
                    let t = ring / st.r[j].powf(0.7);
                    st.harm[j] = (-6.9 / (t * fs)).exp();
                }
            }
            Engine::Particle => {
                st.a = bp(f, 0.6 + 0.395 * m2);
                st.x = (dt * (0.02 + 3.0 * m1 * m1)).min(0.5);
            }
            Engine::Bit => st.x = 1.0 / (1.0 + 31.0 * m2 * m2),
            Engine::Ring => st.x = 0.25 * (5.0 * m1).exp2(),
            _ => {}
        }
        st
    }

    /// Adds the voices into `left` and `right`; whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let d = self.d;
        let bend = crate::dsp::bend_semitones(self.controls.bend, 0.0, 0.0);
        let wheel = self.controls.modulation;
        let (chan_pressure, chan_slide) = (self.pressure, self.slide);
        let noise = &mut self.noise;
        let lfo_step = s.lfo_rate * STEP as f32 / d.fs;
        let quiet = s.mods.iter().all(|m| m.source == Source::None);
        for (vi, v) in self.voices.iter_mut().enumerate() {
            if !v.active() {
                continue;
            }
            let lines = &mut self.lines[vi * 2 * LINE..][..2 * LINE];
            let key_oct = s.key * (v.note as f32 - 60.0) / 12.0;
            let mut cache: Option<(StepKey, [Step; 2])> = None;
            let mut i = 0;
            while i < n {
                let end = (i + STEP).min(n);
                // The matrix, once a step.
                let lfo = lfo_at(s.lfo_shape, v.lfo, v.lfo_held);
                v.lfo += lfo_step;
                if v.lfo >= 1.0 {
                    v.lfo -= v.lfo.floor();
                    v.lfo_held = noise.sample();
                }
                let m = if quiet {
                    [0.0; 12]
                } else {
                    let sources = [
                        0.0,
                        v.velocity,
                        ((v.note as f32 - 60.0) / 24.0).clamp(-1.0, 1.0),
                        v.expr.pressure.max(chan_pressure),
                        v.expr.slide.max(chan_slide),
                        (v.expr.bend / 12.0).clamp(-1.0, 1.0),
                        wheel,
                        lfo,
                        v.fenv,
                        v.random,
                    ];
                    modulate(&s.mods, &sources)
                };
                let note_bend = bend + v.expr.bend;
                // The oscillators' steps are worked out again only when what moves them did.
                let key = (m, note_bend);
                let steps = match cache {
                    Some((k, st)) if k == key => st,
                    _ => {
                        let st = [
                            Self::step(&s, &d, 0, &m, v.note as f32, note_bend),
                            Self::step(&s, &d, 1, &m, v.note as f32, note_bend),
                        ];
                        cache = Some((key, st));
                        st
                    }
                };
                let oct = key_oct + s.filter_env * v.fenv + 4.0 * m[Target::Cutoff as usize];
                let fc = (s.cutoff * oct.exp2()).clamp(20.0, 20_000.0);
                let res = (s.resonance + m[Target::Resonance as usize]).clamp(0.0, 1.0);
                let lp = SvfCoefs::new(svf_g_at(fc, d.fs), svf_k(res));
                let amp_mod = (1.0 + m[Target::Amp as usize]).max(0.0);
                for j in i..end {
                    // The filter envelope: up over its attack, then down over its decay.
                    if v.rising {
                        v.fenv += d.f_rise;
                        if v.fenv >= 1.0 {
                            v.fenv = 1.0;
                            v.rising = false;
                        }
                    } else {
                        v.fenv *= d.f_fall;
                    }
                    let mut x = 0.0;
                    for (k, stp) in steps.iter().enumerate() {
                        if stp.level <= 0.0 {
                            continue;
                        }
                        let line = &mut lines[k * LINE..][..LINE];
                        let y = Self::tick(s.osc[k].engine, stp, &mut v.osc[k], line, noise);
                        x += stp.level * y;
                    }
                    let y = v.lp.tick(&lp, FilterKind::LowPass, x);
                    let e = v.amp.next(&d.amp) * v.level * d.gain * amp_mod;
                    left[j] += y * e;
                    right[j] += y * e;
                }
                i = end;
            }
            v.lp.flush();
            for st in v.osc.iter_mut() {
                st.bp.flush();
                st.bp2.flush();
                for e in st.env.iter_mut() {
                    if *e < 1e-6 {
                        *e = 0.0;
                    }
                }
                if !st.hold.is_finite() || st.hold.abs() < 1e-20 {
                    st.hold = 0.0;
                }
            }
            if !v.active() {
                *v = Voice::idle();
            }
        }
        true
    }

    /// One frame of one oscillator.
    #[inline]
    fn tick(
        engine: Engine,
        stp: &Step,
        st: &mut OscState,
        line: &mut [f32],
        noise: &mut Noise,
    ) -> f32 {
        let (m1, m2, dt) = (stp.m1, stp.m2, stp.dt);
        let p = st.phase;
        let wrap = |x: &mut f32| {
            if *x >= 1.0 {
                *x -= 1.0;
            }
        };
        let y = match engine {
            Engine::Analog => analog(p, dt, m1, m2),
            Engine::Fm => {
                let m = sin_turns(st.modp);
                st.modp += dt * stp.x;
                st.modp -= st.modp.floor();
                sin_turns(p + m2 * 0.8 * m)
            }
            Engine::Fold => fold(p, m1, m2),
            Engine::Harmonic => 2.0 * harmonic(&stp.harm, p, dt),
            Engine::Noise => {
                let w = noise.sample();
                3.0 * st.bp.tick(&stp.a, FilterKind::BandPass, w)
            }
            Engine::Swarm => {
                let mut y = saw(p, dt);
                for (q, r) in st.ph.iter_mut().zip(stp.r) {
                    let dq = (dt * r).min(0.45);
                    y += m2 * saw(*q, dq);
                    *q += dq;
                    wrap(q);
                }
                y / (1.0 + 2.5 * m2)
            }
            Engine::Sync => {
                let q = st.ph[0];
                let dq = (dt * stp.x).min(0.45);
                let y = saw(q, dq) * (1.0 - m2 * p);
                st.ph[0] += dq;
                wrap(&mut st.ph[0]);
                if p + dt >= 1.0 {
                    // The master starts again: so does the slave, as far into its cycle as the
                    // master has gone into its new one.
                    st.ph[0] = ((p + dt - 1.0) * stp.x).fract();
                }
                y
            }
            Engine::PhaseDist => phase_dist(p, dt, m1, m2),
            Engine::Formant => {
                let src = saw(p, dt);
                3.0 * (st.bp.tick(&stp.a, FilterKind::BandPass, src)
                    + 0.6 * st.bp2.tick(&stp.b, FilterKind::BandPass, src))
            }
            Engine::Chord => {
                let tone = |q: f32, dq: f32| {
                    let sn = sin_turns(q);
                    sn + m2 * (saw(q, dq) - sn)
                };
                let mut y = tone(p, dt);
                for (q, r) in st.ph.iter_mut().zip(stp.r).skip(1) {
                    let dq = (dt * r).min(0.45);
                    y += tone(*q, dq);
                    *q += dq;
                    wrap(q);
                }
                0.45 * y
            }
            Engine::String => {
                let len = line.len();
                let delay = stp.x;
                let back = delay.floor();
                let frac = delay - back;
                let r0 = (st.at + len - back as usize) % len;
                let r1 = (r0 + len - 1) % len;
                let tap = line[r0] + frac * (line[r1] - line[r0]);
                st.hold += stp.r[0] * (tap - st.hold);
                let mut y = st.hold * stp.y;
                if st.excite > 0 {
                    st.excite -= 1;
                    if (st.excite as f32) > len as f32 - delay {
                        y += 0.7 * noise.sample();
                    }
                }
                line[st.at] = y;
                st.at = (st.at + 1) % len;
                1.4 * y
            }
            Engine::Modal => {
                let mut y = sin_turns(p) * st.env[0];
                st.env[0] *= stp.harm[0];
                for j in 1..4 {
                    let dq = dt * stp.r[j];
                    if dq < 0.45 {
                        y += sin_turns(st.ph[j]) * st.env[j];
                    }
                    st.env[j] *= stp.harm[j];
                    st.ph[j] += dq.min(0.45);
                    wrap(&mut st.ph[j]);
                }
                y
            }
            Engine::Particle => {
                let u = 0.5 * noise.sample() + 0.5;
                let hit = if u < stp.x { noise.sample() * 2.0 } else { 0.0 };
                let r = st.bp.tick(&stp.a, FilterKind::BandPass, hit);
                (4.0 * r).clamp(-1.5, 1.5)
            }
            Engine::Bit => {
                st.hold_t += stp.x;
                if st.hold_t >= 1.0 {
                    st.hold_t -= 1.0;
                    st.hold = 1.0 - 4.0 * (p - 0.5).abs();
                }
                crush(st.hold, m1)
            }
            Engine::Ring => {
                let car = sin_turns(p);
                let m = sin_turns(st.modp);
                st.modp += (dt * stp.x).min(0.45);
                st.modp -= st.modp.floor();
                car * (1.0 - m2 + m2 * m)
            }
            Engine::Sub => {
                let main = analog(p, dt, 1.0, m2) * 2.0;
                let q = st.ph[0];
                let sub = square(q, 0.5 * dt);
                st.ph[0] += 0.5 * dt;
                wrap(&mut st.ph[0]);
                (main + m1 * sub) / (1.0 + 0.5 * m1)
            }
            Engine::Shapes => shapes(p, dt, m1, m2),
        };
        st.phase = p + dt;
        wrap(&mut st.phase);
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(m: &mut Meld, notes: &[u8], frames: usize) -> (Vec<f32>, Vec<f32>) {
        for &p in notes {
            m.note_on(p, 100.0 / 127.0);
        }
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            m.process(a, b);
        }
        (l, r)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn level_at(x: &[f32], f: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
            re += v as f64 * p.cos();
            im += v as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / x.len() as f64) as f32
    }

    fn solo(e: Engine, m1: f32, m2: f32) -> MeldSettings {
        let mut s = MeldSettings::default();
        s.osc[0] = Osc {
            engine: e,
            macro1: m1,
            macro2: m2,
            tune: 0.0,
            fine: 0.0,
            level: 1.0,
        };
        s.osc[1].level = 0.0;
        s.cutoff = 20_000.0;
        s.filter_env = 0.0;
        s.mods = [Mod::default(); SLOTS];
        s
    }

    #[test]
    fn settings_round_trip() {
        let mut s = MeldSettings::default();
        s.osc[1].engine = Engine::Shapes;
        s.scale = Scale {
            on: true,
            root: 9,
            mode: 13,
        };
        s.lfo_shape = LfoShape::Random;
        s.mods[3] = Mod {
            source: Source::Random,
            target: Target::Amp,
            amount: -0.25,
        };
        assert_eq!(MeldSettings::from_floats(&s.to_floats()), s);
        let wild = MeldSettings::from_floats(&[f32::NAN; MELD_FLOATS]);
        assert_eq!(wild.osc[0].engine, Engine::Analog);
        assert_eq!(wild.cutoff, 20.0);
        assert_eq!(wild.mods[0].source, Source::None);
        let big = MeldSettings::from_floats(&[1e9; MELD_FLOATS]);
        assert_eq!((big.osc[0].engine, big.gain_db), (Engine::Analog, 12.0));
        assert_eq!((big.scale.root, big.scale.mode), (11, 13));
        // An old song's 24 numbers: no scale, no matrix.
        let old = MeldSettings::from_floats(&MeldSettings::default().to_floats()[..24]);
        assert!(!old.scale.on && old.mods.iter().all(|m| m.source == Source::None));
        assert_eq!(old.osc, MeldSettings::default().osc);
    }

    #[test]
    fn the_scales_arithmetic() {
        let c_major = scale_mask(0);
        assert_eq!(c_major, 0b1010_1011_0101);
        assert_eq!(snap(61.0, 0, c_major), 60.0); // C# to C (the lower of two)
        assert_eq!(snap(61.6, 0, c_major), 62.0);
        assert_eq!(snap(66.0, 0, c_major), 65.0);
        assert_eq!(snap(63.2, 0, c_major), 64.0);
        // A minor's notes are C major's.
        assert_eq!(scale_mask(1) << 9 & 0xfff | scale_mask(1) >> 3, c_major);
        assert!(in_scale(57, 9, scale_mask(1)) && !in_scale(58, 9, scale_mask(1)));
        assert_eq!(scale_step(60, 2, 0, c_major), 64);
        assert_eq!(scale_step(60, 4, 0, c_major), 67);
        assert_eq!(scale_step(60, 7, 0, c_major), 72);
        assert_eq!(scale_step(64, -2, 0, c_major), 60);
        assert_eq!(snap(61.3, 0, 0), 61.3);
        // The chord engine: a triad on D in C major is D minor, on C is C major.
        let scale = Some((0, c_major));
        assert_eq!(chord_notes(0.2, 62, scale), [0, 3, 7, 12]);
        assert_eq!(chord_notes(0.2, 60, scale), [0, 4, 7, 12]);
        // A seventh on G is the dominant seventh.
        assert_eq!(chord_notes(0.3, 67, scale), [0, 4, 7, 10]);
        assert_eq!(chord_notes(0.4, 62, None), [0, 3, 7, 12]);
    }

    #[test]
    fn the_engines_arithmetic() {
        for k in 0..64 {
            let x = k as f32 / 64.0 - 0.3;
            assert!((sin_turns(x) - (std::f32::consts::TAU * x).sin()).abs() < 2e-3, "{x}");
        }
        let a = harmonic_levels(0.5, 0.0);
        assert!((a.iter().sum::<f32>() - 1.0).abs() < 1e-5 && a[0] > a[1] && a[1] > a[2]);
        // The recurrence matches the partials summed one by one.
        for k in 0..50 {
            let p = k as f32 / 50.0;
            let direct: f32 = a
                .iter()
                .enumerate()
                .map(|(h, l)| l * (std::f32::consts::TAU * p * (h + 1) as f32).sin())
                .sum();
            assert!((harmonic(&a, p, 0.001) - direct).abs() < 1e-2, "{p}");
        }
        let odd = harmonic_levels(0.5, 1.0);
        assert_eq!(odd[1], 0.0);
        assert_eq!(fm_ratio(0.0), 0.5);
        assert_eq!(fm_ratio(1.0), 8.0);
        // The analog engine at macro 1 = 0 is a saw, at 1 a pulse of the width asked.
        let dt = 0.001;
        assert!((analog(0.25, dt, 0.0, 0.0) + 0.5).abs() < 1e-6);
        let high = (0..1000)
            .filter(|&i| analog(i as f32 / 1000.0, dt, 1.0, 1.0) > 0.0)
            .count();
        assert!((40..70).contains(&high), "{high}");
        for k in 0..100 {
            let p = k as f32 / 100.0;
            assert!(fold(p, 1.0, 1.0).abs() <= 1.001);
            assert!(phase_dist(p, dt, 0.7, 0.5).abs() <= 1.6);
            for m in [0.0, 0.3, 0.6, 1.0] {
                assert!(shapes(p, dt, m, 0.5).abs() <= 1.01, "{p} {m}");
            }
        }
        // Shapes at macro 1 = 0 is a sine; phase distortion at no bend is a (negated) cosine.
        assert!((shapes(0.25, dt, 0.0, 0.0) - 1.0).abs() < 2e-3);
        assert!((phase_dist(0.0, dt, 0.0, 0.0) + 1.0).abs() < 2e-3);
        assert_eq!(bend_phase(0.25, 0.25), 0.5);
        assert_eq!(formants(0.0, 0.5), (730.0, 1090.0));
        assert_eq!(formants(1.0, 0.5), (300.0, 870.0));
        assert_eq!(modal_ratios(0.0), [1.0, 2.0, 3.0, 4.0]);
        assert_eq!(modal_ratios(1.0)[3], 8.933);
        assert_eq!(crush(0.3, 1.0), 0.5);
        assert!((crush(0.3, 0.0) - 0.3).abs() < 1e-4);
        let r = swarm_ratios(1.0);
        assert!(r[0] < 1.0 && r[3] > 1.0 && (r[3] - (40.0f32 / 1200.0).exp2()).abs() < 1e-6);
        // The matrix sums its slots.
        let mods = [
            Mod {
                source: Source::Velocity,
                target: Target::Cutoff,
                amount: 0.5,
            },
            Mod {
                source: Source::Lfo,
                target: Target::Cutoff,
                amount: -1.0,
            },
            Mod {
                source: Source::Pressure,
                target: Target::None,
                amount: 1.0,
            },
            Mod::default(),
        ];
        let mut src = [0.0; 10];
        src[Source::Velocity as usize] = 1.0;
        src[Source::Lfo as usize] = 0.25;
        src[Source::Pressure as usize] = 1.0;
        let out = modulate(&mods, &src);
        assert_eq!(out[Target::Cutoff as usize], 0.25);
        assert_eq!(out.iter().filter(|&&x| x != 0.0).count(), 1);
    }

    #[test]
    fn every_engine_sounds_at_the_note() {
        let f0 = crate::fx2::note_hz(57.0); // 220 Hz
        assert_eq!(Engine::ALL.len(), 17);
        for e in Engine::ALL {
            // The chord's lowest note is the one played at macro 1's first chord (octaves).
            let s = solo(
                e,
                if e == Engine::Particle { 0.6 } else { 0.2 },
                match e {
                    Engine::Noise | Engine::Particle | Engine::String => 1.0,
                    _ => 0.2,
                },
            );
            let mut m = Meld::new(2);
            m.set(&s);
            let (l, _) = play(&mut m, &[57], 24_000);
            let tail = &l[4800..];
            assert!(tail.iter().all(|x| x.is_finite()), "{e:?}");
            let at = level_at(tail, f0);
            let off = level_at(tail, f0 * 1.37);
            assert!(at > 3.0 * off, "{e:?}: {at} vs {off}");
            assert!(peak(&l) < 1.0, "{e:?}: {}", peak(&l));
        }
    }

    #[test]
    fn every_engine_stays_in_range_across_its_macros() {
        for e in Engine::ALL {
            for (m1, m2) in [(0.0, 0.0), (1.0, 1.0), (0.0, 1.0), (1.0, 0.0), (0.5, 0.5)] {
                let mut m = Meld::new(4);
                m.set(&solo(e, m1, m2));
                let (l, _) = play(&mut m, &[24, 60, 96, 108], 9_600);
                assert!(l.iter().all(|x| x.is_finite()), "{e:?} {m1} {m2}");
                assert!(peak(&l) < 2.0, "{e:?} {m1} {m2}: {}", peak(&l));
            }
        }
    }

    #[test]
    fn the_scale_keeps_the_oscillators_to_its_notes() {
        // C# played in C major with the scale on sounds as C (the lower near note).
        let mut s = solo(Engine::Shapes, 0.0, 0.0);
        s.scale = Scale {
            on: true,
            root: 0,
            mode: 0,
        };
        let mut m = Meld::new(2);
        m.set(&s);
        let (l, _) = play(&mut m, &[61], 24_000);
        let c = level_at(&l[4800..], crate::fx2::note_hz(60.0));
        let cs = level_at(&l[4800..], crate::fx2::note_hz(61.0));
        assert!(c > 5.0 * cs, "{c} vs {cs}");
        // Off, it plays C#.
        s.scale.on = false;
        let mut m = Meld::new(2);
        m.set(&s);
        let (l, _) = play(&mut m, &[61], 24_000);
        let c = level_at(&l[4800..], crate::fx2::note_hz(60.0));
        let cs = level_at(&l[4800..], crate::fx2::note_hz(61.0));
        assert!(cs > 5.0 * c, "{c} vs {cs}");
    }

    #[test]
    fn mpe_pressure_and_slide_move_their_targets_per_note() {
        // Pressure to the level on one note leaves the other alone; slide opens the filter.
        let mut s = solo(Engine::Analog, 0.0, 0.0);
        s.cutoff = 400.0;
        s.mods = [
            Mod {
                source: Source::Pressure,
                target: Target::Amp,
                amount: 1.0,
            },
            Mod {
                source: Source::Slide,
                target: Target::Cutoff,
                amount: 1.0,
            },
            Mod::default(),
            Mod::default(),
        ];
        let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
        let run = |press: Option<u8>, slide: bool| {
            let mut m = Meld::new(4);
            m.set(&s);
            m.note_on(48, 0.8);
            if let Some(p) = press {
                m.control(EventKind::NotePressure, p, 1.0);
            }
            if slide {
                m.control(EventKind::NoteSlide, 48, 1.0);
            }
            let mut l = vec![0.0; 24_000];
            let mut r = vec![0.0; 24_000];
            m.process(&mut l, &mut r);
            l
        };
        let plain = run(None, false);
        let pressed = run(Some(48), false);
        let other = run(Some(50), false);
        assert!(rms(&pressed[4800..]) > 1.8 * rms(&plain[4800..]));
        assert!((rms(&other[4800..]) - rms(&plain[4800..])).abs() < 1e-6);
        let f0 = crate::fx2::note_hz(48.0);
        let bright = |x: &[f32]| level_at(&x[4800..], 8.0 * f0) / level_at(&x[4800..], f0);
        assert!(bright(&run(None, true)) > 4.0 * bright(&plain));
    }

    #[test]
    fn the_filter_and_its_envelope_darken_and_open() {
        let mut s = MeldSettings::default();
        s.osc[1].level = 0.0;
        s.filter_env = 0.0;
        let bright = |cutoff: f32| {
            let mut m = Meld::new(2);
            m.set(&MeldSettings { cutoff, ..s });
            let (l, _) = play(&mut m, &[48], 24_000);
            let f0 = crate::fx2::note_hz(48.0);
            level_at(&l[4800..], 8.0 * f0) / level_at(&l[4800..], f0)
        };
        assert!(bright(8000.0) > 4.0 * bright(300.0));
    }

    #[test]
    fn a_note_at_the_defaults_is_near_the_synths_and_chords_stay_under_full_scale() {
        let mut m = Meld::new(8);
        let (l, r) = play(&mut m, &[60], 24_000);
        let one = peak(&l).max(peak(&r));
        assert!((0.08..0.35).contains(&one), "{one}");
        for chord in [[48u8, 55, 60, 64], [36, 43, 48, 52]] {
            let mut m = Meld::new(8);
            let (l, _) = play(&mut m, &chord, 24_000);
            assert!(peak(&l) < 1.0, "{chord:?}: {}", peak(&l));
        }
        // Released, it ends.
        m.release_all();
        play(&mut m, &[], 48_000);
        assert!(!m.active());
    }
}
