//! The inserts added with the Wavetable synth: Glue Compressor, Limiter, EQ Eight and Redux,
//! and the halfband oversampler the Saturator runs its curves through. Like the other devices
//! each owns its state, takes its settings as a small `Copy` struct and never allocates.
//!
//! Sources (all published descriptions; no code was copied):
//! * the biquads are Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter
//!   coefficients" (public), with Q for the shelves and cuts; the 48 dB/oct cuts are four
//!   sections with the Q's of an 8th-order Butterworth filter (pole angles, any DSP text);
//! * the halfband filters are windowed-sinc designs (Kaiser window, beta 8 and 7), polyphase as
//!   in Crochiere & Rabiner, "Multirate Digital Signal Processing" (1983): a halfband's every
//!   other tap is zero, so each output costs half the taps;
//! * the Glue Compressor's dual release (a fast and a slow envelope, blended) is our own take on
//!   the program-dependent release described for bus compressors; the curve is
//!   [`crate::fx::gain_reduction`];
//! * Redux is a sample-and-hold rate reducer and a uniform quantiser.

use crate::effects::soft_clip;
use crate::fx::{coef_ms, db_to_gain, fast_db, fast_gain, gain_reduction, Biquad, Coefs};
use crate::master::{Limiter, LimiterSettings, LOOKAHEAD};
use crate::SAMPLE_RATE;

const FS: f64 = SAMPLE_RATE as f64;

// ---- Halfband oversampling ----

/// The 96 kHz stage's taps: the even-indexed taps of a 63-tap halfband (Kaiser, beta 8); its
/// centre tap is 0.5 and the other odd ones zero. Flat to 0.001 dB below 20 kHz, -80 dB from
/// 28 kHz, so nothing the curve makes above 28 kHz folds back below 20 kHz.
#[allow(clippy::excessive_precision)]
const HALFBAND_A: [f32; 32] = [
    -2.4015252437e-05,
    1.0903623056e-04,
    -2.9356008100e-04,
    6.3810637544e-04,
    -1.2220760032e-03,
    2.1459085711e-03,
    -3.5344143021e-03,
    5.5436470172e-03,
    -8.3762104292e-03,
    1.2315583035e-02,
    -1.7804700212e-02,
    2.5637685282e-02,
    -3.7489381568e-02,
    5.7724044394e-02,
    -1.0244250878e-01,
    3.1707287210e-01,
    3.1707287210e-01,
    -1.0244250878e-01,
    5.7724044394e-02,
    -3.7489381568e-02,
    2.5637685282e-02,
    -1.7804700212e-02,
    1.2315583035e-02,
    -8.3762104292e-03,
    5.5436470172e-03,
    -3.5344143021e-03,
    2.1459085711e-03,
    -1.2220760032e-03,
    6.3810637544e-04,
    -2.9356008100e-04,
    1.0903623056e-04,
    -2.4015252437e-05,
];

/// The 192 kHz stage's: a 23-tap halfband (Kaiser, beta 7), -76 dB from 76 kHz (all it must
/// stop: the 96 kHz stage has already kept the sound below 28 kHz).
#[allow(clippy::excessive_precision)]
const HALFBAND_B: [f32; 12] = [
    -1.7161828267e-04,
    2.4218127561e-03,
    -1.0517505443e-02,
    3.1470200683e-02,
    -8.3021369318e-02,
    3.0984841793e-01,
    3.0984841793e-01,
    -8.3021369318e-02,
    3.1470200683e-02,
    -1.0517505443e-02,
    2.4218127561e-03,
    -1.7161828267e-04,
];

/// The most frames [`Oversampler::run`] takes at once.
pub const OS_BLOCK: usize = 64;

