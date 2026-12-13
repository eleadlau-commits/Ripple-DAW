//! Drum Synth: synthesized drum voices (kick, snare, hi-hat, clap, tom, cymbal, perc), each
//! playable on its own as an instrument and as a Drum Rack pad's instrument.
//!
//! Ported from Mutable Instruments Plaits' drum engines (MIT licence, Copyright 2016 Emilie
//! Gillet; github.com/pichenettes/eurorack, `plaits/dsp/drums/`), translated into Rust with the
//! stmlib filters they use (MIT, Copyright 2012 Emilie Gillet; `stmlib/dsp/filter.h`):
//! * [`AnalogKick`]: `analog_bass_drum.h` (the 808 bass drum, "revisited"): a pulse through a
//!   diode into a resonant band pass whose pitch the pulse and its own output bend;
//! * [`SynthKick`]: `synthetic_bass_drum.h` (909-like): a distorted sine with a pitch envelope,
//!   a click and attack noise, through a transistor-like VCA;
//! * [`AnalogSnare`]: `analog_snare_drum.h` (the 808 snare, with three more modes above it);
//! * [`SynthSnare`]: `synthetic_snare_drum.h` (909-like): two coupled oscillators and filtered
//!   noise with a held envelope;
//! * [`HiHat`]: `hi_hat.h`: six square oscillators (808 "metallic noise") or three ring
//!   modulated pairs, band passed, with clocked noise mixed in.
//!
//! DaisySP (MIT, Copyright 2020 Electrosmith) carries ports of the same five engines; we ported
//! from Plaits directly. The clap, the tom's skin noise, the cymbal's long envelope and the
//! cowbell and rim are Ripple's own, built on the same parts from the circuits' published
//! descriptions (the Roland TR-808 service notes' block diagram as described in K. Werner,
//! J. Abel and J. Smith, "A physically-informed, circuit-bendable, digital model of the Roland
//! TR-808 bass drum circuit", DAFx-14, 2014, and Gordon Reid's "Synth Secrets" articles on the
//! 808's clap, cowbell, rimshot and cymbal, Sound On Sound, 2002).
//!
//! Every voice is a fixed-size `Copy` struct, so the instrument's voices are sized when it is
//! made and nothing allocates while it plays.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::KindInfo;
use crate::fx2::Noise;
use crate::instrument::{Instrument, InstrumentInfo};
use crate::SAMPLE_RATE;

mod more;

// ---- In the device registry ([`crate::kinds`]) ----

/// The Drum Synth's code (the page's `rl_instrument_kind` and `rl_synth3` kind).
pub const CODE: u8 = 12;

/// Its parameters' holder's code (what automation, macros and clip envelopes move: its
/// settings' numbers; [`KindInfo::instrument_params`]). The page's `drumSynth` kind code.
pub const PARAMS: u16 = 120;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/drumSynth.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 120,
    key: "drumSynth",
    name: "Drum Synth",
    role: crate::chain::Role::Params,
    about: "Synthesized drums with no samples: nine kinds of drum (kick, snare, rimshot, hi-hat, clap, tom, percussion, cymbal and FX) and 42 models, from classic drum machines to acoustic and physical ones. Tune, Tone and Decay work on every voice; three more knobs change with the model. Velocity, the pitch wheel and MPE play it: a note’s slide brightens it. Put one on each pad of a Drum Rack to build a kit.",
    tags: &["instrument", "drum", "synth", "kick", "snare", "rim", "rimshot", "hihat", "clap", "tom", "cymbal", "perc", "percussion", "fx", "808", "909", "bongo", "timpani", "guiro", "marbles", "laser", "drip"],
    fields: &[
        Field::choice("voice", "Voice", &["kick", "snare", "hihat", "clap", "tom", "cymbal", "perc", "rim", "fx"], 0),
        Field::int("model", "Model", 0.0, 3.0, 0.0),
        Field::linear("tune", "Tune", -36.0, 36.0, 0.0, "st")
            .param("Drum Synth tune"),
        Field::linear("tone", "Tone", 0.0, 1.0, 0.4, "%")
            .param("Drum Synth tone"),
        Field::linear("decay", "Decay", 0.0, 1.0, 0.5, "%")
            .param("Drum Synth decay"),
        Field::linear("a", "Knob A", 0.0, 1.0, 0.6, "%")
            .param("Drum Synth knob A"),
        Field::linear("b", "Knob B", 0.0, 1.0, 0.3, "%")
            .param("Drum Synth knob B"),
        Field::linear("c", "Knob C", 0.0, 1.0, 0.5, "%")
            .param("Drum Synth knob C"),
        Field::linear("velocity", "Velocity", 0.0, 1.0, 0.7, "%")
            .param("Drum Synth velocity"),
        Field::linear("key", "Key track", 0.0, 1.0, 0.0, "%")
            .param("Drum Synth key track"),
        Field::linear("gain", "Volume", -60.0, 12.0, -7.0, "dB")
            .param("Drum Synth volume"),
    ],
    round_trip: Some(|v| DrumSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::instrument_params(
    PARAMS,
    "drumSynthParams",
    CODE,
    DRUM_FLOATS,
)
.manifest(&MANIFEST)
.bench("Drum Synth (analog tom, long decay, a hit every 1/16)", || {
    DrumSettings {
        decay: 1.0,
        ..DrumSettings::for_kind(DrumKind::Tom)
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[InstrumentInfo {
    manifest: Some(&MANIFEST),
    code: CODE,
    name: "drumSynth",
    floats: DRUM_FLOATS,
    // A few hits ringing over each other is all a drum needs.
    make: |m| Box::new(DrumSynth::at_rate(m.voices.clamp(2, 6), m.sample_rate)),
}];

impl Instrument for DrumSynth {
    fn set(&mut self, v: &[f32]) {
        DrumSynth::set(self, &DrumSettings::from_floats(v));
    }
    fn note_on(&mut self, pitch: u8, velocity: f32) {
        DrumSynth::note_on(self, pitch, velocity);
    }
    fn note_off(&mut self, pitch: u8) {
        DrumSynth::note_off(self, pitch);
    }
    fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        DrumSynth::control(self, kind, number, value);
    }
    fn reset_controls(&mut self) {
        self.bend = 0.0;
    }
    fn release_all(&mut self) {
        // Drums ring out when the notes are let go; a choke is a note on another pad.
    }
    fn active(&self) -> bool {
        DrumSynth::active(self)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        DrumSynth::process(self, left, right)
    }
}

const FS: f32 = SAMPLE_RATE as f32;
/// How many numbers [`DrumSettings::from_floats`] reads.
pub const DRUM_FLOATS: usize = 11;
/// Frames rendered at a time into the voice's scratch buffer.
const CHUNK: usize = 64;

// --- stmlib's small parts ---------------------------------------------------------------------

/// `2^(semitones / 12)`.
#[inline]
pub fn semis(x: f32) -> f32 {
    (x * (1.0 / 12.0)).exp2()
}

/// stmlib `OnePole::tan<FREQUENCY_FAST>`: tan(pi f) for f in cycles per sample, fitted for
/// 16 Hz..16 kHz at 48 kHz.
#[inline]
pub fn tan_fast(f: f32) -> f32 {
    use std::f32::consts::PI;
    let a = 3.260e-1 * PI * PI * PI;
    let b = 1.823e-1 * PI * PI * PI * PI * PI;
    let f2 = f * f;
    f * (PI + f2 * (a + b * f2))
}

/// stmlib `OnePole::tan<FREQUENCY_DIRTY>`: good below 8 kHz.
#[inline]
pub fn tan_dirty(f: f32) -> f32 {
    use std::f32::consts::PI;
    let a = 3.736e-1 * PI * PI * PI;
    f * (PI + a * f * f)
}

/// The exact tangent, clipped below Nyquist (stmlib's `FREQUENCY_EXACT`; also stands in for
/// its `FREQUENCY_ACCURATE` series).
#[inline]
pub fn tan_exact(f: f32) -> f32 {
    (std::f32::consts::PI * f.min(0.497)).tan()
}

/// stmlib `SoftLimit`: a rational tanh-like curve, exact enough for |x| < 3.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    x * (27.0 + x * x) / (27.0 + 9.0 * x * x)
}

/// stmlib `SoftClip`.
#[inline]
pub fn soft_clip(x: f32) -> f32 {
    if x < -3.0 {
        -1.0
    } else if x > 3.0 {
        1.0
    } else {
        soft_limit(x)
    }
}

/// stmlib's `ONE_POLE` macro.
#[inline]
fn one_pole(state: &mut f32, input: f32, coefficient: f32) {
    *state += coefficient * (input - *state);
}

/// Zeroes values gone denormal (they are slow) or non-finite.
#[inline]
fn flush(xs: &mut [&mut f32]) {
    for x in xs.iter_mut() {
        if !x.is_finite() || x.abs() < 1e-15 {
            **x = 0.0;
        }
    }
}

/// A sine of a phase in cycles.
#[inline]
fn sine(phase: f32) -> f32 {
    (std::f32::consts::TAU * phase).sin()
}

/// stmlib `Svf`: the trapezoidal (zero-delay feedback) state-variable filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct Svf {
    g: f32,
    r: f32,
    h: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    /// Sets the filter from its `g` (tan(pi f)) and resonance (Q).
    #[inline]
    pub fn set_g_q(&mut self, g: f32, q: f32) {
        self.g = g;
        self.r = 1.0 / q;
        self.h = 1.0 / (1.0 + self.r * g + g * g);
    }

    /// One sample in; low, band and high pass out.
    #[inline]
    pub fn process(&mut self, x: f32) -> (f32, f32, f32) {
        let hp = (x - self.r * self.s1 - self.g * self.s1 - self.s2) * self.h;
        let bp = self.g * hp + self.s1;
        self.s1 = self.g * hp + bp;
        let lp = self.g * bp + self.s2;
        self.s2 = self.g * bp + lp;
        (lp, bp, hp)
    }

    #[inline]
    pub fn bp(&mut self, x: f32) -> f32 {
        self.process(x).1
    }

    #[inline]
    pub fn lp(&mut self, x: f32) -> f32 {
        self.process(x).0
    }

    #[inline]
    pub fn hp(&mut self, x: f32) -> f32 {
        self.process(x).2
    }

    /// Zeroes state that has blown up or gone denormal.
    pub fn tidy(&mut self) {
        for s in [&mut self.s1, &mut self.s2] {
            if !s.is_finite() || s.abs() < 1e-20 {
                *s = 0.0;
            }
        }
    }
}

/// stmlib `OnePole`: the trapezoidal one-pole low/high pass.
#[derive(Debug, Clone, Copy, Default)]
struct OnePole {
    g: f32,
    gi: f32,
    s: f32,
}

impl OnePole {
    #[inline]
    fn set_g(&mut self, g: f32) {
        self.g = g;
        self.gi = 1.0 / (1.0 + g);
    }

    #[inline]
    fn lp(&mut self, x: f32) -> f32 {
        let lp = (self.g * x + self.s) * self.gi;
        self.s = self.g * (x - lp) + lp;
        lp
    }

    #[inline]
    fn hp(&mut self, x: f32) -> f32 {
        x - self.lp(x)
    }
}

/// Plaits' random source: uniform 0..1.
#[inline]
fn uniform(n: &mut Noise) -> f32 {
    0.5 * n.sample() + 0.5
}

/// What a voice is given each block: pitch in cycles per sample, the knobs 0..1 and the
/// accent (how hard it was hit) 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrumParams {
    pub f0: f32,
    pub tone: f32,
    pub decay: f32,
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub accent: f32,
}

