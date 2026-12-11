//! Built-in effects: EQ, compressor, delay and reverb. Each owns its state, sized when it is made;
//! settings arrive as small `Copy` structs, and nothing here allocates once it exists.

use crate::SAMPLE_RATE;

const FS: f64 = SAMPLE_RATE as f64;

/// Decibels to a gain.
pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A gain to decibels, -160 dB for silence.
pub fn gain_to_db(g: f32) -> f32 {
    20.0 * g.max(1e-8).log10()
}

/// 20 log10(x) for x > 0 (silence as -160 dB), within 0.01 dB: a polynomial for log2 of the
/// mantissa, so the compressor's detector needs no library logarithm per frame (which in
/// WebAssembly is software).
#[inline]
pub fn fast_db(x: f32) -> f32 {
    let bits = x.max(1e-8).to_bits();
    let e = ((bits >> 23) & 0xff) as i32 - 127;
    let m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000) - 1.0; // 0..1
                                                                      // log2(1 + m), degree 6.
    let p = m
        * (std::f32::consts::LOG2_E
            + m * (-0.721_347_5
                + m * (0.479_381_6 + m * (-0.340_271_3 + m * (0.194_607_6 + m * -0.054_062_2)))));
    6.020_6 * (e as f32 + p)
}

/// 10^(db / 20), within 0.1% relative: 2^y as an exponent and a polynomial.
#[inline]
pub fn fast_gain(db: f32) -> f32 {
    let y = (db * 0.166_096_4).max(-126.0); // log2 of the gain
    let i = y.floor();
    let f = y - i;
    let p = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * 0.001_333_4))));
    f32::from_bits(((i as i32 + 127) as u32) << 23) * p
}

// ---- Biquad filters (Robert Bristow-Johnson's cookbook) ----

