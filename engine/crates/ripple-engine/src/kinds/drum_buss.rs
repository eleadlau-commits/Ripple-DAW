//! Drum Buss: the things a drum bus wants, in one device. Trim, a fixed glue compressor, drive
//! (soft, medium or hard), crunch (distortion on the highs only), a transient shaper above
//! 100 Hz, damping (a low pass), and Boom: a low resonator tuned to a note that the kick's low
//! end rings, with its own decay.
//!
//! Sources (published descriptions; no code was copied):
//! * the drive curves are [`crate::devices::Curve`]'s, run with first-order antiderivative
//!   anti-aliasing (Parker, Zavalishin & Le Bivic, "Reducing the aliasing of nonlinear
//!   waveshaping using continuous-time convolution", DAFx 2016);
//! * the transient shaper compares a fast and a slow envelope follower, the usual "differential
//!   envelope" design (e.g. Reiss & McPherson, "Audio Effects: Theory, Implementation and
//!   Application", CRC 2014, ch. 6);
//! * Boom is a two-pole resonator (J. O. Smith, "Introduction to Digital Filters", 2007, "The
//!   Two-Pole Resonator"), its pole radius set from the decay time: r = 10^(-3 / (T60 fs)).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::devices::Curve;
use crate::effects::{svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx::{db_to_gain, fast_db, fast_gain, gain_reduction};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx2::flush;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::smooth::one_pole_at;
use ripple_dsp::svf::svf_g_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 17;
/// How many numbers its settings take.
pub const FLOATS: usize = DRUM_BUSS_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/drumBuss.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 17,
    key: "drumBuss",
    name: "Drum Buss",
    role: Role::Audio,
    about: "Made for drum groups: trim, a compressor, drive (soft, medium or hard), crunch, damping and transients. Boom adds a low resonance tuned to the kick, with its own frequency and decay.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("trim", "Trim", -36.0, 12.0, 0.0, ""),
        Field::flag("comp", "Comp", true),
        Field::linear("drive", "Drive", 0.0, 1.0, 0.2, "")
            .param("Drum Buss drive"),
        Field::choice("driveType", "Drive type", &["soft", "medium", "hard"], 0),
        Field::linear("crunch", "Crunch", 0.0, 1.0, 0.0, "")
            .param("Drum Buss crunch"),
        Field::log("damp", "Damp", 500.0, 20000.0, 20000.0, "Hz")
            .param("Drum Buss damp"),
        Field::linear("transients", "Transients", -1.0, 1.0, 0.0, "")
            .param("Drum Buss transients"),
        Field::linear("boom", "Boom", 0.0, 1.0, 0.0, "")
            .param("Drum Buss boom"),
        Field::linear("boomFreq", "Boom freq", 30.0, 120.0, 55.0, ""),
        Field::linear("boomDecay", "Boom decay", 0.0, 1.0, 0.4, ""),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Drum Buss dry/wet"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, ""),
    ],
    presets: &[
        ("Punchy Kit", &[("drive", Value::Num(0.3)), ("crunch", Value::Num(0.15)), ("transients", Value::Num(0.4)), ("boom", Value::Num(0.25)), ("boomFreq", Value::Num(55.0))]),
        ("Crushed Room", &[("driveType", Value::Name("hard")), ("drive", Value::Num(0.8)), ("crunch", Value::Num(0.6)), ("damp", Value::Num(6000.0)), ("transients", Value::Num(-0.3)), ("mix", Value::Num(0.7))]),
        ("808 Boom", &[("drive", Value::Num(0.15)), ("boom", Value::Num(0.6)), ("boomFreq", Value::Num(45.0)), ("boomDecay", Value::Num(0.7))]),
    ],
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "drumBuss", FLOATS, Role::Audio, |m| {
    Box::new(DrumBussUnit(DrumBuss::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// What it rings on for, seconds.
const SHORT_TAIL_S: f32 = 0.5;

/// Drum Buss as the free chain runs it.
#[derive(Default)]
pub struct DrumBussUnit(DrumBuss);

impl Unit for DrumBussUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = DrumBussSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            (SHORT_TAIL_S * self.0.fs) as u64
        } else {
            0
        }
    }
}