// --- Plaits: analog bass drum ---------------------------------------------------------------

/// The 808 bass drum (Plaits `AnalogBassDrum`). `a`: attack FM, `b`: self FM.
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalogKick {
    pulse_remaining: u32,
    fm_pulse_remaining: u32,
    pulse: f32,
    pulse_height: f32,
    pulse_lp: f32,
    fm_pulse_lp: f32,
    retrig_pulse: f32,
    lp_out: f32,
    tone_lp: f32,
    resonator: Svf,
}

#[inline]
fn diode(x: f32) -> f32 {
    if x >= 0.0 {
        x
    } else {
        let x = 2.0 * x;
        0.7 * x / (1.0 + x.abs())
    }
}

impl AnalogKick {
    pub fn trigger(&mut self, accent: f32, fs: f32) {
        self.pulse_remaining = (1.0e-3 * fs) as u32;
        self.fm_pulse_remaining = (6.0e-3 * fs) as u32;
        self.pulse_height = 3.0 + 7.0 * accent;
        self.lp_out = 0.0;
    }

    pub fn render(&mut self, p: &DrumParams, out: &mut [f32], fs: f32) {
        let pulse_decay = 1.0 - 1.0 / (0.2e-3 * fs);
        let pulse_filter = 1.0 / (0.1e-3 * fs);
        let retrig_decay = 1.0 - 1.0 / (0.05 * fs);
        let f0 = p.f0;
        let scale = 0.001 / f0;
        let q = 1500.0 * semis(p.decay * 80.0);
        let tone_f = (4.0 * f0 * semis(p.tone * 108.0)).min(1.0);
        let exciter_leak = 0.08 * (p.tone + 0.25);
        for o in out.iter_mut() {
            let mut pulse;
            if self.pulse_remaining > 0 {
                self.pulse_remaining -= 1;
                pulse = if self.pulse_remaining > 0 {
                    self.pulse_height
                } else {
                    self.pulse_height - 1.0
                };
                self.pulse = pulse;
            } else {
                self.pulse *= pulse_decay;
                pulse = self.pulse;
            }
            one_pole(&mut self.pulse_lp, pulse, pulse_filter);
            pulse = diode((pulse - self.pulse_lp) + pulse * 0.044);

            let mut fm_pulse = 0.0;
            if self.fm_pulse_remaining > 0 {
                self.fm_pulse_remaining -= 1;
                fm_pulse = 1.0;
                self.retrig_pulse = if self.fm_pulse_remaining > 0 {
                    0.0
                } else {
                    -0.8
                };
            } else {
                self.retrig_pulse *= retrig_decay;
            }
            one_pole(&mut self.fm_pulse_lp, fm_pulse, pulse_filter);

            let punch = 0.7 + diode(10.0 * self.lp_out - 1.0);
            let attack_fm = self.fm_pulse_lp * 1.7 * p.a;
            let self_fm = punch * 0.08 * p.b;
            let f = (f0 * (1.0 + attack_fm + self_fm)).clamp(0.0, 0.4);
            self.resonator.set_g_q(tan_dirty(f), 1.0 + q * f);
            let (lp, bp, _) = self
                .resonator
                .process((pulse - self.retrig_pulse * 0.2) * scale);
            self.lp_out = lp;
            one_pole(&mut self.tone_lp, pulse * exciter_leak + bp, tone_f);
            *o = self.tone_lp;
        }
        self.resonator.tidy();
        flush(&mut [
            &mut self.pulse,
            &mut self.pulse_lp,
            &mut self.fm_pulse_lp,
            &mut self.retrig_pulse,
            &mut self.lp_out,
            &mut self.tone_lp,
        ]);
    }
}

// --- Plaits: synthetic bass drum ------------------------------------------------------------

/// The 909-like bass drum (Plaits `SyntheticBassDrum`). `a`: dirt, `b`: FM envelope amount,
/// `c`: FM envelope decay.
#[derive(Debug, Clone, Copy, Default)]
pub struct SynthKick {
    phase: f32,
    phase_noise: f32,
    fm: f32,
    fm_lp: f32,
    body_env: f32,
    body_env_lp: f32,
    transient_env: f32,
    transient_env_lp: f32,
    tone_lp: f32,
    click_lp: f32,
    click_hp: f32,
    click_filter: Svf,
    noise_lp: f32,
    noise_hp: f32,
    body_env_pulse_width: u32,
    fm_pulse_width: u32,
}

impl SynthKick {
    pub fn trigger(&mut self, accent: f32, fs: f32) {
        self.fm = 1.0;
        self.body_env = 0.3 + 0.7 * accent;
        self.transient_env = self.body_env;
        self.body_env_pulse_width = (fs * 0.001) as u32;
        self.fm_pulse_width = (fs * 0.0013) as u32;
        self.click_filter.set_g_q(tan_fast(5000.0 / fs), 2.0);
    }

    #[inline]
    fn distorted_sine(phase: f32, phase_noise: f32, dirtiness: f32) -> f32 {
        let phase = phase + phase_noise * dirtiness;
        let phase = phase - phase.floor();
        let triangle = (if phase < 0.5 { phase } else { 1.0 - phase }) * 4.0 - 1.0;
        let s = 2.0 * triangle / (1.0 + triangle.abs());
        let clean = sine(phase + 0.75);
        s + (1.0 - dirtiness) * (clean - s)
    }

    #[inline]
    fn transistor_vca(s: f32, gain: f32) -> f32 {
        let s = (s - 0.6) * gain;
        3.0 * s / (2.0 + s.abs()) + gain * 0.3
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let decay = p.decay * p.decay;
        let fm_envelope_decay = p.c * p.c;
        let f0 = p.f0;
        let dirtiness = p.a * (1.0 - 8.0 * f0).max(0.0);
        let fm_decay = 1.0 - 1.0 / (0.008 * (1.0 + fm_envelope_decay * 4.0) * fs);
        let body_env_decay = 1.0 - 1.0 / (0.02 * fs) * semis(-decay * 60.0);
        let transient_env_decay = 1.0 - 1.0 / (0.005 * fs);
        let tone_f = (4.0 * f0 * semis(p.tone * 108.0)).min(1.0);
        let transient_level = p.tone;
        for o in out.iter_mut() {
            one_pole(&mut self.phase_noise, uniform(noise) - 0.5, 0.002);
            if self.fm_pulse_width > 0 {
                self.fm_pulse_width -= 1;
                self.phase = 0.25;
            } else {
                self.fm *= fm_decay;
                let fm = 1.0 + p.b * 3.5 * self.fm_lp;
                self.phase += (f0 * fm).min(0.5);
                if self.phase >= 1.0 {
                    self.phase -= 1.0;
                }
            }
            if self.body_env_pulse_width > 0 {
                self.body_env_pulse_width -= 1;
            } else {
                self.body_env *= body_env_decay;
                self.transient_env *= transient_env_decay;
            }
            one_pole(&mut self.body_env_lp, self.body_env, 0.1);
            one_pole(&mut self.transient_env_lp, self.transient_env, 0.1);
            one_pole(&mut self.fm_lp, self.fm, 0.1);

            let body = Self::distorted_sine(self.phase, self.phase_noise, dirtiness);
            // SyntheticBassDrumClick: a slewed step, high passed, low passed.
            let step = if self.body_env_pulse_width > 0 {
                0.0
            } else {
                1.0
            };
            let err = step - self.click_lp;
            self.click_lp += if err > 0.0 { 0.5 } else { 0.1 } * err;
            one_pole(&mut self.click_hp, self.click_lp, 0.04);
            let click = self.click_filter.lp(self.click_lp - self.click_hp);
            // SyntheticBassDrumAttackNoise.
            one_pole(&mut self.noise_lp, uniform(noise), 0.05);
            one_pole(&mut self.noise_hp, self.noise_lp, 0.005);
            let transient = click + (self.noise_lp - self.noise_hp);

            let mut mix = -Self::transistor_vca(body, self.body_env_lp);
            mix -= transient * self.transient_env_lp * transient_level;
            one_pole(&mut self.tone_lp, mix, tone_f);
            *o = self.tone_lp;
        }
        self.click_filter.tidy();
        flush(&mut [
            &mut self.fm,
            &mut self.fm_lp,
            &mut self.body_env,
            &mut self.body_env_lp,
            &mut self.transient_env,
            &mut self.transient_env_lp,
            &mut self.tone_lp,
            &mut self.click_hp,
        ]);
    }
}

// --- Plaits: analog snare drum --------------------------------------------------------------

const SNARE_MODES: usize = 5;

/// The 808 snare (Plaits `AnalogSnareDrum`). `a`: snappy (noise against shell).
#[derive(Debug, Clone, Copy, Default)]
pub struct AnalogSnare {
    pulse_remaining: u32,
    pulse: f32,
    pulse_height: f32,
    pulse_lp: f32,
    noise_envelope: f32,
    resonator: [Svf; SNARE_MODES],
    noise_filter: Svf,
}