/// The coefficients of one second-order section, normalised so a0 = 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coefs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coefs {
    pub const IDENTITY: Coefs = Coefs {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    fn norm(b: [f64; 3], a: [f64; 3]) -> Coefs {
        Coefs {
            b0: (b[0] / a[0]) as f32,
            b1: (b[1] / a[0]) as f32,
            b2: (b[2] / a[0]) as f32,
            a1: (a[1] / a[0]) as f32,
            a2: (a[2] / a[0]) as f32,
        }
    }

    fn w(freq: f32) -> (f64, f64) {
        let f = (freq as f64).clamp(10.0, FS * 0.49);
        let w = 2.0 * std::f64::consts::PI * f / FS;
        (w.cos(), w.sin())
    }

    /// A bell around `freq`, `db` up or down, `q` wide.
    pub fn peak(freq: f32, db: f32, q: f32) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq);
        let alpha = s / (2.0 * (q as f64).max(0.05));
        Self::norm(
            [1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a],
        )
    }

    /// Everything below `freq` up or down by `db` (slope 1).
    pub fn low_shelf(freq: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq);
        let alpha = s / 2.0 * std::f64::consts::SQRT_2;
        let k = 2.0 * a.sqrt() * alpha;
        Self::norm(
            [
                a * ((a + 1.0) - (a - 1.0) * c + k),
                2.0 * a * ((a - 1.0) - (a + 1.0) * c),
                a * ((a + 1.0) - (a - 1.0) * c - k),
            ],
            [
                (a + 1.0) + (a - 1.0) * c + k,
                -2.0 * ((a - 1.0) + (a + 1.0) * c),
                (a + 1.0) + (a - 1.0) * c - k,
            ],
        )
    }

    /// Everything above `freq` up or down by `db` (slope 1).
    pub fn high_shelf(freq: f32, db: f32) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq);
        let alpha = s / 2.0 * std::f64::consts::SQRT_2;
        let k = 2.0 * a.sqrt() * alpha;
        Self::norm(
            [
                a * ((a + 1.0) + (a - 1.0) * c + k),
                -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
                a * ((a + 1.0) + (a - 1.0) * c - k),
            ],
            [
                (a + 1.0) - (a - 1.0) * c + k,
                2.0 * ((a - 1.0) - (a + 1.0) * c),
                (a + 1.0) - (a - 1.0) * c - k,
            ],
        )
    }

    /// Cuts below `freq` (12 dB per octave, Butterworth). 0 Hz: off.
    pub fn high_pass(freq: f32) -> Coefs {
        if freq <= 0.0 {
            return Self::IDENTITY;
        }
        let (c, s) = Self::w(freq);
        let alpha = s / std::f64::consts::SQRT_2;
        Self::norm(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    /// Cuts above `freq` (12 dB per octave, Butterworth). At or above 20 kHz: off.
    pub fn low_pass(freq: f32) -> Coefs {
        if freq >= 20_000.0 {
            return Self::IDENTITY;
        }
        let (c, s) = Self::w(freq);
        let alpha = s / std::f64::consts::SQRT_2;
        Self::norm(
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    /// The gain at `freq`, for tests and for drawing the curve.
    pub fn magnitude(&self, freq: f32) -> f32 {
        let w = 2.0 * std::f64::consts::PI * freq as f64 / FS;
        let (c1, s1, c2, s2) = (w.cos(), -w.sin(), (2.0 * w).cos(), -(2.0 * w).sin());
        let (b0, b1, b2) = (self.b0 as f64, self.b1 as f64, self.b2 as f64);
        let (a1, a2) = (self.a1 as f64, self.a2 as f64);
        let nr = b0 + b1 * c1 + b2 * c2;
        let ni = b1 * s1 + b2 * s2;
        let dr = 1.0 + a1 * c1 + a2 * c2;
        let di = a1 * s1 + a2 * s2;
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt() as f32
    }

    fn lerp(&self, to: &Coefs, t: f32) -> Coefs {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Coefs {
            b0: m(self.b0, to.b0),
            b1: m(self.b1, to.b1),
            b2: m(self.b2, to.b2),
            a1: m(self.a1, to.a1),
            a2: m(self.a2, to.a2),
        }
    }
}

/// One stereo biquad. New coefficients glide in over a block, so moving a knob doesn't click.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    c: Coefs,
    target: Coefs,
    z: [[f32; 2]; 2],
}

impl Default for Biquad {
    fn default() -> Self {
        Self {
            c: Coefs::IDENTITY,
            target: Coefs::IDENTITY,
            z: [[0.0; 2]; 2],
        }
    }
}

impl Biquad {
    pub fn set(&mut self, c: Coefs) {
        self.target = c;
    }

    pub fn is_identity(&self) -> bool {
        self.c == Coefs::IDENTITY && self.target == Coefs::IDENTITY
    }

    #[inline]
    fn tick(c: &Coefs, z: &mut [f32; 2], x: f32) -> f32 {
        // Transposed direct form II.
        let y = c.b0 * x + z[0];
        z[0] = c.b1 * x - c.a1 * y + z[1];
        z[1] = c.b2 * x - c.a2 * y;
        y
    }

    /// Filters one channel (the left half of the state); the glide is the same as `process`.
    pub fn process_mono(&mut self, x: &mut [f32]) {
        if self.is_identity() {
            return;
        }
        let n = x.len();
        let from = self.c;
        let to = self.target;
        let z = &mut self.z[0];
        let mut i = 0;
        while i < n {
            let end = (i + 16).min(n);
            let c = if from == to {
                to
            } else {
                from.lerp(&to, end as f32 / n as f32)
            };
            for v in &mut x[i..end] {
                *v = Self::tick(&c, z, *v);
            }
            i = end;
        }
        self.c = to;
        for z in self.z[0].iter_mut() {
            if !z.is_finite() || z.abs() < 1e-20 {
                *z = 0.0;
            }
        }
    }

    /// Runs `filters` one after another over both channels, exactly as calling
    /// [`Biquad::process`] on each in turn would, but frame by frame: each section's recursion
    /// waits on its own last frame, so walking the sections inside the frame loop lets them run
    /// side by side instead of one whole block after another. Sections gliding to new
    /// coefficients (or more than 32) go section by section.
    pub fn cascade(filters: &mut [Biquad], left: &mut [f32], right: &mut [f32]) {
        const MOST: usize = 32;
        if filters.len() > MOST || filters.iter().any(|f| f.c != f.target) {
            for f in filters.iter_mut() {
                f.process(left, right);
            }
            return;
        }
        let mut c = [Coefs::IDENTITY; MOST];
        let mut z = [[[0.0f32; 2]; 2]; MOST];
        let mut at = [0usize; MOST];
        let mut k = 0;
        for (i, f) in filters.iter().enumerate() {
            if !f.is_identity() {
                (c[k], z[k], at[k]) = (f.c, f.z, i);
                k += 1;
            }
        }
        let (c, z) = (&c[..k], &mut z[..k]);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (mut xl, mut xr) = (*l, *r);
            for (c, [zl, zr]) in c.iter().zip(z.iter_mut()) {
                xl = Self::tick(c, zl, xl);
                xr = Self::tick(c, zr, xr);
            }
            (*l, *r) = (xl, xr);
        }
        for (z, &i) in z.iter().zip(&at[..k]) {
            filters[i].z = *z;
            filters[i].flush();
        }
    }

    /// Flushes denormals and recovers from a blow-up.
    fn flush(&mut self) {
        for z in self.z.iter_mut().flatten() {
            if !z.is_finite() || z.abs() < 1e-20 {
                *z = 0.0;
            }
        }
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.is_identity() {
            return;
        }
        let n = left.len();
        if self.c == self.target {
            let c = self.c;
            let [zl, zr] = &mut self.z;
            for i in 0..n {
                left[i] = Self::tick(&c, zl, left[i]);
                right[i] = Self::tick(&c, zr, right[i]);
            }
        } else {
            // Glide in steps of 16 frames.
            let from = self.c;
            let to = self.target;
            let [zl, zr] = &mut self.z;
            let mut i = 0;
            while i < n {
                let end = (i + 16).min(n);
                let c = from.lerp(&to, end as f32 / n as f32);
                for j in i..end {
                    left[j] = Self::tick(&c, zl, left[j]);
                    right[j] = Self::tick(&c, zr, right[j]);
                }
                i = end;
            }
            self.c = to;
        }
        self.flush();
    }
}

// ---- EQ ----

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

#[derive(Debug, Clone, Copy, Default)]
pub struct Eq {
    on: bool,
    bands: [Biquad; 4],
}

impl Eq {
    pub fn coefs(s: &EqSettings) -> [Coefs; 4] {
        [
            Coefs::high_pass(s.cut),
            Coefs::low_shelf(s.low_freq, s.low_db),
            Coefs::peak(s.mid_freq, s.mid_db, s.mid_q),
            Coefs::high_shelf(s.high_freq, s.high_db),
        ]
    }

    pub fn set(&mut self, s: &EqSettings) {
        if s.on && !self.on {
            // Switching on starts clean.
            *self = Eq::default();
            for (b, c) in self.bands.iter_mut().zip(Self::coefs(s)) {
                b.c = c;
                b.target = c;
            }
        } else {
            for (b, c) in self.bands.iter_mut().zip(Self::coefs(s)) {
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

// ---- Compressor ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompSettings {
    pub on: bool,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
}

impl Default for CompSettings {
    fn default() -> Self {
        Self {
            on: false,
            threshold_db: -18.0,
            ratio: 4.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        }
    }
}

/// How much a level `x_db` is turned down, in dB (zero or negative): the static curve, with a
/// soft knee `knee` dB wide around the threshold.
pub fn gain_reduction(x_db: f32, threshold: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 / ratio.max(1.0) - 1.0;
    let over = x_db - threshold;
    if knee > 0.0 && 2.0 * over.abs() <= knee {
        let k = over + knee / 2.0;
        slope * k * k / (2.0 * knee)
    } else if over > 0.0 {
        slope * over
    } else {
        0.0
    }
}

/// A stereo-linked feed-forward compressor; the detector follows the louder channel.
///
/// New settings glide in across the next block, as the EQ's coefficients do: the makeup gain
/// (applied straight to the sound) and the threshold, ratio and knee (so a fast attack doesn't
/// turn a jump into a click). A block whose settings didn't change runs the plain loop.
#[derive(Debug, Clone, Copy, Default)]
pub struct Compressor {
    /// The settings it is going to (the threshold, ratio, knee and makeup glide there).
    s: CompSettings,
    attack: f32,
    release: f32,
    /// The makeup gain in use and the one it glides to.
    makeup: f32,
    makeup_to: f32,
    /// The threshold, ratio and knee in use (their targets are in `s`).
    curve: Curve,
    /// The gain reduction in use, dB.
    env: f32,
    /// The deepest reduction in the last block, dB (for the meter).
    pub reduction: f32,
}

/// A compressor's static curve: threshold and knee in dB, and the ratio.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Curve {
    threshold: f32,
    ratio: f32,
    knee: f32,
}

impl Curve {
    fn of(s: &CompSettings) -> Self {
        Self {
            threshold: s.threshold_db,
            ratio: s.ratio,
            knee: s.knee_db,
        }
    }

    /// The level below which nothing is turned down.
    fn quiet_db(&self) -> f32 {
        self.threshold - self.knee.max(0.0) / 2.0
    }
}

/// The one-pole smoothing coefficient for a time constant of `ms`.
pub fn coef_ms(ms: f32) -> f32 {
    coef(ms)
}

fn coef(ms: f32) -> f32 {
    let frames = (ms.max(0.01) * 0.001 * SAMPLE_RATE as f32).max(1.0);
    (-1.0 / frames).exp()
}

/// The per-frame step that takes `from` to `to` over `n` frames, reaching it on the last.
pub fn glide_step(from: f32, to: f32, n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        (to - from) / n as f32
    }
}

impl Compressor {
    pub fn set(&mut self, s: &CompSettings) {
        if s.on && !self.s.on {
            // Switched on: nothing is turned down yet, the curve starts where it is set, and
            // the makeup rises from unity.
            self.env = 0.0;
            self.makeup = 1.0;
            self.curve = Curve::of(s);
        }
        self.s = *s;
        self.attack = coef(s.attack_ms);
        self.release = coef(s.release_ms);
        self.makeup_to = db_to_gain(s.makeup_db);
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_keyed(left, right, None);
    }

    /// Compresses the block; `key` (the same length) is what the detector listens to in place
    /// of the sound itself, for a sidechain.
    pub fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let to = Curve::of(&self.s);
        if self.makeup == self.makeup_to && self.curve == to {
            self.run::<false>(left, right, key, to);
        } else {
            self.run::<true>(left, right, key, to);
        }
        self.makeup = self.makeup_to;
        self.curve = to;
    }

    /// The compressor's loop; with `GLIDE` the curve and the makeup move from where they are
    /// to `to` and `makeup_to` across the block.
    #[inline(always)]
    fn run<const GLIDE: bool>(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
        to: Curve,
    ) {
        let n = left.len();
        let from = self.curve;
        let (mut threshold, mut ratio, mut knee) = (from.threshold, from.ratio, from.knee);
        let mut makeup = if GLIDE { self.makeup } else { self.makeup_to };
        let (dt, dr, dk, dm) = if GLIDE {
            (
                glide_step(from.threshold, to.threshold, n),
                glide_step(from.ratio, to.ratio, n),
                glide_step(from.knee, to.knee, n),
                glide_step(self.makeup, self.makeup_to, n),
            )
        } else {
            (0.0, 0.0, 0.0, 0.0)
        };
        let mut env = self.env;
        let mut deepest = 0.0f32;
        // Below the knee nothing is turned down: skip the logarithms there.
        let quiet = db_to_gain(from.quiet_db().min(to.quiet_db()));
        for i in 0..n {
            if GLIDE {
                threshold += dt;
                ratio += dr;
                knee += dk;
                makeup += dm;
            }
            let x = match key {
                Some((kl, kr)) => kl[i].abs().max(kr[i].abs()),
                None => left[i].abs().max(right[i].abs()),
            };
            let target = if x < quiet {
                0.0
            } else {
                gain_reduction(fast_db(x), threshold, ratio, knee)
            };
            let a = if target < env {
                self.attack
            } else {
                self.release
            };
            env = target + a * (env - target);
            if env > -1e-6 {
                env = 0.0;
            }
            deepest = deepest.min(env);
            let g = if env == 0.0 {
                makeup
            } else {
                fast_gain(env) * makeup
            };
            left[i] *= g;
            right[i] *= g;
        }
        self.env = if env.is_finite() { env } else { 0.0 };
        self.reduction = deepest;
    }
}

// ---- Delay ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelaySettings {
    /// The delay time in beats of the song's tempo.
    pub beats: f32,
    pub feedback: f32,
    /// Echoes alternate left and right.
    pub ping_pong: bool,
    /// The echoes darken above this, Hz.
    pub tone: f32,
}

