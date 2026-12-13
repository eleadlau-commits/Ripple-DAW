//! Clipper: holds peaks under a ceiling by clipping them, with three curves. Hard cuts flat at
//! the ceiling; Soft is straight up to a knee below it and bends smoothly into it (`softness`
//! sets how far below); Analog is a tanh curve with a little bias, so it rounds its tops
//! unevenly and adds even harmonics as a transistor or tube stage does (a DC blocker after it
//! takes away the offset the bias leaves). The input gain drives the signal into the curve, the
//! output gain sets the level after it, and `mix` blends the dry signal back in (delayed to
//! match when the clipping runs oversampled). **Delta** plays only what the clipping takes
//! away (the driven input, delayed to line up, less the clipped signal), so what is being cut
//! can be heard on its own while setting the ceiling.
//!
//! Sources (published descriptions; no code copied):
//! * oversampling runs the curves at 2x or 4x through the Saturator's halfband filters
//!   ([`crate::inserts::Oversampler`]; Crochiere & Rabiner, *Multirate Digital Signal
//!   Processing*, 1983), so the harmonics a clipper makes above the audio band are filtered out
//!   instead of folding back down;
//! * the soft knee, linear below the knee and a tanh into the ceiling above it, is the usual
//!   soft-clipper construction (e.g. U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 4
//!   "Nonlinear processing");
//! * the biased tanh for even harmonics: D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified,
//!   physically-informed models of distortion and overdrive guitar effects pedals", DAFx-07;
//! * the DC blocker is the standard one-pole, one-zero filter (J. O. Smith, *Introduction to
//!   Digital Filters*, CCRMA, "DC blocker").
//!
//! The curves run on the signal over the ceiling (x / ceiling), so the ceiling is where they
//! flatten; after oversampling the filters may let a peak past it by a fraction of a dB, as
//! any oversampled clipper does. Nothing is allocated: the oversampling buffers and the dry
//! delay live in the device.

