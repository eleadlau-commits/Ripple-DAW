//! EQ (code 1, a round-one device): a low cut, a low shelf, a bell and a high shelf, the
//! Robert Bristow-Johnson cookbook biquads ([`ripple_dsp::biquad`]) worked out at the device's
//! sample rate. The track's built-in chain runs the same [`Eq`] (`crate::fx::Eq`).

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::fx::{Biquad, Coefs};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 1;
/// How many numbers its settings take.
pub const FLOATS: usize = 9;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/eq.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 1,
    key: "eq",
    name: "EQ",
    role: Role::Audio,
    about: "The track’s quick EQ: a low cut, a low shelf, a bell and a high shelf, drawn as a curve you can drag. Use it to clear mud, add air or tame a harsh band. Every track has one ready to switch on.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("cut", "Low cut", 0.0, 1000.0, 0.0, "Hz")
            .param("EQ low cut").param_log(true),
        Field::log("lowFreq", "Low frequency", 20.0, 1000.0, 120.0, "Hz")
            .param("EQ low frequency"),
        Field::linear("low", "Low", -24.0, 24.0, 0.0, "dB")
            .param("EQ low"),
        Field::log("midFreq", "Mid frequency", 50.0, 18000.0, 1000.0, "Hz")
            .param("EQ mid frequency"),
        Field::linear("mid", "Mid", -24.0, 24.0, 0.0, "dB")
            .param("EQ mid"),
        Field::log("midQ", "Mid Q", 0.1, 18.0, 0.9, "")
            .param("EQ mid Q"),
        Field::log("highFreq", "High frequency", 1000.0, 20000.0, 8000.0, "Hz")
            .param("EQ high frequency"),
        Field::linear("high", "High", -24.0, 24.0, 0.0, "dB")
            .param("EQ high"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "eq", FLOATS, Role::Audio, |m| {
    Box::new(EqUnit(Eq::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// EQ: on, low cut, low freq, low, mid freq, mid, mid Q, high freq, high.
#[derive(Default)]
pub struct EqUnit(pub Eq);

impl Unit for EqUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<FLOATS>(v);
        self.0.set(&EqSettings {
            on: v[0] != 0.0,
            cut: v[1].clamp(0.0, 1000.0),
            low_freq: v[2].clamp(20.0, 1000.0),
            low_db: v[3].clamp(-24.0, 24.0),
            mid_freq: v[4].clamp(50.0, 18_000.0),
            mid_db: v[5].clamp(-24.0, 24.0),
            mid_q: v[6].clamp(0.1, 18.0),
            high_freq: v[7].clamp(1000.0, 20_000.0),
            high_db: v[8].clamp(-24.0, 24.0),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- The DSP ----

/// A track's EQ: a low cut, a low shelf, a bell and a high shelf.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqSettings {
    pub on: bool,
    /// Low cut, Hz; 0 is off.
    pub cut: f32,
    pub low_freq: f32,
    pub low_db: f32,
    pub mid_freq: f32,
    pub mid_db: f32,
    pub mid_q: f32,
    pub high_freq: f32,
    pub high_db: f32,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            on: false,
            cut: 0.0,
            low_freq: 120.0,
            low_db: 0.0,
            mid_freq: 1000.0,
            mid_db: 0.0,
            mid_q: 0.9,
            high_freq: 8000.0,
            high_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Eq {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    on: bool,
    bands: [Biquad; 4],
}

impl Default for Eq {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Eq {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            on: false,
            bands: Default::default(),
        }
    }

    /// Its sections at the standard rate.
    pub fn coefs(s: &EqSettings) -> [Coefs; 4] {
        Self::coefs_at(s, crate::SAMPLE_RATE as f64)
    }

    /// [`Eq::coefs`] at sample rate `fs`.
    pub fn coefs_at(s: &EqSettings, fs: f64) -> [Coefs; 4] {
        [
            Coefs::high_pass_at(s.cut, fs),
            Coefs::low_shelf_at(s.low_freq, s.low_db, fs),
            Coefs::peak_at(s.mid_freq, s.mid_db, s.mid_q, fs),
            Coefs::high_shelf_at(s.high_freq, s.high_db, fs),
        ]
    }

    pub fn set(&mut self, s: &EqSettings) {
        let coefs = Self::coefs_at(s, self.fs as f64);
        if s.on && !self.on {
            // Switching on starts clean.
            *self = Eq::at_rate(self.fs);
            for (b, c) in self.bands.iter_mut().zip(coefs) {
                b.snap(c);
            }
        } else {
            for (b, c) in self.bands.iter_mut().zip(coefs) {
                b.set(c);
            }
        }
        self.on = s.on;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.on {
            return;
        }
        Biquad::cascade(&mut self.bands, left, right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_frequencies_hold_at_every_rate() {
        let s = EqSettings {
            on: true,
            mid_freq: 2000.0,
            mid_db: 12.0,
            mid_q: 2.0,
            ..Default::default()
        };
        for fs in RATES {
            let gain = |f: f32| {
                let mut eq = Eq::at_rate(fs);
                eq.set(&s);
                sine_gain(fs, f, |l, r| eq.process(l, r))
            };
            assert!((db(gain(2000.0)) - 12.0).abs() < 0.3, "{fs}");
            assert!(db(gain(200.0)).abs() < 0.5, "{fs}");
        }
    }
}
