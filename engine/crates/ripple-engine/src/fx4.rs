//! Effects round four as free-chain kinds ([`crate::chain::KINDS`] codes 78 to 83): Pedal
//! (overdrive, distortion, fuzz), Erosion, Vinyl Distortion, Resonators, and the two meters,
//! Spectrum and Tuner.
//!
//! Each unit's float layout is its settings' `from_floats` order (core/lite.js
//! `DEVICE_KINDS` `layout`). Every buffer is made with the unit on the control side
//! ([`crate::chain::make`]); nothing here allocates, locks or blocks while it runs.
//!
//! Sources (no code copied; see THIRD_PARTY.md):
//! * Pedal's curves are anti-aliased by their antiderivatives (first-order ADAA): J. D. Parker,
//!   V. Zavalishin and E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using
//!   Continuous-Time Convolution", DAFx-16, 2016. The overdrive's mid hump (a high-pass before
//!   the clipper, a low-pass after) is how published analyses of the classic green overdrive
//!   pedal describe it (D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed
//!   models of distortion and overdrive guitar effects pedals", DAFx-07). The tone stack's
//!   shelves and bell are Robert Bristow-Johnson's cookbook biquads (`fx::Coefs`).
//! * Erosion is a short delay whose length a sine or band of noise moves: phase modulation,
//!   which spreads every partial into sidebands (J. O. Smith, *Physical Audio Signal
//!   Processing*, CCRMA 2010, "Variable delay lines" and "Vibrato simulation").
//! * Vinyl Distortion's tracing error is even-order distortion in a band, its pinch effect
//!   odd-order distortion in a band, opposite in each channel (the stylus pinched across the
//!   groove), as described in J. G. Woodward, "Stereo playback distortion", JAES 1963, and
//!   in record-playback literature generally; the crackle is a Poisson train of short clicks.
//! * Resonators are five tuned feedback comb filters with a damping low-pass in the loop, the
//!   Karplus-Strong string (K. Karplus and A. Strong, "Digital synthesis of plucked-string and
//!   drum timbres", CMJ 7(2), 1983; D. A. Jaffe and J. O. Smith, "Extensions of the
//!   Karplus-Strong plucked-string algorithm", CMJ 7(2), 1983) driven by the input. Mode B
//!   negates the feedback: odd harmonics only, an octave lower.
//! * The Tuner finds the pitch with YIN: A. de Cheveigné and H. Kawahara, "YIN, a fundamental
//!   frequency estimator for speech and music", JASA 111(4), 2002.

use crate::chain::{Ctx, KindInfo, Role, Unit};
use crate::effects::{svf_g, svf_k, FilterKind, Svf, SvfCoefs};
use crate::fx::{db_to_gain, Biquad, Coefs};
use crate::fx2::{one_pole, Noise};
use crate::SAMPLE_RATE;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const FS: f32 = SAMPLE_RATE as f32;

/// The kinds' codes in [`crate::chain::KINDS`] (68..76 are effects round six's).
pub const PEDAL: u16 = 78;
pub const EROSION: u16 = 79;
pub const VINYL: u16 = 80;
pub const RESONATORS: u16 = 81;
pub const SPECTRUM: u16 = 82;
pub const TUNER: u16 = 83;

pub const PEDAL_N: usize = 10;
pub const EROSION_N: usize = 5;
pub const VINYL_N: usize = 11;
pub const RESONATORS_N: usize = 28;
pub const PROBE_N: usize = 2;

/// The kind's numbers, made finite (a missing or broken one reads 0).
/// The kinds this file makes (listed in the device registry, [`crate::kinds`]).
pub const KINDS: &[KindInfo] = &[
    // Effects round four (crate::fx4), codes 78..83.
    KindInfo::new(PEDAL, "pedal", PEDAL_N, Role::Audio, |_| {
        Box::<PedalUnit>::default()
    }),
    KindInfo::new(EROSION, "erosion", EROSION_N, Role::Audio, |_| {
        Box::<ErosionUnit>::default()
    }),
    KindInfo::new(VINYL, "vinyl", VINYL_N, Role::Audio, |_| {
        Box::<VinylUnit>::default()
    }),
    KindInfo::new(RESONATORS, "resonators", RESONATORS_N, Role::Audio, |_| {
        resonators_unit()
    }),
    KindInfo::new(SPECTRUM, "spectrum", PROBE_N, Role::Audio, |_| {
        Box::<ProbeUnit>::default()
    }),
    KindInfo::new(TUNER, "tuner", PROBE_N, Role::Audio, |_| {
        Box::<ProbeUnit>::default()
    }),
];

fn clean<const N: usize>(v: &[f32]) -> [f32; N] {
    let mut out = [0.0; N];
    for (o, x) in out.iter_mut().zip(v) {
        *o = if x.is_finite() { *x } else { 0.0 };
    }
    out
}

#[inline]
fn flush(x: &mut f32) {
    if !x.is_finite() || x.abs() < 1e-20 {
        *x = 0.0;
    }
}

// ---- Pedal ----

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