/// out[i] += Σ taps[j] s[i + h - 1 - j] (h taps, an even number), using the taps' symmetry
/// (taps[j] = taps[h - 1 - j]): each pair of inputs a tap shares is added first, so half the
/// multiplies and half the passes over `out`. Tap by tap across the block, so the inner loop
/// vectorises.
#[inline]
fn fold(taps: &[f32], s: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), out.len());
    debug_assert!(h % 2 == 0);
    for j in 0..h / 2 {
        let t = taps[j];
        let (a, b) = (&s[h - 1 - j..h - 1 - j + n], &s[j..j + n]);
        for ((y, x), z) in out.iter_mut().zip(a).zip(b) {
            *y += t * (x + z);
        }
    }
}

/// Doubles the rate of `x` into `out` (twice as long) through a halfband of `taps.len()` even
/// taps; `hist` holds the last `taps.len() - 1` inputs between calls. The filtered (even)
/// outputs are worked out tap by tap across the whole block, so the inner loop vectorises;
/// the odd ones land on an input (the centre tap, 0.5, times the zero-stuffing gain 2).
fn up(taps: &[f32], hist: &mut [f32], x: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), x.len());
    let mut s = [0.0f32; 2 * OS_BLOCK + 32];
    s[..h - 1].copy_from_slice(hist);
    s[h - 1..h - 1 + n].copy_from_slice(x);
    let mut even = [0.0f32; 2 * OS_BLOCK];
    let even = &mut even[..n];
    fold(taps, &s, even);
    let centre = &s[h - 1 - (h - 2) / 2..];
    for i in 0..n {
        out[2 * i] = 2.0 * even[i];
        out[2 * i + 1] = centre[i];
    }
    hist.copy_from_slice(&s[n..n + h - 1]);
}

/// Halves the rate of `v` into `out` (half as long); `even` holds the last `taps.len() - 1`
/// even inputs between calls, `odd` the last `taps.len() / 2` odd ones.
fn down(taps: &[f32], even: &mut [f32], odd: &mut [f32], v: &[f32], out: &mut [f32]) {
    let (h, n) = (taps.len(), v.len() / 2);
    let (mut e, mut o) = ([0.0f32; 2 * OS_BLOCK + 32], [0.0f32; 2 * OS_BLOCK + 32]);
    e[..h - 1].copy_from_slice(even);
    o[..h / 2].copy_from_slice(odd);
    for i in 0..n {
        e[h - 1 + i] = v[2 * i];
        o[h / 2 + i] = v[2 * i + 1];
    }
    let out = &mut out[..n];
    for (y, x) in out.iter_mut().zip(&o[..n]) {
        *y = 0.5 * x;
    }
    fold(taps, &e, out);
    even.copy_from_slice(&e[n..n + h - 1]);
    odd.copy_from_slice(&o[n..n + h / 2]);
}

/// One channel's 2x and 4x oversampling around a curve.
#[derive(Debug, Clone, Copy)]
pub struct Oversampler {
    a_up: [f32; 31],
    a_even: [f32; 31],
    a_odd: [f32; 16],
    b_up: [f32; 11],
    b_even: [f32; 11],
    b_odd: [f32; 6],
    /// One 96 kHz frame of delay after the 192 kHz stage, so 4x is a whole number of frames late.
    pad: f32,
}

impl Default for Oversampler {
    fn default() -> Self {
        Self {
            a_up: [0.0; 31],
            a_even: [0.0; 31],
            a_odd: [0.0; 16],
            b_up: [0.0; 11],
            b_even: [0.0; 11],
            b_odd: [0.0; 6],
            pad: 0.0,
        }
    }
}

/// How many frames late 2x and 4x oversampling make the sound.
pub const OVERSAMPLE_LATENCY: [usize; 2] = [31, 37];