use ripple_device_sdk::{Check, Field, Manifest, Saved, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::inserts::{Oversampler, OS_BLOCK, OVERSAMPLE_LATENCY};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs (`core/devices/clipper.js` has the same). Never change
/// it.
pub const CODE: u16 = 91;
pub const FLOATS: usize = CLIPPER_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/clipper.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 91,
    key: "clipper",
    name: "Clipper",
    role: crate::chain::Role::Audio,
    about: "Holds peaks under a ceiling. Hard cuts them flat, Soft rounds them off, and Analog adds a slightly uneven curve. Oversampling keeps the clipping from adding harsh, unrelated tones. Input and Output set the levels, and Dry/Wet blends in the untouched sound.",
    fields: &[
        Field::flag("on", "On", true),
        Field::choice("curve", "Curve", &["hard", "soft", "analog"], 1),
        Field::linear("softness", "Softness", 0.0, 1.0, 0.3, "%")
            .param("Clipper softness"),
        Field::linear("input", "Input", -24.0, 36.0, 0.0, "dB")
            .param("Clipper input"),
        Field::linear("ceiling", "Ceiling", -36.0, 0.0, -0.3, "dB")
            .param("Clipper ceiling"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, "dB")
            .param("Clipper output"),
        Field::int("oversample", "Oversample", 1.0, 4.0, 2.0).saved(Saved::OneOf(&[1.0, 2.0, 4.0])),
        Field::linear("mix", "Dry/wet", 0.0, 1.0, 1.0, "%")
            .param("Clipper dry/wet"),
        Field::flag("delta", "Delta", false),
    ],
    param_order: &["input", "ceiling", "output", "softness", "mix"],
    presets: &[
        ("Hard Ceiling", &[("curve", Value::Name("hard")), ("ceiling", Value::Num(-1.0)), ("oversample", Value::Num(4.0))]),
        ("Gentle Round", &[("curve", Value::Name("soft")), ("softness", Value::Num(0.7)), ("input", Value::Num(3.0))]),
        ("Drum Smash", &[("curve", Value::Name("hard")), ("input", Value::Num(9.0)), ("ceiling", Value::Num(-0.5)), ("output", Value::Num(-3.0)), ("oversample", Value::Num(4.0))]),
        ("Warm Analog", &[("curve", Value::Name("analog")), ("softness", Value::Num(0.8)), ("input", Value::Num(6.0)), ("output", Value::Num(-2.0))]),
        ("Parallel Bite", &[("curve", Value::Name("hard")), ("input", Value::Num(12.0)), ("mix", Value::Num(0.4))]),
        ("Delta Listen", &[("curve", Value::Name("hard")), ("input", Value::Num(6.0)), ("ceiling", Value::Num(-6.0)), ("delta", Value::Flag(true))]),
    ],
    check: Check {
        card: "clipper",
        heard: &[("ceiling", Value::Num(-24.0)), ("curve", Value::Name("hard"))],
    },
    round_trip: Some(|v| ClipperSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

/// Its kind, with its row in the bench and the speed gate.
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "clipper", FLOATS, Role::Audio, |m| {
    Box::new(ClipperUnit(Clipper::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Clipper (soft, 4x oversampled, +12 dB in)", || {
    ClipperSettings {
        oversample: 4,
        input_db: 12.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// How the free chain runs it. Nothing here allocates, locks or blocks.
#[derive(Default)]
pub struct ClipperUnit(Clipper);

impl Unit for ClipperUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ClipperSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.settings().on {
            self.0.latency() as u64 + 2400
        } else {
            0
        }
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
    fn reduction(&self) -> f32 {
        self.0.reduction()
    }
}

// ---- The DSP ----

/// How many numbers [`ClipperSettings::from_floats`] reads.
pub const CLIPPER_FLOATS: usize = 9;
/// The dry delay's ring (a power of two above the longest oversampling latency).
const DRY: usize = 64;
/// The clipping curve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipCurve {
    Hard,
    #[default]
    Soft,
    Analog,
}

impl ClipCurve {
    /// 0 hard, 1 soft, 2 analog.
    pub fn from_index(i: u32) -> ClipCurve {
        match i {
            0 => ClipCurve::Hard,
            2 => ClipCurve::Analog,
            _ => ClipCurve::Soft,
        }
    }

    pub fn index(self) -> u32 {
        match self {
            ClipCurve::Hard => 0,
            ClipCurve::Soft => 1,
            ClipCurve::Analog => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipperSettings {
    pub on: bool,
    pub curve: ClipCurve,
    /// Soft: how far below the ceiling the knee starts, 0..1 (0 is hard). Analog: its bias
    /// (how uneven the tops are), 0..1.
    pub softness: f32,
    /// dB into the curve (-24..36), the ceiling (-36..0), dB after it (-36..12).
    pub input_db: f32,
    pub ceiling_db: f32,
    pub output_db: f32,
    /// 1, 2 or 4.
    pub oversample: u32,
    /// Dry 0 .. wet 1.
    pub mix: f32,
    /// Plays only what the clipping takes away.
    pub delta: bool,
}

impl Default for ClipperSettings {
    fn default() -> Self {
        Self {
            on: true,
            curve: ClipCurve::Soft,
            softness: 0.3,
            input_db: 0.0,
            ceiling_db: -0.3,
            output_db: 0.0,
            oversample: 2,
            mix: 1.0,
            delta: false,
        }
    }
}

impl ClipperSettings {
    /// on, curve, softness, input (dB), ceiling (dB), output (dB), oversampling, mix, delta.
    pub fn to_floats(&self) -> [f32; CLIPPER_FLOATS] {
        [
            if self.on { 1.0 } else { 0.0 },
            self.curve.index() as f32,
            self.softness,
            self.input_db,
            self.ceiling_db,
            self.output_db,
            self.oversample as f32,
            self.mix,
            if self.delta { 1.0 } else { 0.0 },
        ]
    }

    pub fn from_floats(v: &[f32]) -> ClipperSettings {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        ClipperSettings {
            on: at(0) >= 0.5,
            curve: ClipCurve::from_index(at(1).round().clamp(0.0, 2.0) as u32),
            softness: at(2).clamp(0.0, 1.0),
            input_db: at(3).clamp(-24.0, 36.0),
            ceiling_db: at(4).clamp(-36.0, 0.0),
            output_db: at(5).clamp(-36.0, 12.0),
            oversample: match at(6) as u32 {
                0 | 1 => 1,
                2 | 3 => 2,
                _ => 4,
            },
            mix: at(7).clamp(0.0, 1.0),
            delta: at(8) >= 0.5,
        }
    }
}

/// Hard clipping at ±1.
#[inline]
pub fn clip_hard(u: f32) -> f32 {
    u.clamp(-1.0, 1.0)
}

/// Soft clipping into ±1: straight up to the knee `1 - k`, then a tanh that reaches 1
/// smoothly (slope 1 where it starts, so the curve and its slope are continuous).
#[inline]
pub fn clip_soft(u: f32, k: f32) -> f32 {
    let k = k.clamp(1e-3, 1.0);
    let t = 1.0 - k;
    let a = u.abs();
    if a <= t {
        u
    } else {
        (t + k * fast_tanh((a - t) / k)).copysign(u)
    }
}

/// The analog curve: tanh with a bias `b` (offset taken off so silence stays silent), scaled
/// by 1 / (1 + tanh b) so neither side passes ±1. Its slope at 0 is (1 - tanh b), so small
/// signals lose a little level as the bias grows (at most about 1.7 dB).
#[inline]
pub fn clip_analog(u: f32, b: f32, tb: f32) -> f32 {
    (fast_tanh(u + b) - tb) / (1.0 + tb)
}

/// What the clipping took away from a frame: the driven input (lined up with the clipped
/// signal) less what came out of the curve. Zero while nothing is clipped (Hard and Soft).
#[inline]
pub fn clip_delta(driven: f32, clipped: f32) -> f32 {
    driven - clipped
}

/// The analog curve's bias for a softness 0..1.
pub fn analog_bias(softness: f32) -> f32 {
    0.2 * softness.clamp(0.0, 1.0)
}

#[derive(Debug, Clone)]
pub struct Clipper {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ClipperSettings,
    input: f32,
    ceiling: f32,
    output: f32,
    bias: f32,
    bias_tanh: f32,
    os: [Oversampler; 2],
    /// The dry signal, delayed to line up with the oversampled wet one.
    dry: [[f32; DRY]; 2],
    write: usize,
    /// The DC blocker's last input and output, per channel.
    dc: [[f32; 2]; 2],
    /// The deepest the clipping went in the last block, dB (0 or below).
    reduction: f32,
}

impl Default for Clipper {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Clipper {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut c = Self {
            fs,
            s: ClipperSettings::default(),
            input: 1.0,
            ceiling: 1.0,
            output: 1.0,
            bias: 0.0,
            bias_tanh: 0.0,
            os: Default::default(),
            dry: [[0.0; DRY]; 2],
            write: 0,
            dc: [[0.0; 2]; 2],
            reduction: 0.0,
        };
        c.set(&ClipperSettings::default());
        c
    }

    pub fn set(&mut self, s: &ClipperSettings) {
        self.s = *s;
        self.input = crate::fx::db_to_gain(s.input_db);
        self.ceiling = crate::fx::db_to_gain(s.ceiling_db);
        self.output = crate::fx::db_to_gain(s.output_db);
        self.bias = analog_bias(s.softness);
        self.bias_tanh = fast_tanh(self.bias);
    }

    pub fn settings(&self) -> &ClipperSettings {
        &self.s
    }

    /// Frames the oversampling makes the sound late.
    pub fn latency(&self) -> usize {
        if self.s.on {
            Oversampler::latency(self.s.oversample)
        } else {
            0
        }
    }

    /// How far the loudest peak of the last block went over the ceiling, as a reduction in dB
    /// (0 or below), for the meter.
    pub fn reduction(&self) -> f32 {
        self.reduction
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // The DC blocker after the drive (about 5 Hz).
        let dc_pole = ripple_dsp::smooth::dc_pole(self.fs);
        if !self.s.on {
            self.reduction = 0.0;
            return;
        }
        let n = left.len().min(right.len());
        let s = self.s;
        let (input, ceiling, output) = (self.input, self.ceiling, self.output);
        let inv = 1.0 / ceiling;
        let (k, b, tb) = (s.softness, self.bias, self.bias_tanh);
        let factor = s.oversample;
        let late = self.latency();
        debug_assert!(late < DRY && OVERSAMPLE_LATENCY[1] < DRY);
        let mut peak = 0.0f32;
        let shape = |x: &mut [f32]| match s.curve {
            ClipCurve::Hard => x
                .iter_mut()
                .for_each(|v| *v = clip_hard(*v * inv) * ceiling),
            ClipCurve::Soft => x
                .iter_mut()
                .for_each(|v| *v = clip_soft(*v * inv, k) * ceiling),
            ClipCurve::Analog => x
                .iter_mut()
                .for_each(|v| *v = clip_analog(*v * inv, b, tb) * ceiling),
        };
        let mut done = 0;
        while done < n {
            let m = (n - done).min(OS_BLOCK);
            for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
                let x = &mut ch[done..done + m];
                let mut buf = [0.0f32; OS_BLOCK];
                let buf = &mut buf[..m];
                for (y, v) in buf.iter_mut().zip(x.iter()) {
                    *y = *v * input;
                    peak = peak.max(y.abs());
                }
                if factor > 1 {
                    self.os[c].run(factor, buf, shape);
                } else {
                    shape(buf);
                }
                if s.curve == ClipCurve::Analog {
                    let [x1, y1] = &mut self.dc[c];
                    for y in buf.iter_mut() {
                        let out = *y - *x1 + dc_pole * *y1;
                        *x1 = *y;
                        *y1 = if out.abs() < 1e-20 { 0.0 } else { out };
                        *y = out;
                    }
                }
                let ring = &mut self.dry[c];
                let mut w = self.write;
                if s.delta {
                    for (v, y) in x.iter_mut().zip(buf.iter()) {
                        ring[w] = *v;
                        let dry = ring[(w + DRY - late) & (DRY - 1)];
                        *v = dry + s.mix * (clip_delta(dry * input, *y) * output - dry);
                        w = (w + 1) & (DRY - 1);
                    }
                } else {
                    for (v, y) in x.iter_mut().zip(buf.iter()) {
                        ring[w] = *v;
                        let dry = ring[(w + DRY - late) & (DRY - 1)];
                        *v = dry + s.mix * (*y * output - dry);
                        w = (w + 1) & (DRY - 1);
                    }
                }
            }
            self.write = (self.write + m) & (DRY - 1);
            done += m;
        }
        self.reduction = if peak > ceiling {
            crate::fx::gain_to_db(ceiling / peak)
        } else {
            0.0
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn run(s: ClipperSettings, x: &[f32]) -> (Vec<f32>, Clipper) {
        let mut c = Clipper::default();
        c.set(&s);
        let mut l = x.to_vec();
        let mut r = x.to_vec();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            c.process(bl, br);
        }
        (l, c)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    /// The level of `freq` in `x` (a windowed single-bin DFT).
    fn level_at(x: &[f32], freq: f32) -> f32 {
        let n = x.len() as f32;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n).cos();
            let p = std::f64::consts::TAU * freq as f64 * i as f64 / FS as f64;
            re += (v * w) as f64 * p.cos();
            im += (v * w) as f64 * p.sin();
        }
        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = ClipperSettings {
            curve: ClipCurve::Analog,
            oversample: 4,
            mix: 0.5,
            ..ClipperSettings::default()
        };
        assert_eq!(ClipperSettings::from_floats(&s.to_floats()), s);
        let w = ClipperSettings::from_floats(&[1.0, 7.0, 2.0, 99.0, 5.0, f32::NAN, 3.0]);
        assert!(w.on);
        assert_eq!(w.curve, ClipCurve::Analog);
        assert_eq!(w.softness, 1.0);
        assert_eq!(w.input_db, 36.0);
        assert_eq!(w.ceiling_db, 0.0);
        assert_eq!(w.output_db, 0.0);
        assert_eq!(w.oversample, 2);
        assert_eq!(w.mix, 0.0);
    }

    #[test]
    fn off_passes_the_sound_untouched_and_on_time() {
        let x = sine(997.0, 1.0, 4800);
        let (y, c) = run(
            ClipperSettings {
                on: false,
                input_db: 24.0,
                oversample: 4,
                ..ClipperSettings::default()
            },
            &x,
        );
        assert_eq!(x, y);
        assert_eq!(c.latency(), 0);
        assert_eq!(c.reduction(), 0.0);
    }

    #[test]
    fn the_curves_hold_the_ceiling_and_pass_small_signals() {
        for u in [-10.0f32, -1.5, -1.0, -0.3, 0.0, 0.3, 1.0, 1.5, 10.0] {
            assert!(clip_hard(u).abs() <= 1.0);
            assert!(clip_soft(u, 0.5).abs() <= 1.0 + 1e-6);
            let tb = fast_tanh(0.2);
            assert!(clip_analog(u, 0.2, tb).abs() <= 1.0 + 1e-6, "{u}");
        }
        assert_eq!(clip_soft(0.4, 0.5), 0.4);
        assert!((clip_soft(0.51, 0.5) - 0.51).abs() < 1e-3);
        assert!(clip_soft(0.9, 0.5) < 0.9);
        assert_eq!(clip_analog(0.0, 0.2, fast_tanh(0.2)), 0.0);
        // Softness 0 is hard.
        assert!((clip_soft(0.99, 0.0) - 0.99).abs() < 1e-3);
    }

    #[test]
    fn loud_input_is_held_under_the_ceiling() {
        let x = sine(997.0, 1.0, 9600);
        for curve in [ClipCurve::Hard, ClipCurve::Soft, ClipCurve::Analog] {
            for oversample in [1, 2, 4] {
                let (y, c) = run(
                    ClipperSettings {
                        curve,
                        oversample,
                        input_db: 12.0,
                        ceiling_db: -6.0,
                        ..ClipperSettings::default()
                    },
                    &x,
                );
                let p = crate::fx::gain_to_db(peak(&y[2000..]));
                // Oversampling filters may overshoot a little.
                assert!(p < -6.0 + 0.8, "{curve:?} {oversample}x {p}");
                assert!(p > -9.0, "{curve:?} {oversample}x {p}");
                assert!(c.reduction() < -10.0);
            }
        }
    }

    #[test]
    fn oversampling_folds_less_back() {
        // A high sine clipped hard makes harmonics above Nyquist; at 1x the 5th harmonic of
        // 7 kHz (35 kHz) folds to 13 kHz.
        let x = sine(7000.0, 1.0, 16_384);
        let alias = |oversample| {
            let (y, _) = run(
                ClipperSettings {
                    curve: ClipCurve::Hard,
                    oversample,
                    input_db: 12.0,
                    ceiling_db: 0.0,
                    ..ClipperSettings::default()
                },
                &x,
            );
            level_at(&y[4096..], 13_000.0)
        };
        let (a1, a4) = (alias(1), alias(4));
        assert!(a4 < a1 * 0.3, "{a1} {a4}");
    }

    #[test]
    fn analog_adds_even_harmonics_and_mix_brings_the_dry_back() {
        let x = sine(1000.0, 1.0, 16_384);
        let (soft, _) = run(
            ClipperSettings {
                input_db: 6.0,
                ..ClipperSettings::default()
            },
            &x,
        );
        let (analog, _) = run(
            ClipperSettings {
                curve: ClipCurve::Analog,
                softness: 1.0,
                input_db: 6.0,
                ..ClipperSettings::default()
            },
            &x,
        );
        assert!(level_at(&analog[4096..], 2000.0) > 10.0 * level_at(&soft[4096..], 2000.0));
        // Fully dry is the input, delayed by the oversampling's latency.
        let (dry, c) = run(
            ClipperSettings {
                input_db: 24.0,
                oversample: 4,
                mix: 0.0,
                ..ClipperSettings::default()
            },
            &x,
        );
        let late = c.latency();
        assert_eq!(late, OVERSAMPLE_LATENCY[1]);
        for i in 1000..1100 {
            assert!((dry[i] - x[i - late]).abs() < 1e-6);
        }
    }

    #[test]
    fn delta_plays_only_what_is_cut_away() {
        // Under the ceiling a hard clipper takes nothing: Delta is silent.
        let quiet = sine(997.0, 0.25, 9600);
        let s = ClipperSettings {
            curve: ClipCurve::Hard,
            oversample: 1,
            delta: true,
            ..ClipperSettings::default()
        };
        let (y, _) = run(s, &quiet);
        assert!(peak(&y) < 1e-6, "{}", peak(&y));
        // Over it, the clipped signal and Delta add back up to the driven input.
        let x = sine(997.0, 1.0, 9600);
        for (curve, oversample) in [(ClipCurve::Hard, 1), (ClipCurve::Soft, 1), (ClipCurve::Hard, 4)] {
            let base = ClipperSettings {
                curve,
                oversample,
                input_db: 6.0,
                ceiling_db: -6.0,
                ..ClipperSettings::default()
            };
            let (clipped, c) = run(base, &x);
            let (delta, _) = run(ClipperSettings { delta: true, ..base }, &x);
            let late = c.latency();
            let drive = crate::fx::db_to_gain(6.0);
            for i in 2000..2400 {
                let want = x[i - late] * drive;
                assert!((clipped[i] + delta[i] - want).abs() < 1e-4, "{curve:?} {oversample} {i}");
            }
            assert!(peak(&delta[2000..]) > 0.3);
        }
        assert_eq!(clip_delta(0.5, 0.5), 0.0);
        let r = ClipperSettings::from_floats(&ClipperSettings { delta: true, ..ClipperSettings::default() }.to_floats());
        assert!(r.delta);
        assert!(!ClipperSettings::from_floats(&[1.0; 8]).delta);
    }

    #[test]
    fn a_track_of_clipping_runs_fast_enough() {
        let mut c = Clipper::default();
        c.set(&ClipperSettings {
            oversample: 4,
            input_db: 12.0,
            ..ClipperSettings::default()
        });
        let mut l = sine(440.0, 1.0, 128);
        let mut r = l.clone();
        let t = std::time::Instant::now();
        for _ in 0..375 {
            c.process(&mut l, &mut r);
        }
        assert!(t.elapsed().as_secs_f64() < 1.0);
    }
}