#[derive(Debug, Clone, Default)]
pub struct Pedal {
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

impl Pedal {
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
        self.pre_a = one_pole(hp);
        self.post_a = one_pole(lp);
        let mid_hz = [500.0, 1000.0, 2000.0][s.mid_freq.min(2) as usize];
        self.tone[0].set(Coefs::low_shelf(120.0, 12.0 * s.bass));
        self.tone[1].set(Coefs::peak(mid_hz, 12.0 * s.mid, 0.8));
        self.tone[2].set(Coefs::high_shelf(3000.0, 12.0 * s.treble));
        self.tone[3].set(if s.sub {
            Coefs::low_shelf(100.0, 6.0)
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
        if let Some(s) = PedalSettings::from_floats(&clean::<PEDAL_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        if self.0.on() {
            (0.05 * FS) as u64
        } else {
            0
        }
    }
}

// ---- Erosion ----

/// What moves Erosion's delay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ErosionMode {
    #[default]
    Noise,
    Sine,
    /// Noise of its own in each channel.
    WideNoise,
}

impl ErosionMode {
    pub const ALL: [ErosionMode; 3] = [
        ErosionMode::Noise,
        ErosionMode::Sine,
        ErosionMode::WideNoise,
    ];
    pub fn from_index(i: u32) -> Self {
        Self::ALL.get(i as usize).copied().unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ErosionSettings {
    pub on: bool,
    pub mode: ErosionMode,
    /// The sine's frequency, or the noise band's centre, Hz (800..18000).
    pub freq: f32,
    /// The noise band's width, 0.01..1 (narrow to wide).
    pub width: f32,
    /// How far it moves the delay, 0..1.
    pub amount: f32,
}

impl Default for ErosionSettings {
    fn default() -> Self {
        Self {
            on: false,
            mode: ErosionMode::Noise,
            freq: 6000.0,
            width: 0.5,
            amount: 0.3,
        }
    }
}

impl ErosionSettings {
    /// on, mode (noise sine wide), frequency (Hz), width, amount.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < EROSION_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            mode: ErosionMode::from_index(v[1].max(0.0) as u32),
            freq: v[2].clamp(800.0, 18_000.0),
            width: v[3].clamp(0.01, 1.0),
            amount: v[4].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; EROSION_N] {
        [
            self.on as u32 as f32,
            self.mode as u32 as f32,
            self.freq,
            self.width,
            self.amount,
        ]
    }
}

/// Erosion's delay line (a power of two) and its resting delay, frames.
const ERODE_LINE: usize = 16;
const ERODE_BASE: f32 = 4.0;

#[derive(Debug, Clone)]
pub struct Erosion {
    s: ErosionSettings,
    line: [[f32; ERODE_LINE]; 2],
    at: usize,
    phase: f32,
    step: f32,
    band: [Svf; 2],
    coefs: SvfCoefs,
    noise: [Noise; 2],
}

impl Default for Erosion {
    fn default() -> Self {
        let mut e = Self {
            s: ErosionSettings::default(),
            line: [[0.0; ERODE_LINE]; 2],
            at: 0,
            phase: 0.0,
            step: 0.0,
            band: [Svf::default(); 2],
            coefs: SvfCoefs::new(svf_g(6000.0), 1.0),
            noise: [Noise(0x1357_9bdf), Noise(0x2468_ace1)],
        };
        e.set(&ErosionSettings::default());
        e
    }
}

impl Erosion {
    pub fn set(&mut self, s: &ErosionSettings) {
        self.s = *s;
        self.step = s.freq / FS;
        // Narrow (Q about 30) to wide (Q 0.5).
        self.coefs = SvfCoefs::new(svf_g(s.freq), 0.033 + 1.967 * s.width);
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        // The depth in frames either side of the resting delay; noise through a narrow band
        // is quieter, so it is lifted to match.
        let depth = s.amount * (ERODE_BASE - 1.0);
        let lift = 2.0 / (0.15 + s.width).sqrt();
        let mask = ERODE_LINE - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (ml, mr) = match s.mode {
                ErosionMode::Sine => {
                    let m = (std::f32::consts::TAU * self.phase).sin();
                    self.phase += self.step;
                    if self.phase >= 1.0 {
                        self.phase -= 1.0;
                    }
                    (m, m)
                }
                ErosionMode::Noise => {
                    let n = self.noise[0].sample();
                    let m = (self.band[0].tick(&self.coefs, FilterKind::BandPass, n) * lift)
                        .clamp(-1.0, 1.0);
                    (m, m)
                }
                ErosionMode::WideNoise => {
                    let a = self.noise[0].sample();
                    let b = self.noise[1].sample();
                    (
                        (self.band[0].tick(&self.coefs, FilterKind::BandPass, a) * lift)
                            .clamp(-1.0, 1.0),
                        (self.band[1].tick(&self.coefs, FilterKind::BandPass, b) * lift)
                            .clamp(-1.0, 1.0),
                    )
                }
            };
            self.line[0][self.at] = *l;
            self.line[1][self.at] = *r;
            for (c, (out, m)) in [(&mut *l, ml), (&mut *r, mr)].into_iter().enumerate() {
                let d = ERODE_BASE + depth * m;
                let i = d.floor();
                let t = d - i;
                let a = self.line[c][(self.at + ERODE_LINE - i as usize) & mask];
                let b = self.line[c][(self.at + ERODE_LINE - i as usize - 1) & mask];
                *out = a + (b - a) * t;
            }
            self.at = (self.at + 1) & mask;
        }
        for b in &mut self.band {
            b.flush();
        }
    }
}

#[derive(Default)]
pub struct ErosionUnit(Erosion);

impl Unit for ErosionUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ErosionSettings::from_floats(&clean::<EROSION_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn latency(&self) -> usize {
        if self.0.on() {
            ERODE_BASE as usize
        } else {
            0
        }
    }
}

// ---- Vinyl Distortion ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VinylSettings {
    pub on: bool,
    /// Tracing error: drive 0..1, the band's centre (Hz) and width (octaves 0.1..4).
    pub trace_drive: f32,
    pub trace_freq: f32,
    pub trace_width: f32,
    /// Pinch: drive, centre, width; soft (round) or hard; stereo (opposite in each channel).
    pub pinch_drive: f32,
    pub pinch_freq: f32,
    pub pinch_width: f32,
    pub pinch_soft: bool,
    pub pinch_stereo: bool,
    /// Crackle: volume 0..1 and density 0..1 (clicks a second).
    pub crackle: f32,
    pub density: f32,
}

impl Default for VinylSettings {
    fn default() -> Self {
        Self {
            on: false,
            trace_drive: 0.4,
            trace_freq: 4000.0,
            trace_width: 2.0,
            pinch_drive: 0.0,
            pinch_freq: 2000.0,
            pinch_width: 1.0,
            pinch_soft: true,
            pinch_stereo: true,
            crackle: 0.2,
            density: 0.3,
        }
    }
}

impl VinylSettings {
    /// on, tracing drive, tracing freq (Hz), tracing width (oct), pinch drive, pinch freq (Hz),
    /// pinch width (oct), pinch soft, pinch stereo, crackle, density.
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < VINYL_N {
            return None;
        }
        Some(Self {
            on: v[0] != 0.0,
            trace_drive: v[1].clamp(0.0, 1.0),
            trace_freq: v[2].clamp(50.0, 18_000.0),
            trace_width: v[3].clamp(0.1, 4.0),
            pinch_drive: v[4].clamp(0.0, 1.0),
            pinch_freq: v[5].clamp(50.0, 18_000.0),
            pinch_width: v[6].clamp(0.1, 4.0),
            pinch_soft: v[7] != 0.0,
            pinch_stereo: v[8] != 0.0,
            crackle: v[9].clamp(0.0, 1.0),
            density: v[10].clamp(0.0, 1.0),
        })
    }

