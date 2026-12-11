//! Amp and Cabinet: a guitar (or bass) amplifier and the speaker cabinet it plays through.
//!
//! **Amp** runs the sound through one to three preamp gain stages, a tone stack and a power
//! stage. Seven models differ in how many stages they drive, how hard, how asymmetrically, how
//! bright the input is and which tone stack they use:
//! * each stage is a soft clipper `x / √(1 + x²)` with antiderivative anti-aliasing (Parker,
//!   Zavalishin & Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using
//!   Continuous-Time Convolution", DAFx-16, 2016). Its antiderivative is `√(1 + x²)`, and the
//!   first-order form `(F(x) − F(x₁)) / (x − x₁)` simplifies exactly to `(x + x₁) / (F(x) +
//!   F(x₁))`, which never divides by zero, so no fallback branch is needed. A bias makes the
//!   stage asymmetric (even harmonics), a one-pole high pass after it removes the offset (the
//!   coupling capacitor) and a one-pole low pass tames the fizz between stages;
//! * the tone stack is the passive treble/middle/bass network of the Fender Bassman (and, with
//!   other parts, of Marshall amps), as the third-order transfer function derived by D. T. Yeh
//!   and J. O. Smith, "Discretization of the '59 Fender Bassman Tone Stack", DAFx-06, 2006,
//!   discretised with the bilinear transform. Its coefficients are worked out when a knob moves,
//!   never per sample;
//! * the power stage is a gentler clipper driven by `volume`, and `presence` is a high shelf
//!   after it.
//!
//! **Cabinet** models a speaker cabinet and microphone with fixed filters (no recorded impulse
//! responses): the speaker's low resonance (a resonant high pass) and the closed back's thump,
//! the cone's break-up peaks, the steep roll-off above 4 to 5 kHz, a microphone's presence (a
//! dynamic) or extended top (a condenser), the proximity bass of a close mic, and for a far mic
//! two early reflections from the room. The filters are Robert Bristow-Johnson's cookbook
//! biquads ([`crate::fx::Coefs`]); speaker and microphone figures follow the published
//! measurements summarised in e.g. J. Pakarinen and D. T. Yeh, "A Review of Digital Techniques
//! for Modeling Vacuum-Tube Guitar Amplifiers", Computer Music Journal 33(2), 2009, section 5.

use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::fx2::flush;
use crate::SAMPLE_RATE;

const FS: f64 = SAMPLE_RATE as f64;
/// How many numbers [`AmpSettings::from_floats`] and [`CabinetSettings::from_floats`] read.
pub const AMP_FLOATS: usize = 10;
pub const CABINET_FLOATS: usize = 6;

// ---- The tone stack ----

/// A tone stack's parts: resistors (ohms; R1 treble pot, R2 bass pot, R3 middle pot) and
/// capacitors (farads).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StackParts {
    pub r1: f64,
    pub r2: f64,
    pub r3: f64,
    pub r4: f64,
    pub c1: f64,
    pub c2: f64,
    pub c3: f64,
}

/// The '59 Bassman's (Yeh & Smith's values).
pub const FENDER: StackParts = StackParts {
    r1: 250e3,
    r2: 1e6,
    r3: 25e3,
    r4: 56e3,
    c1: 250e-12,
    c2: 20e-9,
    c3: 20e-9,
};

/// A Marshall-style stack (the same network with the parts of a JCM800 2203).
pub const MARSHALL: StackParts = StackParts {
    r1: 220e3,
    r2: 1e6,
    r3: 22e3,
    r4: 33e3,
    c1: 470e-12,
    c2: 22e-9,
    c3: 22e-9,
};

