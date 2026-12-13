//! Multiband Dynamics (code 11, a round-one device): three bands split by 4th-order
//! Linkwitz-Riley crossovers ([`Crossover`], with the allpass that keeps the low band in phase:
//! D. Self, *The Design of Active Crossovers*, Focal Press 2011), each turned down above one
//! level and brought up below another, like OTT. Its crossovers and times are worked out at the
//! device's sample rate. The track's built-in chain runs the same [`Multiband`]
//! (`crate::effects::Multiband`); Roar splits its bands with the same [`Crossover`].

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::devices::Device;
use crate::effects::{effect_of, flush, Effect, CHUNK, CTRL};
use crate::fx::{db_to_gain, fast_db, fast_gain, Coefs};
use crate::instrument::InstrumentInfo;
use ripple_dsp::smooth::coef_ms_at;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 11;
/// How many numbers its settings take.
pub const FLOATS: usize = 26;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/multiband.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 11,
    key: "multiband",
    name: "Multiband",
    role: Role::Audio,
    about: "Multiband dynamics: three bands, each turned down above one threshold and brought up below another. Amount scales it all, from subtle to the heavy squashed sound often used on electronic music. Set where the bands split.",
    fields: &[
        Field::flag("on", "On", false),
        Field::log("lowFreq", "Low crossover", 30.0, 2000.0, 200.0, "Hz")
            .param("Multiband low crossover"),
        Field::log("highFreq", "High crossover", 400.0, 16000.0, 2500.0, "Hz")
            .param("Multiband high crossover"),
        Field::linear("amount", "Amount", 0.0, 1.0, 1.0, "")
            .param("Multiband amount"),
        Field::linear("output", "Output", -24.0, 24.0, 0.0, "dB")
            .param("Multiband output"),
        Field::linear("lowAbove", "Low above", -60.0, 0.0, -18.0, ""),
        Field::linear("lowRatio", "Low ratio", 1.0, 100.0, 3.0, ""),
        Field::linear("lowBelow", "Low below", -80.0, 0.0, -40.0, ""),
        Field::linear("lowUp", "Low up", 1.0, 10.0, 1.0, ""),
        Field::linear("lowAttack", "Low attack", 0.1, 300.0, 20.0, ""),
        Field::linear("lowRelease", "Low release", 5.0, 3000.0, 150.0, ""),
        Field::linear("lowGain", "Low gain", -24.0, 24.0, 0.0, "dB")
            .param("Multiband low gain"),
        Field::linear("midAbove", "Mid above", -60.0, 0.0, -18.0, ""),
        Field::linear("midRatio", "Mid ratio", 1.0, 100.0, 3.0, ""),
        Field::linear("midBelow", "Mid below", -80.0, 0.0, -40.0, ""),
        Field::linear("midUp", "Mid up", 1.0, 10.0, 1.0, ""),
        Field::linear("midAttack", "Mid attack", 0.1, 300.0, 10.0, ""),
        Field::linear("midRelease", "Mid release", 5.0, 3000.0, 100.0, ""),
        Field::linear("midGain", "Mid gain", -24.0, 24.0, 0.0, "dB")
            .param("Multiband mid gain"),
        Field::linear("highAbove", "High above", -60.0, 0.0, -18.0, ""),
        Field::linear("highRatio", "High ratio", 1.0, 100.0, 3.0, ""),
        Field::linear("highBelow", "High below", -80.0, 0.0, -40.0, ""),
        Field::linear("highUp", "High up", 1.0, 10.0, 1.0, ""),
        Field::linear("highAttack", "High attack", 0.1, 300.0, 5.0, ""),
        Field::linear("highRelease", "High release", 5.0, 3000.0, 80.0, ""),
        Field::linear("highGain", "High gain", -24.0, 24.0, 0.0, "dB")
            .param("Multiband high gain"),
    ],
    param_order: &["lowFreq", "highFreq", "amount", "lowGain", "midGain", "highGain", "output"],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "multiband", FLOATS, Role::Audio, |m| {
    Box::new(MultibandUnit {
        dev: Multiband::at_rate(m.sample_rate),
        on: false,
    })
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Multiband Dynamics: on, crossovers, amount, output, then each band's seven numbers.
pub struct MultibandUnit {
    dev: Multiband,
    on: bool,
}

impl Unit for MultibandUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(Effect::Multiband(s)) = effect_of(Device::Multiband, v) {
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

/// One band's dynamics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandSettings {
    /// Above this level (dBFS) the band is turned down by `ratio`.
    pub above: f32,
    pub ratio: f32,
    /// Below this level the band is brought up by `below_ratio` (1: not at all), like OTT.
    pub below: f32,
    pub below_ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    /// The band's level afterwards, dB.
    pub gain_db: f32,
}

impl BandSettings {
    const fn new(attack_ms: f32, release_ms: f32) -> Self {
        Self {
            above: -18.0,
            ratio: 3.0,
            below: -40.0,
            below_ratio: 1.0,
            attack_ms,
            release_ms,
            gain_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultibandSettings {
    pub on: bool,
    /// The crossovers between low and mid, and mid and high, Hz.
    pub low_freq: f32,
    pub high_freq: f32,
    /// Low, mid, high.
    pub bands: [BandSettings; 3],
    /// How much of the dynamics is applied, 0..1 (the bands' gains always are).
    pub amount: f32,
    pub output_db: f32,
}

impl Default for MultibandSettings {
    fn default() -> Self {
        Self {
            on: false,
            low_freq: 200.0,
            high_freq: 2500.0,
            bands: [
                BandSettings::new(20.0, 150.0),
                BandSettings::new(10.0, 100.0),
                BandSettings::new(5.0, 80.0),
            ],
            amount: 1.0,
            output_db: 0.0,
        }
    }
}

/// The most a band is brought up from below, dB.
pub const LIFT_MAX: f32 = 24.0;
/// Below this level nothing is brought up (so silence and hiss stay down), fading in over 12 dB.
pub const LIFT_FLOOR: f32 = -80.0;

/// A band's gain change for a level `x_db`, dB: turned down above `above` by `ratio`, brought
/// up below `below` by `below_ratio` (at most [`LIFT_MAX`], and not near silence).
pub fn band_gain_db(x_db: f32, above: f32, ratio: f32, below: f32, below_ratio: f32) -> f32 {
    let mut g = 0.0;
    if x_db > above {
        g -= (x_db - above) * (1.0 - 1.0 / ratio.max(1.0));
    }
    if x_db < below && below_ratio > 1.0 {
        let lift = ((below - x_db) * (1.0 - 1.0 / below_ratio)).min(LIFT_MAX);
        g += lift * ((x_db - LIFT_FLOOR) / 12.0).clamp(0.0, 1.0);
    }
    g
}

/// A second-order allpass with a Butterworth pair of poles at `freq`: what a Linkwitz-Riley
/// crossover's two halves add up to, so the low band can be put in phase with the other two.
pub fn all_pass(freq: f32) -> Coefs {
    all_pass_at(freq, crate::SAMPLE_RATE as f64)
}

/// [`all_pass`] at sample rate `fs`.
pub fn all_pass_at(freq: f32, fs: f64) -> Coefs {
    let w = 2.0 * std::f64::consts::PI * freq as f64 / fs;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / std::f64::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    Coefs {
        b0: ((1.0 - alpha) / a0) as f32,
        b1: (-2.0 * c / a0) as f32,
        b2: 1.0,
        a1: (-2.0 * c / a0) as f32,
        a2: ((1.0 - alpha) / a0) as f32,
    }
}

/// The crossovers, held apart and in range: low 30..2000 Hz, high at least 1.5 times it.
pub fn crossovers(low: f32, high: f32) -> (f32, f32) {
    let low = low.clamp(30.0, 2000.0);
    (low, high.clamp(low * 1.5, 16_000.0))
}

/// Three bands with 4th-order Linkwitz-Riley crossovers: low, mid and high add up to the input
/// through an allpass (flat in level).
///
/// Nine biquads a channel, run side by side in one loop: the low band's chain and the rest's are
/// independent, so the processor overlaps them (four sections deep, not nine).
#[derive(Debug, Clone, Copy)]
pub struct Crossover {
    /// Low pass and high pass at the low crossover, low pass and high pass at the high one, and
    /// the high one's allpass: in use, and where they glide to.
    c: [Coefs; 5],
    to: [Coefs; 5],
    /// Per channel, the nine sections' states: low pass twice, allpass (low band); high pass
    /// twice (the rest); low pass twice (mid); high pass twice (high).
    z: [[[f32; 2]; 9]; 2],
}

impl Default for Crossover {
    fn default() -> Self {
        Self {
            c: [Coefs::IDENTITY; 5],
            to: [Coefs::IDENTITY; 5],
            z: [[[0.0; 2]; 9]; 2],
        }
    }
}

#[inline(always)]
fn tick(c: &Coefs, z: &mut [f32; 2], x: f32) -> f32 {
    // Transposed direct form II.
    let y = c.b0 * x + z[0];
    z[0] = c.b1 * x - c.a1 * y + z[1];
    z[1] = c.b2 * x - c.a2 * y;
    y
}

fn lerp_coefs(a: &Coefs, b: &Coefs, t: f32) -> Coefs {
    let m = |x: f32, y: f32| x + (y - x) * t;
    Coefs {
        b0: m(a.b0, b.b0),
        b1: m(a.b1, b.b1),
        b2: m(a.b2, b.b2),
        a1: m(a.a1, b.a1),
        a2: m(a.a2, b.a2),
    }
}

impl Crossover {
    /// New crossovers, glided to across the next block (or at once, with `snap`).
    pub fn set(&mut self, low: f32, high: f32, snap: bool) {
        self.set_at(low, high, snap, crate::SAMPLE_RATE as f64);
    }

    /// [`Crossover::set`] at sample rate `fs`.
    pub fn set_at(&mut self, low: f32, high: f32, snap: bool, fs: f64) {
        let (low, high) = crossovers(low, high);
        self.to = [
            Coefs::low_pass_at(low, fs),
            Coefs::high_pass_at(low, fs),
            Coefs::low_pass_at(high, fs),
            Coefs::high_pass_at(high, fs),
            all_pass_at(high, fs),
        ];
        if snap {
            self.c = self.to;
        }
    }

    /// Splits `l`/`r` (at most CHUNK frames) into the three bands.
    pub fn split(&mut self, l: &[f32], r: &[f32], bands: &mut [[[f32; CHUNK]; 2]; 3]) {
        let n = l.len();
        let mut i = 0;
        while i < n {
            // Coefficients glide in steps of 16 frames, as the EQ's do.
            let end = (i + CTRL).min(n);
            let c = if self.c == self.to {
                self.to
            } else {
                let t = end as f32 / n as f32;
                std::array::from_fn(|k| lerp_coefs(&self.c[k], &self.to[k], t))
            };
            for j in i..end {
                for (ch, x) in [l[j], r[j]].into_iter().enumerate() {
                    let z = &mut self.z[ch];
                    let [z0, z1, z2, z3, z4, z5, z6, z7, z8] = z;
                    let lo = tick(&c[4], z2, tick(&c[0], z1, tick(&c[0], z0, x)));
                    let rest = tick(&c[1], z4, tick(&c[1], z3, x));
                    let mid = tick(&c[2], z6, tick(&c[2], z5, rest));
                    let hi = tick(&c[3], z8, tick(&c[3], z7, rest));
                    bands[0][ch][j] = lo;
                    bands[1][ch][j] = mid;
                    bands[2][ch][j] = hi;
                }
            }
            i = end;
        }
        self.c = self.to;
        for z in self.z.iter_mut().flatten().flatten() {
            flush(z);
        }
    }
}

/// Frames a band's detector looks at per gain step.
const MB_STEP: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct Multiband {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: MultibandSettings,
    xo: Crossover,
    /// Per band: the detector's level (dB), the gain in use (linear) and the smoothing
    /// coefficients per step (attack, release).
    level: [f32; 3],
    gain: [f32; 3],
    coefs: [(f32, f32); 3],
    /// The deepest cut and the highest lift per band in the last block, dB (for a meter).
    pub moves: [f32; 3],
}

impl Default for Multiband {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Multiband {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: MultibandSettings::default(),
            xo: Crossover::default(),
            level: [0.0; 3],
            gain: [0.0; 3],
            coefs: [(0.0, 0.0); 3],
            moves: [0.0; 3],
        }
    }

    pub fn set(&mut self, s: &MultibandSettings) {
        let start = s.on && !self.s.on;
        if start {
            *self = Multiband::at_rate(self.fs);
            self.level = [-120.0; 3];
            self.gain = [1.0; 3];
        }
        self.s = *s;
        self.xo.set_at(s.low_freq, s.high_freq, start, self.fs as f64);
        for (c, b) in self.coefs.iter_mut().zip(&s.bands) {
            let fs = self.fs;
            let per = |ms: f32| coef_ms_at(ms, fs).powi(MB_STEP as i32);
            *c = (per(b.attack_ms), per(b.release_ms));
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let amount = s.amount.clamp(0.0, 1.0);
        let out = db_to_gain(s.output_db);
        let n = left.len();
        let mut bands = [[[0.0f32; CHUNK]; 2]; 3];
        let mut moves = [0.0f32; 3];
        let mut i = 0;
        while i < n {
            let end = (i + CHUNK).min(n);
            let len = end - i;
            self.xo.split(&left[i..end], &right[i..end], &mut bands);
            left[i..end].fill(0.0);
            right[i..end].fill(0.0);
            for (b, [bl, br]) in bands.iter().enumerate() {
                let bs = &s.bands[b];
                let (att, rel) = self.coefs[b];
                let mut j = 0;
                while j < len {
                    let e = (j + MB_STEP).min(len);
                    let mut peak = 0.0f32;
                    for k in j..e {
                        peak = peak.max(bl[k].abs()).max(br[k].abs());
                    }
                    let x = fast_db(peak);
                    let lv = self.level[b];
                    let a = if x > lv { att } else { rel };
                    let lv = x + a * (lv - x);
                    self.level[b] = if lv.is_finite() { lv } else { -120.0 };
                    let dyn_db =
                        band_gain_db(self.level[b], bs.above, bs.ratio, bs.below, bs.below_ratio)
                            * amount;
                    if dyn_db.abs() > moves[b].abs() {
                        moves[b] = dyn_db;
                    }
                    let to = fast_gain(dyn_db + bs.gain_db) * out;
                    let mut g = self.gain[b];
                    let step = (to - g) / (e - j) as f32;
                    for k in j..e {
                        g += step;
                        left[i + k] += bl[k] * g;
                        right[i + k] += br[k] * g;
                    }
                    self.gain[b] = to;
                    j = e;
                }
            }
            i = end;
        }
        self.moves = moves;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_crossovers_hold_in_hz_at_every_rate() {
        // On, crossovers at 200 Hz and 2 kHz, no dynamics; only the mid band up 12 dB.
        let mut v = [0.0; FLOATS];
        v[..5].copy_from_slice(&[1.0, 200.0, 2000.0, 1.0, 0.0]);
        for b in 0..3 {
            let o = 5 + 7 * b;
            v[o..o + 7].copy_from_slice(&[0.0, 1.0, -80.0, 1.0, 10.0, 100.0, 0.0]);
        }
        v[5 + 7 + 6] = 12.0;
        for fs in RATES {
            let low = db(kind_gain(CODE, fs, &v, 40.0));
            let mid = db(kind_gain(CODE, fs, &v, 630.0));
            let high = db(kind_gain(CODE, fs, &v, 10_000.0));
            assert!(low.abs() < 1.0, "{fs}: {low}");
            assert!((mid - 12.0).abs() < 1.0, "{fs}: {mid}");
            assert!(high.abs() < 1.0, "{fs}: {high}");
        }
    }
}