impl Default for DelaySettings {
    fn default() -> Self {
        Self {
            beats: 0.75,
            feedback: 0.35,
            ping_pong: true,
            tone: 6000.0,
        }
    }
}

/// The longest delay, in frames (4 s).
pub const DELAY_MAX: usize = 4 * SAMPLE_RATE as usize;

/// A stereo delay. Its time follows the tempo and glides when it changes, like tape.
#[derive(Debug, Clone)]
pub struct Delay {
    s: DelaySettings,
    buf: [Vec<f32>; 2],
    write: usize,
    /// The delay in use, frames, gliding towards the target.
    time: f32,
    tone: Biquad,
}

impl Default for Delay {
    fn default() -> Self {
        Self::new()
    }
}

impl Delay {
    pub fn new() -> Self {
        let mut d = Self {
            s: DelaySettings::default(),
            buf: [vec![0.0; DELAY_MAX + 2], vec![0.0; DELAY_MAX + 2]],
            write: 0,
            time: 0.0,
            tone: Biquad::default(),
        };
        d.set(&DelaySettings::default());
        d
    }

    pub fn set(&mut self, s: &DelaySettings) {
        self.s = *s;
        self.s.feedback = s.feedback.clamp(0.0, 0.95);
        self.tone.set(Coefs::low_pass(s.tone));
    }