/// The analogue tone stack's transfer function `(b1 s + b2 s² + b3 s³) / (1 + a1 s + a2 s² +
/// a3 s³)` for treble `t`, middle `m` and bass `l` (pot positions 0..1, the bass already
/// tapered), after Yeh & Smith, DAFx-06, eq. (1)-(2). Returned as `([b0..b3], [a0..a3])`.
pub fn stack_analog(p: &StackParts, t: f64, m: f64, l: f64) -> ([f64; 4], [f64; 4]) {
    let StackParts {
        r1,
        r2,
        r3,
        r4,
        c1,
        c2,
        c3,
    } = *p;
    let m2 = m * m;
    let b1 = t * c1 * r1 + m * c3 * r3 + l * (c1 * r2 + c2 * r2) + (c1 * r3 + c2 * r3);
    let b2 = t * (c1 * c2 * r1 * r4 + c1 * c3 * r1 * r4)
        - m2 * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
        + m * (c1 * c3 * r1 * r3 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
        + l * (c1 * c2 * r1 * r2 + c1 * c2 * r2 * r4 + c1 * c3 * r2 * r4)
        + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
        + (c1 * c2 * r1 * r3 + c1 * c2 * r3 * r4 + c1 * c3 * r3 * r4);
    let ccc = c1 * c2 * c3;
    let b3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4)
        - m2 * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
        + m * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
        + t * ccc * r1 * r3 * r4
        - t * m * ccc * r1 * r3 * r4
        + t * l * ccc * r1 * r2 * r4;
    let a1 =
        (c1 * r1 + c1 * r3 + c2 * r3 + c2 * r4 + c3 * r4) + m * c3 * r3 + l * (c1 * r2 + c2 * r2);
    let a2 = m * (c1 * c3 * r1 * r3 - c2 * c3 * r3 * r4 + c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
        + l * m * (c1 * c3 * r2 * r3 + c2 * c3 * r2 * r3)
        - m2 * (c1 * c3 * r3 * r3 + c2 * c3 * r3 * r3)
        + l * (c1 * c2 * r2 * r4 + c1 * c2 * r1 * r2 + c1 * c3 * r2 * r4 + c2 * c3 * r2 * r4)
        + (c1 * c2 * r1 * r4
            + c1 * c3 * r1 * r4
            + c1 * c2 * r3 * r4
            + c1 * c2 * r1 * r3
            + c1 * c3 * r3 * r4
            + c2 * c3 * r3 * r4);
    let a3 = l * m * (ccc * r1 * r2 * r3 + ccc * r2 * r3 * r4)
        - m2 * (ccc * r1 * r3 * r3 + ccc * r3 * r3 * r4)
        + m * (ccc * r3 * r3 * r4 + ccc * r1 * r3 * r3 - ccc * r1 * r3 * r4)
        + l * ccc * r1 * r2 * r4
        + ccc * r1 * r3 * r4;
    ([0.0, b1, b2, b3], [1.0, a1, a2, a3])
}

/// A third-order analogue filter `Σ b_k s^k / Σ a_k s^k` made digital by the bilinear transform
/// `s = 2 fs (1 − z⁻¹) / (1 + z⁻¹)`, normalised so a0 = 1. Each `s^k` becomes
/// `c^k (1 − z⁻¹)^k (1 + z⁻¹)^(3−k)`.
pub fn bilinear3(b: &[f64; 4], a: &[f64; 4], fs: f64) -> ([f64; 4], [f64; 4]) {
    const P: [[f64; 4]; 4] = [
        [1.0, 3.0, 3.0, 1.0],
        [1.0, 1.0, -1.0, -1.0],
        [1.0, -1.0, -1.0, 1.0],
        [1.0, -3.0, 3.0, -1.0],
    ];
    let c = 2.0 * fs;
    let (mut bz, mut az) = ([0.0; 4], [0.0; 4]);
    let mut ck = 1.0;
    for k in 0..4 {
        for j in 0..4 {
            bz[j] += b[k] * ck * P[k][j];
            az[j] += a[k] * ck * P[k][j];
        }
        ck *= c;
    }
    let a0 = az[0];
    for v in bz.iter_mut().chain(az.iter_mut()) {
        *v /= a0;
    }
    (bz, az)
}

/// A digital third-order filter's gain at `freq` (Hz).
pub fn magnitude3(b: &[f64; 4], a: &[f64; 4], freq: f64) -> f64 {
    let w = std::f64::consts::TAU * freq / FS;
    let eval = |c: &[f64; 4]| {
        let (mut re, mut im) = (0.0, 0.0);
        for (k, v) in c.iter().enumerate() {
            re += v * (k as f64 * w).cos();
            im -= v * (k as f64 * w).sin();
        }
        (re * re + im * im).sqrt()
    };
    eval(b) / eval(a)
}

/// The bass pot's taper: an audio (log) pot, as in Yeh & Smith.
pub fn bass_taper(x: f32) -> f64 {
    ((x as f64 - 1.0) * 3.4).exp()
}

/// The tone stack's digital coefficients for knob positions 0..1.
pub fn tone_stack(p: &StackParts, bass: f32, middle: f32, treble: f32) -> ([f64; 4], [f64; 4]) {
    let (b, a) = stack_analog(
        p,
        treble.clamp(0.0, 1.0) as f64,
        middle.clamp(0.0, 1.0) as f64,
        bass_taper(bass.clamp(0.0, 1.0)),
    );
    bilinear3(&b, &a, FS)
}

/// A third-order filter in transposed direct form II, its state in f64 (its poles sit close to
/// z = 1).
#[derive(Debug, Clone, Copy, Default)]
struct Iir3 {
    b: [f64; 4],
    a: [f64; 4],
    z: [f64; 3],
}

impl Iir3 {
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[1] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[2] * y + self.z[2];
        self.z[2] = self.b[3] * x - self.a[3] * y;
        y as f32
    }

    fn flush(&mut self) {
        for z in &mut self.z {
            if !z.is_finite() || z.abs() < 1e-30 {
                *z = 0.0;
            }
        }
    }
}

