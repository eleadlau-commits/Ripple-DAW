//! Pedal: overdrive, distortion and fuzz.
//!
//! Sources (no code copied; see THIRD_PARTY.md): the curves are anti-aliased by their
//! antiderivatives (first-order ADAA): J. D. Parker, V. Zavalishin and E. Le Bivic, "Reducing
//! the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution", DAFx-16, 2016. The
//! overdrive's mid hump (a high-pass before the clipper, a low-pass after) is how published
//! analyses of the classic green overdrive pedal describe it (D. T. Yeh, J. S. Abel and J. O.
//! Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects
//! pedals", DAFx-07). The tone stack's shelves and bell are Robert Bristow-Johnson's cookbook
//! biquads (`fx::Coefs`).

use ripple_device_sdk::{Field, Manifest, Value};
use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::fx2::flush;
use crate::instrument::InstrumentInfo;
use crate::SAMPLE_RATE;
use ripple_dsp::smooth::one_pole_at;

// ---- The device as the registry sees it ----

/// Its code: saved in songs. Never change it.
pub const CODE: u16 = 78;
/// How many numbers its settings take.
pub const FLOATS: usize = PEDAL_N;
pub const PEDAL_N: usize = 10;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/pedal.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 78,
    key: "pedal",
    name: "Pedal",
    role: Role::Audio,
    about: "A guitar pedal: overdrive, distortion or fuzz. Gain sets how hard it breaks up, a three-band EQ with a choice of mid frequency shapes it, and Sub keeps the low end.",
    fields: &[
        Field::flag("on", "On", false),
        Field::choice("type", "Type", &["overdrive", "distortion", "fuzz"], 0),
        Field::linear("gain", "Gain", 0.0, 1.0, 0.5, "")
            .param("Pedal gain"),
        Field::linear("output", "Output", -36.0, 12.0, 0.0, "dB")
            .param("Pedal output"),
        Field::linear("bass", "Bass", -1.0, 1.0, 0.0, "")
            .param("Pedal bass"),
        Field::linear("mid", "Mid", -1.0, 1.0, 0.0, "")
            .param("Pedal mid"),
        Field::choice("midFreq", "Mid freq", &["low", "mid", "high"], 1),
        Field::linear("treble", "Treble", -1.0, 1.0, 0.0, "")
            .param("Pedal treble"),
        Field::flag("sub", "Sub", false),
        Field::linear("mix", "Dry/Wet", 0.0, 1.0, 1.0, "")
            .param("Pedal dry/wet"),
    ],
    presets: &[
        ("Warm Overdrive", &[("type", Value::Name("overdrive")), ("gain", Value::Num(0.4)), ("mid", Value::Num(0.3)), ("treble", Value::Num(-0.1))]),
        ("Crunch Distortion", &[("type", Value::Name("distortion")), ("gain", Value::Num(0.6)), ("bass", Value::Num(0.2)), ("treble", Value::Num(0.2)), ("output", Value::Num(-4.0))]),
        ("Fuzz Wall", &[("type", Value::Name("fuzz")), ("gain", Value::Num(0.85)), ("mid", Value::Num(-0.4)), ("sub", Value::Flag(true)), ("output", Value::Num(-6.0))]),
        ("Bass Drive", &[("type", Value::Name("overdrive")), ("gain", Value::Num(0.5)), ("sub", Value::Flag(true)), ("midFreq", Value::Name("low")), ("mix", Value::Num(0.7))]),
    ],
    round_trip: Some(|v| {
        PedalSettings::from_floats(v)
            .map(|s| s.to_floats().to_vec())
            .unwrap_or_default()
    }),
    ..Manifest::NONE
};

/// Its kind (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "pedal", FLOATS, Role::Audio, |m| {
    Box::new(PedalUnit(Pedal::at_rate(m.sample_rate)))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

// ---- The DSP ----

/// The standard rate, for the tests.
#[cfg(test)]
const FS: f32 = SAMPLE_RATE as f32;

/// Pedal's three circuits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PedalKind {
    #[default]
    Overdrive,
    Distortion,
    Fuzz,
}