    pub fn to_floats(&self) -> [f32; VINYL_N] {
        [
            self.on as u32 as f32,
            self.trace_drive,
            self.trace_freq,
            self.trace_width,
            self.pinch_drive,
            self.pinch_freq,
            self.pinch_width,
            self.pinch_soft as u32 as f32,
            self.pinch_stereo as u32 as f32,
            self.crackle,
            self.density,
        ]
    }
}

/// A band-pass's damping for a width in octaves (the SVF's `k` is 1/Q).
fn band_k(octaves: f32) -> f32 {
    let p = octaves.exp2();
    // Q from the band's edges at ±octaves/2.
    let q = p.sqrt() / (p - 1.0).max(1e-3);
    (1.0 / q).clamp(0.05, 4.0)
}

/// How many clicks a second the density 0..1 makes (a little to a lot).
pub fn crackle_rate(density: f32) -> f32 {
    0.5 + 60.0 * density.clamp(0.0, 1.0).powi(2)
}

#[derive(Debug, Clone)]
pub struct Vinyl {
    s: VinylSettings,
    trace: [Svf; 2],
    trace_c: SvfCoefs,
    pinch: [Svf; 2],
    pinch_c: SvfCoefs,
    /// DC blockers after the even-order tracing distortion: last in, last out.
    dc: [[f32; 2]; 2],
    noise: Noise,
    /// The click sounding: level (decaying), its pole, its tone state per channel.
    click: f32,
    click_pole: f32,
    click_lp: [f32; 2],
    /// Odds of a click starting on a frame.
    odds: f32,
}

impl Default for Vinyl {
    fn default() -> Self {
        let mut v = Self {
            s: VinylSettings::default(),
            trace: [Svf::default(); 2],
            trace_c: SvfCoefs::new(svf_g(4000.0), 1.0),
            pinch: [Svf::default(); 2],
            pinch_c: SvfCoefs::new(svf_g(2000.0), 1.0),
            dc: [[0.0; 2]; 2],
            noise: Noise(0x5bd1_e995),
            click: 0.0,
            click_pole: 0.0,
            click_lp: [0.0; 2],
            odds: 0.0,
        };
        v.set(&VinylSettings::default());
        v
    }
}