/// The numbers the kind reads for these settings (the inverse of `from_floats`).
pub fn drum_buss_floats(s: &DrumBussSettings) -> [f32; FLOATS] {
    let b = |x: bool| x as u32 as f32;
    [
        b(s.on),
        s.trim_db,
        b(s.comp),
        s.drive,
        s.drive_type as f32,
        s.crunch,
        s.damp,
        s.transients,
        s.boom,
        s.boom_freq,
        s.boom_decay,
        s.mix,
        s.output_db,
    ]
}

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

pub const DRUM_BUSS_FLOATS: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrumBussSettings {
    pub on: bool,
    pub trim_db: f32,
    /// The fixed compressor.
    pub comp: bool,
    /// Drive 0..1, and its curve: 0 soft, 1 medium, 2 hard.
    pub drive: f32,
    pub drive_type: u32,
    /// Distortion on the highs, 0..1.
    pub crunch: f32,
    /// The low pass, Hz.
    pub damp: f32,
    /// -1 (softer attacks, longer sustain) .. 1 (sharper attacks).
    pub transients: f32,
    /// The resonator's level 0..1, its note's frequency (Hz) and decay 0..1.
    pub boom: f32,
    pub boom_freq: f32,
    pub boom_decay: f32,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for DrumBussSettings {
    fn default() -> Self {
        Self {
            on: false,
            trim_db: 0.0,
            comp: true,
            drive: 0.2,
            drive_type: 0,
            crunch: 0.0,
            damp: 20_000.0,
            transients: 0.0,
            boom: 0.0,
            boom_freq: 55.0,
            boom_decay: 0.4,
            mix: 1.0,
            output_db: 0.0,
        }
    }
}

impl DrumBussSettings {
    /// on, trim (dB), comp, drive, drive type (soft medium hard), crunch, damp (Hz),
    /// transients, boom, boom freq (Hz), boom decay, mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < DRUM_BUSS_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            trim_db: v[1].clamp(-36.0, 12.0),
            comp: v[2] != 0.0,
            drive: v[3].clamp(0.0, 1.0),
            drive_type: (v[4].max(0.0) as u32).min(2),
            crunch: v[5].clamp(0.0, 1.0),
            damp: v[6].clamp(500.0, 20_000.0),
            transients: v[7].clamp(-1.0, 1.0),
            boom: v[8].clamp(0.0, 1.0),
            boom_freq: v[9].clamp(30.0, 120.0),
            boom_decay: v[10].clamp(0.0, 1.0),
            mix: v[11].clamp(0.0, 1.0),
            output_db: v[12].clamp(-36.0, 12.0),
        })
    }

    fn curve(&self) -> Curve {
        match self.drive_type {
            0 => Curve::Tape,
            1 => Curve::Warm,
            _ => Curve::Hard,
        }
    }
}

/// The drive's gain into the curve for a drive 0..1 (up to +24 dB), and the gain after it that
/// keeps a -12 dBFS peak near its level.
pub fn drive_gains(curve: Curve, drive: f32) -> (f32, f32) {
    let g = db_to_gain(24.0 * drive.clamp(0.0, 1.0));
    let probe = 0.25;
    (g, probe / curve.shape(probe * g).abs().max(1e-3))
}

/// The resonator's pole radius for a decay 0..1 (T60 from 50 ms to 1.5 s), at the standard
/// rate.
pub fn boom_radius(decay: f32) -> f32 {
    boom_radius_at(decay, SAMPLE_RATE as f32)
}

/// [`boom_radius`] at sample rate `fs`.
pub fn boom_radius_at(decay: f32, fs: f32) -> f32 {
    let t60 = 0.05 + 1.45 * decay.clamp(0.0, 1.0);
    10f32.powf(-3.0 / (t60 * fs))
}

/// The transient shaper's gain from its fast and slow envelopes.
#[inline]
pub fn transient_gain(amount: f32, fast: f32, slow: f32) -> f32 {
    if amount == 0.0 {
        return 1.0;
    }
    let ratio = (fast + 1e-5) / (slow + 1e-5);
    // ratio^(1.5 amount), through dB: no library power per frame.
    crate::fx::fast_gain(1.5 * amount * crate::fx::fast_db(ratio)).clamp(0.125, 4.0)
}

#[derive(Debug, Clone, Copy)]
pub struct DrumBuss {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: DrumBussSettings,
    comp_env: f32,
    /// The low band split at 100 Hz, per channel; transient envelopes (fast, slow).
    split: [f32; 2],
    fast: [f32; 2],
    slow: [f32; 2],
    /// The highs for crunch (a one-pole high pass state).
    crunch_lp: [f32; 2],
    last: [f32; 2],
    damp: [Svf; 2],
    /// Boom: the excitation's two low passes and the resonator's past outputs.
    ex: [f32; 2],
    res: [f32; 2],
    gains: [f32; 2],
    /// Everything the settings and the rate fix, worked out when either changes.
    k: Coefs,
}

