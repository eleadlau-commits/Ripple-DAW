//! The master chain's own parts: a look-ahead limiter and a loudness meter (ITU-R BS.1770 /
//! EBU R128). Fixed-size state, nothing allocates.

use crate::fx::{db_to_gain, gain_to_db};
use crate::SAMPLE_RATE;

// ---- Limiter ----

/// How far the limiter looks ahead, in frames (1.33 ms): peaks are met before they arrive.
pub const LOOKAHEAD: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LimiterSettings {
    pub on: bool,
    /// Drive into the limiter, dB.
    pub gain_db: f32,
    /// Nothing leaves louder than this, dB (sample peak).
    pub ceiling_db: f32,
    pub release_ms: f32,
}

impl Default for LimiterSettings {
    fn default() -> Self {
        Self {
            on: false,
            gain_db: 0.0,
            ceiling_db: -1.0,
            release_ms: 100.0,
        }
    }
}

/// A brickwall limiter. The signal is delayed by [`LOOKAHEAD`]; the gain each frame needs is held
/// at its lowest over the look-ahead, released smoothly, then averaged over the look-ahead, so the
/// gain is already down when a peak arrives and never overshoots the ceiling.
#[derive(Debug, Clone, Copy)]
pub struct Limiter {
    s: LimiterSettings,
    drive: f32,
    ceiling: f32,
    release: f32,
    delay: [[f32; LOOKAHEAD]; 2],
    /// The gain each frame in the look-ahead needs.
    need: [f32; LOOKAHEAD],
    /// The released gains being averaged, and their sum.
    avg: [f32; LOOKAHEAD],
    sum: f32,
    held: f32,
    pos: usize,
    /// The deepest reduction in the last block, dB (zero or negative).
    pub reduction: f32,
}

impl Default for Limiter {
    fn default() -> Self {
        let mut l = Self {
            s: LimiterSettings::default(),
            drive: 1.0,
            ceiling: 1.0,
            release: 0.0,
            delay: [[0.0; LOOKAHEAD]; 2],
            need: [1.0; LOOKAHEAD],
            avg: [1.0; LOOKAHEAD],
            sum: LOOKAHEAD as f32,
            held: 1.0,
            pos: 0,
            reduction: 0.0,
        };
        l.set(&LimiterSettings::default());
        l
    }
}

impl Limiter {
    pub fn set(&mut self, s: &LimiterSettings) {
        self.s = *s;
        self.drive = db_to_gain(s.gain_db);
        self.ceiling = db_to_gain(s.ceiling_db.min(0.0));
        let frames = (s.release_ms.max(1.0) * 0.001 * SAMPLE_RATE as f32).max(1.0);
        self.release = 1.0 - (-1.0 / frames).exp();
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        let mut lowest = 1.0f32;
        for i in 0..left.len() {
            let (l, r) = (left[i] * self.drive, right[i] * self.drive);
            let peak = l.abs().max(r.abs());
            let need = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            let p = self.pos;
            // The lowest need from the frame about to leave (written LOOKAHEAD frames ago, at
            // `p`) up to this one: every gain averaged into that frame's output covers it.
            let mut low = need;
            for &x in &self.need {
                low = low.min(x);
            }
            self.need[p] = need;
            // Down at once, back up at the release rate.
            self.held = if low < self.held {
                low
            } else {
                self.held + (low - self.held) * self.release
            };
            self.sum += self.held - self.avg[p];
            self.avg[p] = self.held;
            let g = (self.sum / LOOKAHEAD as f32).min(1.0);
            let (dl, dr) = (self.delay[0][p], self.delay[1][p]);
            self.delay[0][p] = l;
            self.delay[1][p] = r;
            self.pos = (p + 1) % LOOKAHEAD;
            // A safety clamp for rounding in the running sum: the ceiling is a promise.
            left[i] = (dl * g).clamp(-self.ceiling, self.ceiling);
            right[i] = (dr * g).clamp(-self.ceiling, self.ceiling);
            lowest = lowest.min(g);
        }
        // The running sum drifts slowly in f32; re-add it now and then.
        self.sum = self.avg.iter().sum();
        self.reduction = gain_to_db(lowest).min(0.0);
    }
}