impl Vinyl {
    pub fn set(&mut self, s: &VinylSettings) {
        self.s = *s;
        self.trace_c = SvfCoefs::new(svf_g(s.trace_freq), band_k(s.trace_width));
        self.pinch_c = SvfCoefs::new(svf_g(s.pinch_freq), band_k(s.pinch_width));
        self.odds = crackle_rate(s.density) / FS;
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let td = 8.0 * s.trace_drive;
        let pd = 1.0 + 20.0 * s.pinch_drive;
        let crackle = 0.6 * s.crackle * s.crackle;
        let r_dc = 0.995;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            // A click now and then: a random sign and size, dying in 0.2..2 ms.
            if crackle > 0.0 && self.noise.sample().abs() < self.odds {
                let size = 0.3 + 0.7 * self.noise.sample().abs();
                self.click = size * self.noise.sample().signum();
                self.click_pole = 1.0 - 1.0 / ((0.0002 + 0.0018 * self.noise.sample().abs()) * FS);
            }
            let ck = self.click * crackle;
            self.click *= self.click_pole;
            for (c, out) in [&mut *l, &mut *r].into_iter().enumerate() {
                let mut x = *out;
                if td > 0.0 {
                    // Even-order distortion of the band: what it adds is its square, less DC.
                    let b = self.trace[c].tick(&self.trace_c, FilterKind::BandPass, x);
                    let e = td * b * b;
                    let y = e - self.dc[c][0] + r_dc * self.dc[c][1];
                    self.dc[c] = [e, y];
                    x += y;
                }
                if s.pinch_drive > 0.0 {
                    let b = self.pinch[c].tick(&self.pinch_c, FilterKind::BandPass, x);
                    let shaped = if s.pinch_soft {
                        (pd * b).tanh() / pd.sqrt()
                    } else {
                        (pd * b).clamp(-1.0, 1.0) / pd.sqrt()
                    };
                    let d = shaped - b / pd.sqrt();
                    // Pinched across the groove: opposite in the two channels.
                    x += if s.pinch_stereo && c == 1 { -d } else { d };
                }
                // The clicks, a little duller on the right.
                self.click_lp[c] += (0.6 - 0.2 * c as f32) * (ck - self.click_lp[c]);
                *out = x + self.click_lp[c];
            }
        }
        for f in self.trace.iter_mut().chain(self.pinch.iter_mut()) {
            f.flush();
        }
        for d in self.dc.iter_mut().flatten() {
            flush(d);
        }
        flush(&mut self.click);
        for c in &mut self.click_lp {
            flush(c);
        }
    }
}

#[derive(Default)]
pub struct VinylUnit(Vinyl);

impl Unit for VinylUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = VinylSettings::from_floats(&clean::<VINYL_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
}

// ---- Resonators ----

/// How many resonators there are.
pub const RESONATOR_COUNT: usize = 5;
/// The lowest note a resonator tunes to (its delay line's length).
const LOWEST_HZ: f32 = 20.0;
const LINE: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResonatorsSettings {
    pub on: bool,
    /// The input filter: 0 off, 1 low-pass, 2 band-pass, 3 high-pass, 4 notch; its centre (Hz).
    pub filter: u32,
    pub filter_freq: f32,
    /// Mode B: negative feedback (odd harmonics, an octave lower).
    pub mode_b: bool,
    /// How long they ring, 0..1 (50 ms to 10 s), and how bright, 0..1.
    pub decay: f32,
    pub color: f32,
    /// 0: all in the middle; 1: I, III and V on the left, II and IV on the right.
    pub width: f32,
    /// Resonator I's note (MIDI, 24..108) and cents; the others' offsets from it.
    pub note: f32,
    pub fine: f32,
    /// Per resonator: on (I always), semitones from I, cents, level 0..1.
    pub on_r: [bool; RESONATOR_COUNT],
    pub semis: [f32; RESONATOR_COUNT],
    pub cents: [f32; RESONATOR_COUNT],
    pub gain: [f32; RESONATOR_COUNT],
    pub mix: f32,
    pub output_db: f32,
}

impl Default for ResonatorsSettings {
    fn default() -> Self {
        Self {
            on: false,
            filter: 0,
            filter_freq: 1000.0,
            mode_b: false,
            decay: 0.5,
            color: 0.5,
            width: 1.0,
            note: 48.0,
            fine: 0.0,
            on_r: [true; RESONATOR_COUNT],
            // A minor chord with its fifth and octave: Live's resonators default to a chord too.
            semis: [0.0, 12.0, 7.0, 3.0, 19.0],
            cents: [0.0; RESONATOR_COUNT],
            gain: [1.0, 0.8, 0.7, 0.6, 0.5],
            mix: 0.5,
            output_db: 0.0,
        }
    }
}