    /// How long the echoes take to fade below -90 dB, frames (for skipping a silent return).
    pub fn tail(&self, beat: f64) -> u64 {
        let t = self.target(beat) as f64;
        let fb = self.s.feedback.max(0.01) as f64;
        (t * (-4.5 / fb.log10()).min(200.0) + t) as u64
    }

    fn target(&self, beat: f64) -> f32 {
        ((self.s.beats.max(0.0) as f64 * beat) as f32).clamp(1.0, (DELAY_MAX - 1) as f32)
    }

    fn read(buf: &[f32], write: usize, delay: f32) -> f32 {
        let len = buf.len();
        let pos = write as f32 - delay;
        let pos = if pos < 0.0 { pos + len as f32 } else { pos };
        let i = pos as usize;
        let frac = pos - i as f32;
        let a = buf[i % len];
        let b = buf[(i + 1) % len];
        a + (b - a) * frac
    }

    /// Replaces the block with its echoes (a return is all wet). `beat`: frames per beat.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], beat: f64) {
        let target = self.target(beat);
        if self.time == 0.0 {
            self.time = target;
        }
        let len = self.buf[0].len();
        let fb = self.s.feedback;
        let n = left.len();
        for i in 0..n {
            // Glide over about 50 ms: a tape-like pitch bend, never a jump.
            self.time += (target - self.time) * (1.0 / 2400.0);
            let dl = Self::read(&self.buf[0], self.write, self.time);
            let dr = Self::read(&self.buf[1], self.write, self.time);
            let (inl, inr) = (left[i], right[i]);
            let (wl, wr) = if self.s.ping_pong {
                // The input enters on the left only; each echo crosses over.
                ((inl + inr) * 0.5 + dr * fb, dl * fb)
            } else {
                (inl + dl * fb, inr + dr * fb)
            };
            self.buf[0][self.write] = wl;
            self.buf[1][self.write] = wr;
            self.write = (self.write + 1) % len;
            left[i] = dl;
            right[i] = dr;
        }
        self.tone.process(left, right);
        for b in &mut self.buf {
            let w = (self.write + len - 1) % len;
            if !b[w].is_finite() {
                b.fill(0.0); // a blow-up: start again (cannot happen with feedback < 1)
            }
        }
    }
}