impl AnalogSnare {
    pub fn trigger(&mut self, accent: f32, fs: f32) {
        self.pulse_remaining = (1.0e-3 * fs) as u32;
        self.pulse_height = 3.0 + 7.0 * accent;
        self.noise_envelope = 2.0;
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        const MODE_FREQUENCIES: [f32; SNARE_MODES] = [1.00, 2.00, 3.18, 4.16, 5.62];
        let decay = p.decay;
        let decay_xt = decay * (1.0 + decay * (decay - 1.0));
        let pulse_decay = 1.0 - 1.0 / (0.1e-3 * fs);
        let q = 2000.0 * semis(decay_xt * 84.0);
        let mut snappy = p.a;
        let noise_envelope_decay = 1.0 - 0.0017 * semis(-decay * (50.0 + snappy * 10.0));
        let exciter_leak = snappy * (2.0 - snappy) * 0.1;
        snappy = (snappy * 1.1 - 0.05).clamp(0.0, 1.0);
        let f0 = p.f0;
        for (i, r) in self.resonator.iter_mut().enumerate() {
            let f = (f0 * MODE_FREQUENCIES[i]).min(0.499);
            r.set_g_q(tan_fast(f), 1.0 + f * if i == 0 { q } else { q * 0.25 });
        }
        let mut gain = [0.0f32; SNARE_MODES];
        let mut tone = p.tone;
        if tone < 0.666_667 {
            // 808-style (two modes).
            tone *= 1.5;
            gain[0] = 1.5 + (1.0 - tone) * (1.0 - tone) * 4.5;
            gain[1] = 2.0 * tone + 0.15;
        } else {
            // "What the 808 could have been if there were extra modes!"
            tone = (tone - 0.666_667) * 3.0;
            gain[0] = 1.5 - tone * 0.5;
            gain[1] = 2.15 - tone * 0.7;
            for g in gain.iter_mut().skip(2) {
                *g = tone;
                tone *= tone;
            }
        }
        let f_noise = (f0 * 16.0).clamp(0.0, 0.499);
        self.noise_filter
            .set_g_q(tan_fast(f_noise), 1.0 + f_noise * 1.5);
        for o in out.iter_mut() {
            let pulse;
            if self.pulse_remaining > 0 {
                self.pulse_remaining -= 1;
                pulse = if self.pulse_remaining > 0 {
                    self.pulse_height
                } else {
                    self.pulse_height - 1.0
                };
                self.pulse = pulse;
            } else {
                self.pulse *= pulse_decay;
                pulse = self.pulse;
            }
            one_pole(&mut self.pulse_lp, pulse, 0.75);
            let mut shell = 0.0;
            for (i, r) in self.resonator.iter_mut().enumerate() {
                let excitation = if i == 0 {
                    (pulse - self.pulse_lp) + 0.006 * pulse
                } else {
                    0.026 * pulse
                };
                shell += gain[i] * (r.bp(excitation) + excitation * exciter_leak);
            }
            let shell = soft_clip(shell);
            let mut n = (2.0 * uniform(noise) - 1.0).max(0.0);
            self.noise_envelope *= noise_envelope_decay;
            n *= self.noise_envelope * snappy * 2.0;
            let n = self.noise_filter.bp(n);
            *o = n + shell * (1.0 - snappy);
        }
        for r in self.resonator.iter_mut() {
            r.tidy();
        }
        self.noise_filter.tidy();
        flush(&mut [
            &mut self.pulse,
            &mut self.pulse_lp,
            &mut self.noise_envelope,
        ]);
    }
}

// --- Plaits: synthetic snare drum -----------------------------------------------------------

/// The 909-like snare (Plaits `SyntheticSnareDrum`). `a`: snappy, `b`: FM amount.
#[derive(Debug, Clone, Copy, Default)]
pub struct SynthSnare {
    phase: [f32; 2],
    drum_amplitude: f32,
    snare_amplitude: f32,
    fm: f32,
    hold_counter: u32,
    toggle: bool,
    drum_lp: OnePole,
    snare_hp: OnePole,
    snare_lp: Svf,
}

impl SynthSnare {
    pub fn trigger(&mut self, accent: f32, decay: f32, fs: f32) {
        self.drum_amplitude = 0.3 + 0.7 * accent;
        self.snare_amplitude = self.drum_amplitude;
        self.fm = 1.0;
        self.phase = [0.0; 2];
        self.hold_counter = ((0.04 + decay * 0.03) * fs) as u32;
    }

    #[inline]
    fn distorted_sine(phase: f32) -> f32 {
        let triangle = (if phase < 0.5 { phase } else { 1.0 - phase }) * 4.0 - 1.3;
        2.0 * triangle / (1.0 + triangle.abs())
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let decay = p.decay;
        let decay_xt = decay * (1.0 + decay * (decay - 1.0));
        let fm_amount = p.b * p.b;
        let snappy_in = p.a;
        let drum_decay =
            1.0 - 1.0 / (0.015 * fs) * semis(-decay_xt * 72.0 - fm_amount * 12.0 + snappy_in * 7.0);
        let snare_decay = 1.0 - 1.0 / (0.01 * fs) * semis(-decay * 60.0 - snappy_in * 7.0);
        let fm_decay = 1.0 - 1.0 / (0.007 * fs);
        let snappy = (snappy_in * 1.1 - 0.05).clamp(0.0, 1.0);
        let drum_level = (1.0 - snappy).sqrt();
        let snare_level = snappy.sqrt();
        let f0 = p.f0;
        let snare_f_min = (10.0 * f0).min(0.5);
        let snare_f_max = (35.0 * f0).min(0.5);
        self.snare_hp.set_g(tan_fast(snare_f_min));
        self.snare_lp
            .set_g_q(tan_fast(snare_f_max), 0.5 + 2.0 * snappy);
        self.drum_lp.set_g(tan_fast(3.0 * f0));
        let mut reset_noise_amount = ((0.125 - f0) * 8.0).clamp(0.0, 1.0);
        reset_noise_amount *= reset_noise_amount;
        reset_noise_amount *= fm_amount;
        for o in out.iter_mut() {
            // The drum's envelope has a very long tail (it decays every other sample once
            // quiet); the snare's has a hold stage of 40 to 70 ms.
            self.toggle = !self.toggle;
            if self.drum_amplitude > 0.03 || self.toggle {
                self.drum_amplitude *= drum_decay;
            }
            if self.hold_counter > 0 {
                self.hold_counter -= 1;
            } else {
                self.snare_amplitude *= snare_decay;
            }
            self.fm *= fm_decay;
            // The 909's oscillators reset each other a little (intermodulation).
            let mut reset_noise = 0.0;
            reset_noise += if self.phase[0] > 0.5 { -1.0 } else { 1.0 };
            reset_noise += if self.phase[1] > 0.5 { -1.0 } else { 1.0 };
            reset_noise *= reset_noise_amount * 0.025;
            let f = f0 * (1.0 + fm_amount * (4.0 * self.fm));
            self.phase[0] += f;
            self.phase[1] += f * 1.47;
            for ph in self.phase.iter_mut() {
                if reset_noise_amount > 0.1 {
                    if *ph >= 1.0 + reset_noise {
                        *ph = 1.0 - *ph;
                    }
                } else if *ph >= 1.0 {
                    *ph -= 1.0;
                }
            }
            let mut drum = -0.1;
            drum += Self::distorted_sine(self.phase[0]) * 0.60;
            drum += Self::distorted_sine(self.phase[1]) * 0.25;
            drum *= self.drum_amplitude * drum_level;
            let drum = self.drum_lp.lp(drum);
            let n = uniform(noise);
            let snare = self.snare_lp.lp(n);
            let snare = self.snare_hp.hp(snare);
            let snare = (snare + 0.1) * (self.snare_amplitude + self.fm) * snare_level;
            *o = snare + drum;
        }
        self.snare_lp.tidy();
        flush(&mut [
            &mut self.drum_amplitude,
            &mut self.snare_amplitude,
            &mut self.fm,
            &mut self.drum_lp.s,
            &mut self.snare_hp.s,
        ]);
    }
}

// --- Plaits: hi-hat -------------------------------------------------------------------------

/// A band-limited square or saw (polyBLEP; Välimäki and Huovilainen 2007), standing
/// in for Plaits' `Oscillator` in the ring-modulated noise.
#[inline]
fn blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        x + x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + x + x + 1.0
    } else {
        0.0
    }
}

/// The hi-hat (Plaits `HiHat`). Model 0: six square oscillators (the 808's), resonant colour,
/// swing VCA, one-stage envelope. Model 1: three ring-modulated square/saw pairs, linear VCA,
/// two-stage envelope. `a`: noisiness. The cymbal uses it with a longer envelope.
#[derive(Debug, Clone, Copy, Default)]
pub struct HiHat {
    envelope: f32,
    noise_clock: f32,
    noise_sample: f32,
    phase: [u32; 6],
    ring_phase: [f32; 6],
    coloration: Svf,
    hpf: Svf,
}

impl HiHat {
    pub fn trigger(&mut self, accent: f32, decay: f32) {
        self.envelope = (1.5 + 0.5 * (1.0 - decay)) * (0.3 + 0.7 * accent);
    }

    /// `long`: the cymbal's envelope (up to about 4 s) instead of the hat's.
    pub fn render(
        &mut self,
        p: &DrumParams,
        model: u8,
        long: bool,
        noise: &mut Noise,
        out: &mut [f32], fs: f32,
    ) {
        let ring = model == 1;
        let decay = p.decay;
        let (envelope_decay, cut_decay) = if long {
            (
                1.0 - 0.0008 * semis(-decay * 84.0),
                1.0 - 0.0006 * semis(-decay * 48.0),
            )
        } else {
            (
                1.0 - 0.003 * semis(-decay * 84.0),
                1.0 - 0.0025 * semis(-decay * 36.0),
            )
        };
        let f0 = 2.0 * p.f0;
        let cutoff = (150.0 / fs * semis(p.tone * 72.0)).clamp(0.0, 16000.0 / fs);
        self.coloration.set_g_q(
            tan_exact(cutoff),
            if ring { 1.0 } else { 3.0 + 3.0 * p.tone },
        );
        self.hpf.set_g_q(tan_exact(cutoff), 0.5);
        let noisiness = p.a * p.a;
        let noise_f = (p.f0 * (16.0 + 16.0 * (1.0 - noisiness))).clamp(0.0, 0.5);

        // Square noise: increments for six oscillators (nominally 414 Hz and up).
        const RATIOS: [f32; 6] = [1.0, 1.304, 1.466, 1.787, 1.932, 2.536];
        let mut inc = [0u32; 6];
        for (k, i) in inc.iter_mut().enumerate() {
            *i = ((f0 * RATIOS[k]).min(0.499) * 4_294_967_296.0) as u32;
        }
        // Ring-modulated noise: three pairs, square times saw.
        let ratio = f0 / (0.01 + f0);
        let rf = [
            200.0 / fs * ratio,
            7530.0 / fs * ratio,
            510.0 / fs * ratio,
            8075.0 / fs * ratio,
            730.0 / fs * ratio,
            10500.0 / fs * ratio,
        ];
        for o in out.iter_mut() {
            let mut x = if ring {
                let mut sum = 0.0;
                for pair in 0..3 {
                    let (a, b) = (2 * pair, 2 * pair + 1);
                    let (da, db) = (rf[a], rf[b]);
                    self.ring_phase[a] += da;
                    if self.ring_phase[a] >= 1.0 {
                        self.ring_phase[a] -= 1.0;
                    }
                    self.ring_phase[b] += db;
                    if self.ring_phase[b] >= 1.0 {
                        self.ring_phase[b] -= 1.0;
                    }
                    let t = self.ring_phase[a];
                    let mut sq = if t < 0.5 { 1.0 } else { -1.0 };
                    sq += blep(t, da);
                    let t2 = (t + 0.5).fract();
                    sq -= blep(t2, da);
                    let s = self.ring_phase[b];
                    let saw = 2.0 * s - 1.0 - blep(s, db);
                    sum += 0.5 * sq * 0.5 * saw;
                }
                sum
            } else {
                let mut n = 0u32;
                for (ph, i) in self.phase.iter_mut().zip(inc.iter()) {
                    *ph = ph.wrapping_add(*i);
                    n += *ph >> 31;
                }
                0.33 * n as f32 - 1.0
            };
            x = self.coloration.bp(x);
            // Clocked noise mixed in (not the 808's; Plaits adds it for variety).
            self.noise_clock += noise_f;
            if self.noise_clock >= 1.0 {
                self.noise_clock -= 1.0;
                self.noise_sample = uniform(noise) - 0.5;
            }
            x += noisiness * (self.noise_sample - x);
            let two_stage = ring;
            self.envelope *= if self.envelope > 0.5 || !two_stage {
                envelope_decay
            } else {
                cut_decay
            };
            x = if ring {
                x * self.envelope
            } else {
                // SwingVCA.
                let s = x * if x > 0.0 { 4.0 } else { 0.1 };
                let s = s / (1.0 + s.abs());
                (s + 0.1) * self.envelope
            };
            *o = self.hpf.hp(x);
        }
        self.coloration.tidy();
        self.hpf.tidy();
        flush(&mut [&mut self.envelope]);
    }
}