impl ResonatorsSettings {
    /// on, filter (off lp bp hp notch), filter freq, mode (A B), decay, color, width, note,
    /// fine, gain I, then for II..V: on, semitones, cents, gain; mix, output (dB).
    pub fn from_floats(v: &[f32]) -> Option<Self> {
        if v.len() < RESONATORS_N {
            return None;
        }
        let mut s = Self {
            on: v[0] != 0.0,
            filter: (v[1].max(0.0) as u32).min(4),
            filter_freq: v[2].clamp(20.0, 18_000.0),
            mode_b: v[3] != 0.0,
            decay: v[4].clamp(0.0, 1.0),
            color: v[5].clamp(0.0, 1.0),
            width: v[6].clamp(0.0, 1.0),
            note: v[7].clamp(24.0, 108.0),
            fine: v[8].clamp(-50.0, 50.0),
            mix: v[26].clamp(0.0, 1.0),
            output_db: v[27].clamp(-36.0, 12.0),
            ..Default::default()
        };
        s.on_r[0] = true;
        s.semis[0] = 0.0;
        s.cents[0] = 0.0;
        s.gain[0] = v[9].clamp(0.0, 1.0);
        for k in 1..RESONATOR_COUNT {
            let b = 10 + 4 * (k - 1);
            s.on_r[k] = v[b] != 0.0;
            s.semis[k] = v[b + 1].clamp(-24.0, 24.0);
            s.cents[k] = v[b + 2].clamp(-50.0, 50.0);
            s.gain[k] = v[b + 3].clamp(0.0, 1.0);
        }
        Some(s)
    }

    pub fn to_floats(&self) -> [f32; RESONATORS_N] {
        let mut v = [0.0; RESONATORS_N];
        v[0] = self.on as u32 as f32;
        v[1] = self.filter as f32;
        v[2] = self.filter_freq;
        v[3] = self.mode_b as u32 as f32;
        v[4] = self.decay;
        v[5] = self.color;
        v[6] = self.width;
        v[7] = self.note;
        v[8] = self.fine;
        v[9] = self.gain[0];
        for k in 1..RESONATOR_COUNT {
            let b = 10 + 4 * (k - 1);
            v[b] = self.on_r[k] as u32 as f32;
            v[b + 1] = self.semis[k];
            v[b + 2] = self.cents[k];
            v[b + 3] = self.gain[k];
        }
        v[26] = self.mix;
        v[27] = self.output_db;
        v
    }

    /// The decay as resonator I's T60, seconds.
    pub fn t60(&self) -> f32 {
        0.05 * 200f32.powf(self.decay)
    }

    /// Resonator `k`'s frequency, Hz.
    pub fn freq(&self, k: usize) -> f32 {
        let note = self.note + self.fine / 100.0 + self.semis[k] + self.cents[k] / 100.0;
        crate::fx2::note_hz(note).clamp(LOWEST_HZ, 0.4 * FS)
    }
}

/// A comb's loop gain for a period of `period` frames ringing `t60` seconds.
pub fn comb_feedback(period: f32, t60: f32) -> f32 {
    10f32.powf(-3.0 * period / (t60.max(1e-3) * FS))
}

#[derive(Debug, Clone)]
pub struct Resonators {
    s: ResonatorsSettings,
    lines: Vec<[f32; LINE]>,
    at: usize,
    /// Per resonator: its period (frames), loop gain, input level, damping state, pan side.
    period: [f32; RESONATOR_COUNT],
    fb: [f32; RESONATOR_COUNT],
    level: [f32; RESONATOR_COUNT],
    damp: [f32; RESONATOR_COUNT],
    side: [[f32; 2]; RESONATOR_COUNT],
    damp_a: f32,
    filter: Svf,
    filter_c: SvfCoefs,
    out: f32,
}

impl Default for Resonators {
    fn default() -> Self {
        let mut r = Self {
            s: ResonatorsSettings::default(),
            lines: vec![[0.0; LINE]; RESONATOR_COUNT],
            at: 0,
            period: [100.0; RESONATOR_COUNT],
            fb: [0.0; RESONATOR_COUNT],
            level: [0.0; RESONATOR_COUNT],
            damp: [0.0; RESONATOR_COUNT],
            side: [[0.7; 2]; RESONATOR_COUNT],
            damp_a: 1.0,
            filter: Svf::default(),
            filter_c: SvfCoefs::new(svf_g(1000.0), svf_k(0.2)),
            out: 1.0,
        };
        r.set(&ResonatorsSettings::default());
        r
    }
}

