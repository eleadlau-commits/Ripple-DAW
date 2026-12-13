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
    /// The sample rate, Hz (the master's: the engine's; a Limiter device's: its context's).
    /// The look-ahead stays [`LOOKAHEAD`] frames at any rate.
    fs: f32,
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
        Self::at_rate(SAMPLE_RATE as f32)
    }
}

impl Limiter {
    /// One running at sample rate `fs`.
    pub fn at_rate(fs: f32) -> Self {
        let mut l = Self {
            fs,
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

    pub fn set(&mut self, s: &LimiterSettings) {
        self.s = *s;
        self.drive = db_to_gain(s.gain_db);
        self.ceiling = db_to_gain(s.ceiling_db.min(0.0));
        let frames = (s.release_ms.max(1.0) * 0.001 * self.fs).max(1.0);
        self.release = 1.0 - (-1.0 / frames).exp();
    }

    pub fn on(&self) -> bool {
        self.s.on
    }

    /// Limits the block. With `lookahead` false (reduced latency while a track monitors, as
    /// Ableton does) the sound is not delayed: each frame's gain comes down at once to what that
    /// frame needs, so the ceiling still holds, at the cost of harder limiting on peaks. The
    /// look-ahead state keeps running, so switching back is clean after one look-ahead.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], lookahead: bool) {
        self.reduction = 0.0;
        if !self.s.on {
            return;
        }
        if !lookahead {
            return self.process_now(left, right);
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
            // Eight independent lanes (and a plain compare, not f32::min) so it vectorises.
            let mut m = [need; 8];
            let (lanes, _) = self.need.as_chunks::<8>();
            for c in lanes {
                for (mk, &ck) in m.iter_mut().zip(c) {
                    *mk = if ck < *mk { ck } else { *mk };
                }
            }
            let low = m.iter().fold(need, |a, &b| if b < a { b } else { a });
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

    fn process_now(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut lowest = 1.0f32;
        for i in 0..left.len() {
            let (l, r) = (left[i] * self.drive, right[i] * self.drive);
            let peak = l.abs().max(r.abs());
            let need = if peak > self.ceiling {
                self.ceiling / peak
            } else {
                1.0
            };
            self.held = if need < self.held {
                need
            } else {
                self.held + (need - self.held) * self.release
            };
            let p = self.pos;
            self.need[p] = need;
            self.sum += self.held - self.avg[p];
            self.avg[p] = self.held;
            self.delay[0][p] = l;
            self.delay[1][p] = r;
            self.pos = (p + 1) % LOOKAHEAD;
            let g = self.held.min(1.0);
            left[i] = (l * g).clamp(-self.ceiling, self.ceiling);
            right[i] = (r * g).clamp(-self.ceiling, self.ceiling);
            lowest = lowest.min(g);
        }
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
    /// integrated(), recomputed when the histogram changes.
    integ: f32,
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
            integ: f32::NEG_INFINITY,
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
        self.integ = f32::NEG_INFINITY;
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
                self.integ = self.compute_integrated();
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
        self.integ
    }

    fn compute_integrated(&self) -> f32 {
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

/// [`true_peak`] a block at a time, for audio that comes in pieces (an export measured as it
/// streams through the master): the same result as over the whole, without holding it.
/// Offline only (it keeps a growing scratch buffer).
#[derive(Debug, Clone)]
pub struct TruePeak {
    phases: [[f32; TP_TAPS]; 3],
    /// Per channel: the last `TP_TAPS - 1` samples (zeros before the first), then the block.
    buf: [Vec<f32>; 2],
    /// Samples taken per channel.
    seen: usize,
    peak: f32,
}

impl Default for TruePeak {
    fn default() -> Self {
        Self {
            phases: tp_phases(),
            buf: [vec![0.0; TP_TAPS - 1], vec![0.0; TP_TAPS - 1]],
            seen: 0,
            peak: 0.0,
        }
    }
}

impl TruePeak {
    /// Interpolates around every sample whose window `buf` now holds, up to sample `real`
    /// (exclusive), then keeps the last `TP_TAPS - 1` samples for the next block.
    fn run(&mut self, real: usize) {
        // buf[0] is sample `seen - buf.len()`; a window starting at buf[w] is around sample
        // w + that + TP_TAPS / 2 - 1 (taps reach TP_TAPS/2 - 1 back and TP_TAPS/2 ahead).
        let first = self.seen as isize - self.buf[0].len() as isize + TP_TAPS as isize / 2 - 1;
        for ch in &self.buf {
            for (w, win) in ch.windows(TP_TAPS).enumerate() {
                let i = first + w as isize;
                if i < 0 || i as usize >= real {
                    continue;
                }
                for row in &self.phases {
                    let mut acc = 0.0f32;
                    for k in 0..TP_TAPS {
                        acc += row[k] * win[k];
                    }
                    self.peak = self.peak.max(acc.abs());
                }
            }
        }
        for ch in &mut self.buf {
            let keep = ch.len() - (TP_TAPS - 1);
            ch.drain(..keep);
        }
    }

    pub fn process(&mut self, left: &[f32], right: &[f32]) {
        for (c, x) in [left, right].into_iter().enumerate() {
            self.buf[c].extend_from_slice(x);
            self.peak = x.iter().fold(self.peak, |p, v| p.max(v.abs()));
        }
        self.seen += left.len().min(right.len());
        self.run(usize::MAX);
    }

    /// The true peak of everything taken (a gain); the last samples' look-ahead reads silence,
    /// as [`true_peak`]'s does past the end.
    pub fn finish(mut self) -> f32 {
        let real = self.seen;
        for ch in &mut self.buf {
            ch.extend_from_slice(&[0.0; TP_TAPS / 2]);
        }
        self.seen += TP_TAPS / 2;
        self.run(real);
        self.peak
    }
}

/// A whole render's integrated loudness (LUFS) and true peak (gain), for export targets.
pub fn analyse(left: &[f32], right: &[f32]) -> (f32, f32) {
    let mut m = Loudness::default();
    m.process(left, right);
    (m.integrated(), true_peak(left, right))
}

// ---- Spectrum ----

/// Frames the output keeps for the analyser, and the FFT's size.
pub const SCOPE: usize = 4096;
/// The spectrum's bands: log-spaced from 20 Hz to 20 kHz.
pub const BANDS: usize = 96;

/// A spectrum analyser: a Hann-windowed FFT of [`SCOPE`] frames, summed into [`BANDS`] bands.
/// For the control side; made once, then it allocates nothing.
pub struct Spectrum {
    window: Vec<f32>,
    re: Vec<f32>,
    im: Vec<f32>,
    /// Per band: its first and one-past-last FFT bin.
    edges: Vec<(usize, usize)>,
}

impl Default for Spectrum {
    fn default() -> Self {
        Self::new()
    }
}

/// The centre frequency of band `b` of [`BANDS`].
pub fn band_freq(b: usize) -> f32 {
    20.0 * 1000f32.powf((b as f32 + 0.5) / BANDS as f32)
}

impl Spectrum {
    pub fn new() -> Self {
        let n = SCOPE;
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
            .collect();
        let bin_hz = crate::SAMPLE_RATE as f32 / n as f32;
        let edges = (0..BANDS)
            .map(|b| {
                let lo = 20.0 * 1000f32.powf(b as f32 / BANDS as f32);
                let hi = 20.0 * 1000f32.powf((b + 1) as f32 / BANDS as f32);
                let a = (lo / bin_hz).round() as usize;
                let z = ((hi / bin_hz).round() as usize).max(a + 1);
                (a.clamp(1, n / 2 - 1), z.clamp(2, n / 2))
            })
            .collect();
        Spectrum {
            window,
            re: vec![0.0; n],
            im: vec![0.0; n],
            edges,
        }
    }

    /// The level of each band in dB (a full-scale sine reads about 0 dB in its band), from
    /// [`SCOPE`] frames of audio.
    pub fn analyse(&mut self, frames: &[f32], bands: &mut [f32]) {
        let n = SCOPE;
        for i in 0..n {
            self.re[i] = frames.get(i).copied().unwrap_or(0.0) * self.window[i];
            self.im[i] = 0.0;
        }
        fft(&mut self.re, &mut self.im);
        // A Hann window halves a sine's amplitude; one side of the spectrum holds half of it.
        let scale = 4.0 / n as f32;
        for (b, out) in bands.iter_mut().enumerate().take(BANDS) {
            let (a, z) = self.edges[b];
            let mut peak = 0.0f32;
            for k in a..z {
                peak = peak.max(self.re[k] * self.re[k] + self.im[k] * self.im[k]);
            }
            *out = 10.0 * (peak * scale * scale).max(1e-12).log10();
        }
    }
}

/// An in-place radix-2 FFT (the length a power of two).
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    debug_assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f64::consts::TAU / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f64, 0.0f64);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (xr, xi) = (
                    re[b] as f64 * cr - im[b] as f64 * ci,
                    re[b] as f64 * ci + im[b] as f64 * cr,
                );
                re[b] = (re[a] as f64 - xr) as f32;
                im[b] = (im[a] as f64 - xi) as f32;
                re[a] = (re[a] as f64 + xr) as f32;
                im[a] = (im[a] as f64 + xi) as f32;
                let t = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = t;
            }
        }
        len <<= 1;
    }
}