// --- Ripple's own: clap, cowbell, rim ---------------------------------------------------------

/// The hand clap: band-passed noise, struck as a few quick bursts (each a sharp attack and a
/// fast decay) and then a longer tail, as the 808's clap circuit does. `tone`: the band's
/// centre, `decay`: the tail, `a`: spread (burst spacing), `b`: the tail's level, `c`: how
/// many bursts (1 to 6).
#[derive(Debug, Clone, Copy, Default)]
pub struct Clap {
    t: u32,
    accent: f32,
    tail: f32,
    band: Svf,
    hp: Svf,
}

impl Clap {
    pub fn trigger(&mut self, accent: f32) {
        self.t = 0;
        self.accent = 0.3 + 0.7 * accent;
        self.tail = self.accent;
    }

    /// Model 0 is the 808's (a darker, ringing band); model 1 brighter and wider, 909-like.
    pub fn render(&mut self, p: &DrumParams, model: u8, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let (lift, q) = if model == 0 { (1.0, 2.5) } else { (1.6, 1.2) };
        let centre = (lift * p.f0 * semis((p.tone - 0.5) * 36.0)).clamp(100.0 / fs, 0.45);
        self.band.set_g_q(tan_fast(centre), q);
        self.hp.set_g_q(tan_fast(300.0 / fs), 0.7);
        let gap = ((0.004 + 0.016 * p.a) * fs) as u32;
        let bursts = 1 + (p.c * 5.0).round() as u32;
        let burst_decay = 1.0 - 1.0 / (0.003 * fs);
        let tail_decay = 1.0 - 1.0 / ((0.03 + 0.6 * p.decay * p.decay) * fs);
        let tail_level = 0.2 + 0.8 * p.b;
        let tail_start = gap * bursts;
        for o in out.iter_mut() {
            let t = self.t;
            self.t = self.t.saturating_add(1);
            let env = if t < tail_start {
                // Inside a burst: exp decay from its start.
                let k = t % gap.max(1);
                burst_decay.powi(k as i32) * self.accent
            } else {
                self.tail *= tail_decay;
                self.tail * tail_level
            };
            let n = noise.sample();
            let x = self.band.bp(n) * env * 2.0;
            *o = self.hp.hp(x);
        }
        self.band.tidy();
        self.hp.tidy();
        flush(&mut [&mut self.tail]);
    }
}

/// The cowbell (model 0: two detuned squares through a band pass with the 808's two-stage
/// envelope) and the rim shot (model 1: two pinged resonators, high passed and overdriven).
/// `a`: (cowbell) the second square's ratio / (rim) the upper mode's level.
#[derive(Debug, Clone, Copy, Default)]
pub struct Perc {
    phase: [f32; 2],
    envelope: f32,
    ping: f32,
    band: Svf,
    modes: [Svf; 2],
    hp: Svf,
}

impl Perc {
    pub fn trigger(&mut self, accent: f32) {
        self.envelope = 0.3 + 0.7 * accent;
        self.ping = self.envelope;
        self.phase = [0.0; 2];
    }

    pub fn render(&mut self, p: &DrumParams, model: u8, out: &mut [f32], fs: f32) {
        let f0 = p.f0;
        if model == 0 {
            // 540 and 800 Hz in the 808: a ratio of 1.48.
            let ratio = 1.3 + 0.36 * p.a;
            let d = [f0.min(0.45), (f0 * ratio).min(0.45)];
            let centre = (f0 * 2.0 * semis((p.tone - 0.5) * 24.0)).clamp(0.001, 0.45);
            self.band.set_g_q(tan_fast(centre), 1.5 + 2.0 * p.b);
            let fast = 1.0 - 1.0 / (0.012 * fs);
            let slow = 1.0 - 1.0 / ((0.05 + 0.6 * p.decay * p.decay) * fs);
            for o in out.iter_mut() {
                let mut x = 0.0;
                for (ph, dt) in self.phase.iter_mut().zip(d) {
                    *ph += dt;
                    if *ph >= 1.0 {
                        *ph -= 1.0;
                    }
                    let mut sq = if *ph < 0.5 { 1.0 } else { -1.0 };
                    sq += blep(*ph, dt);
                    sq -= blep((*ph + 0.5).fract(), dt);
                    x += 0.5 * sq;
                }
                self.envelope *= if self.envelope > 0.25 { fast } else { slow };
                *o = self.band.bp(x) * self.envelope;
            }
            self.band.tidy();
            flush(&mut [&mut self.envelope]);
        } else {
            let f = [f0.min(0.45), (f0 * 3.66).min(0.45)];
            let q = 4.0 + 60.0 * p.decay;
            for (k, m) in self.modes.iter_mut().enumerate() {
                m.set_g_q(tan_fast(f[k]), q * if k == 0 { 1.0 } else { 0.7 });
            }
            self.hp.set_g_q(
                tan_fast((f0 * semis((p.tone - 0.5) * 24.0)).clamp(0.001, 0.45)),
                0.7,
            );
            let ping_decay = 1.0 - 1.0 / (0.0005 * fs);
            let drive = 1.0 + 4.0 * p.b;
            for o in out.iter_mut() {
                let x = self.ping;
                self.ping *= ping_decay;
                let y = self.modes[0].bp(x) + (0.3 + 0.7 * p.a) * self.modes[1].bp(x);
                *o = soft_clip(self.hp.hp(y) * drive) / drive.sqrt();
            }
            for m in self.modes.iter_mut() {
                m.tidy();
            }
            self.hp.tidy();
            flush(&mut [&mut self.ping]);
        }
    }
}

// --- Ripple's own, M22: more models ---------------------------------------------------------
//
// Built from the same parts, after the voices Live 12 Suite's DS devices describe in public
// (an FM kick, a noise snare, a noise hat, a modal tom, an FM cymbal, the clave, conga, shaker,
// clang and zap): the arithmetic is Ripple's own. The membrane's mode ratios are the ideal
// circular membrane's (P. M. Morse, "Vibration and Sound", 1948); the cymbal's are the 808's
// metallic oscillator ratios that [`HiHat`] uses.

/// A decay a frame that falls 60 dB in `seconds`.
#[inline]
pub fn decay_per_frame(seconds: f32) -> f32 {
    decay_per_frame_at(seconds, FS)
}

/// [`decay_per_frame`] at the sample rate `fs`.
#[inline]
pub fn decay_per_frame_at(seconds: f32, fs: f32) -> f32 {
    (-6.9 / (seconds.max(1e-4) * fs)).exp()
}

/// The FM kick: a sine with a falling pitch, phase-modulated by a second at a ratio (`a`, 0.5 to
/// 4) and depth (`b`) that fall away faster, with a click at the start (`tone`). `c`: how far the
/// pitch falls from (up to four octaves above).
#[derive(Debug, Clone, Copy, Default)]
pub struct FmKick {
    phase: f32,
    mod_phase: f32,
    amp: f32,
    pitch: f32,
    index: f32,
    t: u32,
}

impl FmKick {
    pub fn trigger(&mut self, accent: f32) {
        *self = FmKick {
            amp: 0.4 + 0.6 * accent,
            pitch: 1.0,
            index: 1.0,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let amp_d = decay_per_frame_at(0.08 + 1.6 * p.decay * p.decay, fs);
        let pitch_d = decay_per_frame_at(0.03 + 0.05 * (1.0 - p.c), fs);
        let index_d = decay_per_frame_at(0.05 + 0.2 * p.decay, fs);
        let ratio = 0.5 + 3.5 * p.a;
        let depth = 3.0 * p.b;
        let reach = 4.0 * p.c;
        let click = (0.002 * fs) as u32;
        for o in out.iter_mut() {
            let f = (p.f0 * (reach * self.pitch).exp2()).min(0.45);
            let m = sine(self.mod_phase) * depth * self.index;
            let mut y = sine(self.phase + 0.16 * m) * self.amp;
            if self.t < click {
                y += p.tone * 0.5 * noise.sample() * self.amp;
            }
            self.t = self.t.saturating_add(1);
            self.phase = (self.phase + f).fract();
            self.mod_phase = (self.mod_phase + (f * ratio).min(0.45)).fract();
            self.amp *= amp_d;
            self.pitch *= pitch_d;
            self.index *= index_d;
            *o = y;
        }
        flush(&mut [&mut self.amp, &mut self.pitch, &mut self.index]);
    }
}

/// The noise snare: a body (a sine at the pitch, dropping a little) under noise through a band
/// pass the tone sets (1 to 8 kHz). `a`: the noise ("snappy"), `b`: the body's level.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoiseSnare {
    phase: f32,
    body: f32,
    snap: f32,
    drop: f32,
    band: Svf,
}

impl NoiseSnare {
    pub fn trigger(&mut self, accent: f32) {
        let a = 0.4 + 0.6 * accent;
        *self = NoiseSnare {
            body: a,
            snap: a,
            drop: 1.0,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let body_d = decay_per_frame_at(0.04 + 0.3 * p.decay, fs);
        let snap_d = decay_per_frame_at(0.06 + 0.6 * p.decay, fs);
        let drop_d = decay_per_frame_at(0.02, fs);
        let centre = (1000.0 * 8f32.powf(p.tone) / fs).min(0.45);
        self.band.set_g_q(tan_fast(centre), 0.8);
        for o in out.iter_mut() {
            let f = (p.f0 * (1.0 + 0.5 * self.drop)).min(0.45);
            let body = sine(self.phase) * self.body * (0.2 + 0.8 * p.b);
            let n = self.band.bp(noise.sample()) * self.snap * (0.2 + 1.2 * p.a);
            self.phase = (self.phase + f).fract();
            self.body *= body_d;
            self.snap *= snap_d;
            self.drop *= drop_d;
            *o = body + n;
        }
        self.band.tidy();
        flush(&mut [&mut self.body, &mut self.snap, &mut self.drop]);
    }
}

/// The noise hat: white noise high passed where the tone sets it (3 to 12 kHz) and rung by a
/// band pass (`a`), with a decay as short as a closed hat's or as long as an open one's.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoiseHat {
    env: f32,
    hp: Svf,
    band: Svf,
}