/// What [`DrumBuss::process`] reads per frame that only the settings and the rate decide:
/// worked out in `set`, not per block. (Worked out per block they cost 13% at 64 tracks: the
/// compiler sank the `exp` of the envelopes' coefficients into the per-frame branches that
/// choose between them, so it ran per frame; M28 performance referee.)
#[derive(Debug, Clone, Copy)]
struct Coefs {
    trim: f32,
    drive: f32,
    makeup: f32,
    damp: SvfCoefs,
    a_split: f32,
    a_crunch: f32,
    fa: f32,
    fr: f32,
    sa: f32,
    sr: f32,
    comp_a: f32,
    comp_r: f32,
    b1: f32,
    b2: f32,
    b_in: f32,
    a_ex: f32,
    gains: [f32; 2],
}

impl Coefs {
    fn new(s: &DrumBussSettings, fs: f32) -> Self {
        let one_pole = |f: f32| one_pole_at(f, fs);
        let (drive, makeup) = drive_gains(s.curve(), s.drive);
        let w = std::f32::consts::TAU * s.boom_freq / fs;
        let r = boom_radius_at(s.boom_decay, fs);
        Self {
            trim: db_to_gain(s.trim_db),
            drive,
            makeup,
            damp: SvfCoefs::new(svf_g_at(s.damp, fs), svf_k(0.3)),
            a_split: one_pole(100.0),
            a_crunch: one_pole(1500.0),
            fa: one_pole(1000.0),
            fr: one_pole(40.0),
            sa: one_pole(60.0),
            sr: one_pole(8.0),
            comp_a: one_pole(400.0),
            comp_r: one_pole(6.0),
            b1: 2.0 * r * w.cos(),
            b2: -r * r,
            // A hit's low end (its area, frames x level) sets the ring's level: an impulse of
            // area A rings at about A b_in / sin w, so scaling by w² makes a kick ring at about
            // its own level whatever the note.
            b_in: 3.0 * w * w * s.boom,
            a_ex: one_pole(s.boom_freq * 1.5),
            gains: DrumBuss::gains(s),
        }
    }
}

impl Default for DrumBuss {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl DrumBuss {
    /// A Drum Buss for sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: DrumBussSettings::default(),
            comp_env: 0.0,
            split: [0.0; 2],
            fast: [0.0; 2],
            slow: [0.0; 2],
            crunch_lp: [0.0; 2],
            last: [0.0; 2],
            damp: Default::default(),
            ex: [0.0; 2],
            res: [0.0; 2],
            gains: [0.0; 2],
            k: Coefs::new(&DrumBussSettings::default(), fs),
        }
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    fn gains(s: &DrumBussSettings) -> [f32; 2] {
        let out = db_to_gain(s.output_db);
        [s.mix * out, (1.0 - s.mix) * out]
    }