// ---- Loudness ----

/// K-weighting at 48 kHz (BS.1770-4): a high shelf, then a high pass, each as [b0, b1, b2, a1, a2].
const K_SHELF: [f64; 5] = [
    1.53512485958697,
    -2.69169618940638,
    1.19839281085285,
    -1.69065929318241,
    0.73248077421585,
];
const K_HIGHPASS: [f64; 5] = [1.0, -2.0, 1.0, -1.99004745483398, 0.99007225036621];

/// 100 ms of frames: loudness is measured in 400 ms blocks stepped by 100 ms.
pub const STEP: usize = SAMPLE_RATE as usize / 10;
const SHORT_STEPS: usize = 30; // 3 s
const BINS: usize = 1000; // 0.1 LU each, from -70 LUFS up to +30
const BIN_LU: f64 = 0.1;

#[derive(Debug, Clone, Copy, Default)]
struct KFilter {
    z: [[f64; 2]; 2],
}

impl KFilter {
    #[inline]
    fn stage(c: &[f64; 5], z: &mut [f64; 2], x: f64) -> f64 {
        let y = c[0] * x + z[0];
        z[0] = c[1] * x - c[3] * y + z[1];
        z[1] = c[2] * x - c[4] * y;
        y
    }

    #[inline]
    fn tick(&mut self, x: f32) -> f64 {
        let [a, b] = &mut self.z;
        Self::stage(&K_HIGHPASS, b, Self::stage(&K_SHELF, a, x as f64))
    }
}

/// Loudness from a mean square (both channels summed, K-weighted), LUFS.
pub fn lufs(power: f64) -> f32 {
    if power <= 0.0 {
        return f32::NEG_INFINITY;
    }
    (-0.691 + 10.0 * power.log10()) as f32
}

/// Momentary (400 ms), short-term (3 s) and integrated (gated, since the last reset) loudness.
#[derive(Debug, Clone)]
pub struct Loudness {
    k: [KFilter; 2],
    /// The current 100 ms step's sum of squares, and how many frames it has.
    acc: f64,
    count: usize,
    /// Mean squares of the last 30 steps, a ring.
    steps: [f64; SHORT_STEPS],
    filled: usize,
    at: usize,
    /// Gating histogram of 400 ms blocks: how many fell in each 0.1 LU bin, and their power.
    hist_n: [u32; BINS],
    hist_p: [f64; BINS],
}

impl Default for Loudness {
    fn default() -> Self {
        Self {
            k: [KFilter::default(); 2],
            acc: 0.0,
            count: 0,
            steps: [0.0; SHORT_STEPS],
            filled: 0,
            at: 0,
            hist_n: [0; BINS],
            hist_p: [0.0; BINS],
        }
    }
}

impl Loudness {
    /// Starts the integrated measurement again (the filters keep running).
    pub fn reset(&mut self) {
        self.steps = [0.0; SHORT_STEPS];
        self.filled = 0;
        self.hist_n = [0; BINS];
        self.hist_p = [0.0; BINS];
    }

    pub fn process(&mut self, left: &[f32], right: &[f32]) {
        for i in 0..left.len() {
            let l = self.k[0].tick(left[i]);
            let r = self.k[1].tick(right[i]);
            self.acc += l * l + r * r;
            self.count += 1;
            if self.count == STEP {
                self.step();
            }
        }
        for k in &mut self.k {
            for z in k.z.iter_mut().flatten() {
                if !z.is_finite() || z.abs() < 1e-30 {
                    *z = 0.0;
                }
            }
        }
    }

    fn step(&mut self) {
        self.steps[self.at] = self.acc / STEP as f64;
        self.at = (self.at + 1) % SHORT_STEPS;
        self.filled = (self.filled + 1).min(SHORT_STEPS);
        self.acc = 0.0;
        self.count = 0;
        if self.filled >= 4 {
            let p = self.mean(4);
            let l = lufs(p) as f64;
            if l > -70.0 {
                let b = (((l + 70.0) / BIN_LU) as usize).min(BINS - 1);
                self.hist_n[b] += 1;
                self.hist_p[b] += p;
            }
        }
    }