impl NoiseHat {
    pub fn trigger(&mut self, accent: f32) {
        *self = NoiseHat {
            env: 0.4 + 0.6 * accent,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let d = decay_per_frame_at(0.02 + 1.2 * p.decay * p.decay, fs);
        let f = (3000.0 * 4f32.powf(p.tone) / fs).min(0.45);
        self.hp.set_g_q(tan_fast(f), 0.7);
        self.band.set_g_q(tan_fast((f * 1.3).min(0.45)), 1.0 + 12.0 * p.a);
        for o in out.iter_mut() {
            let x = self.hp.hp(noise.sample());
            let rung = self.band.bp(x) / (1.0 + 3.0 * p.a);
            *o = (x + p.a * (rung - x)) * self.env;
            self.env *= d;
        }
        self.hp.tidy();
        self.band.tidy();
        flush(&mut [&mut self.env]);
    }
}

/// The modal tom: four band passes at an ideal membrane's first modes, struck by a short burst
/// and bent down from a little above (`a`); the decay sets how long they ring.
#[derive(Debug, Clone, Copy, Default)]
pub struct ModalTom {
    modes: [Svf; 4],
    strike: u32,
    bend: f32,
    accent: f32,
}

/// An ideal membrane's first four modes over its fundamental (Bessel zeros j01, j11, j21, j02).
pub const MEMBRANE: [f32; 4] = [1.0, 1.594, 2.136, 2.296];

impl ModalTom {
    pub fn trigger(&mut self, accent: f32, fs: f32) {
        *self = ModalTom {
            strike: (0.0015 * fs) as u32,
            bend: 1.0,
            accent: 0.4 + 0.6 * accent,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let f = p.f0 * (0.6 * p.a * self.bend).exp2();
        let q = 20.0 + 380.0 * p.decay * p.decay;
        let levels = [1.0, 0.6 * p.tone + 0.1, 0.45 * p.tone, 0.3 * p.tone];
        for (k, m) in self.modes.iter_mut().enumerate() {
            m.set_g_q(tan_fast((f * MEMBRANE[k]).min(0.45)), q);
        }
        self.bend *= decay_per_frame_at(0.04, fs).powi(out.len() as i32);
        for o in out.iter_mut() {
            let x = if self.strike > 0 {
                self.strike -= 1;
                noise.sample() * self.accent
            } else {
                0.0
            };
            let mut y = 0.0;
            for (m, l) in self.modes.iter_mut().zip(levels) {
                y += m.bp(x) * l;
            }
            *o = 0.5 * y;
        }
        for m in self.modes.iter_mut() {
            m.tidy();
        }
        flush(&mut [&mut self.bend]);
    }
}

/// The FM cymbal: six sines at the 808's metallic ratios, each phase-modulated by the next, high
/// passed where the tone sets it, with white noise (`a`) and a long decay.
#[derive(Debug, Clone, Copy, Default)]
pub struct FmCymbal {
    phase: [f32; 6],
    env: f32,
    hp: Svf,
}

impl FmCymbal {
    pub fn trigger(&mut self, accent: f32) {
        *self = FmCymbal {
            env: 0.4 + 0.6 * accent,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
        const RATIOS: [f32; 6] = [1.0, 1.304, 1.466, 1.787, 1.932, 2.536];
        let d = decay_per_frame_at(0.15 + 4.0 * p.decay * p.decay, fs);
        self.hp.set_g_q(
            tan_fast((2000.0 * 5f32.powf(p.tone) / fs).min(0.45)),
            0.7,
        );
        let mut inc = [0.0; 6];
        for (k, i) in inc.iter_mut().enumerate() {
            *i = (p.f0 * RATIOS[k]).min(0.45);
        }
        for o in out.iter_mut() {
            let mut y = 0.0;
            for k in 0..6 {
                let m = sine(self.phase[(k + 1) % 6]);
                y += sine(self.phase[k] + 0.35 * m);
            }
            for (ph, i) in self.phase.iter_mut().zip(inc) {
                *ph = (*ph + i).fract();
            }
            let x = y / 6.0 + p.a * (noise.sample() - y / 6.0);
            *o = self.hp.hp(x) * self.env;
            self.env *= d;
        }
        self.hp.tidy();
        flush(&mut [&mut self.env]);
    }
}

/// The percussion models after the cowbell and the rim: the clave (a ping through one sharp band
/// pass), the conga (a band pass bent down, with a slap of noise `b`), the shaker (noise with an
/// attack `a`, grainy `b`), the clang (two squares ring-modulated at a ratio `a` through a band
/// pass rung by `b`) and the zap (a sine swept down `a` octaves at a speed `b`).
#[derive(Debug, Clone, Copy, Default)]
pub struct PercMore {
    phase: [f32; 2],
    env: f32,
    rise: f32,
    sweep: f32,
    t: u32,
    band: Svf,
    hp: Svf,
}

impl PercMore {
    pub fn trigger(&mut self, accent: f32) {
        *self = PercMore {
            env: 0.4 + 0.6 * accent,
            sweep: 1.0,
            ..Default::default()
        };
    }

    pub fn render(&mut self, p: &DrumParams, model: u8, noise: &mut Noise, out: &mut [f32], fs: f32) {
        let f0 = p.f0;
        match model {
            // The clave.
            2 => {
                self.band
                    .set_g_q(tan_fast(f0.min(0.45)), 15.0 + 120.0 * p.decay);
                let ping = (0.0003 * fs) as u32;
                for o in out.iter_mut() {
                    let x = if self.t < ping { self.env } else { 0.0 };
                    self.t = self.t.saturating_add(1);
                    *o = self.band.bp(x) * (0.3 + 0.7 * p.tone);
                }
            }
            // The conga.
            3 => {
                let f = f0 * (0.5 * p.a * self.sweep).exp2();
                self.band
                    .set_g_q(tan_fast(f.min(0.45)), 10.0 + 60.0 * p.decay);
                self.sweep *= decay_per_frame_at(0.03, fs).powi(out.len() as i32);
                let ping = (0.0008 * fs) as u32;
                let slap_d = decay_per_frame_at(0.015, fs);
                if self.t == 0 {
                    self.rise = self.env;
                }
                for o in out.iter_mut() {
                    let x = if self.t < ping { self.env } else { 0.0 };
                    self.t = self.t.saturating_add(1);
                    let slap = noise.sample() * self.rise * p.b;
                    self.rise *= slap_d;
                    *o = 0.5 * self.band.bp(x) + 0.5 * slap;
                }
            }
            // The shaker.
            4 => {
                let attack = ((0.001 + 0.04 * p.a) * fs).max(1.0);
                let d = decay_per_frame_at(0.02 + 0.3 * p.decay, fs);
                self.band.set_g_q(
                    tan_fast((f0 * 2f32.powf(2.0 * p.tone - 1.0)).min(0.45)),
                    1.5,
                );
                for o in out.iter_mut() {
                    let level = if (self.t as f32) < attack {
                        self.t as f32 / attack
                    } else {
                        self.env *= d;
                        1.0
                    };
                    self.t = self.t.saturating_add(1);
                    let n = noise.sample();
                    // Grainy: only the larger noise values pass.
                    let g = if n.abs() > 0.9 * p.b { n } else { 0.0 };
                    *o = self.band.bp(g) * level * self.env * 1.5;
                }
            }
            // The clang.
            5 => {
                let ratio = 1.48 + 1.5 * p.a;
                let d = [f0.min(0.45), (f0 * ratio).min(0.45)];
                self.band
                    .set_g_q(tan_fast((2.0 * f0).min(0.45)), 1.0 + 10.0 * p.b);
                self.hp.set_g_q(tan_fast((f0 * 0.7).min(0.45)), 0.7);
                let env_d = decay_per_frame_at(0.05 + 1.5 * p.decay * p.decay, fs);
                for o in out.iter_mut() {
                    let mut sq = [0.0; 2];
                    for k in 0..2 {
                        let ph = &mut self.phase[k];
                        *ph += d[k];
                        if *ph >= 1.0 {
                            *ph -= 1.0;
                        }
                        let mut s = if *ph < 0.5 { 1.0 } else { -1.0 };
                        s += blep(*ph, d[k]);
                        s -= blep((*ph + 0.5).fract(), d[k]);
                        sq[k] = s;
                    }
                    let x = sq[0] * sq[1] * (0.5 + 0.5 * p.tone) + (1.0 - p.tone) * 0.5 * sq[0];
                    *o = self.hp.hp(self.band.bp(x) / (1.0 + 0.3 * p.b)) * self.env;
                    self.env *= env_d;
                }
            }
            // The zap.
            _ => {
                let env_d = decay_per_frame_at(0.05 + 0.8 * p.decay, fs);
                let sweep_d = decay_per_frame_at(0.005 + 0.15 * p.b, fs);
                let reach = 1.0 + 5.0 * p.a;
                for o in out.iter_mut() {
                    let f = (f0 * (reach * self.sweep).exp2()).min(0.45);
                    self.phase[0] = (self.phase[0] + f).fract();
                    let s = sine(self.phase[0]);
                    *o = (s + p.tone * (soft_clip(3.0 * s) - s)) * self.env;
                    self.env *= env_d;
                    self.sweep *= sweep_d;
                }
            }
        }
        self.band.tidy();
        self.hp.tidy();
        flush(&mut [&mut self.env, &mut self.rise, &mut self.sweep]);
    }
}

// --- The instrument -------------------------------------------------------------------------

/// The drum voices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DrumKind {
    #[default]
    Kick,
    Snare,
    HiHat,
    Clap,
    Tom,
    Cymbal,
    Perc,
    /// M25: Live 13's nine sound types (saved after the first seven).
    Rim,
    Fx,
}

impl DrumKind {
    pub const ALL: [DrumKind; 9] = [
        DrumKind::Kick,
        DrumKind::Snare,
        DrumKind::HiHat,
        DrumKind::Clap,
        DrumKind::Tom,
        DrumKind::Cymbal,
        DrumKind::Perc,
        DrumKind::Rim,
        DrumKind::Fx,
    ];

    pub fn from_index(i: usize) -> DrumKind {
        DrumKind::ALL.get(i).copied().unwrap_or_default()
    }

    /// How many models the voice has (the page's `DRUM_MODELS`). Songs keep a model's index, so
    /// new ones go at the end.
    pub fn models(self) -> u8 {
        match self {
            DrumKind::Kick | DrumKind::Clap | DrumKind::Cymbal => 4,
            DrumKind::Snare | DrumKind::HiHat | DrumKind::Fx => 5,
            DrumKind::Tom => 3,
            DrumKind::Perc => 10,
            DrumKind::Rim => 2,
        }
    }

