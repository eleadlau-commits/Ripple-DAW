//! Biquad filters (Robert Bristow-Johnson's "Cookbook formulae for audio EQ biquad filter
//! coefficients"): the coefficients of one section, and a stereo section that glides to new
//! coefficients over a block. Every design takes the sample rate (`*_at`); the plain names are
//! at Ripple's standard rate ([`crate::STANDARD_RATE`]).

/// The standard rate, for the plain-named designs.
const FS: f64 = crate::STANDARD_RATE as f64;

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

    fn w(freq: f32, fs: f64) -> (f64, f64) {
        let f = (freq as f64).clamp(10.0, fs * 0.49);
        let w = 2.0 * std::f64::consts::PI * f / fs;
        (w.cos(), w.sin())
    }

    /// A bell around `freq`, `db` up or down, `q` wide. At the standard rate.
    pub fn peak(freq: f32, db: f32, q: f32) -> Coefs {
        Self::peak_at(freq, db, q, FS)
    }

    /// [`Coefs::peak`] at sample rate `fs`.
    pub fn peak_at(freq: f32, db: f32, q: f32, fs: f64) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq, fs);
        let alpha = s / (2.0 * (q as f64).max(0.05));
        Self::norm(
            [1.0 + alpha * a, -2.0 * c, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * c, 1.0 - alpha / a],
        )
    }

    /// Everything below `freq` up or down by `db` (slope 1). At the standard rate.
    pub fn low_shelf(freq: f32, db: f32) -> Coefs {
        Self::low_shelf_at(freq, db, FS)
    }

    /// [`Coefs::low_shelf`] at sample rate `fs`.
    pub fn low_shelf_at(freq: f32, db: f32, fs: f64) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq, fs);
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

    /// Everything above `freq` up or down by `db` (slope 1). At the standard rate.
    pub fn high_shelf(freq: f32, db: f32) -> Coefs {
        Self::high_shelf_at(freq, db, FS)
    }

    /// [`Coefs::high_shelf`] at sample rate `fs`.
    pub fn high_shelf_at(freq: f32, db: f32, fs: f64) -> Coefs {
        if db == 0.0 {
            return Self::IDENTITY;
        }
        let a = 10f64.powf(db as f64 / 40.0);
        let (c, s) = Self::w(freq, fs);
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

    /// Cuts below `freq` (12 dB per octave, Butterworth). 0 Hz: off. At the standard rate.
    pub fn high_pass(freq: f32) -> Coefs {
        Self::high_pass_at(freq, FS)
    }

    /// [`Coefs::high_pass`] at sample rate `fs`.
    pub fn high_pass_at(freq: f32, fs: f64) -> Coefs {
        if freq <= 0.0 {
            return Self::IDENTITY;
        }
        let (c, s) = Self::w(freq, fs);
        let alpha = s / std::f64::consts::SQRT_2;
        Self::norm(
            [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    /// Cuts above `freq` (12 dB per octave, Butterworth). At or above 20 kHz: off. At the standard rate.
    pub fn low_pass(freq: f32) -> Coefs {
        Self::low_pass_at(freq, FS)
    }

    /// [`Coefs::low_pass`] at sample rate `fs`.
    pub fn low_pass_at(freq: f32, fs: f64) -> Coefs {
        if freq >= 20_000.0 {
            return Self::IDENTITY;
        }
        let (c, s) = Self::w(freq, fs);
        let alpha = s / std::f64::consts::SQRT_2;
        Self::norm(
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
            [1.0 + alpha, -2.0 * c, 1.0 - alpha],
        )
    }

    /// The gain at `freq`, for tests and for drawing the curve.
    pub fn magnitude(&self, freq: f32) -> f32 {
        self.magnitude_at(freq, FS)
    }

    /// [`Coefs::magnitude`] at sample rate `fs`.
    pub fn magnitude_at(&self, freq: f32, fs: f64) -> f32 {
        let w = 2.0 * std::f64::consts::PI * freq as f64 / fs;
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

    /// Takes `c` at once, with no glide (a filter switched on starts clean on its curve).
    pub fn snap(&mut self, c: Coefs) {
        self.c = c;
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