impl Oversampler {
    /// Runs `x` (at most [`OS_BLOCK`] frames) through `shape` at `factor` (2 or 4) times the
    /// rate, in place; `shape` gets the whole oversampled block.
    pub fn run(&mut self, factor: u32, x: &mut [f32], mut shape: impl FnMut(&mut [f32])) {
        let n = x.len().min(OS_BLOCK);
        let x = &mut x[..n];
        let mut a = [0.0f32; 2 * OS_BLOCK];
        let a = &mut a[..2 * n];
        up(&HALFBAND_A, &mut self.a_up, x, a);
        if factor >= 4 {
            let mut b = [0.0f32; 4 * OS_BLOCK];
            let b = &mut b[..4 * n];
            up(&HALFBAND_B, &mut self.b_up, a, b);
            shape(b);
            down(&HALFBAND_B, &mut self.b_even, &mut self.b_odd, b, a);
            // A frame (at 96 kHz) later.
            let last = a[2 * n - 1];
            a.copy_within(0..2 * n - 1, 1);
            a[0] = self.pad;
            self.pad = last;
        } else {
            shape(a);
        }
        down(&HALFBAND_A, &mut self.a_even, &mut self.a_odd, a, x);
    }

    /// The frames `factor` makes the sound late (0 for 1).
    pub fn latency(factor: u32) -> usize {
        match factor {
            0 | 1 => 0,
            2 | 3 => OVERSAMPLE_LATENCY[0],
            _ => OVERSAMPLE_LATENCY[1],
        }
    }
}

// ---- Glue Compressor ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlueSettings {
    pub on: bool,
    pub threshold_db: f32,
    /// 2, 4 or 10 (any value works).
    pub ratio: f32,
    pub attack_ms: f32,
    /// 0: auto (a fast and a slow release blended, so it breathes with the music).
    pub release_ms: f32,
    pub makeup_db: f32,
    /// The most it turns down, dB (negative).
    pub range_db: f32,
    /// A soft clip after the makeup, so it can't go over 0 dBFS.
    pub soft_clip: bool,
    /// Dry/wet, 0..1 (parallel compression).
    pub mix: f32,
}

impl Default for GlueSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -12.0,
            ratio: 4.0,
            attack_ms: 3.0,
            release_ms: 0.0,
            makeup_db: 0.0,
            range_db: -40.0,
            soft_clip: false,
            mix: 1.0,
        }
    }
}