// ---- The clipper ----

/// The soft clipper `x / √(1 + x²)`, anti-aliased: given this input and the last, the average
/// of the curve between them (its antiderivative's difference over the step).
#[inline]
pub fn clip_adaa(x: f32, last: f32) -> f32 {
    (x + last) / ((1.0 + x * x).sqrt() + (1.0 + last * last).sqrt())
}

/// A one-pole coefficient for a cutoff (Hz).
fn pole(freq: f32) -> f32 {
    crate::fx2::one_pole(freq)
}

// ---- Amp ----

/// The amp models.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AmpModel {
    #[default]
    Clean,
    Boost,
    Blues,
    Rock,
    Lead,
    Heavy,
    Bass,
}

impl AmpModel {
    pub const ALL: [AmpModel; 7] = [
        AmpModel::Clean,
        AmpModel::Boost,
        AmpModel::Blues,
        AmpModel::Rock,
        AmpModel::Lead,
        AmpModel::Heavy,
        AmpModel::Bass,
    ];

    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

/// What makes a model: its stages, the most gain into them (dB), their bias, the input's
/// high pass (Hz) and brightness (a high shelf, dB), the low pass between stages (Hz), its tone
/// stack and how hard the power stage can be driven (dB).
#[derive(Debug, Clone, Copy)]
struct Voice {
    stages: usize,
    gain_db: f32,
    bias: f32,
    low_cut: f32,
    bright_db: f32,
    between: f32,
    stack: StackParts,
    power_db: f32,
}

fn voice(m: AmpModel) -> Voice {
    let v = |stages, gain_db, bias, low_cut, bright_db, between, stack, power_db| Voice {
        stages,
        gain_db,
        bias,
        low_cut,
        bright_db,
        between,
        stack,
        power_db,
    };
    match m {
        AmpModel::Clean => v(1, 18.0, 0.05, 40.0, 3.0, 12_000.0, FENDER, 6.0),
        AmpModel::Boost => v(2, 30.0, 0.12, 60.0, 6.0, 9000.0, FENDER, 10.0),
        AmpModel::Blues => v(2, 28.0, 0.2, 50.0, 1.0, 6000.0, FENDER, 12.0),
        AmpModel::Rock => v(2, 38.0, 0.15, 70.0, 3.0, 7000.0, MARSHALL, 12.0),
        AmpModel::Lead => v(3, 46.0, 0.12, 90.0, 4.0, 6500.0, MARSHALL, 10.0),
        AmpModel::Heavy => v(3, 54.0, 0.08, 130.0, 2.0, 5500.0, MARSHALL, 8.0),
        AmpModel::Bass => v(2, 26.0, 0.1, 25.0, 0.0, 5000.0, FENDER, 9.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AmpSettings {
    pub on: bool,
    pub model: AmpModel,
    /// The preamp's drive, the tone controls, presence and the power stage's drive: 0..1.
    pub gain: f32,
    pub bass: f32,
    pub middle: f32,
    pub treble: f32,
    pub presence: f32,
    pub volume: f32,
    pub output_db: f32,
    pub mix: f32,
}

impl Default for AmpSettings {
    fn default() -> Self {
        Self {
            on: false,
            model: AmpModel::Clean,
            gain: 0.5,
            bass: 0.5,
            middle: 0.5,
            treble: 0.5,
            presence: 0.5,
            volume: 0.5,
            output_db: 0.0,
            mix: 1.0,
        }
    }
}

impl AmpSettings {
    /// on, model (clean boost blues rock lead heavy bass), gain, bass, middle, treble,
    /// presence, volume, output (dB), mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < AMP_FLOATS {
            return None;
        }
        let u = |x: f32| x.clamp(0.0, 1.0);
        Some(Self {
            on: v[0] != 0.0,
            model: AmpModel::from_index(v[1].max(0.0) as u32),
            gain: u(v[2]),
            bass: u(v[3]),
            middle: u(v[4]),
            treble: u(v[5]),
            presence: u(v[6]),
            volume: u(v[7]),
            output_db: v[8].clamp(-36.0, 12.0),
            mix: u(v[9]),
        })
    }

    pub fn to_floats(&self) -> [f32; AMP_FLOATS] {
        [
            self.on as u32 as f32,
            self.model as u32 as f32,
            self.gain,
            self.bass,
            self.middle,
            self.treble,
            self.presence,
            self.volume,
            self.output_db,
            self.mix,
        ]
    }
}

/// One channel's state.
#[derive(Debug, Clone, Copy, Default)]
struct AmpChannel {
    /// Per stage: the clipper's last input, the coupling high pass's and the low pass's state.
    last: [f32; 3],
    hp: [f32; 3],
    lp: [f32; 3],
    input_hp: f32,
    stack: Iir3,
    power_last: f32,
}

/// What the settings work out to (made in [`Amp::set`]).
#[derive(Debug, Clone, Copy, Default)]
struct AmpCoefs {
    stages: usize,
    drive: f32,
    bias: f32,
    bias_out: f32,
    low_cut: f32,
    between: f32,
    couple: f32,
    stack_b: [f64; 4],
    stack_a: [f64; 4],
    power: f32,
    out: f32,
    dry: f32,
    wet: f32,
}

#[derive(Debug, Clone, Default)]
pub struct Amp {
    s: AmpSettings,
    k: AmpCoefs,
    ch: [AmpChannel; 2],
    /// Brightness before the stages and presence after the power stage.
    bright: Biquad,
    presence: Biquad,
}

impl Amp {
    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn set(&mut self, s: &AmpSettings) {
        let model_changed = s.model != self.s.model;
        self.s = *s;
        let v = voice(s.model);
        let (b, a) = tone_stack(&v.stack, s.bass, s.middle, s.treble);
        // The stack loses level; the loss with the knobs at noon (at 500 Hz) is made up.
        let (nb, na) = tone_stack(&v.stack, 0.5, 0.5, 0.5);
        let makeup = 1.0 / magnitude3(&nb, &na, 500.0).max(1e-4);
        let stack_b = b.map(|x| x * makeup);
        // More drive into the stages turns down what comes out (they're levelled by ear: a
        // driven amp is about as loud as a clean one).
        let drive = db_to_gain(v.gain_db * s.gain - 6.0);
        let power = db_to_gain(v.power_db * s.volume);
        let out = db_to_gain(s.output_db) * (1.0 / (0.6 + 0.4 * power.sqrt()));
        self.k = AmpCoefs {
            stages: v.stages,
            drive,
            bias: v.bias,
            bias_out: v.bias / (1.0 + v.bias * v.bias).sqrt(),
            low_cut: pole(v.low_cut),
            between: pole(v.between),
            couple: pole(25.0),
            stack_b,
            stack_a: a,
            power,
            out,
            dry: 1.0 - s.mix,
            wet: s.mix,
        };
        for c in &mut self.ch {
            c.stack.b = self.k.stack_b;
            c.stack.a = self.k.stack_a;
            if model_changed {
                c.stack.z = [0.0; 3];
            }
        }
        self.bright.set(Coefs::high_shelf(
            1500.0,
            v.bright_db * (1.0 - 0.5 * s.gain),
        ));
        self.presence
            .set(Coefs::high_shelf(2800.0, (s.presence - 0.5) * 16.0));
    }

    #[inline]
    fn tick(k: &AmpCoefs, c: &mut AmpChannel, x: f32) -> f32 {
        // The input's high pass (one pole).
        c.input_hp += k.low_cut * (x - c.input_hp);
        let mut v = (x - c.input_hp) * k.drive;
        for st in 0..k.stages {
            let u = v + k.bias;
            let y = clip_adaa(u, c.last[st]) - k.bias_out;
            c.last[st] = u;
            // Coupling capacitor (high pass) then the low pass between stages.
            c.hp[st] += k.couple * (y - c.hp[st]);
            let y = y - c.hp[st];
            c.lp[st] += k.between * (y - c.lp[st]);
            // Each later stage gets the earlier's level back up.
            v = c.lp[st] * if st + 1 < k.stages { 4.0 } else { 1.0 };
        }
        let t = c.stack.tick(v);
        let u = t * k.power;
        let y = clip_adaa(u, c.power_last);
        c.power_last = u;
        y * k.out
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let k = self.k;
        // Keep the dry sound for the mix (a block at a time, on the stack).
        let mut done = 0;
        let n = left.len().min(right.len());
        while done < n {
            let len = (n - done).min(256);
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let mut dl = [0.0f32; 256];
            let mut dr = [0.0f32; 256];
            dl[..len].copy_from_slice(l);
            dr[..len].copy_from_slice(r);
            self.bright.process(l, r);
            let [cl, cr] = &mut self.ch;
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                *a = Self::tick(&k, cl, *a);
                *b = Self::tick(&k, cr, *b);
            }
            self.presence.process(l, r);
            if k.dry > 0.0 {
                for i in 0..len {
                    l[i] = dl[i] * k.dry + l[i] * k.wet;
                    r[i] = dr[i] * k.dry + r[i] * k.wet;
                }
            }
            done += len;
        }
        for c in &mut self.ch {
            for v in c
                .last
                .iter_mut()
                .chain(c.hp.iter_mut())
                .chain(c.lp.iter_mut())
                .chain([&mut c.input_hp, &mut c.power_last])
            {
                flush(v);
            }
            c.stack.flush();
        }
    }
}

// ---- Cabinet ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Speaker {
    #[default]
    OneByTwelve,
    TwoByTwelve,
    FourByTwelve,
    FourByTen,
    FourByTenBass,
}