impl Resonators {
    pub fn set(&mut self, s: &ResonatorsSettings) {
        self.s = *s;
        let t60 = s.t60();
        // The loop's low-pass: dark (1 kHz) to open (16 kHz).
        self.damp_a = one_pole(1000.0 * 16f32.powf(s.color));
        for k in 0..RESONATOR_COUNT {
            let p = (FS / s.freq(k)).clamp(2.0, (LINE - 2) as f32);
            self.period[k] = p;
            let g = comb_feedback(p, t60);
            self.fb[k] = if s.mode_b { -g } else { g };
            // White noise in comes out at about its own level (a comb's power gain is
            // 1 / (1 - g²)), shared by the resonators that sound.
            let on = s.on_r[k] && s.gain[k] > 0.0;
            self.level[k] = if on {
                s.gain[k] * (1.0 - g * g).sqrt()
            } else {
                0.0
            };
            // I, III and V lean left, II and IV right.
            let pan = if k % 2 == 0 { -s.width } else { s.width } * 0.8;
            self.side[k] = crate::pan_gains(1.0, pan);
        }
        let n = (0..RESONATOR_COUNT)
            .filter(|&k| self.level[k] > 0.0)
            .count()
            .max(1) as f32;
        for l in &mut self.level {
            *l /= n.sqrt();
        }
        self.filter_c = SvfCoefs::new(svf_g(s.filter_freq), svf_k(0.2));
        self.out = db_to_gain(s.output_db);
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn tail(&self) -> u64 {
        if self.s.on {
            (self.s.t60() * FS) as u64
        } else {
            0
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let s = self.s;
        let kind = match s.filter {
            1 => Some(FilterKind::LowPass),
            2 => Some(FilterKind::BandPass),
            3 => Some(FilterKind::HighPass),
            4 => Some(FilterKind::Notch),
            _ => None,
        };
        let (wet, dry) = (s.mix * self.out, 1.0 - s.mix);
        let mask = LINE - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mut x = 0.5 * (*l + *r);
            if let Some(k) = kind {
                x = self.filter.tick(&self.filter_c, k, x);
            }
            let (mut ol, mut or) = (0.0f32, 0.0f32);
            for k in 0..RESONATOR_COUNT {
                if self.level[k] == 0.0 {
                    continue;
                }
                let line = &mut self.lines[k];
                // The sound a period ago, read between frames.
                let p = self.period[k];
                let i = p as usize;
                let t = p - i as f32;
                let a = line[(self.at + LINE - i) & mask];
                let b = line[(self.at + LINE - i - 1) & mask];
                let back = a + (b - a) * t;
                self.damp[k] += self.damp_a * (back - self.damp[k]);
                let y = x * self.level[k] + self.fb[k] * self.damp[k];
                line[self.at] = y;
                ol += y * self.side[k][0];
                or += y * self.side[k][1];
            }
            self.at = (self.at + 1) & mask;
            *l = *l * dry + ol * wet;
            *r = *r * dry + or * wet;
        }
        self.filter.flush();
        for d in &mut self.damp {
            flush(d);
        }
    }
}

/// Resonators: their delay lines made with it.
pub struct ResonatorsUnit(Box<Resonators>);

pub fn resonators_unit() -> Box<dyn Unit> {
    Box::new(ResonatorsUnit(Box::default()))
}

impl Unit for ResonatorsUnit {
    fn set(&mut self, v: &[f32]) {
        if let Some(s) = ResonatorsSettings::from_floats(&clean::<RESONATORS_N>(v)) {
            self.0.set(&s);
        }
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        self.0.process(l, r);
    }
    fn tail(&self, _frames_per_beat: f64) -> u64 {
        self.0.tail()
    }
}

// ---- Spectrum and Tuner: probes ----

/// How many probes there are (Spectrum and Tuner devices showing at once), and the frames each
/// keeps (as many as the output's spectrum analyser reads, [`crate::master::SCOPE`]).
pub const PROBES: usize = 16;
pub const PROBE_FRAMES: usize = crate::master::SCOPE;

/// One probe: a ring of the last frames a Spectrum or Tuner heard (mono, f32 bits), and how
/// many it has written.
struct Probe {
    ring: [AtomicU32; PROBE_FRAMES],
    at: AtomicUsize,
}

#[allow(clippy::declare_interior_mutable_const)]
const PROBE: Probe = Probe {
    ring: [const { AtomicU32::new(0) }; PROBE_FRAMES],
    at: AtomicUsize::new(0),
};

/// The probes, shared by every engine in the process: the page gives each Spectrum and Tuner
/// a number of its own (1..=[`PROBES`]) in its settings, and reads that probe back
/// ([`read_probe`]). Written by the audio thread with relaxed stores (no locks); a reader may
/// see a block half-written, which a meter doesn't mind.
static PROBE_RINGS: [Probe; PROBES] = [PROBE; PROBES];

/// Writes frames (left and right averaged) into probe `i`.
fn write_probe(i: usize, left: &[f32], right: &[f32]) {
    let Some(p) = PROBE_RINGS.get(i) else {
        return;
    };
    let mut at = p.at.load(Ordering::Relaxed);
    for (l, r) in left.iter().zip(right) {
        p.ring[at % PROBE_FRAMES].store((0.5 * (l + r)).to_bits(), Ordering::Relaxed);
        at = at.wrapping_add(1);
    }
    p.at.store(at, Ordering::Release);
}

/// Copies probe `i`'s last [`PROBE_FRAMES`] frames, oldest first, into `out` (silence for a
/// probe that doesn't exist). Returns how many frames it has heard in all.
pub fn read_probe(i: usize, out: &mut [f32]) -> usize {
    let Some(p) = PROBE_RINGS.get(i) else {
        out.fill(0.0);
        return 0;
    };
    let at = p.at.load(Ordering::Acquire);
    let n = out.len().min(PROBE_FRAMES);
    for (k, o) in out[..n].iter_mut().enumerate() {
        let j = at.wrapping_sub(n).wrapping_add(k) % PROBE_FRAMES;
        *o = f32::from_bits(p.ring[j].load(Ordering::Relaxed));
    }
    at
}

/// The probe a Spectrum's or Tuner's numbers name (`1 +` its index), if any.
pub fn probe_of(v: &[f32]) -> Option<usize> {
    let k = v.get(1).copied().unwrap_or(0.0);
    (k.is_finite() && k >= 1.0 && k < PROBES as f32 + 1.0).then(|| k as usize - 1)
}

/// A Spectrum or a Tuner: passes the sound on untouched and keeps its last frames in its probe.
#[derive(Default)]
pub struct ProbeUnit {
    on: bool,
    probe: Option<usize>,
}

impl Unit for ProbeUnit {
    fn set(&mut self, v: &[f32]) {
        self.on = v.first().is_some_and(|x| *x != 0.0);
        self.probe = probe_of(v);
    }
    fn process(&mut self, l: &mut [f32], r: &mut [f32], _ctx: &Ctx) {
        if let (true, Some(p)) = (self.on, self.probe) {
            write_probe(p, l, r);
        }
    }
}

/// The pitch of `x` (YIN), with how clear it is (1 - its aperiodicity, 0..1): `None` for
/// silence or noise. Looks between 30 Hz and 2 kHz over the last 2048 frames of `x`.
pub fn pitch_of(x: &[f32]) -> Option<(f32, f32)> {
    const W: usize = 1024;
    let lo = (FS / 2000.0) as usize;
    let hi = (FS / 30.0) as usize;
    if x.len() < W + hi + 2 {
        return None;
    }
    let x = &x[x.len() - W - hi - 2..];
    let energy: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
    if energy < 1e-7 {
        return None;
    }
    // The difference function and its cumulative mean normalised form (YIN steps 2 and 3).
    let mut d = [0.0f32; 1700];
    let hi = hi.min(d.len() - 2);
    let mut sum = 0.0f32;
    let mut best: Option<usize> = None;
    let mut dn = [1.0f32; 1700];
    for tau in 1..=hi + 1 {
        let mut s = 0.0f32;
        for j in 0..W {
            let e = x[j] - x[j + tau];
            s += e * e;
        }
        d[tau] = s;
        sum += s;
        dn[tau] = if sum > 0.0 { s * tau as f32 / sum } else { 1.0 };
    }
    // Step 4: the first dip under the threshold, followed to its bottom.
    const THRESHOLD: f32 = 0.15;
    let mut tau = lo.max(2);
    while tau < hi {
        if dn[tau] < THRESHOLD {
            while tau + 1 < hi && dn[tau + 1] < dn[tau] {
                tau += 1;
            }
            best = Some(tau);
            break;
        }
        tau += 1;
    }
    let tau = best?;
    // Step 5: parabolic interpolation between the neighbours.
    let (a, b, c) = (dn[tau - 1], dn[tau], dn[tau + 1]);
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 {
        (0.5 * (a - c) / den).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let hz = FS / (tau as f32 + shift);
    Some((hz, (1.0 - b).clamp(0.0, 1.0)))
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
    fn erosion_spreads_a_sine_into_sidebands() {
        for mode in ErosionMode::ALL {
            let mut e = Erosion::default();
            e.set(&ErosionSettings {
                on: true,
                mode,
                freq: 3000.0,
                width: 0.3,
                amount: 1.0,
            });
            let mut l = sine(1000.0, 0.5, 48_000);
            let mut r = l.clone();
            e.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|x| x.is_finite() && x.abs() < 1.0));
            let main = level_at(&l[4800..], 1000.0);
            assert!(main > 0.05, "{mode:?}: the tone stays");
            if mode == ErosionMode::Sine {
                // Sidebands at 1000 ± 3000: 4 kHz.
                assert!(level_at(&l[4800..], 4000.0) > 0.02 * main, "{mode:?}");
            }
        }
        // Wide noise differs per channel.
        let mut e = Erosion::default();
        e.set(&ErosionSettings {
            on: true,
            mode: ErosionMode::WideNoise,
            amount: 1.0,
            ..Default::default()
        });
        let mut l = sine(1000.0, 0.5, 9600);
        let mut r = l.clone();
        e.process(&mut l, &mut r);
        assert!(l.iter().zip(&r).any(|(a, b)| (a - b).abs() > 1e-3));
    }