// ---- Reverb ----

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbSettings {
    /// Room size, 0..1.
    pub size: f32,
    /// High-frequency damping, 0..1.
    pub damp: f32,
    /// Stereo width, 0..1.
    pub width: f32,
    /// Pre-delay, ms (up to 200).
    pub predelay_ms: f32,
}

impl Default for ReverbSettings {
    fn default() -> Self {
        Self {
            size: 0.7,
            damp: 0.4,
            width: 1.0,
            predelay_ms: 20.0,
        }
    }
}

// Freeverb's tunings (Jezar at Dreampoint, public domain), at 44.1 kHz; scaled to 48 kHz.
const COMBS: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASSES: [usize; 4] = [556, 441, 341, 225];
const SPREAD: usize = 23;
const PREDELAY_MAX: usize = SAMPLE_RATE as usize / 5;

fn scaled(n: usize) -> usize {
    n * SAMPLE_RATE as usize / 44_100
}

#[derive(Debug, Clone)]
struct Comb {
    buf: Vec<f32>,
    i: usize,
    store: f32,
}

impl Comb {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            i: 0,
            store: 0.0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.i];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.i] = x + self.store * feedback;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        y
    }
}

#[derive(Debug, Clone)]
struct Allpass {
    buf: Vec<f32>,
    i: usize,
}

