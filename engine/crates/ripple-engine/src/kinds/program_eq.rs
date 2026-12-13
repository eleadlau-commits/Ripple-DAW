//! Program EQ: a broad, gentle equaliser of the passive "program" kind, of Ripple's own design
//! (no particular unit is modelled). It has few, wide controls in steps rather than surgical
//! ones: a low boost and a low cut at one chosen frequency (boosting and cutting together
//! lifts the deep lows and scoops just above them, as broad shelves of different slopes do),
//! a high bell with a width, a high cut shelf, and an output stage that adds a little warmth
//! (mostly even harmonics) as it is driven.
//!
//! Sources (published; no code copied):
//! * the sections are R. Bristow-Johnson's cookbook shelves and bells ("Audio EQ Cookbook"),
//!   the shelves with a gentle slope (S < 1) as passive networks have;
//! * the boost-and-cut interaction of overlapping shelves: D. Self, *Small Signal Audio
//!   Design*, 3rd ed., ch. 15;
//! * the warm stage is a biased soft clip (even harmonics) with a DC blocker (D. T. Yeh,
//!   J. S. Abel and J. O. Smith, DAFx-07; J. O. Smith, *Introduction to Digital Filters*,
//!   "DC blocker").
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/program-eq.js` has the same). Never
/// change it.
pub const CODE: u16 = 123;
pub const FLOATS: usize = PROGRAM_EQ_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/programEq.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 123,
    key: "programEq",
    name: "Program EQ",
    role: crate::chain::Role::Audio,
    about: "A broad, gentle EQ of the passive kind. Boost and cut the lows at the same frequency to lift the deep end and scoop just above it. A high bell with a width, a high cut and a warm output stage finish it.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("lowFreq", "Low Freq", &["20", "30", "60", "100"], 2).saved(Saved::NumericChoice),
        Field::linear("lowBoost", "Low boost", 0.0, 10.0, 0.0, "")
            .param("Program EQ low boost"),
        Field::linear("lowCut", "Low cut", 0.0, 10.0, 0.0, "")
            .param("Program EQ low cut"),
        Field::choice("highFreq", "High Freq", &["3000", "4000", "5000", "8000", "10000", "12000", "16000"], 3).saved(Saved::NumericChoice),
        Field::linear("highBoost", "High boost", 0.0, 10.0, 0.0, "")
            .param("Program EQ high boost"),
        Field::linear("highWidth", "High width", 0.0, 1.0, 0.5, "%")
            .param("Program EQ high width"),
        Field::choice("cutFreq", "Cut Freq", &["5000", "10000", "20000"], 1).saved(Saved::NumericChoice),
        Field::linear("highCut", "High cut", 0.0, 10.0, 0.0, "")
            .param("Program EQ high cut"),
        Field::linear("drive", "Warmth", 0.0, 1.0, 0.0, "%")
            .param("Program EQ warmth"),
        Field::linear("output", "Output", -18.0, 18.0, 0.0, "dB")
            .param("Program EQ output"),
    ],
    presets: &[
        ("Low End Trick", &[("lowFreq", Value::Num(60.0)), ("lowBoost", Value::Num(5.0)), ("lowCut", Value::Num(4.0))]),
        ("Kick Thump", &[("lowFreq", Value::Num(30.0)), ("lowBoost", Value::Num(6.0)), ("highFreq", Value::Num(4000.0)), ("highBoost", Value::Num(2.0))]),
        ("Vocal Air", &[("highFreq", Value::Num(12000.0)), ("highBoost", Value::Num(4.0)), ("highWidth", Value::Num(0.8)), ("drive", Value::Num(0.2))]),
        ("Silky Top", &[("highFreq", Value::Num(10000.0)), ("highBoost", Value::Num(3.0)), ("highWidth", Value::Num(1.0)), ("cutFreq", Value::Num(20000.0)), ("highCut", Value::Num(2.0))]),
        ("Warm Master", &[("lowFreq", Value::Num(30.0)), ("lowBoost", Value::Num(2.0)), ("highFreq", Value::Num(16000.0)), ("highBoost", Value::Num(2.0)), ("highWidth", Value::Num(1.0)), ("drive", Value::Num(0.35))]),
        ("Vintage Dull", &[("cutFreq", Value::Num(5000.0)), ("highCut", Value::Num(6.0)), ("drive", Value::Num(0.6))]),
    ],
    check: Check {
        card: "program-eq",
        heard: &[("output", Value::Num(-18.0))],
    },
    round_trip: Some(|v| ProgramEqSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "programEq", FLOATS, Role::Audio, |m| {
    Box::new(ProgramEqUnit(ProgramEq::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Program EQ (low boost and cut, high bell, warmth)", || {
    ProgramEqSettings {
        low_boost: 6.0,
        low_cut: 4.0,
        high_boost: 5.0,
        high_cut: 2.0,
        drive: 0.5,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct ProgramEqUnit(ProgramEq);

impl Unit for ProgramEqUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ProgramEqSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- Settings ----

pub const PROGRAM_EQ_FLOATS: usize = 11;
/// The low band's frequencies, the high bell's and the high cut's (the page's lists).
pub const LOW_FREQS: [f32; 4] = [20.0, 30.0, 60.0, 100.0];
pub const HIGH_FREQS: [f32; 7] = [3000.0, 4000.0, 5000.0, 8000.0, 10_000.0, 12_000.0, 16_000.0];
pub const CUT_FREQS: [f32; 3] = [5000.0, 10_000.0, 20_000.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgramEqSettings {
    pub on: bool,
    /// Index into [`LOW_FREQS`]; boost and cut, 0..10 steps each.
    pub low_freq: usize,
    pub low_boost: f32,
    pub low_cut: f32,
    /// Index into [`HIGH_FREQS`]; boost 0..10; width 0 (narrow) .. 1 (broad).
    pub high_freq: usize,
    pub high_boost: f32,
    pub high_width: f32,
    /// Index into [`CUT_FREQS`]; cut 0..10.
    pub cut_freq: usize,
    pub high_cut: f32,
    /// The warm stage, 0..1, and the output (-18..18 dB).
    pub drive: f32,
    pub output_db: f32,
}

impl Default for ProgramEqSettings {
    fn default() -> Self {
        Self {
            on: true,
            low_freq: 2,
            low_boost: 0.0,
            low_cut: 0.0,
            high_freq: 3,
            high_boost: 0.0,
            high_width: 0.5,
            cut_freq: 1,
            high_cut: 0.0,
            drive: 0.0,
            output_db: 0.0,
        }
    }
}

impl ProgramEqSettings {
    /// on, low freq (index), low boost, low cut, high freq (index), high boost, high width,
    /// cut freq (index), high cut, drive, output.
    pub fn to_floats(&self) -> [f32; PROGRAM_EQ_FLOATS] {
        [
            self.on as u32 as f32,
            self.low_freq as f32,
            self.low_boost,
            self.low_cut,
            self.high_freq as f32,
            self.high_boost,
            self.high_width,
            self.cut_freq as f32,
            self.high_cut,
            self.drive,
            self.output_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        let pick = |i: usize, n: usize| (at(i).round().max(0.0) as usize).min(n - 1);
        Self {
            on: at(0) >= 0.5,
            low_freq: pick(1, LOW_FREQS.len()),
            low_boost: at(2).clamp(0.0, 10.0),
            low_cut: at(3).clamp(0.0, 10.0),
            high_freq: pick(4, HIGH_FREQS.len()),
            high_boost: at(5).clamp(0.0, 10.0),
            high_width: at(6).clamp(0.0, 1.0),
            cut_freq: pick(7, CUT_FREQS.len()),
            high_cut: at(8).clamp(0.0, 10.0),
            drive: at(9).clamp(0.0, 1.0),
            output_db: at(10).clamp(-18.0, 18.0),
        }
    }
}

// ---- Pure arithmetic ----

/// A gentle shelf (slope `s` < 1: broader than the cookbook's slope-1 shelf), low or high.
pub fn gentle_shelf(low: bool, freq: f32, db: f32, slope: f64) -> Coefs {
    gentle_shelf_at(low, freq, db, slope, crate::SAMPLE_RATE as f64)
}

/// [`gentle_shelf`] at sample rate `fs`.
pub fn gentle_shelf_at(low: bool, freq: f32, db: f32, slope: f64, fs: f64) -> Coefs {
    if db == 0.0 {
        return Coefs::IDENTITY;
    }
    let a = 10f64.powf(db as f64 / 40.0);
    let w = std::f64::consts::TAU * (freq as f64).clamp(10.0, fs * 0.45) / fs;
    let (c, sn) = (w.cos(), w.sin());
    let alpha = sn / 2.0 * ((a + 1.0 / a) * (1.0 / slope - 1.0) + 2.0).max(1e-6).sqrt();
    let k = 2.0 * a.sqrt() * alpha;
    let g = if low { 1.0 } else { -1.0 };
    let b = [
        a * ((a + 1.0) - g * (a - 1.0) * c + k),
        g * 2.0 * a * ((a - 1.0) - g * (a + 1.0) * c),
        a * ((a + 1.0) - g * (a - 1.0) * c - k),
    ];
    let d = [
        (a + 1.0) + g * (a - 1.0) * c + k,
        -g * 2.0 * ((a - 1.0) + g * (a + 1.0) * c),
        (a + 1.0) + g * (a - 1.0) * c - k,
    ];
    Coefs {
        b0: (b[0] / d[0]) as f32,
        b1: (b[1] / d[0]) as f32,
        b2: (b[2] / d[0]) as f32,
        a1: (d[1] / d[0]) as f32,
        a2: (d[2] / d[0]) as f32,
    }
}

/// The sections for `s`: the low boost, the low cut (a little higher and steeper, so the two
/// together leave a dip above the boost), the high bell, the high cut.
pub fn sections(s: &ProgramEqSettings) -> [Coefs; 4] {
    sections_at(s, crate::SAMPLE_RATE as f64)
}

/// [`sections`] at sample rate `fs`.
pub fn sections_at(s: &ProgramEqSettings, fs: f64) -> [Coefs; 4] {
    let lf = LOW_FREQS[s.low_freq];
    let hf = HIGH_FREQS[s.high_freq];
    [
        gentle_shelf_at(true, lf * 1.2, 1.5 * s.low_boost, 0.5, fs),
        gentle_shelf_at(true, lf * 3.0, -s.low_cut, 0.8, fs),
        Coefs::peak_at(hf, 1.6 * s.high_boost, 2.4 - 2.0 * s.high_width, fs),
        gentle_shelf_at(false, CUT_FREQS[s.cut_freq], -1.6 * s.high_cut, 0.6, fs),
    ]
}

/// The filters' response at `freq`, dB, with the output gain: for tests and the card.
pub fn response_db(s: &ProgramEqSettings, freq: f32) -> f32 {
    let g: f32 = sections(s).iter().map(|c| c.magnitude(freq)).product();
    crate::fx::gain_to_db(g * db_to_gain(s.output_db))
}

/// The warm stage's curve before its DC blocker: a soft clip with a bias that grows with
/// `drive` (0..1), its small-signal gain held at 1. 0 passes the sound untouched.
#[inline]
pub fn warm(x: f32, drive: f32, bias: f32, bias_tanh: f32) -> f32 {
    if drive <= 0.0 {
        return x;
    }
    let g = 1.0 + 2.0 * drive;
    // d/dx tanh(g x + b) at 0 is g (1 - tanh² b).
    (fast_tanh(g * x + bias) - bias_tanh) / (g * (1.0 - bias_tanh * bias_tanh))
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct ProgramEq {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ProgramEqSettings,
    filters: [Biquad; 4],
    gain: f32,
    target: f32,
    bias: f32,
    bias_tanh: f32,
    dc: [[f32; 2]; 2],
}

impl Default for ProgramEq {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            filters: Default::default(),
            gain: Default::default(),
            target: Default::default(),
            bias: Default::default(),
            bias_tanh: Default::default(),
            dc: Default::default(),
        }
    }
}

impl ProgramEq {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &ProgramEqSettings) {
        for (f, c) in self.filters.iter_mut().zip(sections_at(s, self.fs as f64)) {
            f.set(c);
        }
        self.target = db_to_gain(s.output_db);
        if self.gain == 0.0 {
            self.gain = self.target;
        }
        self.bias = 0.25 * s.drive;
        self.bias_tanh = fast_tanh(self.bias);
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // The DC blocker after the drive (about 5 Hz).
        let dc_pole = ripple_dsp::smooth::dc_pole(self.fs);
        if !self.s.on {
            self.gain = self.target;
            return;
        }
        Biquad::cascade(&mut self.filters, left, right);
        let (from, to, drive) = (self.gain, self.target, self.s.drive);
        let (b, tb) = (self.bias, self.bias_tanh);
        let n = left.len().max(1);
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let [x1, y1] = &mut self.dc[c];
            for (i, v) in ch.iter_mut().enumerate() {
                let g = if from == to {
                    to
                } else {
                    from + (to - from) * (i + 1) as f32 / n as f32
                };
                let mut y = warm(*v, drive, b, tb);
                if drive > 0.0 {
                    let out = y - *x1 + dc_pole * *y1;
                    *x1 = y;
                    *y1 = if out.abs() < 1e-20 { 0.0 } else { out };
                    y = out;
                }
                *v = y * g;
            }
        }
        self.gain = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn run(s: ProgramEqSettings, f: f32, amp: f32) -> (Vec<f32>, Vec<f32>) {
        let x: Vec<f32> = (0..24_000)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect();
        let mut e = ProgramEq::default();
        e.set(&s);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b);
        }
        (x, l)
    }

    fn level(s: ProgramEqSettings, f: f32) -> f32 {
        let (x, y) = run(s, f, 0.3);
        let rms = |v: &[f32]| (v.iter().map(|y| y * y).sum::<f32>() / v.len() as f32).sqrt();
        crate::fx::gain_to_db(rms(&y[8000..]) / rms(&x[8000..]))
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = ProgramEqSettings {
            low_freq: 1,
            low_boost: 5.0,
            high_freq: 6,
            cut_freq: 2,
            drive: 0.3,
            ..Default::default()
        };
        assert_eq!(ProgramEqSettings::from_floats(&s.to_floats()), s);
        let w = ProgramEqSettings::from_floats(&[1.0, 9.0, 20.0, -1.0, -3.0, f32::NAN, 2.0]);
        assert_eq!((w.low_freq, w.low_boost, w.low_cut, w.high_freq), (3, 10.0, 0.0, 0));
        assert_eq!(w.high_width, 1.0);
    }

    #[test]
    fn flat_at_rest_and_each_control_where_it_should_be() {
        let flat = ProgramEqSettings::default();
        for f in [30.0, 1000.0, 14_000.0] {
            assert!(level(flat, f).abs() < 0.05, "{f}");
            assert!(response_db(&flat, f).abs() < 0.01);
        }
        let boost = ProgramEqSettings {
            low_boost: 8.0,
            ..flat
        };
        assert!(level(boost, 30.0) > 6.0);
        assert!(level(boost, 3000.0).abs() < 0.5);
        // Boost and cut together: the deep lows still up, a dip above them.
        let both = ProgramEqSettings {
            low_cut: 8.0,
            ..boost
        };
        assert!(response_db(&both, 25.0) > 2.0, "{}", response_db(&both, 25.0));
        let dip = (100..600)
            .map(|f| response_db(&both, f as f32))
            .fold(f32::MAX, f32::min);
        assert!(dip < -2.0, "{dip}");
        let air = ProgramEqSettings {
            high_boost: 8.0,
            high_freq: 4,
            ..flat
        };
        assert!(level(air, 10_000.0) > 10.0);
        let broad = ProgramEqSettings {
            high_width: 1.0,
            ..air
        };
        assert!(response_db(&broad, 5000.0) > response_db(&air, 5000.0) + 1.0);
        let dark = ProgramEqSettings {
            high_cut: 10.0,
            cut_freq: 0,
            ..flat
        };
        assert!(level(dark, 15_000.0) < -8.0);
    }

    #[test]
    fn warmth_adds_even_harmonics_and_leaves_no_offset() {
        let s = ProgramEqSettings {
            drive: 1.0,
            ..Default::default()
        };
        let (_, y) = run(s, 1000.0, 0.8);
        let tail = &y[12_000..];
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!(mean.abs() < 1e-3, "{mean}");
        let bin = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in tail.iter().enumerate() {
                let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt() / tail.len() as f64
        };
        assert!(bin(2000.0) > 1e-3, "{}", bin(2000.0));
        assert!((warm(0.001, 1.0, 0.25, fast_tanh(0.25)) - 0.001).abs() < 2e-5);
    }
}