impl PedalKind {
    pub const ALL: [PedalKind; 3] = [PedalKind::Overdrive, PedalKind::Distortion, PedalKind::Fuzz];
    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PedalSettings {
    pub on: bool,
    pub kind: PedalKind,
    /// How hard it is driven, 0..1.
    pub gain: f32,
    pub output_db: f32,
    /// The tone stack, -1..1 each (±12 dB).
    pub bass: f32,
    pub mid: f32,
    /// The bell's centre: 0 low (500 Hz), 1 mid (1 kHz), 2 high (2 kHz).
    pub mid_freq: u32,
    pub treble: f32,
    /// More low end under 250 Hz.
    pub sub: bool,
    pub mix: f32,
}

impl Default for PedalSettings {
    fn default() -> Self {
        Self {
            on: false,
            kind: PedalKind::Overdrive,
            gain: 0.5,
            output_db: 0.0,
            bass: 0.0,
            mid: 0.0,
            mid_freq: 1,
            treble: 0.0,
            sub: false,
            mix: 1.0,
        }
    }
}

impl PedalSettings {
    /// on, kind (overdrive distortion fuzz), gain, output (dB), bass, mid, mid freq (low mid
    /// high), treble, sub, mix.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < PEDAL_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            kind: PedalKind::from_index(v[1].max(0.0) as u32),
            gain: v[2].clamp(0.0, 1.0),
            output_db: v[3].clamp(-36.0, 12.0),
            bass: v[4].clamp(-1.0, 1.0),
            mid: v[5].clamp(-1.0, 1.0),
            mid_freq: (v[6].max(0.0) as u32).min(2),
            treble: v[7].clamp(-1.0, 1.0),
            sub: v[8] != 0.0,
            mix: v[9].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; PEDAL_N] {
        [
            self.on as u32 as f32,
            self.kind as u32 as f32,
            self.gain,
            self.output_db,
            self.bass,
            self.mid,
            self.mid_freq as f32,
            self.treble,
            self.sub as u32 as f32,
            self.mix,
        ]
    }
}

/// The fuzz's bias: it clips one side sooner (even harmonics).
const FUZZ_BIAS: f32 = 0.35;

/// `ln(cosh(x))`, stable for large |x|: tanh's antiderivative.
#[inline]
fn ln_cosh(x: f32) -> f32 {
    let a = x.abs();
    a + (-2.0 * a).exp().ln_1p() - std::f32::consts::LN_2
}

/// Pedal's curve for a circuit at `x` (the input already driven).
#[inline]
pub fn pedal_curve(kind: PedalKind, x: f32) -> f32 {
    match kind {
        PedalKind::Overdrive => x.tanh(),
        PedalKind::Distortion => x.clamp(-1.0, 1.0),
        PedalKind::Fuzz => (x + FUZZ_BIAS).tanh() - FUZZ_BIAS.tanh(),
    }
}

/// The curve's antiderivative (for ADAA).
#[inline]
pub fn pedal_antiderivative(kind: PedalKind, x: f32) -> f32 {
    match kind {
        PedalKind::Overdrive => ln_cosh(x),
        PedalKind::Distortion => {
            if x.abs() <= 1.0 {
                0.5 * x * x
            } else {
                x.abs() - 0.5
            }
        }
        PedalKind::Fuzz => ln_cosh(x + FUZZ_BIAS) - FUZZ_BIAS.tanh() * x,
    }
}

/// One step of first-order antiderivative anti-aliasing: the curve averaged over the line from
/// the last input `x1` to this one, `x`.
#[inline]
pub fn adaa(kind: PedalKind, x: f32, x1: f32, f1: f32) -> (f32, f32) {
    let f = pedal_antiderivative(kind, x);
    let d = x - x1;
    let y = if d.abs() > 1e-4 {
        (f - f1) / d
    } else {
        pedal_curve(kind, 0.5 * (x + x1))
    };
    (y, f)
}