impl Allpass {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; n],
            i: 0,
        }
    }
    #[inline]
    fn tick(&mut self, x: f32) -> f32 {
        let b = self.buf[self.i];
        self.buf[self.i] = x + b * 0.5;
        self.i += 1;
        if self.i == self.buf.len() {
            self.i = 0;
        }
        b - x
    }
}

/// A stereo reverb (Schroeder-Moorer, after Freeverb), all wet.
#[derive(Debug, Clone)]
pub struct Reverb {
    s: ReverbSettings,
    combs: [Vec<Comb>; 2],
    allpasses: [Vec<Allpass>; 2],
    pre: [Vec<f32>; 2],
    pre_i: usize,
}

impl Default for Reverb {
    fn default() -> Self {
        Self::new()
    }
}

impl Reverb {
    pub fn new() -> Self {
        let side = |spread: usize| {
            (
                COMBS
                    .iter()
                    .map(|&n| Comb::new(scaled(n + spread)))
                    .collect(),
                ALLPASSES
                    .iter()
                    .map(|&n| Allpass::new(scaled(n + spread)))
                    .collect(),
            )
        };
        let (cl, al) = side(0);
        let (cr, ar) = side(SPREAD);
        Self {
            s: ReverbSettings::default(),
            combs: [cl, cr],
            allpasses: [al, ar],
            pre: [vec![0.0; PREDELAY_MAX], vec![0.0; PREDELAY_MAX]],
            pre_i: 0,
        }
    }

    pub fn set(&mut self, s: &ReverbSettings) {
        self.s = ReverbSettings {
            size: s.size.clamp(0.0, 1.0),
            damp: s.damp.clamp(0.0, 1.0),
            width: s.width.clamp(0.0, 1.0),
            predelay_ms: s.predelay_ms.clamp(0.0, 200.0),
        };
    }

    fn feedback(&self) -> f32 {
        0.7 + 0.28 * self.s.size
    }

