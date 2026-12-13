//! Channel EQ: a quick console-style EQ. A switchable 80 Hz high pass, a low shelf at 100 Hz,
//! a sweepable mid bell (120 Hz to 7.5 kHz) whose width narrows as its gain grows, a high
//! shelf (boosting at 8 kHz; cutting, it also slopes the top away like a gentle low pass) and
//! an output gain.
//!
//! Sources (published; no code copied):
//! * every section is R. Bristow-Johnson's cookbook biquad ("Audio EQ Cookbook"): shelves,
//!   bell and the Butterworth high pass;
//! * the gain-dependent ("proportional") Q of the mid band is the usual analog-console
//!   behaviour described in D. Self, *Small Signal Audio Design*, 3rd ed. (Focal Press 2020),
//!   ch. 15 "Variable-frequency equalisers".
//!
//! Nothing is allocated.

use ripple_device_sdk::{Check, Field, Manifest, Value};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

/// Its code: saved by the page in songs (`core/devices/channel-eq.js` has the same). Never
/// change it.
pub const CODE: u16 = 87;
pub const FLOATS: usize = CHANNEL_EQ_FLOATS;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/channelEq.js`) and the plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 87,
    key: "channelEq",
    name: "Channel EQ",
    role: crate::chain::Role::Audio,
    about: "A quick console-style EQ: an 80 Hz high pass, a low shelf at 100 Hz, a sweepable mid bell and a high shelf at 8 kHz, then an output gain. The mid narrows as you boost it. Use it for fast tone fixes on a track.",
    fields: &[
        Field::flag("on", "On", true),
        Field::flag("highPass", "High Pass", false),
        Field::linear("low", "Low", -15.0, 15.0, 0.0, "dB")
            .param("Channel EQ low"),
        Field::linear("mid", "Mid", -12.0, 12.0, 0.0, "dB")
            .param("Channel EQ mid"),
        Field::log("midFreq", "Mid freq", 120.0, 7500.0, 1000.0, "Hz")
            .param("Channel EQ mid freq"),
        Field::linear("high", "High", -15.0, 15.0, 0.0, "dB")
            .param("Channel EQ high"),
        Field::linear("output", "Output", -12.0, 12.0, 0.0, "dB")
            .param("Channel EQ output"),
    ],
    presets: &[
        ("Vocal Clean", &[("highPass", Value::Flag(true)), ("low", Value::Num(-2.0)), ("mid", Value::Num(-3.0)), ("midFreq", Value::Num(350.0)), ("high", Value::Num(3.0))]),
        ("Kick Weight", &[("low", Value::Num(6.0)), ("mid", Value::Num(-4.0)), ("midFreq", Value::Num(400.0))]),
        ("Bright Guitar", &[("highPass", Value::Flag(true)), ("mid", Value::Num(2.0)), ("midFreq", Value::Num(2500.0)), ("high", Value::Num(4.0))]),
        ("Dark Pad", &[("high", Value::Num(-10.0))]),
        ("Telephone", &[("highPass", Value::Flag(true)), ("low", Value::Num(-15.0)), ("mid", Value::Num(9.0)), ("midFreq", Value::Num(1500.0)), ("high", Value::Num(-15.0))]),
    ],
    check: Check {
        card: "channel-eq",
        heard: &[("output", Value::Num(-12.0))],
    },
    round_trip: Some(|v| ChannelEqSettings::from_floats(v).to_floats().to_vec()),
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "channelEq", FLOATS, Role::Audio, |m| {
    Box::new(ChannelEqUnit(ChannelEq::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)
.bench("Channel EQ (high pass, every band moved)", || {
    ChannelEqSettings {
        high_pass: true,
        low_db: 4.0,
        mid_db: -6.0,
        high_db: -8.0,
        ..Default::default()
    }
    .to_floats()
    .to_vec()
})];
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[derive(Default)]
pub struct ChannelEqUnit(ChannelEq);

impl Unit for ChannelEqUnit {
    fn set(&mut self, v: &[f32]) {
        self.0.set(&ChannelEqSettings::from_floats(&clean::<FLOATS>(v)));
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- Settings ----

pub const CHANNEL_EQ_FLOATS: usize = 7;
/// The fixed frequencies: the high pass, the low shelf and the high shelf.
pub const HIGH_PASS_HZ: f32 = 80.0;
pub const LOW_HZ: f32 = 100.0;
pub const HIGH_HZ: f32 = 8000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelEqSettings {
    pub on: bool,
    pub high_pass: bool,
    /// dB: low (-15..15), mid (-12..12), high (-15..15), output (-12..12).
    pub low_db: f32,
    pub mid_db: f32,
    /// The mid band's centre, Hz (120..7500).
    pub mid_freq: f32,
    pub high_db: f32,
    pub output_db: f32,
}

impl Default for ChannelEqSettings {
    fn default() -> Self {
        Self {
            on: true,
            high_pass: false,
            low_db: 0.0,
            mid_db: 0.0,
            mid_freq: 1000.0,
            high_db: 0.0,
            output_db: 0.0,
        }
    }
}

impl ChannelEqSettings {
    /// on, high pass, low (dB), mid (dB), mid freq (Hz), high (dB), output (dB).
    pub fn to_floats(&self) -> [f32; CHANNEL_EQ_FLOATS] {
        let b = |x: bool| x as u32 as f32;
        [
            b(self.on),
            b(self.high_pass),
            self.low_db,
            self.mid_db,
            self.mid_freq,
            self.high_db,
            self.output_db,
        ]
    }

    pub fn from_floats(v: &[f32]) -> Self {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        Self {
            on: at(0) >= 0.5,
            high_pass: at(1) >= 0.5,
            low_db: at(2).clamp(-15.0, 15.0),
            mid_db: at(3).clamp(-12.0, 12.0),
            mid_freq: at(4).clamp(120.0, 7500.0),
            high_db: at(5).clamp(-15.0, 15.0),
            output_db: at(6).clamp(-12.0, 12.0),
        }
    }
}

// ---- Pure arithmetic ----

/// The mid bell's Q for its gain: wide (0.7) when gentle, narrower (up to 2.0) as it grows.
pub fn mid_q(db: f32) -> f32 {
    0.7 + 1.3 * (db.abs() / 12.0).clamp(0.0, 1.0)
}

/// Where the high band's gentle low pass sits for a cut of `db` (off, 0 Hz, when boosting):
/// from 20 kHz at 0 dB down to 4 kHz at -15 dB.
pub fn high_cut_hz(db: f32) -> f32 {
    if db >= 0.0 {
        0.0
    } else {
        20_000.0 * (0.2f32).powf((-db / 15.0).clamp(0.0, 1.0))
    }
}

/// The sections for `s`, in order: high pass, low shelf, mid bell, high shelf, high cut.
pub fn sections(s: &ChannelEqSettings) -> [Coefs; 5] {
    sections_at(s, crate::SAMPLE_RATE as f64)
}

/// [`sections`] at sample rate `fs`.
pub fn sections_at(s: &ChannelEqSettings, fs: f64) -> [Coefs; 5] {
    let cut = high_cut_hz(s.high_db);
    [
        if s.high_pass {
            Coefs::high_pass_at(HIGH_PASS_HZ, fs)
        } else {
            Coefs::IDENTITY
        },
        Coefs::low_shelf_at(LOW_HZ, s.low_db, fs),
        Coefs::peak_at(s.mid_freq, s.mid_db, mid_q(s.mid_db), fs),
        // Cutting, half of the cut is the shelf and the low pass does the rest.
        Coefs::high_shelf_at(HIGH_HZ, if s.high_db < 0.0 { 0.5 * s.high_db } else { s.high_db }, fs),
        if cut > 0.0 && cut < 19_000.0 {
            Coefs::low_pass_at(cut, fs)
        } else {
            Coefs::IDENTITY
        },
    ]
}

/// The whole response at `freq`, dB (output gain included): for tests and the card.
pub fn response_db(s: &ChannelEqSettings, freq: f32) -> f32 {
    let g: f32 = sections(s).iter().map(|c| c.magnitude(freq)).product();
    crate::fx::gain_to_db(g * db_to_gain(s.output_db))
}

// ---- The DSP ----

#[derive(Debug, Clone)]
pub struct ChannelEq {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: ChannelEqSettings,
    filters: [Biquad; 5],
    gain: f32,
    target: f32,
}

impl Default for ChannelEq {
    fn default() -> Self {
        Self {
            fs: crate::SAMPLE_RATE as f32,
            s: Default::default(),
            filters: Default::default(),
            gain: Default::default(),
            target: Default::default(),
        }
    }
}

impl ChannelEq {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            ..Self::default()
        }
    }

    pub fn set(&mut self, s: &ChannelEqSettings) {
        for (f, c) in self.filters.iter_mut().zip(sections_at(s, self.fs as f64)) {
            f.set(c);
        }
        self.target = db_to_gain(s.output_db);
        if self.s == ChannelEqSettings::default() && self.gain == 0.0 {
            self.gain = self.target;
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            self.gain = self.target;
            return;
        }
        Biquad::cascade(&mut self.filters, left, right);
        let (from, to) = (self.gain, self.target);
        let n = left.len();
        if from == to {
            if to != 1.0 {
                left.iter_mut().chain(right.iter_mut()).for_each(|v| *v *= to);
            }
        } else {
            for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
                let g = from + (to - from) * (i + 1) as f32 / n as f32;
                *l *= g;
                *r *= g;
            }
        }
        self.gain = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FS: f32 = crate::SAMPLE_RATE as f32;

    fn level(s: ChannelEqSettings, f: f32) -> f32 {
        let x: Vec<f32> = (0..24_000)
            .map(|i| (std::f32::consts::TAU * f * i as f32 / FS).sin())
            .collect();
        let mut e = ChannelEq::default();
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
        let s = ChannelEqSettings {
            high_pass: true,
            mid_db: 5.0,
            mid_freq: 300.0,
            ..Default::default()
        };
        assert_eq!(ChannelEqSettings::from_floats(&s.to_floats()), s);
        let w = ChannelEqSettings::from_floats(&[1.0, 0.0, 99.0, -99.0, 1.0, f32::NAN, 40.0]);
        assert_eq!((w.low_db, w.mid_db, w.mid_freq), (15.0, -12.0, 120.0));
        assert_eq!((w.high_db, w.output_db), (0.0, 12.0));
        assert!(mid_q(12.0) > mid_q(2.0));
        assert_eq!(high_cut_hz(3.0), 0.0);
        assert!((high_cut_hz(-15.0) - 4000.0).abs() < 1.0);
    }

    #[test]
    fn flat_at_rest_and_each_band_where_it_should_be() {
        let flat = ChannelEqSettings::default();
        for f in [50.0, 1000.0, 12_000.0] {
            assert!(level(flat, f).abs() < 0.1, "{f}");
            assert!(response_db(&flat, f).abs() < 0.01);
        }
        let hp = ChannelEqSettings {
            high_pass: true,
            ..flat
        };
        assert!(level(hp, 30.0) < -12.0);
        assert!(level(hp, 1000.0).abs() < 0.2);
        let low = ChannelEqSettings { low_db: 12.0, ..flat };
        assert!(level(low, 40.0) > 10.0);
        assert!(level(low, 5000.0).abs() < 0.5);
        let mid = ChannelEqSettings {
            mid_db: -10.0,
            mid_freq: 2000.0,
            ..flat
        };
        assert!((level(mid, 2000.0) + 10.0).abs() < 0.5);
        assert!(level(mid, 100.0).abs() < 1.0);
        let dark = ChannelEqSettings {
            high_db: -15.0,
            ..flat
        };
        assert!(level(dark, 15_000.0) < -12.0);
        assert!(level(dark, 500.0).abs() < 0.5);
        let out = ChannelEqSettings {
            output_db: -6.0,
            ..flat
        };
        assert!((level(out, 1000.0) + 6.0).abs() < 0.1);
        assert!((response_db(&out, 1000.0) + 6.0).abs() < 0.01);
    }
}