#[cfg(test)]
mod spectrum_tests {
    use super::*;

    #[test]
    fn fft_matches_a_plain_dft() {
        let n = 64;
        let x: Vec<f32> = (0..n).map(|i| ((i * 37) % 11) as f32 / 5.0 - 1.0).collect();
        let (mut re, mut im) = (x.clone(), vec![0.0; n]);
        fft(&mut re, &mut im);
        for k in 0..n {
            let (mut r, mut i) = (0.0f64, 0.0f64);
            for (t, v) in x.iter().enumerate() {
                let a = -std::f64::consts::TAU * (k * t) as f64 / n as f64;
                r += *v as f64 * a.cos();
                i += *v as f64 * a.sin();
            }
            assert!((re[k] as f64 - r).abs() < 1e-3 && (im[k] as f64 - i).abs() < 1e-3);
        }
    }

    #[test]
    fn a_sine_shows_in_its_band_at_its_level() {
        let mut s = Spectrum::new();
        let mut bands = [0.0; BANDS];
        let tone: Vec<f32> = (0..SCOPE)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin())
            .collect();
        s.analyse(&tone, &mut bands);
        let b = (0..BANDS)
            .max_by(|&a, &b| bands[a].total_cmp(&bands[b]))
            .unwrap();
        assert!(
            (band_freq(b) / 1000.0 - 1.0).abs() < 0.08,
            "peak at {} Hz",
            band_freq(b)
        );
        assert!(bands[b].abs() < 1.5, "{} dB", bands[b]);
        assert!(bands[10] < -60.0 && bands[BANDS - 5] < -60.0);
        // Silence reads very low.
        s.analyse(&[0.0; SCOPE], &mut bands);
        assert!(bands.iter().all(|&v| v < -100.0));
    }
}