    /// How long the tail takes to fade below -90 dB, frames.
    pub fn tail(&self) -> u64 {
        let longest = scaled(COMBS[7] + SPREAD) as f64;
        let fb = self.feedback() as f64;
        (longest * (-4.5 / fb.log10()) + PREDELAY_MAX as f64) as u64
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let fb = self.feedback();
        let damp = self.s.damp * 0.4;
        let pre =
            ((self.s.predelay_ms * 0.001 * SAMPLE_RATE as f32) as usize).min(PREDELAY_MAX - 1);
        let w = self.s.width;
        let (wet1, wet2) = ((w / 2.0 + 0.5) * 0.25, ((1.0 - w) / 2.0) * 0.25);
        let n = left.len();
        for i in 0..n {
            // A mono sum feeds both sides, as in Freeverb; the sides differ by their tunings.
            self.pre[0][self.pre_i] = (left[i] + right[i]) * 0.5;
            let r = (self.pre_i + PREDELAY_MAX - pre) % PREDELAY_MAX;
            let x = self.pre[0][r] * 0.3;
            self.pre_i = (self.pre_i + 1) % PREDELAY_MAX;
            let mut out = [0.0f32; 2];
            for (ch, o) in out.iter_mut().enumerate() {
                let mut acc = 0.0;
                for c in &mut self.combs[ch] {
                    acc += c.tick(x, fb, damp);
                }
                for a in &mut self.allpasses[ch] {
                    acc = a.tick(acc);
                }
                *o = acc;
            }
            left[i] = out[0] * wet1 + out[1] * wet2;
            right[i] = out[1] * wet1 + out[0] * wet2;
        }
        // Flush denormals in the damping state.
        for c in self.combs.iter_mut().flatten() {
            if c.store.abs() < 1e-20 || !c.store.is_finite() {
                c.store = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_decibels_match_the_library() {
        let mut worst_db = 0.0f32;
        let mut x = 1e-6f32;
        while x < 8.0 {
            worst_db = worst_db.max((fast_db(x) - gain_to_db(x)).abs());
            x *= 1.0007;
        }
        let mut worst_gain = 0.0f32;
        let mut d = -120.0f32;
        while d < 24.0 {
            let a = db_to_gain(d);
            worst_gain = worst_gain.max(((fast_gain(d) - a) / a).abs());
            d += 0.013;
        }
        assert!(worst_db < 0.01, "{worst_db} dB");
        assert!(worst_gain < 1e-3, "{worst_gain}");
    }

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn shelves_and_bell_have_the_asked_gain() {
        let c = Coefs::peak(1000.0, 6.0, 1.0);
        assert!(close(gain_to_db(c.magnitude(1000.0)), 6.0, 0.05));
        assert!(close(gain_to_db(c.magnitude(20.0)), 0.0, 0.1));
        let lo = Coefs::low_shelf(200.0, -9.0);
        assert!(close(gain_to_db(lo.magnitude(20.0)), -9.0, 0.2));
        assert!(close(gain_to_db(lo.magnitude(10_000.0)), 0.0, 0.1));
        let hi = Coefs::high_shelf(5000.0, 4.0);
        assert!(close(gain_to_db(hi.magnitude(20_000.0)), 4.0, 0.2));
        assert!(close(gain_to_db(hi.magnitude(50.0)), 0.0, 0.1));
        let hp = Coefs::high_pass(100.0);
        assert!(close(gain_to_db(hp.magnitude(100.0)), -3.01, 0.05));
        assert!(gain_to_db(hp.magnitude(25.0)) < -23.0);
        assert_eq!(Coefs::peak(1000.0, 0.0, 1.0), Coefs::IDENTITY);
    }

    #[test]
    fn eq_filters_a_sine_by_its_curve() {
        let mut eq = Eq::default();
        let s = EqSettings {
            on: true,
            mid_db: -12.0,
            ..Default::default()
        };
        eq.set(&s);
        let n = 48_000;
        let mut l: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin())
            .collect();
        let mut r = l.clone();
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            eq.process(a, b);
        }
        let peak = l[n / 2..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let want = Eq::coefs(&s)
            .iter()
            .map(|c| c.magnitude(1000.0))
            .product::<f32>();
        assert!(close(peak, want, 0.01), "{peak} vs {want}");
        assert!(close(gain_to_db(peak), -12.0, 0.3));
    }

    #[test]
    fn compressor_curve() {
        assert_eq!(gain_reduction(-30.0, -20.0, 4.0, 0.0), 0.0);
        assert!(close(gain_reduction(-10.0, -20.0, 4.0, 0.0), -7.5, 1e-5));
        // In the knee it is between the two lines, and it meets them at the edges.
        assert!(close(gain_reduction(-23.0, -20.0, 4.0, 6.0), 0.0, 1e-5));
        assert!(close(gain_reduction(-17.0, -20.0, 4.0, 6.0), -2.25, 1e-5));
        let mid = gain_reduction(-20.0, -20.0, 4.0, 6.0);
        assert!(mid < 0.0 && mid > -1.0);
    }

    #[test]
    fn compressor_settles_on_its_curve() {
        let mut c = Compressor::default();
        c.set(&CompSettings {
            on: true,
            threshold_db: -20.0,
            ratio: 4.0,
            knee_db: 0.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            makeup_db: 0.0,
        });
        // A steady 0 dBFS square: 20 dB over, so 15 dB down.
        let mut l = vec![1.0f32; 48_000];
        let mut r = vec![-1.0f32; 48_000];
        c.process(&mut l, &mut r);
        assert!(
            close(gain_to_db(l[47_999]), -15.0, 0.05),
            "{}",
            gain_to_db(l[47_999])
        );
        assert!(close(c.reduction, -15.0, 0.05));
        // Off: untouched.
        c.set(&CompSettings::default());
        let mut l = vec![1.0f32; 64];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert_eq!(l[63], 1.0);
    }

    #[test]
    fn glide_step_reaches_the_target_on_the_last_frame() {
        assert_eq!(glide_step(1.0, 3.0, 4), 0.5);
        assert_eq!(glide_step(1.0, 3.0, 0), 0.0);
        let mut x = -12.0f32;
        let d = glide_step(-12.0, 6.0, 64);
        for _ in 0..64 {
            x += d;
        }
        assert!(close(x, 6.0, 1e-4));
    }

    #[test]
    fn compressor_makeup_glides_across_a_block() {
        // Quiet input, so nothing is turned down: the output is the input times the makeup.
        let s = CompSettings {
            on: true,
            ..Default::default()
        };
        let mut c = Compressor::default();
        c.set(&s);
        let x = 0.01f32;
        let n = 128;
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(close(l[n - 1], x, 1e-6));
        // +24 dB at once: the gain rises across the block, never by more than its share of
        // the change per frame, and arrives on the block's last frame.
        c.set(&CompSettings {
            makeup_db: 24.0,
            ..s
        });
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let total = x * db_to_gain(24.0) - x;
        let bound = total / n as f32 * 1.001;
        assert!(l[0] - x <= bound, "first step {}", l[0] - x);
        for w in l.windows(2) {
            let step = w[1] - w[0];
            assert!(step >= 0.0 && step <= bound, "step {step} > {bound}");
        }
        assert!(close(l[n - 1], x * db_to_gain(24.0), 1e-5), "{}", l[n - 1]);
        // Unchanged: it stays put (the plain loop).
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(l.iter().all(|v| close(*v, x * db_to_gain(24.0), 1e-5)));
        // Switched on with makeup already set, the makeup rises from unity rather than jumping.
        let mut c = Compressor::default();
        c.set(&CompSettings {
            makeup_db: 24.0,
            ..s
        });
        let mut l = vec![x; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(l[0] < x * 1.2, "{}", l[0]);
        assert!(close(l[n - 1], x * db_to_gain(24.0), 1e-5));
    }

    #[test]
    fn compressor_threshold_glides_with_a_fast_attack() {
        // A loud steady tone and an instant attack: lowering the threshold 30 dB turns the
        // sound down gradually across the block, not in one step.
        let s = CompSettings {
            on: true,
            threshold_db: 0.0,
            ratio: 20.0,
            attack_ms: 0.01,
            knee_db: 0.0,
            ..Default::default()
        };
        let mut c = Compressor::default();
        c.set(&s);
        let n = 256;
        let mut l = vec![0.5f32; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        assert!(close(l[n - 1], 0.5, 1e-4));
        c.set(&CompSettings {
            threshold_db: -30.0,
            ..s
        });
        let mut l = vec![0.5f32; n];
        let mut r = l.clone();
        c.process(&mut l, &mut r);
        let biggest = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(biggest < 0.01, "biggest step {biggest}");
        assert!(l[n - 1] < 0.05, "turned down by the end: {}", l[n - 1]);
    }

    #[test]
    fn delay_echoes_on_the_beat_and_fades() {
        let mut d = Delay::new();
        d.set(&DelaySettings {
            beats: 0.5,
            feedback: 0.5,
            ping_pong: false,
            tone: 20_000.0,
        });
        let beat = 24_000.0; // 120 bpm
        let mut l = vec![0.0f32; 48_000];
        let mut r = vec![0.0f32; 48_000];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(128).zip(r.chunks_mut(128)) {
            d.process(a, b, beat);
        }
        assert!(close(l[12_000], 1.0, 1e-4), "first echo {}", l[12_000]);
        assert!(close(l[24_000], 0.5, 1e-4));
        assert!(close(l[36_000], 0.25, 1e-4));
        assert_eq!(l[100], 0.0);
        assert!(d.tail(beat) > 36_000);
    }

    #[test]
    fn ping_pong_crosses_over() {
        let mut d = Delay::new();
        d.set(&DelaySettings {
            beats: 0.25,
            feedback: 0.5,
            ping_pong: true,
            tone: 20_000.0,
        });
        let mut l = vec![0.0f32; 24_000];
        let mut r = vec![0.0f32; 24_000];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r, 24_000.0);
        assert!(close(l[6000], 1.0, 1e-4) && r[6000].abs() < 1e-6);
        assert!(close(r[12_000], 0.5, 1e-4) && l[12_000].abs() < 1e-6);
    }

    #[test]
    fn reverb_has_a_tail_that_fades() {
        let mut v = Reverb::new();
        v.set(&ReverbSettings {
            predelay_ms: 10.0,
            ..Default::default()
        });
        let n = 48_000 * 8;
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            v.process(a, b);
        }
        // Nothing before the pre-delay, something after, and almost nothing by the tail's end.
        assert!(l[..400].iter().all(|x| *x == 0.0));
        let early = l[480..48_000].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(early > 0.01, "{early}");
        let tail = v.tail() as usize;
        assert!(tail < n, "{tail}");
        let late = l[tail..].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(late < early * 1e-3, "{late}");
        // Stereo: the sides differ.
        assert!(l[5000..6000] != r[5000..6000]);
    }
}