impl Speaker {
    pub const ALL: [Speaker; 5] = [
        Speaker::OneByTwelve,
        Speaker::TwoByTwelve,
        Speaker::FourByTwelve,
        Speaker::FourByTen,
        Speaker::FourByTenBass,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MicPosition {
    #[default]
    NearOnAxis,
    NearOffAxis,
    Far,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CabinetSettings {
    pub on: bool,
    pub speaker: Speaker,
    /// A condenser microphone (else a dynamic).
    pub condenser: bool,
    pub position: MicPosition,
    pub mix: f32,
    pub output_db: f32,
}

impl Default for CabinetSettings {
    fn default() -> Self {
        Self {
            on: false,
            speaker: Speaker::TwoByTwelve,
            condenser: false,
            position: MicPosition::NearOnAxis,
            mix: 1.0,
            output_db: 0.0,
        }
    }
}

impl CabinetSettings {
    /// on, speaker (1x12 2x12 4x12 4x10 4x10 bass), mic (dynamic condenser), position (near
    /// on-axis, near off-axis, far), mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < CABINET_FLOATS {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            speaker: Speaker::ALL
                .get(v[1].max(0.0) as usize)
                .copied()
                .unwrap_or_default(),
            condenser: v[2] != 0.0,
            position: match v[3] as u32 {
                1 => MicPosition::NearOffAxis,
                2 => MicPosition::Far,
                _ => MicPosition::NearOnAxis,
            },
            mix: v[4].clamp(0.0, 1.0),
            output_db: v[5].clamp(-36.0, 12.0),
        })
    }