/// The drive (a gain) a circuit's `gain` 0..1 sets, and the make-up after the curve.
pub fn pedal_drive(kind: PedalKind, gain: f32) -> (f32, f32) {
    let top = match kind {
        PedalKind::Overdrive => 40.0f32,
        PedalKind::Distortion => 120.0,
        PedalKind::Fuzz => 300.0,
    };
    let drive = 1.5 * (top / 1.5).powf(gain.clamp(0.0, 1.0));
    // The curves top out at ±1: level them to about the input's level at moderate drive.
    let makeup = match kind {
        PedalKind::Overdrive => 0.42,
        PedalKind::Distortion => 0.3,
        PedalKind::Fuzz => 0.3,
    };
    (drive, makeup)
}

#[derive(Debug, Clone)]
pub struct Pedal {
    /// The sample rate, Hz (from the device's context).
    fs: f32,
    s: PedalSettings,
    drive: f32,
    makeup: f32,
    out: f32,
    /// Before the curve (high-pass, one-pole state per channel) and after (low-pass).
    pre_a: f32,
    post_a: f32,
    pre: [f32; 2],
    post: [f32; 2],
    /// The last input to the curve and its antiderivative there, per channel.
    x1: [f32; 2],
    f1: [f32; 2],
    tone: [Biquad; 4],
}

impl Default for Pedal {
    fn default() -> Self {
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Pedal {
    /// A Pedal for sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        Self {
            fs,
            s: PedalSettings::default(),
            drive: 0.0,
            makeup: 0.0,
            out: 0.0,
            pre_a: 0.0,
            post_a: 0.0,
            pre: [0.0; 2],
            post: [0.0; 2],
            x1: [0.0; 2],
            f1: [0.0; 2],
            tone: Default::default(),
        }
    }

    pub fn set(&mut self, s: &PedalSettings) {
        if s.kind != self.s.kind {
            self.x1 = [0.0; 2];
            self.f1 = [pedal_antiderivative(s.kind, 0.0); 2];
        }
        self.s = *s;
        (self.drive, self.makeup) = pedal_drive(s.kind, s.gain);
        self.out = db_to_gain(s.output_db);
        let (hp, lp) = match s.kind {
            PedalKind::Overdrive => (720.0, 5000.0),
            PedalKind::Distortion => (180.0, 7000.0),
            PedalKind::Fuzz => (60.0, 4000.0),
        };
        let fs = self.fs;
        self.pre_a = one_pole_at(hp, fs);
        self.post_a = one_pole_at(lp, fs);
        let mid_hz = [500.0, 1000.0, 2000.0][s.mid_freq.min(2) as usize];
        let fd = fs as f64;
        self.tone[0].set(Coefs::low_shelf_at(120.0, 12.0 * s.bass, fd));
        self.tone[1].set(Coefs::peak_at(mid_hz, 12.0 * s.mid, 0.8, fd));
        self.tone[2].set(Coefs::high_shelf_at(3000.0, 12.0 * s.treble, fd));
        self.tone[3].set(if s.sub {
            Coefs::low_shelf_at(100.0, 6.0, fd)
        } else {
            Coefs::IDENTITY
        });
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (wet, dry) = (s.mix * self.out, 1.0 - s.mix);
        let gain = self.makeup * wet;
        // The overdrive keeps some of the low end it cut out before the curve (its mixed path).
        let keep = if s.kind == PedalKind::Overdrive {
            0.5
        } else {
            0.15
        };
        for (c, ch) in [&mut *left, &mut *right].into_iter().enumerate() {
            let (mut pre, mut post) = (self.pre[c], self.post[c]);
            let (mut x1, mut f1) = (self.x1[c], self.f1[c]);
            for v in ch.iter_mut() {
                let x = *v;
                pre += self.pre_a * (x - pre);
                let shaped_in = (x - pre + keep * pre) * self.drive;
                let (y, f) = adaa(s.kind, shaped_in, x1, f1);
                x1 = shaped_in;
                f1 = f;
                post += self.post_a * (y - post);
                *v = x * dry + post * gain;
            }
            flush(&mut pre);
            flush(&mut post);
            if !x1.is_finite() || !f1.is_finite() {
                x1 = 0.0;
                f1 = pedal_antiderivative(s.kind, 0.0);
            }
            (self.pre[c], self.post[c], self.x1[c], self.f1[c]) = (pre, post, x1, f1);
        }
        Biquad::cascade(&mut self.tone, left, right);
    }
}