/// The Glue's soft clip: untouched below -6 dBFS, then rounded off into 0 dBFS.
#[inline]
pub fn glue_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.5 {
        x
    } else {
        // The excess through a tanh-like curve (slope 1 at 0, so no kink), reaching 0 dBFS at
        // +6 dBFS in.
        (0.5 + 0.5 * soft_clip(2.0 * (a - 0.5))).min(1.0) * x.signum()
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Glue {
    s: GlueSettings,
    attack: f32,
    fast: f32,
    slow: f32,
    env_fast: f32,
    env_slow: f32,
    makeup: f32,
    mix: f32,
    /// The deepest reduction in the last block, dB.
    pub reduction: f32,
}

impl Glue {
    pub fn set(&mut self, s: &GlueSettings) {
        if s.on && !self.s.on {
            *self = Glue::default();
            self.makeup = db_to_gain(s.makeup_db);
            self.mix = s.mix.clamp(0.0, 1.0);
        }
        self.s = *s;
        self.attack = coef_ms(s.attack_ms.max(0.01));
        if s.release_ms > 0.0 {
            self.fast = coef_ms(s.release_ms);
            self.slow = self.fast;
        } else {
            self.fast = coef_ms(150.0);
            self.slow = coef_ms(1500.0);
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let s = self.s;
        let (m0, m1) = (self.makeup, db_to_gain(s.makeup_db));
        let (x0, x1) = (self.mix, s.mix.clamp(0.0, 1.0));
        let n = left.len();
        let mut deepest = 0.0f32;
        let (mut ef, mut es) = (self.env_fast, self.env_slow);
        let range = s.range_db.min(0.0);
        for i in 0..n {
            let t = (i + 1) as f32 / n as f32;
            let makeup = m0 + (m1 - m0) * t;
            let mix = x0 + (x1 - x0) * t;
            let (l, r) = (left[i], right[i]);
            let peak = l.abs().max(r.abs());
            let target = if peak < 1e-6 {
                0.0
            } else {
                gain_reduction(fast_db(peak), s.threshold_db, s.ratio, 6.0).max(range)
            };
            let step = |env: f32, release: f32| {
                let a = if target < env { self.attack } else { release };
                target + a * (env - target)
            };
            ef = step(ef, self.fast);
            es = step(es, self.slow);
            let env = 0.65 * ef + 0.35 * es;
            deepest = deepest.min(env);
            let g = fast_gain(env) * makeup;
            let (mut wl, mut wr) = (l * g, r * g);
            if s.soft_clip {
                wl = glue_clip(wl);
                wr = glue_clip(wr);
            }
            left[i] = l + (wl - l) * mix;
            right[i] = r + (wr - r) * mix;
        }
        let fix = |x: f32| if x.is_finite() && x < -1e-6 { x } else { 0.0 };
        self.env_fast = fix(ef);
        self.env_slow = fix(es);
        self.makeup = m1;
        self.mix = x1;
        self.reduction = deepest;
    }
}

// ---- Limiter (an insert: the master's) ----

/// A track's Limiter: the master's brickwall limiter. It looks ahead (and its latency is
/// compensated) where the engine compensates latency; otherwise it limits without delay.
#[derive(Debug, Clone, Copy, Default)]
pub struct InsertLimiter {
    pub limiter: Limiter,
    /// Whether it may look ahead (set once, from the engine's latency budget).
    pub lookahead: bool,
}

impl InsertLimiter {
    pub fn set(&mut self, s: &LimiterSettings) {
        self.limiter.set(s);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.limiter.process(left, right, self.lookahead);
    }

    /// The frames it makes the sound late.
    pub fn latency(&self) -> usize {
        if self.lookahead && self.limiter.on() {
            LOOKAHEAD
        } else {
            0
        }
    }
}

// ---- EQ Eight ----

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

/// cos and sin of a frequency's angle, and the cookbook's alpha for `q`.
fn angle(freq: f32, q: f32) -> (f64, f64, f64) {
    let f = (freq as f64).clamp(10.0, FS * 0.49);
    let w = std::f64::consts::TAU * f / FS;
    (w.cos(), w.sin(), w.sin() / (2.0 * (q as f64).max(0.05)))
}

/// Cookbook high-pass with this Q.
pub fn high_pass_q(freq: f32, q: f32) -> Coefs {
    let (c, _, al) = angle(freq, q);
    norm(
        [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

/// Cookbook low-pass with this Q.
pub fn low_pass_q(freq: f32, q: f32) -> Coefs {
    let (c, _, al) = angle(freq, q);
    norm(
        [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
        [1.0 + al, -2.0 * c, 1.0 - al],
    )
}

fn shelf(freq: f32, db: f32, q: f32, high: bool) -> Coefs {
    if db == 0.0 {
        return Coefs::IDENTITY;
    }
    let a = 10f64.powf(db as f64 / 40.0);
    let (c, _, al) = angle(freq, q);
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

fn notch(freq: f32, q: f32) -> Coefs {
    let (c, _, al) = angle(freq, q);
    norm([1.0, -2.0 * c, 1.0], [1.0 + al, -2.0 * c, 1.0 - al])
}

/// A band's sections (identity where it uses fewer): the 48 dB cuts use all four, with the
/// band's Q setting how much the last (the resonant one) peaks.
pub fn band_coefs(b: &Eq8Band) -> [Coefs; 4] {
    let mut out = [Coefs::IDENTITY; 4];
    if !b.on {
        return out;
    }
    let q = b.q.clamp(0.1, 18.0);
    let res = q as f64 / std::f64::consts::FRAC_1_SQRT_2;
    match b.kind {
        BandKind::LowCut12 => out[0] = high_pass_q(b.freq, q),
        BandKind::HighCut12 => out[0] = low_pass_q(b.freq, q),
        BandKind::LowCut48 | BandKind::HighCut48 => {
            for (k, o) in out.iter_mut().enumerate() {
                let qk = if k == 3 {
                    BUTTER8_Q[k] * res
                } else {
                    BUTTER8_Q[k]
                } as f32;
                *o = if b.kind == BandKind::LowCut48 {
                    high_pass_q(b.freq, qk)
                } else {
                    low_pass_q(b.freq, qk)
                };
            }
        }
        BandKind::LowShelf => out[0] = shelf(b.freq, b.gain_db, q, false),
        BandKind::HighShelf => out[0] = shelf(b.freq, b.gain_db, q, true),
        BandKind::Bell => out[0] = Coefs::peak(b.freq, b.gain_db, q),
        BandKind::Notch => out[0] = notch(b.freq, q),
    }
    out
}

/// Eight bands, each up to four biquads; a band switched off costs nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct Eq8 {
    s: Eq8Settings,
    filters: [[Biquad; 4]; EQ8_BANDS],
    output: f32,
}

impl Eq8 {
    pub fn set(&mut self, s: &Eq8Settings) {
        if s.on && !self.s.on {
            *self = Eq8::default();
            self.output = db_to_gain(s.output_db);
        }
        self.s = *s;
        for (f, b) in self.filters.iter_mut().zip(&s.bands) {
            for (q, c) in f.iter_mut().zip(band_coefs(b)) {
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

// ---- Redux ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReduxSettings {
    pub on: bool,
    /// Bit depth, 1..16 (fractions step smoothly between depths).
    pub bits: f32,
    /// The rate it samples at, Hz (48 000: untouched).
    pub rate: f32,
    pub mix: f32,
}

impl Default for ReduxSettings {
    fn default() -> Self {
        Self {
            on: false,
            bits: 8.0,
            rate: 8000.0,
            mix: 1.0,
        }
    }
}

/// `x` on a grid of 2^(bits-1) steps per unit (a mid-tread quantiser).
#[inline]
pub fn crush(x: f32, steps: f32) -> f32 {
    (x * steps).round() / steps
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Redux {
    s: ReduxSettings,
    phase: f32,
    held: [f32; 2],
}

impl Redux {
    pub fn set(&mut self, s: &ReduxSettings) {
        if s.on && !self.s.on {
            *self = Redux::default();
            self.phase = 1.0;
        }
        self.s = *s;
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.s.on {
            return;
        }
        let step = (self.s.rate / SAMPLE_RATE as f32).clamp(0.001, 1.0);
        let steps = 2f32.powf(self.s.bits.clamp(1.0, 16.0) - 1.0);
        let mix = self.s.mix.clamp(0.0, 1.0);
        let mut phase = self.phase;
        for i in 0..left.len() {
            phase += step;
            if phase >= 1.0 {
                phase -= 1.0;
                self.held = [crush(left[i], steps), crush(right[i], steps)];
            }
            left[i] = self.held[0] * mix + left[i] * (1.0 - mix);
            right[i] = self.held[1] * mix + right[i] * (1.0 - mix);
        }
        self.phase = phase;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn run(mut f: impl FnMut(&mut [f32], &mut [f32]), x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            f(a, b);
        }
        (l, r)
    }

    #[test]
    fn the_folded_halfbands_match_the_tap_by_tap_sums() {
        for taps in [&HALFBAND_A[..], &HALFBAND_B[..]] {
            let h = taps.len();
            for j in 0..h {
                assert_eq!(taps[j], taps[h - 1 - j], "the taps are symmetric");
            }
            let n = 2 * OS_BLOCK;
            let x: Vec<f32> = (0..n + h)
                .map(|i| (i as f32 * 0.731).sin() * 0.9 + (i as f32 * 2.3).cos() * 0.3)
                .collect();
            let mut want = vec![0.25f32; n];
            for (j, &t) in taps.iter().enumerate() {
                for (i, y) in want.iter_mut().enumerate() {
                    *y += t * x[i + h - 1 - j];
                }
            }
            let mut got = vec![0.25f32; n];
            fold(taps, &x, &mut got);
            for (g, w) in got.iter().zip(&want) {
                assert!((g - w).abs() < 1e-6, "{g} vs {w}");
            }
        }
    }

    #[test]
    fn oversampling_passes_the_audio_band_flat_and_on_time() {
        for factor in [2, 4] {
            let mut o = Oversampler::default();
            let late = Oversampler::latency(factor);
            let x = sine(5000.0, 0.5, 4800);
            let mut y = x.clone();
            for c in y.chunks_mut(50) {
                o.run(factor, c, |_| {});
            }
            // A straight curve: the same sine, `late` frames later.
            let err = (1000..4800)
                .map(|i| (y[i] - x[i - late]).abs())
                .fold(0.0f32, f32::max);
            assert!(err < 2e-3, "{factor}x off by {err}");
        }
    }

    #[test]
    fn oversampling_keeps_a_clipped_high_note_clean() {
        // A hard-clipped 9 kHz sine makes harmonics at 27, 45, 63 kHz...: at 48 kHz they fold
        // back to 21, 3, 15 kHz. Oversampled, only what is left after the halfbands folds.
        let x = sine(9000.0, 0.9, 48_000);
        let clip = |s: f32| (s * 4.0).clamp(-1.0, 1.0);
        let alias = |y: &[f32]| {
            // Energy at 3 kHz (the fold of 45 kHz), by correlation.
            let (mut c, mut s) = (0.0f64, 0.0f64);
            for (i, v) in y.iter().enumerate().skip(4800) {
                let w = std::f64::consts::TAU * 3000.0 * i as f64 / 48_000.0;
                c += *v as f64 * w.cos();
                s += *v as f64 * w.sin();
            }
            ((c * c + s * s).sqrt() * 2.0 / (y.len() - 4800) as f64) as f32
        };
        let plain: Vec<f32> = x.iter().map(|&v| clip(v)).collect();
        let mut o = Oversampler::default();
        let mut four = x.clone();
        for c in four.chunks_mut(64) {
            o.run(4, c, |b| b.iter_mut().for_each(|v| *v = clip(*v)));
        }
        let (a1, a4) = (alias(&plain), alias(&four));
        assert!(a1 > 0.01, "plain clipping aliases: {a1}");
        assert!(20.0 * (a4 / a1).log10() < -30.0, "{a1} → {a4}");
    }

    #[test]
    fn glue_turns_loud_down_and_the_clip_holds_0_dbfs() {
        let x = sine(200.0, 0.9, 24_000);
        let mut g = Glue::default();
        g.set(&GlueSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 4.0,
            ..Default::default()
        });
        let (l, _) = run(|a, b| g.process(a, b), &x);
        assert!(rms(&l[12_000..]) < rms(&x) * 0.5);
        assert!(g.reduction < -6.0);
        // Driven hard with the clip on, it never passes full scale.
        let mut g = Glue::default();
        g.set(&GlueSettings {
            on: true,
            threshold_db: 0.0,
            makeup_db: 12.0,
            soft_clip: true,
            ..Default::default()
        });
        let (l, _) = run(|a, b| g.process(a, b), &x);
        assert!(l.iter().all(|v| v.abs() <= 1.0));
        assert!(rms(&l[12_000..]) > rms(&x));
        // The clip is continuous and leaves the quiet alone.
        assert_eq!(glue_clip(0.3), 0.3);
        assert!((glue_clip(0.5001) - 0.5001).abs() < 1e-3);
        assert!(glue_clip(10.0) <= 1.0 && glue_clip(10.0) > 0.99);
    }

    #[test]
    fn the_insert_limiter_holds_its_ceiling() {
        for lookahead in [false, true] {
            let mut lim = InsertLimiter {
                lookahead,
                ..Default::default()
            };
            lim.set(&LimiterSettings {
                on: true,
                gain_db: 12.0,
                ceiling_db: -1.0,
                release_ms: 50.0,
            });
            let (l, _) = run(|a, b| lim.process(a, b), &sine(100.0, 0.8, 9600));
            let top = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(top <= db_to_gain(-1.0) + 1e-4, "{top}");
            assert_eq!(lim.latency(), if lookahead { LOOKAHEAD } else { 0 });
        }
    }

    #[test]
    fn eq_eight_bands_shape_as_drawn() {
        let mut s = Eq8Settings {
            on: true,
            ..Default::default()
        };
        s.bands[0] = Eq8Band {
            on: true,
            kind: BandKind::LowCut48,
            freq: 100.0,
            gain_db: 0.0,
            q: 0.71,
        };
        s.bands[1] = Eq8Band {
            on: true,
            kind: BandKind::Bell,
            freq: 1000.0,
            gain_db: 6.0,
            q: 1.0,
        };
        s.bands[2] = Eq8Band {
            on: true,
            kind: BandKind::HighShelf,
            freq: 8000.0,
            gain_db: -6.0,
            q: 0.71,
        };
        let db = |f: f32| 20.0 * Eq8::magnitude(&s, f).log10();
        // 48 dB an octave: 50 Hz is about 48 dB under 100 Hz's -3.
        assert!((db(50.0) - db(100.0) + 48.0).abs() < 3.0, "{}", db(50.0));
        assert!((db(1000.0) - 6.0).abs() < 0.2);
        assert!((db(18000.0) + 6.0).abs() < 0.5);
        // The engine's filters agree with the curve.
        let mut eq = Eq8::default();
        eq.set(&s);
        for f in [50.0, 1000.0, 15000.0] {
            let x = sine(f, 0.25, 24_000);
            let (l, _) = run(|a, b| eq.process(a, b), &x);
            let got = 20.0 * (rms(&l[12_000..]) / rms(&x[12_000..])).log10();
            assert!((got - db(f)).abs() < 0.5, "{f}: {got} vs {}", db(f));
        }
        // A resonant 12 dB cut peaks at its Q.
        let b = Eq8Band {
            on: true,
            kind: BandKind::HighCut12,
            freq: 2000.0,
            gain_db: 0.0,
            q: 4.0,
        };
        assert!((20.0 * band_coefs(&b)[0].magnitude(2000.0).log10() - 12.0).abs() < 0.2);
    }

    #[test]
    fn eq_eight_stays_stable_at_its_extremes() {
        let mut s = Eq8Settings {
            on: true,
            ..Default::default()
        };
        for (i, k) in BandKind::ALL.iter().enumerate() {
            s.bands[i] = Eq8Band {
                on: true,
                kind: *k,
                freq: [20.0, 30.0, 40.0, 19000.0, 20000.0, 15.0, 22000.0, 21000.0][i],
                gain_db: 15.0,
                q: 18.0,
            };
        }
        let mut eq = Eq8::default();
        eq.set(&s);
        let mut noise = 1u32;
        let x: Vec<f32> = (0..48_000)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (noise >> 9) as f32 / (1u32 << 23) as f32 - 0.5
            })
            .collect();
        let (l, _) = run(|a, b| eq.process(a, b), &x);
        assert!(l.iter().all(|v| v.is_finite() && v.abs() < 1e4));
        // It rings (a 20 Hz cut at Q 65 rings for seconds) but dies away.
        let (l, _) = run(|a, b| eq.process(a, b), &vec![0.0; 480_000]);
        let top = l[..48_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let tail = l[470_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(tail < 1e-3 * top.max(1.0), "{top} → {tail}");
    }

    #[test]
    fn redux_crushes_bits_and_rate() {
        assert_eq!(crush(0.3, 2.0), 0.5);
        assert_eq!(crush(0.2, 2.0), 0.0);
        let x = sine(440.0, 0.8, 4800);
        let mut r = Redux::default();
        r.set(&ReduxSettings {
            on: true,
            bits: 3.0,
            rate: 4000.0,
            mix: 1.0,
        });
        let (l, _) = run(|a, b| r.process(a, b), &x);
        // Only 3-bit levels, each held for 12 frames.
        assert!(l.iter().all(|v| (v * 4.0 - (v * 4.0).round()).abs() < 1e-6));
        let changes = l.windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes <= 4800 / 12 + 1, "{changes}");
        // Off, or all dry, it leaves the sound alone.
        let mut r = Redux::default();
        r.set(&ReduxSettings {
            on: true,
            mix: 0.0,
            ..Default::default()
        });
        let (l, _) = run(|a, b| r.process(a, b), &x);
        assert_eq!(l, x);
    }
}
