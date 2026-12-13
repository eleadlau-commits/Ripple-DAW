//! Console EQ: the full equaliser of a large-format console's channel strip, of Ripple's own
//! design (no particular desk is modelled). A high pass and a low pass, a low band and a high
//! band that are shelves or bells, two sweepable mid bells whose width narrows as their gain
//! grows, a drive stage that rounds the peaks as a console's line amplifier does when pushed,
//! and an output gain. M25 voices the drive as the class A amplifier of a British console
//! (the character Live 13's release notes give its console EQ and drive): a single-ended
//! stage is biased off centre, so it rounds one side of the wave before the other and adds
//! mostly the second harmonic, rather than a symmetric clip's odd ones.
//!
//! Sources (published; no code copied):
//! * every section is R. Bristow-Johnson's cookbook biquad ("Audio EQ Cookbook");
//! * the gain-dependent ("proportional") Q of console bells: D. Self, *Small Signal Audio
//!   Design*, 3rd ed. (Focal Press 2020), ch. 15 "Variable-frequency equalisers";
//! * the drive stage is a biased tanh soft clip scaled to unity gain for small signals, with a
//!   DC blocker after it (U. Zölzer (ed.), *DAFX*, 2nd ed., Wiley 2011, ch. 4 "Nonlinear
//!   processing": asymmetric clipping and its even harmonics); a single-ended class A stage's
//!   even-order distortion: D. Self, *Small Signal Audio Design*, ch. 2.
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/console-eq.js` has the same). Never
/// change it.
pub const CODE: u16 = 122;
pub const FLOATS: usize = CONSOLE_EQ_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/consoleEq.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 122,
    key: "consoleEq",
    name: "Console EQ",
    role: crate::chain::Role::Audio,
    about: "A large British console’s channel EQ: high and low pass, low and high bands that are shelves or bells, and two sweepable mids that narrow as you boost. Its class A drive warms the sound with mostly even harmonics, and an output gain sets the level.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("highPass", "High Pass", false),
        Field::log("hpFreq", "High pass", 20.0, 400.0, 80.0, "Hz")
            .param("Console EQ high pass"),
        Field::log("lpFreq", "Low pass", 3000.0, 20000.0, 20000.0, "Hz")
            .param("Console EQ low pass"),
        Field::linear("low", "Low", -16.0, 16.0, 0.0, "dB")
            .param("Console EQ low"),
        Field::log("lowFreq", "Low freq", 30.0, 450.0, 100.0, "Hz")
            .param("Console EQ low freq"),
        Field::flag("lowBell", "Low Bell", false),
        Field::linear("lowMid", "Low mid", -16.0, 16.0, 0.0, "dB")
            .param("Console EQ low mid"),
        Field::log("lowMidFreq", "Low mid freq", 200.0, 2500.0, 600.0, "Hz")
            .param("Console EQ low mid freq"),
        Field::linear("lowMidQ", "Low Mid Q", 0.4, 4.0, 1.0, ""),
        Field::linear("highMid", "High mid", -16.0, 16.0, 0.0, "dB")
            .param("Console EQ high mid"),
        Field::log("highMidFreq", "High mid freq", 600.0, 7000.0, 2500.0, "Hz")
            .param("Console EQ high mid freq"),
        Field::linear("highMidQ", "High Mid Q", 0.4, 4.0, 1.0, ""),
        Field::linear("high", "High", -16.0, 16.0, 0.0, "dB")
            .param("Console EQ high"),
        Field::log("highFreq", "High freq", 1500.0, 16000.0, 8000.0, "Hz")
            .param("Console EQ high freq"),
        Field::flag("highBell", "High Bell", false),
        Field::linear("drive", "Drive", 0.0, 1.0, 0.0, "%")
            .param("Console EQ drive"),
        Field::linear("output", "Output", -18.0, 18.0, 0.0, "dB")
            .param("Console EQ output"),
    ],
    param_order: &["low", "lowFreq", "lowMid", "lowMidFreq", "highMid", "highMidFreq", "high", "highFreq", "hpFreq", "lpFreq", "drive", "output"],
    presets: &[
        ("Vocal Presence", &[("highPass", Value::Flag(true)), ("hpFreq", Value::Num(90.0)), ("lowMid", Value::Num(-3.0)), ("lowMidFreq", Value::Num(300.0)), ("highMid", Value::Num(3.0)), ("highMidFreq", Value::Num(3500.0)), ("high", Value::Num(2.0)), ("highFreq", Value::Num(10000.0))]),
        ("Kick Punch", &[("low", Value::Num(5.0)), ("lowFreq", Value::Num(60.0)), ("lowBell", Value::Flag(true)), ("lowMid", Value::Num(-5.0)), ("lowMidFreq", Value::Num(400.0)), ("highMid", Value::Num(3.0)), ("highMidFreq", Value::Num(3500.0))]),
        ("Snare Crack", &[("highPass", Value::Flag(true)), ("hpFreq", Value::Num(70.0)), ("low", Value::Num(2.0)), ("lowFreq", Value::Num(200.0)), ("lowBell", Value::Flag(true)), ("lowMid", Value::Num(-3.0)), ("lowMidFreq", Value::Num(700.0)), ("high", Value::Num(4.0)), ("highFreq", Value::Num(6000.0))]),
        ("Acoustic Air", &[("highPass", Value::Flag(true)), ("hpFreq", Value::Num(60.0)), ("lowMid", Value::Num(-2.0)), ("lowMidFreq", Value::Num(250.0)), ("high", Value::Num(3.0)), ("highFreq", Value::Num(12000.0))]),
        ("Driven Bus", &[("drive", Value::Num(0.6)), ("low", Value::Num(1.5)), ("high", Value::Num(1.5)), ("output", Value::Num(-2.0))]),
        ("Class A Drive", &[("drive", Value::Num(0.75)), ("output", Value::Num(-3.0))]),
        ("Warm Console", &[("drive", Value::Num(0.35)), ("low", Value::Num(1.0)), ("lowFreq", Value::Num(100.0)), ("high", Value::Num(1.0)), ("highFreq", Value::Num(12000.0))]),
        ("Lo-Fi Band", &[("highPass", Value::Flag(true)), ("hpFreq", Value::Num(300.0)), ("lpFreq", Value::Num(4000.0)), ("highMid", Value::Num(4.0)), ("highMidFreq", Value::Num(1800.0)), ("drive", Value::Num(0.5))]),
    ],
    check: Check {
        card: "console-eq",
        heard: &[("output", Value::Num(-18.0))],
    },
    round_trip: Some(|v| ConsoleEqSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "consoleEq", FLOATS, Role::Audio, |m| {
    Box::new(ConsoleEqUnit(ConsoleEq::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Console EQ (filters, four bands, drive)", || {
    ConsoleEqSettings {
        high_pass: true,
        low_db: 4.0,
        lm_db: -5.0,
        hm_db: 3.0,
        high_db: 2.0,
        drive: 0.6,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct ConsoleEqUnit(ConsoleEq);

impl Unit for ConsoleEqUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ConsoleEqSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- Settings ----

pub const CONSOLE_EQ_FLOATS: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConsoleEqSettings {
    pub on: bool,
    pub high_pass: bool,
    /// The high pass (20..400 Hz) and the low pass (3..20 kHz; 20 kHz is off).
    pub hp_freq: f32,
    pub lp_freq: f32,
    /// The low band: dB (-16..16), Hz (30..450), a bell rather than a shelf.
    pub low_db: f32,
    pub low_freq: f32,
    pub low_bell: bool,
    /// The low-mid bell: dB (-16..16), Hz (200..2500), Q (0.4..4).
    pub lm_db: f32,
    pub lm_freq: f32,
    pub lm_q: f32,
    /// The high-mid bell: dB (-16..16), Hz (600..7000), Q (0.4..4).
    pub hm_db: f32,
    pub hm_freq: f32,
    pub hm_q: f32,
    /// The high band: dB (-16..16), Hz (1.5..16 kHz), a bell rather than a shelf.
    pub high_db: f32,
    pub high_freq: f32,
    pub high_bell: bool,
    /// The drive stage, 0..1, and the output (-18..18 dB).
    pub drive: f32,
    pub output_db: f32,
}

impl Default for ConsoleEqSettings {
    fn default() -> Self {
        Self {
            on: true,
            high_pass: false,
            hp_freq: 80.0,
            lp_freq: 20_000.0,
            low_db: 0.0,
            low_freq: 100.0,
            low_bell: false,
            lm_db: 0.0,
            lm_freq: 600.0,
            lm_q: 1.0,
            hm_db: 0.0,
            hm_freq: 2500.0,
            hm_q: 1.0,
            high_db: 0.0,
            high_freq: 8000.0,
            high_bell: false,
            drive: 0.0,
            output_db: 0.0,
        }
    }
}

impl ConsoleEqSettings {
    /// on, high pass, hp freq, lp freq, low dB, low freq, low bell, low-mid dB, freq, Q,
    /// high-mid dB, freq, Q, high dB, high freq, high bell, drive, output.
    pub fn to_floats(&self) -> [f32; CONSOLE_EQ_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            b(self.high_pass),
            self.hp_freq,
            self.lp_freq,
            self.low_db,
            self.low_freq,
            b(self.low_bell),
            self.lm_db,
            self.lm_freq,
            self.lm_q,
            self.hm_db,
            self.hm_freq,
            self.hm_q,
            self.high_db,
            self.high_freq,
            b(self.high_bell),
            self.drive,
            self.output_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            high_pass: at(1) >= 0.5,
            hp_freq: at(2).clamp(20.0, 400.0),
            lp_freq: at(3).clamp(3000.0, 20_000.0),
            low_db: at(4).clamp(-16.0, 16.0),
            low_freq: at(5).clamp(30.0, 450.0),
            low_bell: at(6) >= 0.5,
            lm_db: at(7).clamp(-16.0, 16.0),
            lm_freq: at(8).clamp(200.0, 2500.0),
            lm_q: at(9).clamp(0.4, 4.0),
            hm_db: at(10).clamp(-16.0, 16.0),
            hm_freq: at(11).clamp(600.0, 7000.0),
            hm_q: at(12).clamp(0.4, 4.0),
            high_db: at(13).clamp(-16.0, 16.0),
            high_freq: at(14).clamp(1500.0, 16_000.0),
            high_bell: at(15) >= 0.5,
            drive: at(16).clamp(0.0, 1.0),
            output_db: at(17).clamp(-18.0, 18.0),
        }
    }
}

// ---- Pure arithmetic ----

/// A bell's Q for its set Q and gain: wider than set when gentle, up to 1.6 times narrower
/// at full gain (proportional Q).
pub fn console_q(q: f32, db: f32) -> f32 {
    q * (0.6 + (db.abs() / 16.0).clamp(0.0, 1.0))
}

/// The drive stage's bias for a drive of 0..1 (how far off centre the class A stage sits).
#[inline]
pub fn console_bias(drive: f32) -> f32 {
    0.6 * drive.clamp(0.0, 1.0)
}

/// The drive stage's numbers for a drive of 0..1: its gain into the curve, its bias, tanh of
/// the bias and the scale that brings its small-signal gain back to 1 (d/dx tanh(g x + b) at
/// 0 is g (1 - tanh² b)).
#[inline]
pub fn console_stage(drive: f32) -> [f32; 4] {
    let g = 1.0 + 3.0 * drive.clamp(0.0, 1.0);
    let b = console_bias(drive);
    let bt = crate::devices::fast_tanh(b);
    [g, b, bt, 1.0 / (g * (1.0 - bt * bt))]
}

/// The drive stage's curve before its DC blocker (`stage` from [`console_stage`]): a tanh
/// soft clip biased by [`console_bias`], its small-signal gain held at 1, harder as the drive
/// grows. A drive of 0 passes the sound untouched.
#[inline]
pub fn console_drive(x: f32, drive: f32, stage: &[f32; 4]) -> f32 {
    if drive <= 0.0 {
        return x;
    }
    let [g, b, bt, scale] = *stage;
    (crate::devices::fast_tanh(g * x + b) - bt) * scale
}

/// The sections for `s`, in order: high pass, low pass, low, low-mid, high-mid, high.
pub fn sections(s: &ConsoleEqSettings) -> [Coefs; 6] {
    sections_at(s, crate::SAMPLE_RATE as f64)
}

/// [`sections`] at sample rate `fs`.
pub fn sections_at(s: &ConsoleEqSettings, fs: f64) -> [Coefs; 6] {
    [
        if s.high_pass {
            Coefs::high_pass_at(s.hp_freq, fs)
        } else {
            Coefs::IDENTITY
        },
        Coefs::low_pass_at(s.lp_freq, fs),
        if s.low_bell {
            Coefs::peak_at(s.low_freq, s.low_db, console_q(0.9, s.low_db), fs)
        } else {
            Coefs::low_shelf_at(s.low_freq, s.low_db, fs)
        },
        Coefs::peak_at(s.lm_freq, s.lm_db, console_q(s.lm_q, s.lm_db), fs),
        Coefs::peak_at(s.hm_freq, s.hm_db, console_q(s.hm_q, s.hm_db), fs),
        if s.high_bell {
            Coefs::peak_at(s.high_freq, s.high_db, console_q(0.9, s.high_db), fs)
        } else {
            Coefs::high_shelf_at(s.high_freq, s.high_db, fs)
        },
    ]
}

/// The filters' response at `freq`, dB, with the output gain (the drive left out): for tests
/// and the card.
pub fn response_db(s: &ConsoleEqSettings, freq: f32) -> f32 {
    let g: f32 = sections(s).iter().map(|c| c.magnitude(freq)).product();
    crate::fx::gain_to_db(g * db_to_gain(s.output_db))
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct ConsoleEq {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ConsoleEqSettings,
    filters: [Biquad; 6],
    gain: f32,
    target: f32,
    stage: [f32; 4],
    /// The DC blocker's last input and output, per channel.
    dc: [[f32; 2]; 2],
}

impl Default for ConsoleEq {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            filters: Default::default(),
            gain: Default::default(),
            target: Default::default(),
            stage: Default::default(),
            dc: Default::default(),
        }
    }
}

impl ConsoleEq {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &ConsoleEqSettings) {
        for (f, c) in self.filters.iter_mut().zip(sections_at(s, self.fs as f64)) {
            f.set(c);
        }
        self.target = db_to_gain(s.output_db);
        if self.gain == 0.0 {
            self.gain = self.target;
        }
        self.stage = console_stage(s.drive);
        if s.drive <= 0.0 {
            self.dc = [[0.0; 2]; 2];
        }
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
        let n = left.len().max(1);
        let ramp = |i: usize| {
            if from == to {
                to
            } else {
                from + (to - from) * (i + 1) as f32 / n as f32
            }
        };
        if drive <= 0.0 {
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let g = ramp(i);
                *l *= g;
                *r *= g;
            }
        } else {
            // The curve first, sample by sample with nothing carried over (so it runs in SIMD
            // lanes), then the DC blocker, which carries its last values (M25 referee: one loop
            // of both kept the curve from vectorising, 22% of the device).
            let [g0, b0, bt, scale] = self.stage;
            for side in [&mut *left, &mut *right] {
                for v in side.iter_mut() {
                    *v = (crate::devices::fast_tanh(g0 * *v + b0) - bt) * scale;
                }
            }
            let [[lx, ly], [rx, ry]] = &mut self.dc;
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let g = ramp(i);
                let (a, b) = (*l, *r);
                let (oa, ob) = (a - *lx + dc_pole * *ly, b - *rx + dc_pole * *ry);
                (*lx, *ly, *rx, *ry) = (a, oa, b, ob);
                *l = oa * g;
                *r = ob * g;
            }
            for v in [ly, ry] {
                if !v.is_finite() || v.abs() < 1e-20 {
                    *v = 0.0;
                }
            }
        }
        self.gain = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn level(s: ConsoleEqSettings, f: f32, amp: f32) -> f32 {
        let x: Vec<f32> = (0..24_000)
            .map(|i| amp * (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect();
        let mut e = ConsoleEq::default();
        e.set(&s);
        let (mut l, mut r) = (x.clone(), x.clone());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            e.process(a, b);
        }
        let rms = |v: &[f32]| (v.iter().map(|y| y * y).sum::<f32>() / v.len() as f32).sqrt();
        crate::fx::gain_to_db(rms(&l[8000..]) / rms(&x[8000..]))
    }

    #[test]
    fn settings_round_trip_and_hold_to_range() {
        let s = ConsoleEqSettings {
            high_pass: true,
            low_bell: true,
            lm_db: 5.0,
            hm_q: 2.5,
            drive: 0.4,
            ..Default::default()
        };
        assert_eq!(ConsoleEqSettings::from_floats(&s.to_floats()), s);
        let w = ConsoleEqSettings::from_floats(&[1.0, 0.0, 1.0, 1e6, 99.0, f32::NAN]);
        assert_eq!((w.hp_freq, w.lp_freq, w.low_db, w.low_freq), (20.0, 20_000.0, 16.0, 30.0));
        assert!(console_q(1.0, 16.0) > console_q(1.0, 2.0));
        let st = console_stage(1.0);
        assert_eq!(console_drive(0.3, 0.0, &console_stage(0.0)), 0.3);
        assert!((console_drive(0.001, 1.0, &st) - 0.001).abs() < 1e-5);
        assert!(console_drive(2.0, 1.0, &st) < 0.3);
        // Class A: one side gives way before the other.
        assert!(console_drive(-2.0, 1.0, &st).abs() > 1.5 * console_drive(2.0, 1.0, &st));
    }

    #[test]
    fn flat_at_rest_and_each_band_where_it_should_be() {
        let flat = ConsoleEqSettings::default();
        for f in [40.0, 1000.0, 15_000.0] {
            assert!(level(flat, f, 0.5).abs() < 0.05, "{f}");
            assert!(response_db(&flat, f).abs() < 0.01);
        }
        let hp = ConsoleEqSettings {
            high_pass: true,
            hp_freq: 200.0,
            ..flat
        };
        assert!(level(hp, 60.0, 0.5) < -15.0);
        let lp = ConsoleEqSettings {
            lp_freq: 4000.0,
            ..flat
        };
        assert!(level(lp, 14_000.0, 0.5) < -15.0);
        let lm = ConsoleEqSettings {
            lm_db: -12.0,
            lm_freq: 500.0,
            ..flat
        };
        assert!((level(lm, 500.0, 0.5) + 12.0).abs() < 0.5);
        assert!(level(lm, 8000.0, 0.5).abs() < 0.5);
        let shelf = ConsoleEqSettings {
            high_db: 10.0,
            high_freq: 6000.0,
            ..flat
        };
        assert!(level(shelf, 16_000.0, 0.2) > 8.0);
        let bell = ConsoleEqSettings {
            high_bell: true,
            ..shelf
        };
        assert!(level(bell, 6000.0, 0.2) > 8.0);
        assert!(level(bell, 19_000.0, 0.2) < level(shelf, 19_000.0, 0.2) - 3.0);
        // Driven hard, loud peaks are held down; quiet ones pass.
        let driven = ConsoleEqSettings { drive: 1.0, ..flat };
        assert!(level(driven, 1000.0, 1.0) < -6.0);
        assert!(level(driven, 1000.0, 0.01).abs() < 0.1);
    }

    #[test]
    fn the_drive_adds_mostly_the_second_harmonic() {
        // A 1 kHz sine at -6 dBFS, driven halfway: the second harmonic stands above the third.
        let mut eq = ConsoleEq::default();
        eq.set(&ConsoleEqSettings {
            drive: 0.5,
            ..ConsoleEqSettings::default()
        });
        let n = 48_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / FS).sin())
            .collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            eq.process(a, b);
        }
        let tail = &l[24_000..];
        let at = |f: f32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in tail.iter().enumerate() {
                let p = std::f64::consts::TAU * f as f64 * i as f64 / FS as f64;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        let (h1, h2, h3) = (at(1000.0), at(2000.0), at(3000.0));
        assert!(h2 > h3, "{h2} {h3}");
        assert!(h2 / h1 > 0.01 && h2 / h1 < 0.2, "{}", h2 / h1);
        // No DC is left.
        let mean = tail.iter().sum::<f32>() / tail.len() as f32;
        assert!(mean.abs() < 1e-3, "{mean}");
    }
}
