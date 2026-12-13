//! EQ Eight (code 14, a round-one device): eight bands, each a cut (12 or 48 dB/oct), shelf,
//! bell or notch. The biquads are Robert Bristow-Johnson's "Cookbook formulae for audio EQ
//! biquad filter coefficients" with Q for the shelves and cuts; the 48 dB/oct cuts are four
//! sections with the Q's of an 8th-order Butterworth filter. All worked out at the device's
//! sample rate. The track's built-in chain runs the same [`Eq8`] (`crate::inserts::Eq8`).

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{effect_of, Effect};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 14;
/// How many numbers its settings take.
pub const FLOATS: usize = 42;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/eq8.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 14,
    key: "eq8",
    name: "EQ Eight",
    role: Role::Audio,
    about: "An eight-band EQ. Each band is a cut, a shelf, a bell or a notch, at the frequency, gain and Q you drag on its curve. Use it for detailed tone shaping.",
    fields: &[
        Field::flag("on", "On", false),
        Field::linear("output", "Output", -24.0, 24.0, 0.0, ""),
        Field::flag("bands.0.on", "Bands on 1", false),
        Field::choice("bands.0.type", "Bands type 1", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 0),
        Field::linear("bands.0.freq", "Bands freq 1", 10.0, 22000.0, 30.0, ""),
        Field::linear("bands.0.gain", "Bands gain 1", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.0.q", "Bands q 1", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.1.on", "Bands on 2", true).saved(Saved::Truthy),
        Field::choice("bands.1.type", "Bands type 2", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 2),
        Field::linear("bands.1.freq", "Bands freq 2", 10.0, 22000.0, 100.0, ""),
        Field::linear("bands.1.gain", "Bands gain 2", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.1.q", "Bands q 2", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.2.on", "Bands on 3", true).saved(Saved::Truthy),
        Field::choice("bands.2.type", "Bands type 3", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 3),
        Field::linear("bands.2.freq", "Bands freq 3", 10.0, 22000.0, 250.0, ""),
        Field::linear("bands.2.gain", "Bands gain 3", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.2.q", "Bands q 3", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.3.on", "Bands on 4", true).saved(Saved::Truthy),
        Field::choice("bands.3.type", "Bands type 4", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 3),
        Field::linear("bands.3.freq", "Bands freq 4", 10.0, 22000.0, 500.0, ""),
        Field::linear("bands.3.gain", "Bands gain 4", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.3.q", "Bands q 4", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.4.on", "Bands on 5", true).saved(Saved::Truthy),
        Field::choice("bands.4.type", "Bands type 5", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 3),
        Field::linear("bands.4.freq", "Bands freq 5", 10.0, 22000.0, 1000.0, ""),
        Field::linear("bands.4.gain", "Bands gain 5", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.4.q", "Bands q 5", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.5.on", "Bands on 6", true).saved(Saved::Truthy),
        Field::choice("bands.5.type", "Bands type 6", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 3),
        Field::linear("bands.5.freq", "Bands freq 6", 10.0, 22000.0, 2500.0, ""),
        Field::linear("bands.5.gain", "Bands gain 6", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.5.q", "Bands q 6", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.6.on", "Bands on 7", true).saved(Saved::Truthy),
        Field::choice("bands.6.type", "Bands type 7", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 5),
        Field::linear("bands.6.freq", "Bands freq 7", 10.0, 22000.0, 6000.0, ""),
        Field::linear("bands.6.gain", "Bands gain 7", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.6.q", "Bands q 7", 0.1, 18.0, 0.71, ""),
        Field::flag("bands.7.on", "Bands on 8", false),
        Field::choice("bands.7.type", "Bands type 8", &["lowCut48", "lowCut12", "lowShelf", "bell", "notch", "highShelf", "highCut12", "highCut48"], 6),
        Field::linear("bands.7.freq", "Bands freq 8", 10.0, 22000.0, 18000.0, ""),
        Field::linear("bands.7.gain", "Bands gain 8", -15.0, 15.0, 0.0, ""),
        Field::linear("bands.7.q", "Bands q 8", 0.1, 18.0, 0.71, ""),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "eq8", FLOATS, Role::Audio, |m| {
    Box::new(Eq8Unit {
        dev: Eq8::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// EQ Eight: on, output, then per band on, kind, freq, gain, Q.
pub struct Eq8Unit {
    dev: Eq8,
    on: bool,
}

impl Unit for Eq8Unit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Eq8(s)) = effect_of(Device::Eq8, v) {
            self.on = s.on;
            self.dev.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if self.on {
            self.dev.process(l, r);
        }
    }
}

// ---- The DSP ----

/// A band's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BandKind {
    LowCut48,
    LowCut12,
    LowShelf,
    #[default]
    Bell,
    Notch,
    HighShelf,
    HighCut12,
    HighCut48,
}

impl BandKind {
    pub const ALL: [BandKind; 8] = [
        BandKind::LowCut48,
        BandKind::LowCut12,
        BandKind::LowShelf,
        BandKind::Bell,
        BandKind::Notch,
        BandKind::HighShelf,
        BandKind::HighCut12,
        BandKind::HighCut48,
    ];

    pub fn from_index(i: u32) -> BandKind {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eq8Band {
    pub on: bool,
    pub kind: BandKind,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for Eq8Band {
    fn default() -> Self {
        Self {
            on: false,
            kind: BandKind::Bell,
            freq: 1000.0,
            gain_db: 0.0,
            q: 0.71,
        }
    }
}

pub const EQ8_BANDS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Eq8Settings {
    pub on: bool,
    pub output_db: f32,
    pub bands: [Eq8Band; EQ8_BANDS],
}

/// Q's of the four sections of an 8th-order Butterworth filter: 1 / (2 cos θ) for its pole
/// angles θ = π/16, 3π/16, 5π/16, 7π/16.
/// The standard rate, as the biquads' arithmetic takes it.
const STANDARD: f64 = crate::SAMPLE_RATE as f64;

const BUTTER8_Q: [f64; 4] = [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4];

fn norm(b: [f64; 3], a: [f64; 3]) -> Coefs {
    Coefs {
        b0: (b[0] / a[0]) as f32,
        b1: (b[1] / a[0]) as f32,
        b2: (b[2] / a[0]) as f32,
        a1: (a[1] / a[0]) as f32,
        a2: (a[2] / a[0]) as f32,
    }
}

/// cos and sin of a frequency's angle at sample rate `fs`, and the cookbook's alpha for `q`.
fn angle(freq: f32, q: f32, fs: f64) -> (f64, f64, f64) {
    let f = (freq as f64).clamp(10.0, fs * 0.49);
    let w = std::f64::consts::TAU * f / fs;
    (w.cos(), w.sin(), w.sin() / (2.0 * (q as f64).max(0.05)))
}

/// Cookbook high-pass with this Q, at the standard rate.
pub fn high_pass_q(freq: f32, q: f32) -> Coefs {
    high_pass_q_at(freq, q, STANDARD)
}

/// [`high_pass_q`] at sample rate `fs`.
pub fn high_pass_q_at(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, _, al) = angle(freq, q, fs);
    norm(
        [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

/// Cookbook low-pass with this Q, at the standard rate.
pub fn low_pass_q(freq: f32, q: f32) -> Coefs {
    low_pass_q_at(freq, q, STANDARD)
}

/// [`low_pass_q`] at sample rate `fs`.
pub fn low_pass_q_at(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, _, al) = angle(freq, q, fs);
    norm(
        [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

fn shelf(freq: f32, db: f32, q: f32, high: bool, fs: f64) -> Coefs {
    if db == 0.0 {
        return Coefs::IDENTITY;
    }
    let a = 10f64.powf(db as f64 / 40.0);
    let (c, _, al) = angle(freq, q, fs);
    let k = 2.0 * a.sqrt() * al;
    let sg = if high { -1.0 } else { 1.0 };
    norm(
        [
            a * ((a + 1.0) - sg * (a - 1.0) * c + k),
            sg * 2.0 * a * ((a - 1.0) - sg * (a + 1.0) * c),
            a * ((a + 1.0) - sg * (a - 1.0) * c - k),
        ],
        [
            (a + 1.0) + sg * (a - 1.0) * c + k,
            -sg * 2.0 * ((a - 1.0) + sg * (a + 1.0) * c),
            (a + 1.0) + sg * (a - 1.0) * c - k,
        ],
    )
}

fn notch(freq: f32, q: f32, fs: f64) -> Coefs {
    let (c, _, al) = angle(freq, q, fs);
    norm([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al])
}

/// A band's sections (identity where it uses fewer): the 48 dB cuts use all four, with the
/// band's Q setting how much the last (the resonant one) peaks.
/// At the standard rate.
pub fn band_coefs(b: &Eq8Band) -> [Coefs; 4] {
    band_coefs_at(b, STANDARD)
}

/// [`band_coefs`] at sample rate `fs`.
pub fn band_coefs_at(b: &Eq8Band, fs: f64) -> [Coefs; 4] {
    let mut out = [Coefs::IDENTITY; 4];
    if !b.on {
        return out;
    }
    let q = b.q.clamp(0.1, 18.0);
    let res = q as f64 / std::f64::consts::FRAC_1_SQRT_2;
    match b.kind {
        BandKind::LowCut12 => out[0] = high_pass_q_at(b.freq, q, fs),
        BandKind::HighCut12 => out[0] = low_pass_q_at(b.freq, q, fs),
        BandKind::LowCut48 | BandKind::HighCut48 => {
            for (k, o) in out.iter_mut().enumerate() {
                let qk = if k == 3 {
                    BUTTER8_Q[k] * res
                } else {
                    BUTTER8_Q[k]
                } as f32;
                *o = if b.kind == BandKind::LowCut48 {
                    high_pass_q_at(b.freq, qk, fs)
                } else {
                    low_pass_q_at(b.freq, qk, fs)
                };
            }
        }
        BandKind::LowShelf => out[0] = shelf(b.freq, b.gain_db, q, false, fs),
        BandKind::HighShelf => out[0] = shelf(b.freq, b.gain_db, q, true, fs),
        BandKind::Bell => out[0] = Coefs::peak_at(b.freq, b.gain_db, q, fs),
        BandKind::Notch => out[0] = notch(b.freq, q, fs),
    }
    out
}

/// Eight bands, each up to four biquads; a band switched off costs nothing.
#[derive(Debug, Clone, Copy)]
pub struct Eq8 {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: Eq8Settings,
    filters: [[Biquad; 4]; EQ8_BANDS],
    output: f32,
}

impl Default for Eq8 {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Eq8 {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: Eq8Settings::default(),
            filters: Default::default(),
            output: 0.0,
        }
    }

    pub fn set(&mut self, s: &Eq8Settings) {
        if s.on && !self.s.on {
            *self = Eq8::at_rate(self.fs);
            self.output = db_to_gain(s.output_db);
        }
        self.s = *s;
        for (f, b) in self.filters.iter_mut().zip(&s.bands) {
            for (q, c) in f.iter_mut().zip(band_coefs_at(b, self.fs as f64)) {
                q.set(c);
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        Biquad::cascade(self.filters.as_flattened_mut(), left, right);
        let to = db_to_gain(self.s.output_db);
        let from = self.output;
        if from != 1.0 || to != 1.0 {
            let n = left.len();
            for i in 0..n {
                let g = from + (to - from) * ((i + 1) as f32 / n as f32);
                left[i] *= g;
                right[i] *= g;
            }
        }
        self.output = to;
    }

    /// The gain of the whole EQ at `freq` (for tests; the page draws its own).
    pub fn magnitude(s: &Eq8Settings, freq: f32) -> f32 {
        let mut m = db_to_gain(s.output_db);
        for b in &s.bands {
            for c in band_coefs(b) {
                m *= c.magnitude(freq);
            }
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_bands_hold_in_hz_at_every_rate() {
        // On; band 1 a 48 dB low cut at 500 Hz, band 2 a +9 dB bell at 3 kHz.
        let mut v = [0.0; FLOATS];
        v[0] = 1.0;
        v[2..7].copy_from_slice(&[1.0, 0.0, 500.0, 0.0, 0.71]);
        v[7..12].copy_from_slice(&[1.0, 3.0, 3000.0, 9.0, 1.0]);
        for fs in RATES {
            let cut = db(kind_gain(CODE, fs, &v, 125.0));
            let corner = db(kind_gain(CODE, fs, &v, 500.0));
            let bell = db(kind_gain(CODE, fs, &v, 3000.0));
            assert!(cut < -40.0, "{fs}: {cut}");
            assert!((corner + 3.0).abs() < 1.0, "{fs}: {corner}");
            assert!((bell - 9.0).abs() < 0.3, "{fs}: {bell}");
        }
    }
}
