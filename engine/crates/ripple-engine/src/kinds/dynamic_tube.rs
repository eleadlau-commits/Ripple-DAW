//! Dynamic Tube: tube-style saturation whose bias follows the input's level. Three tubes: A is
//! clean until the signal passes a high threshold, then turns bright; B has a lower threshold
//! and a sharper edge; C is rough and uneven (it clips its negative side early, so it rattles).
//! Bias pushes the curve off centre (more even harmonics, more grit); Envelope moves the bias
//! with the input's level (positive: louder is dirtier; negative: louder is cleaner), with its
//! own attack and release. Tone tilts the result brighter or darker; Output and Dry/Wet follow.
//!
//! Sources (published; no code copied):
//! * the biased, asymmetric soft clipper as a tube stage's static curve: J. Pakarinen and D. T.
//!   Yeh, "A review of digital techniques for modeling vacuum-tube guitar amplifiers", Computer
//!   Music Journal 33(2), 2009, section 3 ("static waveshaping"); D. T. Yeh, J. S. Abel and J. O.
//!   Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects
//!   pedals", DAFx-07;
//! * the envelope follower is the usual peak detector with separate attack and release
//!   (U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 4);
//! * the tilt is a one-pole split at 800 Hz with the two halves weighted against each other, and
//!   the DC blocker the one-pole, one-zero filter (J. O. Smith, *Introduction to Digital
//!   Filters*, "DC blocker").
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::fx::db_to_gain;
use crate::fx2::flush;
use ripple_dsp::smooth::one_pole_at;
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/dynamic-tube.js` has the same). Never
/// change it.
pub const CODE: u16 = 89;
pub const FLOATS: usize = TUBE_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/dynamicTube.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 89,
    key: "dynamicTube",
    name: "Dynamic Tube",
    role: crate::chain::Role::Audio,
    about: "Tube-style saturation whose bias moves with the input level. Tube A stays clean until it is pushed hard, B bends sooner, C is rough. Bias pushes the curve off centre, Envelope makes the level move the bias, and Tone tilts the result brighter or darker.",
    fields: &[
        Field::flag("on", "On", true),
        Field::linear("drive", "Drive", -12.0, 36.0, 6.0, "dB")
            .param("Dynamic Tube drive"),
        Field::choice("tube", "Tube", &["a", "b", "c"], 0),
        Field::linear("bias", "Bias", 0.0, 1.0, 0.3, "%")
            .param("Dynamic Tube bias"),
        Field::linear("envelope", "Envelope", -3.0, 3.0, 0.0, "")
            .param("Dynamic Tube envelope"),
        Field::linear("attack", "Attack", 0.1, 1000.0, 10.0, ""),
        Field::linear("release", "Release", 1.0, 3000.0, 200.0, ""),
        Field::linear("tone", "Tone", -1.0, 1.0, 0.0, "")
            .param("Dynamic Tube tone"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, "dB")
            .param("Dynamic Tube output"),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Dynamic Tube dry/wet"),
    ],
    presets: &[
        ("Warm Glow", &[("tube", Value::Name("a")), ("drive", Value::Num(9.0)), ("bias", Value::Num(0.4)), ("tone", Value::Num(-0.2))]),
        ("Breathing Drums", &[("tube", Value::Name("b")), ("drive", Value::Num(12.0)), ("bias", Value::Num(0.1)), ("envelope", Value::Num(2.0)), ("attack", Value::Num(5.0)), ("release", Value::Num(120.0))]),
        ("Rattle", &[("tube", Value::Name("c")), ("drive", Value::Num(18.0)), ("bias", Value::Num(0.7)), ("output", Value::Num(-6.0))]),
        ("Clean Until Loud", &[("tube", Value::Name("a")), ("drive", Value::Num(4.0)), ("bias", Value::Num(0.0)), ("envelope", Value::Num(1.5))]),
        ("Parallel Grit", &[("tube", Value::Name("c")), ("drive", Value::Num(24.0)), ("mix", Value::Num(0.35)), ("output", Value::Num(-6.0))]),
    ],
    check: Check {
        card: "dynamic-tube",
        heard: &[("drive", Value::Num(36.0)), ("tube", Value::Name("c")), ("output", Value::Num(-24.0))],
    },
    round_trip: Some(|v| TubeSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "dynamicTube", FLOATS, Role::Audio, |m| {
    Box::new(DynamicTubeUnit(DynamicTube::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Dynamic Tube (C, +18 dB, envelope)", || {
    TubeSettings {
        tube: TubeKind::C,
        drive_db: 18.0,
        envelope: 1.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct DynamicTubeUnit(DynamicTube);

impl Unit for DynamicTubeUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&TubeSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.s.on {
            2400
        } else {
            0
        }
    }
}

// ---- Settings ----

pub const TUBE_FLOATS: usize = 10;
#[cfg(test)]
const FS: f32 = crate::SAMPLE_RATE as f32;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TubeKind {
    #[default]
    A,
    B,
    C,
}

impl TubeKind {
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => TubeKind::B,
            2 => TubeKind::C,
            _ => TubeKind::A,
        }
    }
    pub fn index(self) -> u32 {
        self as u32
    }
    /// Where the curve starts to bend (of full scale), how hard the negative side is pushed
    /// (1: even), and how far bias moves the curve.
    fn shape(self) -> (f32, f32, f32) {
        match self {
            TubeKind::A => (0.7, 1.0, 0.35),
            TubeKind::B => (0.35, 1.3, 0.5),
            TubeKind::C => (0.12, 2.2, 0.8),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TubeSettings {
    pub on: bool,
    /// dB into the tube (-12..36).
    pub drive_db: f32,
    pub tube: TubeKind,
    /// 0..1: how far off centre the tube sits.
    pub bias: f32,
    /// -3..3: how much the input's level adds to (or takes from) the bias.
    pub envelope: f32,
    /// The envelope's attack and release, ms.
    pub attack_ms: f32,
    pub release_ms: f32,
    /// -1 (dark) .. 1 (bright).
    pub tone: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for TubeSettings {
    fn default() -> Self {
        Self {
            on: true,
            drive_db: 6.0,
            tube: TubeKind::A,
            bias: 0.3,
            envelope: 0.0,
            attack_ms: 10.0,
            release_ms: 200.0,
            tone: 0.0,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl TubeSettings {
    /// on, drive (dB), tube (A B C), bias, envelope, attack (ms), release (ms), tone, output
    /// (dB), mix.
    pub fn to_floats(&self) -> [f32; TUBE_FLOATS] {
        [
            self.on as u32 as f32,
            self.drive_db,
            self.tube.index() as f32,
            self.bias,
            self.envelope,
            self.attack_ms,
            self.release_ms,
            self.tone,
            self.output_db,
            self.mix,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            drive_db: at(1).clamp(-12.0, 36.0),
            tube: TubeKind::from_index(at(2).round().clamp(0.0, 2.0) as u32),
            bias: at(3).clamp(0.0, 1.0),
            envelope: at(4).clamp(-3.0, 3.0),
            attack_ms: at(5).clamp(0.1, 1000.0),
            release_ms: at(6).clamp(1.0, 3000.0),
            tone: at(7).clamp(-1.0, 1.0),
            output_db: at(8).clamp(-36.0, 12.0),
            mix: at(9).clamp(0.0, 1.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The tube's curve at input `u` with bias `b` (0..1, already moved by the envelope): straight
/// below its threshold, a tanh knee above it, the negative side pushed harder, the bias moving
/// the working point off centre (its own offset taken away, so silence stays silent).
pub fn tube_curve(kind: TubeKind, u: f32, b: f32) -> f32 {
    let (t, neg, reach) = kind.shape();
    let off = reach * b.clamp(0.0, 1.0);
    let f = |x: f32| -> f32 {
        let x = if x < 0.0 { x * neg } else { x };
        let a = x.abs();
        let y = if a <= t {
            x
        } else {
            let k = 1.0 - t;
            (t + k * fast_tanh((a - t) / k.max(1e-3))).copysign(x)
        };
        if y < 0.0 {
            y / neg
        } else {
            y
        }
    };
    f(u + off) - f(off)
}

/// A one-pole follower's coefficient for `ms`.
fn follow(ms: f32, fs: f32) -> f32 {
    one_pole_at(1000.0 / (std::f32::consts::TAU * ms.max(0.01)), fs)
}

/// The tone's two weights (low, high) for a tilt of -1..1: ±6 dB at the ends, either side of
/// 800 Hz.
pub fn tilt(tone: f32) -> (f32, f32) {
    let t = tone.clamp(-1.0, 1.0);
    (db_to_gain(-6.0 * t), db_to_gain(6.0 * t))
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct DynamicTube {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: TubeSettings,
    drive: f32,
    out: f32,
    att: f32,
    rel: f32,
    env: f32,
    lows: [f32; 2],
    split: f32,
    dc: [[f32; 2]; 2],
    tilt: (f32, f32),
}

impl Default for DynamicTube {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl DynamicTube {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut t = Self {
            fs,
            s: TubeSettings::default(),
            drive: 1.0,
            out: 1.0,
            att: 0.0,
            rel: 0.0,
            env: 0.0,
            lows: [0.0; 2],
            split: one_pole_at(800.0, fs),
            dc: [[0.0; 2]; 2],
            tilt: (1.0, 1.0),
        };
        t.set(&TubeSettings::default());
        t
    }

    pub fn set(&mut self, s: &TubeSettings) {
        self.s = *s;
        self.drive = db_to_gain(s.drive_db);
        // Most of the drive is made up for, so turning it up changes colour more than level.
        self.out = db_to_gain(s.output_db) / self.drive.sqrt().max(1.0);
        self.att = follow(s.attack_ms, self.fs);
        self.rel = follow(s.release_ms, self.fs);
        self.tilt = tilt(s.tone);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // The DC blocker after the drive (about 5 Hz).
        let dc_pole = ripple_dsp::smooth::dc_pole(self.fs);
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (lo, hi) = self.tilt;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let level = 0.5 * (l.abs() + r.abs()) * self.drive;
            let a = if level > self.env { self.att } else { self.rel };
            self.env += a * (level - self.env);
            let b = (s.bias + s.envelope * self.env.min(2.0)).clamp(0.0, 1.0);
            for (c, v) in [&mut *l, &mut *r].into_iter().enumerate() {
                let dry = *v;
                let y = tube_curve(s.tube, dry * self.drive, b);
                // DC blocker: the bias leaves an offset that moves with the envelope.
                let [x1, y1] = &mut self.dc[c];
                let y = {
                    let o = y - *x1 + dc_pole * *y1;
                    *x1 = y;
                    *y1 = o;
                    o
                };
                let low = &mut self.lows[c];
                *low += self.split * (y - *low);
                let toned = lo * *low + hi * (y - *low);
                *v = dry + s.mix * (toned * self.out - dry);
            }
        }
        flush(&mut self.env);
        for v in self.lows.iter_mut().chain(self.dc.iter_mut().flatten()) {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect()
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

    fn run(s: TubeSettings, x: &[f32]) -> Vec<f32> {
        let mut t = DynamicTube::default();
        t.set(&s);
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            t.process(a, b);
        }
        assert!(l.iter().all(|v| v.is_finite()));
        l
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = TubeSettings {
            tube: TubeKind::C,
            envelope: -2.0,
            ..Default::default()
        };
        assert_eq!(TubeSettings::from_floats(&s.to_floats()), s);
        let w = TubeSettings::from_floats(&[1.0, 99.0, 7.0, 2.0, -9.0, 0.0, f32::NAN]);
        assert_eq!((w.drive_db, w.tube, w.bias, w.envelope), (36.0, TubeKind::C, 1.0, -3.0));
        assert_eq!((w.attack_ms, w.release_ms), (0.1, 1.0));
    }

    #[test]
    fn the_curves_are_quiet_at_rest_and_bend_where_they_should() {
        for k in [TubeKind::A, TubeKind::B, TubeKind::C] {
            for b in [0.0, 0.5, 1.0] {
                assert!(tube_curve(k, 0.0, b).abs() < 1e-6);
            }
        }
        // A is straight for small signals without bias; C bends early.
        assert!((tube_curve(TubeKind::A, 0.3, 0.0) - 0.3).abs() < 1e-6);
        assert!(tube_curve(TubeKind::C, 0.6, 0.0) < 0.58);
        assert!(tube_curve(TubeKind::A, 5.0, 0.0) <= 1.0);
        let (l, h) = tilt(1.0);
        assert!(h > 1.9 && l < 0.51);
    }

    #[test]
    fn drive_and_bias_add_harmonics() {
        let x = sine(500.0, 0.5, 24_000);
        let h2 = |s| level_at(&run(s, &x)[4000..], 1000.0);
        let h3 = |s| level_at(&run(s, &x)[4000..], 1500.0);
        let clean = TubeSettings {
            drive_db: 0.0,
            bias: 0.0,
            ..Default::default()
        };
        let hot = TubeSettings {
            drive_db: 24.0,
            bias: 0.0,
            tube: TubeKind::A,
            ..Default::default()
        };
        let biased = TubeSettings { bias: 1.0, ..hot };
        assert!(h3(hot) > 20.0 * h3(clean).max(1e-6));
        assert!(h2(biased) > 5.0 * h2(hot).max(1e-6));
        // Dry is dry.
        let dry = run(TubeSettings { mix: 0.0, ..hot }, &x);
        assert!(dry.iter().zip(&x).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn the_envelope_moves_the_bias_with_the_level() {
        // Louder input with a positive envelope: more even harmonic than the same with none.
        let x = sine(500.0, 0.7, 24_000);
        let s = TubeSettings {
            drive_db: 12.0,
            bias: 0.0,
            tube: TubeKind::A,
            ..Default::default()
        };
        let h2 = |s| level_at(&run(s, &x)[4000..], 1000.0);
        assert!(h2(TubeSettings { envelope: 3.0, ..s }) > 5.0 * h2(s).max(1e-6));
    }
}