    #[test]
    fn vinyl_adds_harmonics_and_crackle() {
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            trace_drive: 1.0,
            trace_freq: 1000.0,
            crackle: 0.0,
            ..Default::default()
        });
        let mut l = sine(1000.0, 0.4, 48_000);
        let mut r = l.clone();
        v.process(&mut l, &mut r);
        // Tracing: even (second) harmonic.
        assert!(level_at(&l[4800..], 2000.0) > 0.01 * level_at(&l[4800..], 1000.0));
        // Pinch in stereo: what it adds is opposite in the channels.
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            trace_drive: 0.0,
            pinch_drive: 1.0,
            pinch_freq: 1000.0,
            crackle: 0.0,
            ..Default::default()
        });
        let x = sine(1000.0, 0.4, 24_000);
        let (mut l, mut r) = (x.clone(), x.clone());
        v.process(&mut l, &mut r);
        let dl: Vec<f32> = l.iter().zip(&x).map(|(a, b)| a - b).collect();
        let dr: Vec<f32> = r.iter().zip(&x).map(|(a, b)| a - b).collect();
        assert!(rms(&dl) > 1e-3);
        assert!(dl.iter().zip(&dr).all(|(a, b)| (a + b).abs() < 1e-5));
        // Crackle on silence.
        let mut v = Vinyl::default();
        v.set(&VinylSettings {
            on: true,
            crackle: 1.0,
            density: 1.0,
            ..Default::default()
        });
        let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
        v.process(&mut l, &mut r);
        assert!(peak(&l) > 0.05 && peak(&l) < 1.0);
    }

    #[test]
    fn resonators_ring_at_their_notes() {
        let mut res = Resonators::default();
        let s = ResonatorsSettings {
            on: true,
            note: 57.0, // A3, 220 Hz
            on_r: [true, false, false, false, false],
            decay: 0.7,
            mix: 1.0,
            width: 0.0,
            ..Default::default()
        };
        res.set(&s);
        let mut l = vec![0.0; 48_000];
        l[0] = 1.0;
        let mut r = l.clone();
        res.process(&mut l, &mut r);
        assert!(level_at(&l, 220.0) > 5.0 * level_at(&l, 330.0));
        // Mode B: an octave lower.
        let mut res = Resonators::default();
        res.set(&ResonatorsSettings { mode_b: true, ..s });
        let mut l = vec![0.0; 48_000];
        l[0] = 1.0;
        let mut r = l.clone();
        res.process(&mut l, &mut r);
        assert!(level_at(&l, 110.0) > 5.0 * level_at(&l, 220.0));
    }

    #[test]
    fn resonators_on_noise_stay_near_unity() {
        let mut res = Resonators::default();
        res.set(&ResonatorsSettings {
            on: true,
            mix: 1.0,
            ..Default::default()
        });
        let mut n = Noise(7);
        let mut l: Vec<f32> = (0..96_000).map(|_| 0.3 * n.sample()).collect();
        let mut r = l.clone();
        let input = rms(&l);
        res.process(&mut l, &mut r);
        let out = rms(&l[48_000..]);
        assert!(out > 0.25 * input && out < 2.0 * input, "{out} vs {input}");
        assert!(l.iter().all(|x| x.is_finite()));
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
        let e = ErosionSettings {
            on: true,
            mode: ErosionMode::Sine,
            ..Default::default()
        };
        assert_eq!(ErosionSettings::from_floats(&e.to_floats()), Some(e));
        let v = VinylSettings {
            on: true,
            pinch_soft: false,
            ..Default::default()
        };
        assert_eq!(VinylSettings::from_floats(&v.to_floats()), Some(v));
        let r = ResonatorsSettings {
            on: true,
            mode_b: true,
            ..Default::default()
        };
        assert_eq!(ResonatorsSettings::from_floats(&r.to_floats()), Some(r));
    }

    #[test]
    fn a_probe_keeps_the_last_frames() {
        let mut u = ProbeUnit::default();
        // Probe 16 (the last), so other tests' probes don't meet it.
        u.set(&[1.0, PROBES as f32]);
        let mut l = sine(440.0, 0.5, PROBE_FRAMES + 300);
        let mut r = l.clone();
        let want = l.clone();
        run(&mut u, &mut l, &mut r);
        assert_eq!(l, want, "it passes the sound on");
        let mut out = vec![0.0; PROBE_FRAMES];
        read_probe(PROBES - 1, &mut out);
        assert_eq!(out[..], want[300..]);
        // Off, or with no probe: nothing written, nothing breaks.
        u.set(&[0.0, PROBES as f32]);
        run(&mut u, &mut vec![9.0; 64], &mut vec![9.0; 64]);
        read_probe(PROBES - 1, &mut out);
        assert_eq!(out[..], want[300..]);
        assert_eq!(read_probe(99, &mut out), 0);
        assert!(out.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn yin_finds_the_pitch() {
        for hz in [41.2f32, 82.4, 110.0, 220.0, 440.0, 1046.5] {
            let x = sine(hz, 0.5, 4096);
            let (f, clear) = pitch_of(&x).expect("a pitch");
            let cents = 1200.0 * (f / hz).log2();
            assert!(cents.abs() < 3.0, "{hz}: {f} ({cents} cents)");
            assert!(clear > 0.8);
        }
        // A sawtooth (rich in harmonics) is found at its fundamental, not an octave up.
        let saw: Vec<f32> = (0..4096)
            .map(|i| ((i as f32 * 196.0 / FS).fract() - 0.5) * 0.6)
            .collect();
        let (f, _) = pitch_of(&saw).unwrap();
        assert!((1200.0 * (f / 196.0).log2()).abs() < 5.0, "{f}");
        assert!(pitch_of(&vec![0.0; 4096]).is_none());
        let mut n = Noise(3);
        let noise: Vec<f32> = (0..4096).map(|_| n.sample()).collect();
        assert!(pitch_of(&noise).is_none_or(|(_, c)| c < 0.9));
    }
}