    /// Every voice and model: the engines.
    pub fn engines() -> impl Iterator<Item = (DrumKind, u8)> {
        DrumKind::ALL
            .into_iter()
            .flat_map(|k| (0..k.models()).map(move |m| (k, m)))
    }

    /// The pitch a voice sits at with its tune at 0, Hz.
    pub fn base_hz(self, model: u8) -> f32 {
        match (self, model) {
            (DrumKind::Kick, 2 | 3) => 55.0,
            (DrumKind::Snare, 3) => 185.0,
            (DrumKind::Snare, 4) => 190.0,
            (DrumKind::Rim, 0) => 455.0,
            (DrumKind::Rim, _) => 900.0,
            (DrumKind::Clap, 3) => 1800.0,
            (DrumKind::Perc, 7) => 380.0,
            (DrumKind::Perc, 8) => 98.0,
            (DrumKind::Perc, 9) => 200.0,
            (DrumKind::Fx, 0) => 220.0,
            (DrumKind::Fx, 1) => 600.0,
            (DrumKind::Fx, 2) => 330.0,
            (DrumKind::Fx, 3) => 150.0,
            (DrumKind::Fx, _) => 1000.0,
            (DrumKind::Snare, 2) => 190.0,
            (DrumKind::Tom, 2) => 120.0,
            (DrumKind::Cymbal, 2) => 520.0,
            (DrumKind::Perc, 2) => 2500.0,
            (DrumKind::Perc, 3) => 330.0,
            (DrumKind::Perc, 4) => 5000.0,
            (DrumKind::Perc, 5) => 400.0,
            (DrumKind::Perc, 6) => 80.0,
            (DrumKind::Kick, _) => 50.0,
            (DrumKind::Snare, 0) => 200.0,
            (DrumKind::Snare, _) => 180.0,
            (DrumKind::HiHat, _) => 207.0,
            (DrumKind::Clap, _) => 1100.0,
            (DrumKind::Tom, _) => 110.0,
            (DrumKind::Cymbal, _) => 160.0,
            (DrumKind::Perc, 0) => 540.0,
            (DrumKind::Perc, _) => 455.0,
        }
    }