    pub fn to_floats(&self) -> [f32; CABINET_FLOATS] {
        [
            self.on as u32 as f32,
            self.speaker as u32 as f32,
            self.condenser as u32 as f32,
            self.position as u32 as f32,
            self.mix,
            self.output_db,
        ]
    }
}

/// The cabinet's filter sections.
pub const CAB_SECTIONS: usize = 9;

/// A resonant high pass (the RBJ high pass with its Q).
fn high_pass_q(freq: f32, q: f32) -> Coefs {
    let w = std::f64::consts::TAU * freq as f64 / FS;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / (2.0 * q as f64);
    let a0 = 1.0 + alpha;
    Coefs {
        b0: ((1.0 + c) / 2.0 / a0) as f32,
        b1: (-(1.0 + c) / a0) as f32,
        b2: ((1.0 + c) / 2.0 / a0) as f32,
        a1: (-2.0 * c / a0) as f32,
        a2: ((1.0 - alpha) / a0) as f32,
    }
}

/// The filters for a cabinet: each speaker's resonance (Hz, Q), thump (Hz, dB), roll-off (Hz)
/// and break-up peaks; then the microphone and where it stands.
pub fn cabinet_coefs(s: &CabinetSettings) -> [Coefs; CAB_SECTIONS] {
    // (resonance, Q, thump Hz, thump dB, roll-off, [(peak Hz, dB, Q); 3])
    type Peaks = [(f32, f32, f32); 3];
    let (res, q, thump, thump_db, rolloff, peaks): (f32, f32, f32, f32, f32, Peaks) =
        match s.speaker {
            Speaker::OneByTwelve => (
                95.0,
                1.1,
                180.0,
                1.0,
                5200.0,
                [(1400.0, 2.5, 1.2), (2600.0, 4.0, 1.6), (3900.0, -5.0, 3.0)],
            ),
            Speaker::TwoByTwelve => (
                85.0,
                1.0,
                140.0,
                2.0,
                4900.0,
                [(1200.0, 2.0, 1.0), (2400.0, 4.5, 1.5), (3600.0, -6.0, 3.0)],
            ),
            Speaker::FourByTwelve => (
                75.0,
                1.2,
                110.0,
                3.5,
                4300.0,
                [(900.0, -2.0, 1.0), (2100.0, 5.0, 1.4), (3300.0, -6.0, 2.5)],
            ),
            Speaker::FourByTen => (
                90.0,
                0.9,
                160.0,
                1.5,
                5600.0,
                [(1600.0, 3.0, 1.2), (3000.0, 4.0, 1.8), (4300.0, -4.0, 3.0)],
            ),
            Speaker::FourByTenBass => (
                48.0,
                0.8,
                90.0,
                3.0,
                3800.0,
                [(700.0, -2.5, 0.9), (1800.0, 3.0, 1.2), (2900.0, -5.0, 2.5)],
            ),
        };
    let (mic_freq, mic_db, top) = if s.condenser {
        (9000.0, 2.0, 1.25)
    } else {
        (5000.0, 4.0, 1.0)
    };
    // Off axis: duller; far: no proximity bass and a little duller.
    let (lp_scale, presence_scale, prox_db) = match s.position {
        MicPosition::NearOnAxis => (1.0, 1.0, 3.0),
        MicPosition::NearOffAxis => (0.62, 0.5, 2.5),
        MicPosition::Far => (0.85, 0.7, -2.0),
    };
    let lp = (rolloff * top * lp_scale).min(16_000.0);
    [
        high_pass_q(res, q),
        Coefs::peak(thump, thump_db, 1.4),
        Coefs::low_pass(lp),
        Coefs::low_pass(lp * 1.15),
        Coefs::peak(peaks[0].0, peaks[0].1, peaks[0].2),
        Coefs::peak(peaks[1].0, peaks[1].1 * presence_scale, peaks[1].2),
        Coefs::peak(peaks[2].0, peaks[2].1, peaks[2].2),
        Coefs::peak(mic_freq * lp_scale.max(0.75), mic_db * presence_scale, 1.5),
        Coefs::low_shelf(160.0, prox_db),
    ]
}