    /// The mean square of the last `n` steps.
    fn mean(&self, n: usize) -> f64 {
        let n = n.min(self.filled);
        if n == 0 {
            return 0.0;
        }
        (0..n)
            .map(|k| self.steps[(self.at + SHORT_STEPS - 1 - k) % SHORT_STEPS])
            .sum::<f64>()
            / n as f64
    }

    /// The last 400 ms, LUFS.
    pub fn momentary(&self) -> f32 {
        if self.filled < 4 {
            f32::NEG_INFINITY
        } else {
            lufs(self.mean(4))
        }
    }

    /// The last 3 s, LUFS.
    pub fn short_term(&self) -> f32 {
        if self.filled < SHORT_STEPS {
            f32::NEG_INFINITY
        } else {
            lufs(self.mean(SHORT_STEPS))
        }
    }

    /// Since the last reset, gated as BS.1770 says (absolute -70 LUFS, then 10 LU under the
    /// absolutely gated loudness), LUFS.
    pub fn integrated(&self) -> f32 {
        let (mut n, mut p) = (0u64, 0.0f64);
        for b in 0..BINS {
            n += self.hist_n[b] as u64;
            p += self.hist_p[b];
        }
        if n == 0 {
            return f32::NEG_INFINITY;
        }
        let gate = lufs(p / n as f64) as f64 - 10.0;
        let first = (((gate + 70.0) / BIN_LU).max(0.0) as usize).min(BINS);
        let (mut n, mut p) = (0u64, 0.0f64);
        for b in first..BINS {
            n += self.hist_n[b] as u64;
            p += self.hist_p[b];
        }
        if n == 0 {
            f32::NEG_INFINITY
        } else {
            lufs(p / n as f64)
        }
    }
}

// ---- True peak ----

/// Taps per phase of the 4x oversampling filter (BS.1770-4 Annex 2 asks for at least 4x).
const TP_TAPS: usize = 12;

/// The 4x polyphase interpolator: phase p (1..3) of a windowed sinc, `TP_TAPS` taps each.
fn tp_phases() -> [[f32; TP_TAPS]; 3] {
    let mut out = [[0.0f32; TP_TAPS]; 3];
    let half = TP_TAPS as f64 / 2.0;
    for (p, row) in out.iter_mut().enumerate() {
        let frac = (p + 1) as f64 / 4.0;
        for (k, tap) in row.iter_mut().enumerate() {
            // Tap k weighs the input sample k - half + 1 frames from the current one.
            let x = k as f64 - half + 1.0 - frac;
            let sinc = if x.abs() < 1e-9 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.5 + 0.5 * (std::f64::consts::PI * x / (half + 1.0)).cos(); // Hann
            *tap = (sinc * w) as f32;
        }
    }
    out
}

/// The highest level between and on the samples of `left` and `right` (4x oversampled), as a
/// gain. A file's true peak: what a player's converter can reach.
pub fn true_peak(left: &[f32], right: &[f32]) -> f32 {
    let phases = tp_phases();
    let mut peak = 0.0f32;
    for ch in [left, right] {
        let n = ch.len();
        for i in 0..n {
            peak = peak.max(ch[i].abs());
            // Between sample i and i + 1.
            for row in &phases {
                let mut acc = 0.0f32;
                for (k, &tap) in row.iter().enumerate() {
                    let j = i as isize + k as isize - TP_TAPS as isize / 2 + 1;
                    if j >= 0 && (j as usize) < n {
                        acc += tap * ch[j as usize];
                    }
                }
                peak = peak.max(acc.abs());
            }
        }
    }
    peak
}

/// A whole render's integrated loudness (LUFS) and true peak (gain), for export targets.
pub fn analyse(left: &[f32], right: &[f32]) -> (f32, f32) {
    let mut m = Loudness::default();
    m.process(left, right);
    (m.integrated(), true_peak(left, right))
}