    /// The output level that brings each voice to about the same loudness.
    fn trim(self, model: u8) -> f32 {
        match (self, model) {
            (DrumKind::Kick, 3) => 1.0,
            (DrumKind::Snare, 3) => 0.2,
            (DrumKind::Snare, 4) => 1.0,
            (DrumKind::Rim, 0) => 1.6,
            (DrumKind::Rim, _) => 1.0,
            (DrumKind::HiHat, 3) => 1.0,
            (DrumKind::HiHat, 4) => 0.3,
            (DrumKind::Clap, 2) => 4.5,
            (DrumKind::Clap, 3) => 1.0,
            (DrumKind::Cymbal, 3) => 1.0,
            (DrumKind::Perc, 7) => 1.0,
            (DrumKind::Perc, 8) => 1.0,
            (DrumKind::Perc, 9) => 1.0,
            (DrumKind::Fx, _) => 1.0,
            (DrumKind::Kick, 2) => 0.75,
            (DrumKind::Snare, 2) => 1.0,
            (DrumKind::HiHat, 2) => 1.0,
            (DrumKind::Tom, 2) => 15.0,
            (DrumKind::Cymbal, 2) => 2.0,
            (DrumKind::Perc, 2) => 1.0,
            (DrumKind::Perc, 3) => 1.0,
            (DrumKind::Perc, 4) => 0.75,
            (DrumKind::Perc, 5) => 0.55,
            (DrumKind::Perc, 6) => 1.0,
            (DrumKind::Kick, 0) => 1.6,
            (DrumKind::Kick, _) => 0.8,
            (DrumKind::Snare, 0) => 0.6,
            (DrumKind::Snare, _) => 0.6,
            (DrumKind::HiHat, 0) => 1.0,
            (DrumKind::HiHat, _) => 2.0,
            (DrumKind::Clap, _) => 0.9,
            (DrumKind::Tom, 0) => 1.6,
            (DrumKind::Tom, _) => 0.8,
            (DrumKind::Cymbal, 0) => 0.8,
            (DrumKind::Cymbal, _) => 1.6,
            (DrumKind::Perc, 0) => 0.7,
            (DrumKind::Perc, _) => 1.6,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrumSettings {
    pub kind: DrumKind,
    /// 0 analog (808-like), 1 synthetic (909-like), 2 FM (kick), noise (snare, hat), modal
    /// (tom), FM (cymbal); hats and cymbals: 0 square, 1 ring; claps: 0 analog, 1 bright; perc:
    /// 0 cowbell, 1 rim, 2 clave, 3 conga, 4 shaker, 5 clang, 6 zap ([`DrumKind::models`]).
    pub model: u8,
    /// Semitones from the voice's own pitch, -36..36.
    pub tune: f32,
    pub tone: f32,
    pub decay: f32,
    /// The voice's own three knobs, 0..1 (see each voice).
    pub a: f32,
    pub b: f32,
    pub c: f32,
    /// How much velocity drives the hit (accent and level), 0..1.
    pub velocity: f32,
    /// How much the played note moves the pitch, 0..1 (1: a semitone per key, from C3 = 60).
    pub key: f32,
    pub gain_db: f32,
}

impl Default for DrumSettings {
    fn default() -> Self {
        DrumSettings::for_kind(DrumKind::Kick)
    }
}

impl DrumSettings {
    /// Each voice's starting point.
    pub fn for_kind(kind: DrumKind) -> DrumSettings {
        let base = DrumSettings {
            kind,
            model: 0,
            tune: 0.0,
            tone: 0.5,
            decay: 0.5,
            a: 0.5,
            b: 0.5,
            c: 0.5,
            velocity: 0.7,
            key: 0.0,
            // A four-note chord of one voice (four of the same hit, key tracking off) stays
            // under full scale on a track (app/web/lite/instruments.test.mjs).
            gain_db: -7.0,
        };
        match kind {
            DrumKind::Kick => DrumSettings {
                tone: 0.4,
                a: 0.6,
                b: 0.3,
                ..base
            },
            DrumKind::Snare => DrumSettings {
                tone: 0.4,
                a: 0.6,
                b: 0.3,
                ..base
            },
            DrumKind::HiHat => DrumSettings {
                tone: 0.7,
                decay: 0.3,
                a: 0.2,
                ..base
            },
            DrumKind::Clap => DrumSettings {
                a: 0.4,
                b: 0.5,
                c: 0.6,
                ..base
            },
            DrumKind::Tom => DrumSettings {
                tone: 0.35,
                a: 0.4,
                b: 0.2,
                ..base
            },
            DrumKind::Cymbal => DrumSettings {
                model: 1,
                tone: 0.75,
                decay: 0.6,
                a: 0.3,
                ..base
            },
            DrumKind::Perc => DrumSettings { decay: 0.3, ..base },
            DrumKind::Rim => DrumSettings {
                tone: 0.6,
                decay: 0.2,
                a: 0.6,
                ..base
            },
            DrumKind::Fx => DrumSettings {
                decay: 0.4,
                a: 0.3,
                c: 0.0,
                ..base
            },
        }
    }

    /// kind, model, tune, tone, decay, a, b, c, velocity, key, gain (dB).
    pub fn to_floats(&self) -> [f32; DRUM_FLOATS] {
        [
            self.kind as u8 as f32,
            self.model as f32,
            self.tune,
            self.tone,
            self.decay,
            self.a,
            self.b,
            self.c,
            self.velocity,
            self.key,
            self.gain_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> DrumSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let u = |i: usize| at(i).clamp(0.0, 1.0);
        let kind = DrumKind::from_index(at(0).round().max(0.0) as usize);
        DrumSettings {
            kind,
            model: (at(1).round() as i32).clamp(0, kind.models() as i32 - 1) as u8,
            tune: at(2).clamp(-36.0, 36.0),
            tone: u(3),
            decay: u(4),
            a: u(5),
            b: u(6),
            c: u(7),
            velocity: u(8),
            key: u(9),
            gain_db: at(10).clamp(-60.0, 12.0),
        }
    }

    /// The voice's pitch for a note, cycles per sample.
    pub fn f0(&self, note: u8) -> f32 {
        self.f0_at(note, FS)
    }

    /// [`DrumSettings::f0`] at the sample rate `fs`.
    pub fn f0_at(&self, note: u8, fs: f32) -> f32 {
        let st = self.tune + self.key * (note as f32 - 60.0);
        (self.kind.base_hz(self.model) * semis(st) / fs).clamp(10.0 / fs, 0.45)
    }
}

/// One voice's model and state.
#[derive(Debug, Clone, Copy)]
enum Engine {
    Idle,
    AnalogKick(AnalogKick),
    SynthKick(SynthKick),
    AnalogSnare(AnalogSnare),
    SynthSnare(SynthSnare),
    HiHat(HiHat),
    Clap(Clap),
    /// The tom: a kick's body pitched up, with skin noise.
    AnalogTom(AnalogKick, Svf, f32),
    SynthTom(SynthKick, Svf, f32),
    Perc(Perc),
    FmKick(FmKick),
    NoiseSnare(NoiseSnare),
    NoiseHat(NoiseHat),
    ModalTom(ModalTom, Svf, f32),
    FmCymbal(FmCymbal),
    PercMore(PercMore),
    /// M25's models ([`more`]).
    More(more::More),
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    engine: Engine,
    params: DrumParams,
    /// The note that struck it, and its own expression (MPE: bend, slide, pressure).
    note: u8,
    expr: crate::mpe::Expr,
    gain: f32,
    age: u64,
    /// Frames played (a voice is let go once quiet, and at the latest after 12 s).
    played: u32,
}

impl Voice {
    const IDLE: Voice = Voice {
        engine: Engine::Idle,
        params: DrumParams {
            f0: 0.0,
            tone: 0.0,
            decay: 0.0,
            a: 0.0,
            b: 0.0,
            c: 0.0,
            accent: 0.0,
        },
        note: 0,
        expr: crate::mpe::Expr::REST,
        gain: 0.0,
        age: 0,
        played: 0,
    };

    fn active(&self) -> bool {
        !matches!(self.engine, Engine::Idle)
    }
}

/// The Drum Synth instrument: one drum voice, played polyphonically (a few hits ring over
/// each other). Notes trigger; note-offs are ignored (drums are one-shots).
#[derive(Debug, Clone)]
pub struct DrumSynth {
    s: DrumSettings,
    gain: f32,
    voices: Box<[Voice]>,
    clock: u64,
    noise: Noise,
    /// The pitch wheel, -1..1.
    bend: f32,
    fs: f32,
}

impl Default for DrumSynth {
    fn default() -> Self {
        Self::new(4)
    }
}

impl DrumSynth {
    pub fn new(voices: usize) -> Self {
        Self::at_rate(voices, FS)
    }

    /// A Drum Synth with `voices` voices at the sample rate `fs`.
    pub fn at_rate(voices: usize, fs: f32) -> Self {
        let mut d = Self {
            s: DrumSettings::default(),
            gain: 0.0,
            voices: vec![Voice::IDLE; voices.max(1)].into_boxed_slice(),
            clock: 0,
            noise: Noise(0x2545_f491),
            bend: 0.0,
            fs,
        };
        d.set(&DrumSettings::default());
        d
    }

    /// New settings. Voices still ringing keep their model, take the new knobs.
    pub fn set(&mut self, s: &DrumSettings) {
        let kind_changed = s.kind != self.s.kind || s.model != self.s.model;
        self.s = *s;
        self.gain = crate::fx::db_to_gain(s.gain_db) * s.kind.trim(s.model);
        if kind_changed {
            for v in self.voices.iter_mut() {
                *v = Voice::IDLE;
            }
        }
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let accent = v.params.accent;
            v.params = DrumParams {
                f0: v.params.f0,
                accent,
                ..Self::params(s, 0.0, accent)
            };
        }
    }

    pub fn settings(&self) -> &DrumSettings {
        &self.s
    }

    pub fn active(&self) -> bool {
        self.voices.iter().any(Voice::active)
    }

    fn params(s: &DrumSettings, f0: f32, accent: f32) -> DrumParams {
        DrumParams {
            f0,
            tone: s.tone,
            decay: s.decay,
            a: s.a,
            b: s.b,
            c: s.c,
            accent,
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        if velocity <= 0.0 {
            return;
        }
        // A free voice, else the oldest.
        let i = self
            .voices
            .iter()
            .position(|v| !v.active())
            .unwrap_or_else(|| {
                (0..self.voices.len())
                    .min_by_key(|&i| self.voices[i].age)
                    .unwrap_or(0)
            });
        self.clock += 1;
        let s = self.s;
        let vel = velocity.clamp(0.0, 1.0);
        let accent = 1.0 - s.velocity + s.velocity * vel;
        let fs = self.fs;
        let f0 = s.f0_at(note, fs);
        let p = Self::params(&s, f0, accent);
        let engine = match s.kind {
            kind if more::handles(kind, s.model) => {
                Engine::More(more::More::start(kind, s.model, accent, &mut self.noise, fs))
            }
            DrumKind::Kick if s.model == 2 => {
                let mut k = FmKick::default();
                k.trigger(accent);
                Engine::FmKick(k)
            }
            DrumKind::Snare if s.model == 2 => {
                let mut k = NoiseSnare::default();
                k.trigger(accent);
                Engine::NoiseSnare(k)
            }
            DrumKind::HiHat if s.model == 2 => {
                let mut k = NoiseHat::default();
                k.trigger(accent);
                Engine::NoiseHat(k)
            }
            DrumKind::Tom if s.model == 2 => {
                let mut k = ModalTom::default();
                k.trigger(accent, fs);
                Engine::ModalTom(k, Svf::default(), accent)
            }
            DrumKind::Cymbal if s.model == 2 => {
                let mut k = FmCymbal::default();
                k.trigger(accent);
                Engine::FmCymbal(k)
            }
            DrumKind::Perc if s.model >= 2 => {
                let mut k = PercMore::default();
                k.trigger(accent);
                Engine::PercMore(k)
            }
            DrumKind::Kick if s.model == 0 => {
                let mut k = AnalogKick::default();
                k.trigger(accent, fs);
                Engine::AnalogKick(k)
            }
            DrumKind::Kick => {
                let mut k = SynthKick::default();
                k.trigger(accent, fs);
                Engine::SynthKick(k)
            }
            DrumKind::Snare if s.model == 0 => {
                let mut k = AnalogSnare::default();
                k.trigger(accent, fs);
                Engine::AnalogSnare(k)
            }
            DrumKind::Snare => {
                let mut k = SynthSnare::default();
                k.trigger(accent, s.decay, fs);
                Engine::SynthSnare(k)
            }
            DrumKind::HiHat | DrumKind::Cymbal => {
                let mut k = HiHat::default();
                k.trigger(accent, s.decay);
                Engine::HiHat(k)
            }
            DrumKind::Clap => {
                let mut k = Clap::default();
                k.trigger(accent);
                Engine::Clap(k)
            }
            DrumKind::Tom if s.model == 0 => {
                let mut k = AnalogKick::default();
                k.trigger(accent, fs);
                Engine::AnalogTom(k, Svf::default(), accent)
            }
            DrumKind::Tom => {
                let mut k = SynthKick::default();
                k.trigger(accent, fs);
                Engine::SynthTom(k, Svf::default(), accent)
            }
            // The rimshot's analog model is the percussion's rim.
            DrumKind::Perc | DrumKind::Rim | DrumKind::Fx => {
                let mut k = Perc::default();
                k.trigger(accent);
                Engine::Perc(k)
            }
        };
        // Velocity also scales the level a little, as the accent alone may not.
        let level = 1.0 - 0.5 * s.velocity * (1.0 - vel);
        self.voices[i] = Voice {
            engine,
            params: p,
            note,
            expr: crate::mpe::Expr::REST,
            gain: level,
            age: self.clock,
            played: 0,
        };
    }

    /// The pitch wheel bends every ringing hit; a note's own bend, slide and pressure (MPE)
    /// bend it, brighten it (its tone) and make it louder, as Live 13's Drum Synth takes slide
    /// as a timbre source. Reset all controllers (CC 121) puts the wheel back.
    pub fn control(&mut self, kind: crate::EventKind, number: u8, value: f32) {
        match kind {
            crate::EventKind::Bend => self.bend = value.clamp(-1.0, 1.0),
            crate::EventKind::Cc if number == 121 => self.bend = 0.0,
            k if crate::mpe::per_note(k) => {
                for v in self.voices.iter_mut().filter(|v| v.active() && v.note == number) {
                    v.expr.set(k, value);
                }
            }
            _ => {}
        }
    }

    /// Drums ring out; a note-off does nothing.
    pub fn note_off(&mut self, _note: u8) {}

    /// Stops every voice at once (a choke, or the transport's panic).
    pub fn stop_all(&mut self) {
        for v in self.voices.iter_mut() {
            *v = Voice::IDLE;
        }
    }

    /// Renders and adds into `left` and `right`. Returns whether anything sounded.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> bool {
        let fs = self.fs;
        if !self.active() {
            return false;
        }
        let n = left.len().min(right.len());
        let gain = self.gain;
        let s = self.s;
        let noise = &mut self.noise;
        let wheel = crate::dsp::bend_semitones(self.bend, 0.0, 0.0);
        let mut buf = [0.0f32; CHUNK];
        for v in self.voices.iter_mut().filter(|v| v.active()) {
            let mut start = 0;
            let mut loud = 0.0f32;
            while start < n {
                let len = (n - start).min(CHUNK);
                let out = &mut buf[..len];
                let p = expressed_at(&v.params, wheel + v.expr.bend, v.expr.slide, fs);
                match &mut v.engine {
                    Engine::Idle => {}
                    Engine::AnalogKick(k) => k.render(&p, out, fs),
                    Engine::SynthKick(k) => k.render(&p, noise, out, fs),
                    Engine::AnalogSnare(k) => k.render(&p, noise, out, fs),
                    Engine::SynthSnare(k) => k.render(&p, noise, out, fs),
                    Engine::HiHat(k) => {
                        k.render(&p, s.model, s.kind == DrumKind::Cymbal, noise, out, fs)
                    }
                    Engine::Clap(k) => k.render(&p, s.model, noise, out, fs),
                    Engine::AnalogTom(k, skin, env) => {
                        let body = DrumParams { b: 0.0, ..p };
                        k.render(&body, out, fs);
                        tom_skin(skin, env, &p, noise, out, fs);
                    }
                    Engine::SynthTom(k, skin, env) => {
                        let body = DrumParams {
                            a: 0.0,
                            b: p.a,
                            c: 0.3,
                            ..p
                        };
                        k.render(&body, noise, out, fs);
                        tom_skin(skin, env, &p, noise, out, fs);
                    }
                    Engine::Perc(k) => {
                        k.render(&p, if s.kind == DrumKind::Rim { 1 } else { s.model }, out, fs)
                    }
                    Engine::FmKick(k) => k.render(&p, noise, out, fs),
                    Engine::NoiseSnare(k) => k.render(&p, noise, out, fs),
                    Engine::NoiseHat(k) => k.render(&p, noise, out, fs),
                    Engine::ModalTom(k, skin, env) => {
                        k.render(&p, noise, out, fs);
                        tom_skin(skin, env, &p, noise, out, fs);
                    }
                    Engine::FmCymbal(k) => k.render(&p, noise, out, fs),
                    Engine::PercMore(k) => k.render(&p, s.model, noise, out, fs),
                    Engine::More(k) => k.render(&p, noise, out, fs),
                }
                let g = gain * v.gain * v.expr.gain();
                for (i, x) in out.iter().enumerate() {
                    let o = x * g;
                    left[start + i] += o;
                    right[start + i] += o;
                    loud = loud.max(o.abs());
                }
                start += len;
            }
            v.played = v.played.saturating_add(n as u32);
            // Quiet after the attack, or too long: let it go.
            let attack = (0.03 * fs) as u32;
            if (v.played > attack && loud < 2e-5)
                || v.played > (12.0 * fs) as u32
                || !loud.is_finite()
            {
                *v = Voice::IDLE;
            }
        }
        true
    }
}

/// A hit's knobs with the bend (semitones) and the slide (0..1, up to half the tone's range
/// brighter) on them.
pub fn expressed(p: &DrumParams, bend: f32, slide: f32) -> DrumParams {
    expressed_at(p, bend, slide, FS)
}

/// [`expressed`] at the sample rate `fs`.
pub fn expressed_at(p: &DrumParams, bend: f32, slide: f32, fs: f32) -> DrumParams {
    let mut q = *p;
    if bend != 0.0 {
        q.f0 = (p.f0 * semis(bend)).clamp(10.0 / fs, 0.45);
    }
    if slide > 0.0 {
        q.tone = (p.tone + 0.5 * slide).min(1.0);
    }
    q
}

/// The tom's skin: band-passed noise at the tom's pitch with a fast decay, level `b`.
fn tom_skin(skin: &mut Svf, env: &mut f32, p: &DrumParams, noise: &mut Noise, out: &mut [f32], fs: f32) {
    if p.b <= 0.0 || *env < 1e-5 {
        return;
    }
    skin.set_g_q(tan_fast((p.f0 * 6.0).min(0.45)), 1.2);
    let decay = 1.0 - 1.0 / ((0.01 + 0.08 * p.decay) * fs);
    let level = 0.25 * p.b;
    for o in out.iter_mut() {
        *env *= decay;
        *o += skin.bp(noise.sample()) * *env * level;
    }
    skin.tidy();
    flush(&mut [env]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(s: DrumSettings, frames: usize) -> Vec<f32> {
        let mut d = DrumSynth::new(4);
        d.set(&s);
        d.note_on(60, 1.0);
        let mut l = vec![0.0; frames];
        let mut r = vec![0.0; frames];
        for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(cl, cr);
        }
        l
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn settings_round_trip_and_clamp() {
        let s = DrumSettings {
            kind: DrumKind::Cymbal,
            model: 1,
            tune: -5.0,
            tone: 0.2,
            decay: 0.9,
            a: 0.1,
            b: 0.2,
            c: 0.3,
            velocity: 0.4,
            key: 1.0,
            gain_db: -3.0,
        };
        assert_eq!(DrumSettings::from_floats(&s.to_floats()), s);
        let wild = DrumSettings::from_floats(&[99.0, 7.0, 500.0, f32::NAN, -2.0]);
        assert_eq!(wild.kind, DrumKind::Kick);
        assert_eq!(wild.model, 3);
        let perc = DrumSettings::from_floats(&[6.0, 6.0]);
        assert_eq!((perc.kind, perc.model), (DrumKind::Perc, 6));
        let clap = DrumSettings::from_floats(&[3.0, 6.0]);
        assert_eq!(clap.model, 3);
        let fx = DrumSettings::from_floats(&[8.0, 4.0]);
        assert_eq!((fx.kind, fx.model), (DrumKind::Fx, 4));
        assert_eq!(wild.tune, 36.0);
        assert_eq!(wild.tone, 0.0);
        assert_eq!(wild.decay, 0.0);
    }

    #[test]
    fn every_voice_sounds_finite_and_ends() {
        assert_eq!(DrumKind::engines().count(), 42);
        for (kind, model) in DrumKind::engines() {
            let s = DrumSettings {
                model,
                gain_db: 0.0,
                ..DrumSettings::for_kind(kind)
            };
            let x = hit(s, 48_000 * 6);
            assert!(x.iter().all(|v| v.is_finite()), "{kind:?}/{model}");
            let p = peak(&x[..9600]);
            assert!(p > 0.05 && p < 2.0, "{kind:?}/{model} peak {p}");
            // Silent by the end (nothing rings for six seconds at these settings).
            assert!(peak(&x[48_000 * 5..]) < 1e-3, "{kind:?}/{model} rings on");
        }
    }

    #[test]
    fn every_model_is_about_as_loud_as_the_others() {
        // Each engine's hit at its voice's defaults peaks within 9 dB of the 808 kick's.
        let kick = peak(&hit(DrumSettings::for_kind(DrumKind::Kick), 9600));
        let mut bad = vec![];
        for (kind, model) in DrumKind::engines() {
            let s = DrumSettings {
                model,
                ..DrumSettings::for_kind(kind)
            };
            let p = peak(&hit(s, 9600));
            eprintln!("{kind:?}/{model}: {:.3} ({:.1} dB)", p, 20.0 * (p / kick).log10());
            if !(p > kick / 2.8 && p < kick * 2.8) {
                bad.push((kind, model, p));
            }
        }
        assert!(bad.is_empty(), "{bad:?} against {kick}");
    }

    #[test]
    fn voices_free_themselves() {
        let mut d = DrumSynth::new(2);
        d.set(&DrumSettings::for_kind(DrumKind::HiHat));
        d.note_on(60, 1.0);
        let mut l = vec![0.0; 128];
        let mut r = vec![0.0; 128];
        for _ in 0..(48_000 * 3 / 128) {
            d.process(&mut l, &mut r);
        }
        assert!(!d.active());
    }

    #[test]
    fn decay_lengthens_the_kick() {
        let short = hit(
            DrumSettings {
                decay: 0.1,
                ..DrumSettings::for_kind(DrumKind::Kick)
            },
            48_000,
        );
        let long = hit(
            DrumSettings {
                decay: 0.9,
                ..DrumSettings::for_kind(DrumKind::Kick)
            },
            48_000,
        );
        assert!(rms(&long[9600..24_000]) > 4.0 * rms(&short[9600..24_000]));
    }

    #[test]
    fn the_kick_rings_at_its_pitch() {
        // Count zero crossings in the tail: about 50 Hz.
        let x = hit(
            DrumSettings {
                decay: 0.8,
                a: 0.0,
                b: 0.0,
                ..DrumSettings::for_kind(DrumKind::Kick)
            },
            48_000,
        );
        let tail = &x[9600..24_000];
        let crossings = tail
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        let hz = crossings as f32 / (tail.len() as f32 / FS);
        assert!((hz - 50.0).abs() < 6.0, "{hz}");
    }

    #[test]
    fn the_wheel_and_a_notes_own_bend_move_the_pitch_and_slide_brightens() {
        let p = DrumParams {
            f0: 0.01,
            tone: 0.4,
            decay: 0.5,
            a: 0.5,
            b: 0.5,
            c: 0.5,
            accent: 1.0,
        };
        assert!((expressed(&p, 12.0, 0.0).f0 - 0.02).abs() < 1e-6);
        assert_eq!(expressed(&p, 0.0, 1.0).tone, 0.9);
        assert_eq!(expressed(&p, 0.0, 0.0), p);
        // A bent hit rings an octave up: count the tail's crossings.
        let crossings = |bend: f32| {
            let mut d = DrumSynth::new(2);
            d.set(&DrumSettings {
                decay: 0.8,
                a: 0.0,
                b: 0.0,
                ..DrumSettings::for_kind(DrumKind::Kick)
            });
            d.note_on(60, 1.0);
            d.control(crate::EventKind::NoteBend, 60, bend);
            d.control(crate::EventKind::NoteBend, 61, -24.0);
            let mut l = vec![0.0; 24_000];
            let mut r = vec![0.0; 24_000];
            for (cl, cr) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
                d.process(cl, cr);
            }
            l[9600..].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32
        };
        let ratio = crossings(12.0) / crossings(0.0);
        assert!((ratio - 2.0).abs() < 0.2, "{ratio}");
        let mut d = DrumSynth::new(2);
        d.control(crate::EventKind::Bend, 0, 1.0);
        assert_eq!(d.bend, 1.0);
        Instrument::reset_controls(&mut d);
        assert_eq!(d.bend, 0.0);
    }

    #[test]
    fn nine_sound_types_as_live_13_has() {
        assert_eq!(DrumKind::ALL.len(), 9);
        assert_eq!(DrumKind::from_index(7), DrumKind::Rim);
        assert_eq!(DrumKind::from_index(8), DrumKind::Fx);
        // The rimshot's analog model rings like the percussion's rim.
        let rim = hit(DrumSettings::for_kind(DrumKind::Rim), 4800);
        let perc = hit(
            DrumSettings {
                model: 1,
                ..DrumSettings::for_kind(DrumKind::Rim)
            },
            4800,
        );
        assert!(peak(&rim) > 0.05 && peak(&perc) > 0.05);
    }

    #[test]
    fn velocity_scales_the_hit() {
        let mut d = DrumSynth::new(4);
        d.set(&DrumSettings {
            velocity: 1.0,
            ..DrumSettings::for_kind(DrumKind::Snare)
        });
        let mut loud = (vec![0.0; 4800], vec![0.0; 4800]);
        d.note_on(60, 1.0);
        d.process(&mut loud.0, &mut loud.1);
        d.stop_all();
        let mut soft = (vec![0.0; 4800], vec![0.0; 4800]);
        d.note_on(60, 0.2);
        d.process(&mut soft.0, &mut soft.1);
        assert!(peak(&loud.0) > 1.5 * peak(&soft.0));
    }

    #[test]
    fn key_tracking_moves_the_pitch() {
        let s = DrumSettings {
            key: 1.0,
            ..DrumSettings::for_kind(DrumKind::Tom)
        };
        assert!((s.f0(72) / s.f0(60) - 2.0).abs() < 1e-3);
        let s = DrumSettings::for_kind(DrumKind::Tom);
        assert_eq!(s.f0(72), s.f0(36));
    }

    #[test]
    fn polyphony_steals_the_oldest() {
        let mut d = DrumSynth::new(2);
        d.set(&DrumSettings::for_kind(DrumKind::Cymbal));
        d.note_on(60, 1.0);
        d.note_on(60, 1.0);
        d.note_on(60, 1.0);
        assert_eq!(d.voices.iter().filter(|v| v.active()).count(), 2);
        assert_eq!(d.voices.iter().map(|v| v.age).min(), Some(2));
    }

    #[test]
    fn svf_band_pass_peaks_at_its_frequency() {
        let mut f = Svf::default();
        f.set_g_q(tan_exact(1000.0 / FS), 10.0);
        let mut at = |hz: f32| {
            let mut m = 0.0f32;
            for i in 0..48_000 {
                let y = f.bp((std::f32::consts::TAU * hz * i as f32 / FS).sin());
                if i > 24_000 {
                    m = m.max(y.abs());
                }
            }
            m
        };
        let on = at(1000.0);
        let off = at(3000.0);
        // stmlib's band pass peaks at Q (not normalised).
        assert!((on - 10.0).abs() < 0.5, "{on}");
        assert!(off < on / 5.0);
    }

    #[test]
    fn tan_approximations_hold_in_the_audio_band() {
        for hz in [50.0f32, 500.0, 5000.0] {
            let f = hz / FS;
            let t = tan_exact(f);
            assert!((tan_fast(f) - t).abs() / t < 0.01, "{hz}");
        }
        assert!((tan_dirty(1000.0 / FS) - tan_exact(1000.0 / FS)).abs() < 1e-3);
    }

    #[test]
    fn soft_clip_is_bounded_and_odd() {
        for x in [-10.0f32, -3.0, -1.0, 0.0, 0.5, 3.0, 10.0] {
            assert!(soft_clip(x).abs() <= 1.0 + 1e-6);
            assert_eq!(soft_clip(-x), -soft_clip(x));
        }
    }

    /// 64 tracks of one drum each, 128-frame blocks: comfortably inside a block's time.
    #[test]
    fn timing_sanity() {
        let mut drums: Vec<DrumSynth> = (0..64)
            .map(|i| {
                let mut d = DrumSynth::new(4);
                d.set(&DrumSettings::for_kind(DrumKind::from_index(i % 9)));
                d
            })
            .collect();
        let mut l = vec![0.0; 128];
        let mut r = vec![0.0; 128];
        let start = std::time::Instant::now();
        let blocks = 375; // one second
        for b in 0..blocks {
            for d in drums.iter_mut() {
                if b % 47 == 0 {
                    d.note_on(60, 0.9);
                }
                d.process(&mut l, &mut r);
            }
        }
        let secs = start.elapsed().as_secs_f32();
        // Debug builds are slow; this only catches something pathological.
        assert!(secs < 20.0, "{secs}");
    }
}