/// The far microphone's two early reflections: delays (frames) and levels.
const ROOM: [(usize, f32); 2] = [(110, 0.32), (247, 0.18)];
const ROOM_LEN: usize = 256;

#[derive(Debug, Clone)]
pub struct Cabinet {
    s: CabinetSettings,
    filters: [Biquad; CAB_SECTIONS],
    room: [[f32; ROOM_LEN]; 2],
    room_lp: [f32; 2],
    at: usize,
}

impl Default for Cabinet {
    fn default() -> Self {
        Self {
            s: CabinetSettings::default(),
            filters: [Biquad::default(); CAB_SECTIONS],
            room: [[0.0; ROOM_LEN]; 2],
            room_lp: [0.0; 2],
            at: 0,
        }
    }
}

impl Cabinet {
    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn set(&mut self, s: &CabinetSettings) {
        self.s = *s;
        for (f, c) in self.filters.iter_mut().zip(cabinet_coefs(s)) {
            f.set(c);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let out = db_to_gain(s.output_db);
        let (dry, wet) = (1.0 - s.mix, s.mix * out);
        let n = left.len().min(right.len());
        let mut done = 0;
        while done < n {
            let len = (n - done).min(256);
            let (l, r) = (&mut left[done..done + len], &mut right[done..done + len]);
            let mut dl = [0.0f32; 256];
            let mut dr = [0.0f32; 256];
            dl[..len].copy_from_slice(l);
            dr[..len].copy_from_slice(r);
            Biquad::cascade(&mut self.filters, l, r);
            if s.position == MicPosition::Far {
                let a = 0.35;
                for i in 0..len {
                    for (c, x) in [&mut l[i], &mut r[i]].into_iter().enumerate() {
                        let buf = &mut self.room[c];
                        buf[self.at] = *x;
                        let mut e = 0.0;
                        for &(d, g) in &ROOM {
                            e += g * buf[(self.at + ROOM_LEN - d) % ROOM_LEN];
                        }
                        self.room_lp[c] += a * (e - self.room_lp[c]);
                        *x = 0.85 * *x + self.room_lp[c];
                    }
                    self.at = (self.at + 1) % ROOM_LEN;
                }
            }
            for i in 0..len {
                l[i] = dl[i] * dry + l[i] * wet;
                r[i] = dr[i] * dry + r[i] * wet;
            }
            done += len;
        }
        for v in &mut self.room_lp {
            flush(v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_anti_aliased_clipper_is_the_curve_when_still() {
        for x in [-3.0f32, -0.5, 0.0, 0.2, 4.0] {
            let want = x / (1.0 + x * x).sqrt();
            assert!((clip_adaa(x, x) - want).abs() < 1e-6);
        }
        // Between two inputs it is the curve's average (here by numerical integration).
        let (a, b) = (0.3f32, 1.7f32);
        let avg: f32 = (0..1000)
            .map(|i| {
                let x = a + (b - a) * (i as f32 + 0.5) / 1000.0;
                x / (1.0 + x * x).sqrt()
            })
            .sum::<f32>()
            / 1000.0;
        assert!((clip_adaa(b, a) - avg).abs() < 1e-4);
        assert!(clip_adaa(1e6, 1e6) <= 1.0);
    }

    #[test]
    fn the_bilinear_transform_keeps_dc_and_a_flat_filter_flat() {
        // H(s) = 1.
        let (b, a) = bilinear3(&[1.0, 0.0, 0.0, 0.0], &[1.0, 0.0, 0.0, 0.0], FS);
        assert!((magnitude3(&b, &a, 1000.0) - 1.0).abs() < 1e-9);
        // H(s) = 1 / (1 + s/ω): a low pass at 1 kHz is 3 dB down there (pre-warping aside).
        let w = std::f64::consts::TAU * 1000.0;
        let (b, a) = bilinear3(&[1.0, 0.0, 0.0, 0.0], &[1.0, 1.0 / w, 0.0, 0.0], FS);
        assert!((magnitude3(&b, &a, 10.0) - 1.0).abs() < 1e-3);
        let m = magnitude3(&b, &a, 1000.0);
        assert!((m - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01, "{m}");
    }

    #[test]
    fn the_tone_stack_answers_its_knobs() {
        let at = |b, m, t, f| {
            let (bz, az) = tone_stack(&FENDER, b, m, t);
            20.0 * magnitude3(&bz, &az, f).log10()
        };
        // Passive: never louder than what goes in.
        for f in [30.0, 100.0, 500.0, 2000.0, 8000.0] {
            assert!(at(1.0, 1.0, 1.0, f) < 0.5);
        }
        // Each knob lifts its own band.
        assert!(at(1.0, 0.5, 0.5, 60.0) > at(0.0, 0.5, 0.5, 60.0) + 6.0);
        assert!(at(0.5, 1.0, 0.5, 1000.0) > at(0.5, 0.0, 0.5, 1000.0) + 6.0);
        assert!(at(0.5, 0.5, 1.0, 5000.0) > at(0.5, 0.5, 0.0, 5000.0) + 6.0);
        // The famous mid scoop at noon: 500 Hz under both 60 Hz and 5 kHz... for the Fender.
        assert!(at(0.5, 0.5, 0.5, 500.0) < at(0.5, 0.5, 0.5, 4000.0));
        // Marshall's mids sit higher than Fender's.
        let mar = |f| {
            let (bz, az) = tone_stack(&MARSHALL, 0.5, 0.5, 0.5);
            20.0 * magnitude3(&bz, &az, f).log10()
        };
        assert!(mar(500.0) > at(0.5, 0.5, 0.5, 500.0));
    }

    /// The level of harmonics 2..10 against the fundamental of the amp's answer to a 220 Hz sine.
    fn distortion(s: AmpSettings) -> f32 {
        let mut a = Amp::default();
        a.set(&s);
        let n = 48_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| 0.5 * (std::f64::consts::TAU * 220.0 * i as f64 / FS).sin() as f32)
            .collect();
        let mut r = l.clone();
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            a.process(bl, br);
        }
        let x = &l[24_000..];
        let bin = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in x.iter().enumerate() {
                let p = std::f64::consts::TAU * f * i as f64 / FS;
                re += v as f64 * p.cos();
                im += v as f64 * p.sin();
            }
            (re * re + im * im).sqrt()
        };
        let fund = bin(220.0);
        let harm: f64 = (2..=10)
            .map(|k| bin(220.0 * k as f64).powi(2))
            .sum::<f64>()
            .sqrt();
        (harm / fund) as f32
    }

    #[test]
    fn more_gain_more_distortion_and_heavy_models_drive_harder() {
        let s = AmpSettings {
            on: true,
            gain: 0.1,
            ..Default::default()
        };
        let low = distortion(s);
        let high = distortion(AmpSettings { gain: 1.0, ..s });
        let heavy = distortion(AmpSettings {
            gain: 1.0,
            model: AmpModel::Heavy,
            ..s
        });
        assert!(high > 2.0 * low, "{low} {high}");
        assert!(heavy > high, "{high} {heavy}");
        // Asymmetric stages make even harmonics too: covered by any distortion; bounded output.
        assert!(heavy < 5.0);
    }

    #[test]
    fn the_amp_is_silent_in_silence_and_bounded() {
        for m in AmpModel::ALL {
            let mut a = Amp::default();
            a.set(&AmpSettings {
                on: true,
                model: m,
                gain: 1.0,
                volume: 1.0,
                ..Default::default()
            });
            let mut l = vec![0.0f32; 4096];
            let mut r = vec![0.0f32; 4096];
            a.process(&mut l, &mut r);
            // The bias settles out through the coupling high pass.
            assert!(l[4000].abs() < 1e-3, "{m:?} {}", l[4000]);
            let mut l = vec![10.0f32; 4096];
            let mut r = vec![-10.0f32; 4096];
            a.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 4.0));
        }
    }