#[derive(Default)]
pub struct PedalUnit(Pedal);

impl Unit for PedalUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = PedalSettings::from_floats(&crate::chain::clean::<FLOATS>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            (0.05 * self.0.fs) as u64
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / FS).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// The magnitude at `freq` (one DFT bin, Hann-windowed).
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

    fn run(u: &mut dyn Unit, l: &mut [f32], r: &mut [f32]) {
        let ctx = Ctx {
            clock: crate::effects::Clock::STOPPED,
            keys: [None; crate::chain::SIDECHAINS],
            lookahead: false,
            cpu: None,
            io: crate::external::Io::NONE,
            sample_rate: crate::SAMPLE_RATE as f32,
        };
        for (bl, br) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            u.process(bl, br, &ctx);
        }
    }

    #[test]
    fn adaa_matches_the_curve_on_slow_inputs() {
        for kind in PedalKind::ALL {
            let mut x1 = 0.0;
            let mut f1 = pedal_antiderivative(kind, 0.0);
            for i in 1..200 {
                let x = i as f32 * 0.01;
                let (y, f) = adaa(kind, x, x1, f1);
                let mid = pedal_curve(kind, x - 0.005);
                assert!((y - mid).abs() < 1e-3, "{kind:?} at {x}: {y} vs {mid}");
                x1 = x;
                f1 = f;
            }
        }
    }

    #[test]
    fn pedal_distorts_and_stays_near_its_input_level() {
        for kind in PedalKind::ALL {
            let mut u = PedalUnit::default();
            u.set(
                &PedalSettings {
                    on: true,
                    kind,
                    ..Default::default()
                }
                .to_floats(),
            );
            let mut l = sine(220.0, 0.3, 48_000);
            let mut r = l.clone();
            run(&mut u, &mut l, &mut r);
            let tail = &l[24_000..];
            assert!(tail.iter().all(|x| x.is_finite()));
            let p = peak(tail);
            // Within ±7 dB of the input's 0.3.
            assert!(p > 0.13 && p < 0.67, "{kind:?}: peak {p}");
            // Harmonics: the third (overdrive, distortion) or the second (fuzz) is there.
            let h = if kind == PedalKind::Fuzz {
                440.0
            } else {
                660.0
            };
            assert!(level_at(tail, h) > 0.05 * level_at(tail, 220.0), "{kind:?}");
        }
    }

    #[test]
    fn pedal_tone_stack_moves_the_bands() {
        let mut bright = Pedal::default();
        let mut dark = Pedal::default();
        let base = PedalSettings {
            on: true,
            gain: 0.0,
            ..Default::default()
        };
        bright.set(&PedalSettings {
            treble: 1.0,
            ..base
        });
        dark.set(&PedalSettings {
            treble: -1.0,
            ..base
        });
        let x = sine(4000.0, 0.05, 24_000);
        let (mut a, mut b) = (x.clone(), x.clone());
        let (mut a2, mut b2) = (x.clone(), x);
        for (x, y) in a.chunks_mut(128).zip(a2.chunks_mut(128)) {
            bright.process(x, y);
        }
        for (x, y) in b.chunks_mut(128).zip(b2.chunks_mut(128)) {
            dark.process(x, y);
        }
        let (ra, rb) = (rms(&a[12_000..]), rms(&b[12_000..]));
        assert!(ra > 4.0 * rb, "{ra} {rb}");
    }

    #[test]
    fn settings_come_back_from_their_numbers() {
        let p = PedalSettings {
            on: true,
            kind: PedalKind::Fuzz,
            sub: true,
            ..Default::default()
        };
        assert_eq!(PedalSettings::from_floats(&p.to_floats()), Some(p));
    }
}