    pub fn set(&mut self, s: &DrumBussSettings) {
        if s.on && !self.s.on {
            *self = DrumBuss::at_rate(self.fs);
            self.gains = Self::gains(s);
        }
        self.s = *s;
        self.k = Coefs::new(s, self.fs);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let n = left.len();
        let Coefs {
            trim,
            drive,
            makeup,
            damp,
            a_split,
            a_crunch,
            fa,
            fr,
            sa,
            sr,
            comp_a,
            comp_r,
            b1,
            b2,
            b_in,
            a_ex,
            gains: to,
        } = self.k;
        let curve = s.curve();
        let damp_on = s.damp < 19_900.0;
        let from = self.gains;
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let wet = from[0] + (to[0] - from[0]) * t;
            let dry = from[1] + (to[1] - from[1]) * t;
            let (dl, dr) = (left[i], right[i]);
            let mut x = [dl * trim, dr * trim];
            if s.comp {
                // Fixed: -16 dB, 3.5:1, fast attack, 150 ms-ish release, a little makeup.
                let peak = x[0].abs().max(x[1].abs());
                let a = if peak > self.comp_env { comp_a } else { comp_r };
                self.comp_env += a * (peak - self.comp_env);
                let db = fast_db(self.comp_env.max(1e-6));
                let g = fast_gain(gain_reduction(db, -16.0, 3.5, 6.0) + 3.0);
                x[0] *= g;
                x[1] *= g;
            }
            // Boom: the low end, smoothed, rings the resonator (mono).
            self.ex[0] += a_ex * (0.5 * (x[0] + x[1]) - self.ex[0]);
            self.ex[1] += a_ex * (self.ex[0] - self.ex[1]);
            let boom = b1 * self.res[0] + b2 * self.res[1] + b_in * self.ex[1];
            self.res[1] = self.res[0];
            self.res[0] = boom;
            for c in 0..2 {
                let mut v = x[c];
                // Transients: above 100 Hz only, so the low end stays steady.
                if s.transients != 0.0 {
                    self.split[c] += a_split * (v - self.split[c]);
                    let high = v - self.split[c];
                    let level = high.abs();
                    let (af, as_) = if level > self.fast[c] {
                        (fa, sa)
                    } else {
                        (fr, sr)
                    };
                    self.fast[c] += af * (level - self.fast[c]);
                    self.slow[c] += as_ * (level - self.slow[c]);
                    v = self.split[c]
                        + high * transient_gain(s.transients, self.fast[c], self.slow[c]);
                }
                // Crunch: the highs through a hard-ish curve, the difference added.
                if s.crunch > 0.0 {
                    self.crunch_lp[c] += a_crunch * (v - self.crunch_lp[c]);
                    let high = v - self.crunch_lp[c];
                    let k = 1.0 + 8.0 * s.crunch;
                    v += s.crunch * (Curve::Warm.smooth_shape(high * k) / k.sqrt() - high * 0.3);
                }
                // Drive, anti-aliased.
                if s.drive > 0.0 {
                    let x1 = v * drive;
                    v = curve.step(self.last[c], x1) * makeup;
                    self.last[c] = x1;
                }
                v += boom * 0.7;
                if damp_on {
                    v = self.damp[c].tick(&damp, FilterKind::LowPass, v);
                }
                x[c] = v;
            }
            left[i] = x[0] * wet + dl * dry;
            right[i] = x[1] * wet + dr * dry;
        }
        self.gains = to;
        for v in self
            .split
            .iter_mut()
            .chain(self.fast.iter_mut())
            .chain(self.slow.iter_mut())
            .chain(self.crunch_lp.iter_mut())
            .chain(self.ex.iter_mut())
            .chain(self.res.iter_mut())
            .chain(self.last.iter_mut())
        {
            flush(v);
        }
        flush(&mut self.comp_env);
        for d in &mut self.damp {
            d.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: DrumBussSettings, x: &[f32]) -> Vec<f32> {
        let mut d = DrumBuss::default();
        d.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    /// Clicks every quarter second: a drum-ish test signal.
    fn clicks() -> Vec<f32> {
        (0..48_000)
            .map(|i| {
                let k = i % 12_000;
                if k < 200 {
                    0.6 * (-(k as f32) / 40.0).exp()
                } else {
                    0.0
                }
            })
            .collect()
    }

    /// Energy near `f` (Goertzel).
    fn energy(x: &[f32], f: f32) -> f32 {
        let w = std::f32::consts::TAU * f / FS;
        let (mut s1, mut s2) = (0.0f32, 0.0f32);
        for v in x {
            let s0 = v + 2.0 * w.cos() * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - 2.0 * w.cos() * s1 * s2
    }

    fn plain() -> DrumBussSettings {
        DrumBussSettings {
            on: true,
            comp: false,
            drive: 0.0,
            ..Default::default()
        }
    }

    #[test]
    fn boom_rings_at_its_note() {
        let x = clicks();
        let dry = run(plain(), &x);
        let boomed = run(
            DrumBussSettings {
                boom: 1.0,
                boom_freq: 60.0,
                boom_decay: 0.6,
                ..plain()
            },
            &x,
        );
        assert!(
            energy(&boomed, 60.0) > 20.0 * energy(&dry, 60.0),
            "{} {} {}",
            energy(&boomed, 60.0),
            energy(&dry, 60.0),
            energy(&boomed, 200.0)
        );
        // Off its note it adds far less.
        assert!(energy(&boomed, 60.0) > 10.0 * energy(&boomed, 200.0));
        assert!(boom_radius(0.0) < boom_radius(1.0) && boom_radius(1.0) < 1.0);
    }

    #[test]
    fn transients_shape_the_attack_and_drive_raises_the_level() {
        let x = clicks();
        let crest = |y: &[f32]| {
            let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let rms = (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
            peak / rms
        };
        let sharp = run(
            DrumBussSettings {
                transients: 1.0,
                ..plain()
            },
            &x,
        );
        let soft = run(
            DrumBussSettings {
                transients: -1.0,
                ..plain()
            },
            &x,
        );
        assert!(
            crest(&sharp) > crest(&soft),
            "{} {}",
            crest(&sharp),
            crest(&soft)
        );
        let quiet: Vec<f32> = (0..24_000)
            .map(|i| 0.05 * (i as f32 * 0.03).sin())
            .collect();
        let loud = run(
            DrumBussSettings {
                drive: 1.0,
                drive_type: 2,
                ..plain()
            },
            &quiet,
        );
        let rms = |y: &[f32]| (y.iter().map(|v| v * v).sum::<f32>() / y.len() as f32).sqrt();
        assert!(rms(&loud) > 1.5 * rms(&quiet));
        assert_eq!(transient_gain(0.0, 1.0, 0.1), 1.0);
        assert!(transient_gain(1.0, 1.0, 0.1) > 1.0 && transient_gain(-1.0, 1.0, 0.1) < 1.0);
    }

    #[test]
    fn damp_and_crunch_change_the_highs() {
        let x: Vec<f32> = (0..24_000).map(|i| 0.3 * (i as f32 * 0.9).sin()).collect(); // ~6.9 kHz
        let damped = run(
            DrumBussSettings {
                damp: 1000.0,
                ..plain()
            },
            &x,
        );
        assert!(energy(&damped, 6875.0) < 0.05 * energy(&x, 6875.0));
        let crunched = run(
            DrumBussSettings {
                crunch: 1.0,
                ..plain()
            },
            &x,
        );
        assert!(crunched.iter().zip(&x).any(|(a, b)| (a - b).abs() > 0.02));
        let mut v = [0.0f32; DRUM_BUSS_FLOATS];
        v[0] = 1.0;
        v[9] = 500.0;
        assert_eq!(DrumBussSettings::from_floats(&v).unwrap().boom_freq, 120.0);
    }

    #[test]
    fn a_change_while_it_plays_is_heard_in_the_next_block() {
        // Its coefficients are worked out in `set` (not per block): every setting that moves
        // one must reach the next block. Clicks over a quiet tone.
        let x: Vec<f32> = clicks()
            .iter()
            .enumerate()
            .map(|(i, c)| c + 0.1 * (i as f32 * 0.05).sin())
            .collect();
        let block = |d: &mut DrumBuss, from: usize| {
            let (mut l, mut r) = (x[from..from + 128].to_vec(), x[from..from + 128].to_vec());
            d.process(&mut l, &mut r);
            l
        };
        let base = DrumBussSettings {
            transients: 0.5,
            crunch: 0.3,
            boom: 0.5,
            damp: 9000.0,
            ..plain()
        };
        let moved = [
            DrumBussSettings { trim_db: -6.0, ..base },
            DrumBussSettings { drive: 0.8, ..base },
            DrumBussSettings { drive_type: 2, drive: 0.5, ..base },
            DrumBussSettings { damp: 1000.0, ..base },
            DrumBussSettings { boom_freq: 100.0, ..base },
            DrumBussSettings { boom_decay: 1.0, ..base },
            DrumBussSettings { boom: 1.0, ..base },
            DrumBussSettings { mix: 0.5, ..base },
            DrumBussSettings { output_db: -6.0, ..base },
        ];
        for s in moved {
            let mut kept = DrumBuss::default();
            kept.set(&base);
            let mut changed = kept;
            // Past the first click, so Boom rings and the envelopes have moved.
            for i in 0..20 {
                assert_eq!(block(&mut kept, i * 128), block(&mut changed, i * 128));
            }
            changed.set(&s);
            assert_ne!(block(&mut kept, 20 * 128), block(&mut changed, 20 * 128), "{s:?}");
        }
    }

    #[test]
    fn the_numbers_come_back_as_its_settings() {
        let d = DrumBussSettings {
            on: true,
            drive_type: 2,
            ..Default::default()
        };
        assert_eq!(
            DrumBussSettings::from_floats(&drum_buss_floats(&d)),
            Some(d)
        );
    }
}
