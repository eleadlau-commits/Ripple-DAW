//! Saturator (code 3, a round-one device): six curves (warm, tape, hard, soft, fold, ...) with
//! drive, a tone tilt, dry/wet and output, anti-aliased by the curve's antiderivative
//! (J. Parker, V. Zavalishin, E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping
//! Using Continuous-Time Convolution", DAFx 2016) or oversampled 2 or 4 times. Its tone shelf is
//! worked out at the device's sample rate (the oversampler's halfbands are relative to the
//! rate). The track's built-in chain runs the same [`Saturator`] (`crate::devices::Saturator`).

use ripple_device_sdk::{Field, Manifest, Saved};
use crate::chain::{clean, Ctx, KindInfo, Role, Unit};
use crate::devices::fast_tanh;
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::instrument::InstrumentInfo;

// ---- The device as the registry sees it ----

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 3;
/// How many numbers its settings take.
pub const FLOATS: usize = 7;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/saturator.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 3,
    key: "saturator",
    name: "Saturator",
    role: Role::Audio,
    about: "Adds warmth and grit by bending the wave. Pick a curve (warm, soft, hard, tape or fold), set Drive, and Tone to tilt it brighter or darker. Oversampling keeps it clean at high drive; Dry/Wet blends in the original.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("curve", "Curve", &["warm", "soft", "hard", "tape", "fold"], 0),
        Field::linear("drive", "Drive", 0.0, 36.0, 6.0, "dB")
            .param("Saturator drive"),
        Field::linear("tone", "Tone", -12.0, 12.0, 0.0, "dB")
            .param("Saturator tone"),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Saturator dry/wet"),
        Field::linear("output", "Output", -24.0, 12.0, 0.0, "dB")
            .param("Saturator output"),
        Field::int("oversample", "Oversample", 1.0, 4.0, 1.0).saved(Saved::Exactly(&[1.0, 2.0, 4.0])),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "saturator", FLOATS, Role::Audio, |m| {
    Box::new(SatUnit(Saturator::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

/// Saturator: on, curve, drive, tone, mix, output, oversample.
pub struct SatUnit(Saturator);

impl Unit for SatUnit {
    fn set(&mut self, v: &[f32]) {
        let v = clean::<FLOATS>(v);
        self.0.set(&SaturatorSettings {
            on: v[0] != 0.0,
            curve: Curve::from_index(v[1].max(0.0) as u32),
            drive_db: v[2].clamp(0.0, 36.0),
            tone_db: v[3].clamp(-12.0, 12.0),
            mix: v[4].clamp(0.0, 1.0),
            output_db: v[5].clamp(-24.0, 12.0),
            oversample: (v[6].max(1.0) as u32).min(4),
        });
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        self.0.latency()
    }
}

// ---- The DSP ----

/// The saturator's curves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Curve {
    /// tanh: rounds off smoothly, like an analogue stage.
    #[default]
    Warm,
    /// A cubic that reaches full level at 1: gentler at low drive, then flat.
    Soft,
    /// Hard clipping at full level.
    Hard,
    /// An arctangent: a softer knee than Warm, and it keeps rising (tape's gentle compression).
    Tape,
    /// A sine wavefolder: past full level the wave folds back down, bright and metallic.
    Fold,
}

impl Curve {
    pub fn from_index(i: u32) -> Curve {
        match i {
            1 => Curve::Soft,
            2 => Curve::Hard,
            3 => Curve::Tape,
            4 => Curve::Fold,
            _ => Curve::Warm,
        }
    }

    /// The curve at `x`.
    pub fn shape(self, x: f32) -> f32 {
        match self {
            Curve::Warm => x.tanh(),
            Curve::Soft => {
                if x.abs() >= 1.0 {
                    x.signum()
                } else {
                    1.5 * (x - x * x * x / 3.0)
                }
            }
            Curve::Hard => x.clamp(-1.0, 1.0),
            Curve::Tape => std::f32::consts::FRAC_2_PI * (x * TAPE_K).atan(),
            Curve::Fold => (x * std::f32::consts::FRAC_PI_2).sin(),
        }
    }

    /// The curve, with tanh as a rational approximation (Lambert's continued fraction to the
    /// 7th order: within 1e-4 everywhere, clamped past ±5), for the oversampled path.
    #[inline]
    pub fn smooth_shape(self, x: f32) -> f32 {
        match self {
            Curve::Warm => fast_tanh(x),
            c => c.shape(x),
        }
    }

    /// An antiderivative of the curve, for anti-aliasing (zero at 0, even).
    pub fn integral(self, x: f32) -> f32 {
        let a = x.abs();
        match self {
            // ln cosh x, written so it can't overflow.
            Curve::Warm => a + (-2.0 * a).exp().ln_1p() - std::f32::consts::LN_2,
            Curve::Soft => {
                if a >= 1.0 {
                    a - 0.375
                } else {
                    let x2 = x * x;
                    1.5 * (x2 / 2.0 - x2 * x2 / 12.0)
                }
            }
            Curve::Hard => {
                if a >= 1.0 {
                    a - 0.5
                } else {
                    x * x / 2.0
                }
            }
            // ∫ (2/π) atan(kx) dx = (2/π) (x atan(kx) - ln(1 + k²x²) / 2k).
            Curve::Tape => {
                let k = TAPE_K;
                std::f32::consts::FRAC_2_PI
                    * (a * (k * a).atan() - (k * k * a * a).ln_1p() / (2.0 * k))
            }
            // ∫ sin(kx) dx = (1 - cos(kx)) / k.
            Curve::Fold => {
                let k = std::f32::consts::FRAC_PI_2;
                (1.0 - (k * a).cos()) / k
            }
        }
    }

    /// One anti-aliased step from the previous input `x0` to `x1`: the curve's average between
    /// them (first-order antiderivative anti-aliasing). Half a frame late, like any such filter.
    pub fn step(self, x0: f32, x1: f32) -> f32 {
        let d = x1 - x0;
        if d.abs() < 1e-4 {
            self.shape(0.5 * (x0 + x1))
        } else {
            (self.integral(x1) - self.integral(x0)) / d
        }
    }
}

/// The Tape curve's steepness: (2/π) atan(kx) has slope 1 at 0 with k = π/2.
const TAPE_K: f32 = std::f32::consts::FRAC_PI_2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaturatorSettings {
    pub on: bool,
    pub curve: Curve,
    /// Gain into the curve, dB.
    pub drive_db: f32,
    /// A tilt after the curve: negative darker, positive brighter, dB at the top end.
    pub tone_db: f32,
    /// How much of the saturated sound is heard, 0..1.
    pub mix: f32,
    pub output_db: f32,
    /// 1 (anti-aliased by its antiderivative), 2 or 4 times the rate through halfband filters
    /// ([`crate::inserts::Oversampler`]); oversampled, it is a little late (compensated).
    pub oversample: u32,
}

impl Default for SaturatorSettings {
    fn default() -> Self {
        Self {
            on: false,
            curve: Curve::Warm,
            drive_db: 6.0,
            tone_db: 0.0,
            mix: 1.0,
            output_db: 0.0,
            oversample: 1,
        }
    }
}

/// How much louder the curve makes a quiet signal at `drive` (as a gain), so the output can be
/// brought back down: the saturator stays about as loud as it gets more driven.
pub fn drive_makeup(curve: Curve, drive: f32) -> f32 {
    // The curve's level for a -12 dBFS sine peak, against the input's.
    let x = 0.25f32;
    // A fold can come back to nothing: never lift more than 4 times.
    x / curve.shape(x * drive).abs().max(x / 4.0)
}

/// The longest the oversampled Saturator delays its dry sound by, frames (a power of two).
const DRY_DELAY: usize = 64;

#[derive(Debug, Clone, Copy)]
pub struct Saturator {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: SaturatorSettings,
    /// The gains in use at the end of the last block: drive, wet, dry.
    current: [f32; 3],
    /// The last input to the curve, per channel.
    last: [f32; 2],
    tone: Biquad,
    /// Oversampled: each channel's filters, and the dry sound delayed to meet the wet.
    os: [crate::inserts::Oversampler; 2],
    dry: [DryLine; 2],
    dry_pos: usize,
}

#[derive(Debug, Clone, Copy)]
struct DryLine([f32; DRY_DELAY]);

impl Default for DryLine {
    fn default() -> Self {
        Self([0.0; DRY_DELAY])
    }
}

impl Default for Saturator {
    fn default() -> Self {
        Self::at_rate(crate::SAMPLE_RATE as f32)
    }
}

impl Saturator {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: SaturatorSettings::default(),
            current: [0.0; 3],
            last: [0.0; 2],
            tone: Biquad::default(),
            os: Default::default(),
            dry: Default::default(),
            dry_pos: 0,
        }
    }

    fn gains(s: &SaturatorSettings) -> [f32; 3] {
        let drive = db_to_gain(s.drive_db);
        let out = db_to_gain(s.output_db);
        let mix = s.mix.clamp(0.0, 1.0);
        [
            drive,
            mix * out * drive_makeup(s.curve, drive),
            (1.0 - mix) * out,
        ]
    }

    /// The oversampling factor in use: 1, 2 or 4.
    fn factor(s: &SaturatorSettings) -> u32 {
        match s.oversample {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        }
    }

    /// The frames it makes the sound late (oversampled and on).
    pub fn latency(&self) -> usize {
        if self.s.on {
            crate::inserts::Oversampler::latency(Self::factor(&self.s))
        } else {
            0
        }
    }

    pub fn set(&mut self, s: &SaturatorSettings) {
        if (s.on && !self.s.on) || (s.on && Self::factor(s) != Self::factor(&self.s)) {
            *self = Saturator::at_rate(self.fs);
            self.current = Self::gains(s);
        }
        self.s = *s;
        self.tone.set(Coefs::high_shelf_at(3000.0, s.tone_db, self.fs as f64));
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let factor = Self::factor(&self.s);
        if factor > 1 {
            return self.process_oversampled(left, right, factor);
        }
        let n = left.len();
        let to = Self::gains(&self.s);
        let from = self.current;
        let curve = self.s.curve;
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let mut x0 = self.last[c];
            let mut i0 = curve.integral(x0);
            for (i, v) in ch.iter_mut().enumerate() {
                let t = (i + 1) as f32 / n as f32;
                let g = |k: usize| from[k] + (to[k] - from[k]) * t;
                let x1 = *v * g(0);
                let i1 = curve.integral(x1);
                let d = x1 - x0;
                let y = if d.abs() < 1e-4 {
                    curve.shape(0.5 * (x0 + x1))
                } else {
                    (i1 - i0) / d
                };
                x0 = x1;
                i0 = i1;
                *v = y * g(1) + *v * g(2);
            }
            self.last[c] = if x0.is_finite() { x0 } else { 0.0 };
        }
        self.current = to;
        self.tone.process(left, right);
    }

    /// The curve at `factor` times the rate; the dry part is delayed as much as the wet.
    fn process_oversampled(&mut self, left: &mut [f32], right: &mut [f32], factor: u32) {
        let n = left.len();
        let to = Self::gains(&self.s);
        let from = self.current;
        let curve = self.s.curve;
        let late = crate::inserts::Oversampler::latency(factor);
        let start = self.dry_pos;
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let (os, dry) = (&mut self.os[c], &mut self.dry[c].0);
            // The curves with corners (hard clip, fold) make harmonics that fall off slowly:
            // antiderivative anti-aliasing at the higher rate too softens what little the
            // halfbands let fold back. The smooth ones need only the oversampling.
            let kinked = matches!(curve, Curve::Hard | Curve::Fold);
            let mut x0 = self.last[c];
            let mut pos = start;
            let os_block = crate::inserts::OS_BLOCK;
            for (k, part) in ch.chunks_mut(os_block).enumerate() {
                let m = part.len();
                let mut wet = [0.0f32; 64];
                let mut dryd = [0.0f32; 64];
                for (i, v) in part.iter().enumerate() {
                    let t = (k * os_block + i + 1) as f32 / n as f32;
                    wet[i] = v * (from[0] + (to[0] - from[0]) * t);
                    dry[pos] = *v;
                    dryd[i] = dry[(pos + DRY_DELAY - late) & (DRY_DELAY - 1)];
                    pos = (pos + 1) & (DRY_DELAY - 1);
                }
                os.run(factor, &mut wet[..m], |b| {
                    if kinked {
                        for v in b.iter_mut() {
                            let x1 = *v;
                            *v = curve.step(x0, x1);
                            x0 = x1;
                        }
                    } else {
                        for v in b.iter_mut() {
                            *v = curve.smooth_shape(*v);
                        }
                    }
                });
                for (i, v) in part.iter_mut().enumerate() {
                    let t = (k * os_block + i + 1) as f32 / n as f32;
                    let g = |q: usize| from[q] + (to[q] - from[q]) * t;
                    *v = wet[i] * g(1) + dryd[i] * g(2);
                }
            }
            self.last[c] = if x0.is_finite() { x0 } else { 0.0 };
            if c == 1 {
                self.dry_pos = pos;
            }
        }
        self.current = to;
        self.tone.process(left, right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kinds::rate_check::*;

    #[test]
    fn its_tone_shelf_holds_in_hz_at_every_rate() {
        // On, the soft curve barely driven, all wet, the tone 12 dB darker at the top.
        let v = [1.0, 1.0, 0.0, -12.0, 1.0, 0.0, 1.0];
        // The shelf's corner (half way down) stays at 3 kHz; well above it the cut is about 12 dB
        // (a little more nearer Nyquist, as a bilinear shelf goes).
        for fs in RATES {
            let low = db(kind_gain(CODE, fs, &v, 200.0));
            let corner = db(kind_gain(CODE, fs, &v, 3000.0)) - low;
            let high = db(kind_gain(CODE, fs, &v, 12_000.0)) - low;
            assert!(low.abs() < 1.5, "{fs}: {low}");
            assert!((corner + 6.0).abs() < 1.0, "{fs}: {corner}");
            assert!(high < -10.0 && high > -17.0, "{fs}: {high}");
        }
    }
}