    #[test]
    fn a_cabinet_rolls_off_the_fizz_and_keeps_the_body() {
        for sp in Speaker::ALL {
            let s = CabinetSettings {
                on: true,
                speaker: sp,
                ..Default::default()
            };
            let c = cabinet_coefs(&s);
            let gain = |f: f32| c.iter().map(|k| k.magnitude(f)).product::<f32>();
            let db = |f| 20.0 * gain(f).log10();
            assert!(db(10_000.0) < db(1000.0) - 18.0, "{sp:?}");
            assert!(db(25.0) < db(400.0) - 6.0, "{sp:?}");
        }
        // Off axis is darker than on axis.
        let on = cabinet_coefs(&CabinetSettings::default());
        let off = cabinet_coefs(&CabinetSettings {
            position: MicPosition::NearOffAxis,
            ..Default::default()
        });
        let g = |c: &[Coefs], f| c.iter().map(|k| k.magnitude(f)).product::<f32>();
        assert!(g(&off, 4000.0) < 0.7 * g(&on, 4000.0));
    }

    #[test]
    fn a_far_microphone_hears_the_room() {
        let mut c = Cabinet::default();
        c.set(&CabinetSettings {
            on: true,
            position: MicPosition::Far,
            ..Default::default()
        });
        let mut l = vec![0.0f32; 1024];
        l[0] = 1.0;
        let mut r = l.clone();
        // Twice: the filters glide to their coefficients over the first block.
        c.process(&mut vec![0.0; 1024], &mut vec![0.0; 1024]);
        c.process(&mut l, &mut r);
        let energy = |a: &[f32]| a.iter().map(|x| x * x).sum::<f32>();
        assert!(energy(&l[105..140]) > 0.01 * energy(&l[..100]));
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let a = AmpSettings {
            on: true,
            model: AmpModel::Lead,
            ..Default::default()
        };
        assert_eq!(AmpSettings::from_floats(&a.to_floats()), Some(a));
        let c = CabinetSettings {
            on: true,
            speaker: Speaker::FourByTenBass,
            condenser: true,
            position: MicPosition::Far,
            ..Default::default()
        };
        assert_eq!(CabinetSettings::from_floats(&c.to_floats()), Some(c));
    }
}
