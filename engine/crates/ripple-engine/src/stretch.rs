//! Warping, worked out ahead of playback (never on the audio thread): time-stretching that keeps
//! the pitch (WSOLA: overlap-add of windows from the source, each nudged to where it lines up best
//! with what came before), and finding a recording's tempo.
//!
//! A warped clip is rendered through a [`WarpMap`] (which source frame each output frame plays:
//! its warp markers and the song's tempo map, worked out by the page) in one of Ableton's warp
//! modes ([`Mode`]): Beats slices at transients, Tones is WSOLA, Complex a phase vocoder with
//! phase locking, Re-Pitch varispeed. [`transients`] finds where the hits are.

/// Window length (about 43 ms at 48 kHz) and the output hop between windows.
const N: usize = 2048;
const HS: usize = N / 2;
/// How far a window may move to line up, each way, in frames.
const SEEK: usize = 384;
/// Line-up is judged on every this-many-th frame (speed; the result barely changes).
const STEP: usize = 4;

fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect()
}

/// Stretches stereo audio by `factor` (2.0: twice as long, half the speed, same pitch). Returns
/// the new left and right, `round(len · factor)` frames long.
pub fn stretch(left: &[f32], right: &[f32], factor: f64) -> (Vec<f32>, Vec<f32>) {
    let len = left.len().min(right.len());
    let out_len = (len as f64 * factor).round() as usize;
    if len == 0 || out_len == 0 {
        return (Vec::new(), Vec::new());
    }
    if (factor - 1.0).abs() < 1e-9 {
        return (left[..len].to_vec(), right[..len].to_vec());
    }
    let win = hann(N);
    let mono: Vec<f32> = (0..len).map(|i| left[i] + right[i]).collect();
    let at = |x: &[f32], i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    let mut out_l = vec![0.0f32; out_len + N];
    let mut out_r = vec![0.0f32; out_len + N];
    let mut norm = vec![0.0f32; out_len + N];
    let ha = HS as f64 / factor; // input hop
                                 // Where the previous window was taken from: its natural continuation is the target.
    let mut prev: isize = 0;
    let mut k = 0usize;
    loop {
        let out_at = k * HS;
        if out_at >= out_len {
            break;
        }
        let nominal = (k as f64 * ha).round() as isize;
        let pos = if k == 0 {
            0
        } else {
            let target = prev + HS as isize; // what would have followed the last window
            let mut best = nominal;
            let mut best_score = f32::NEG_INFINITY;
            let lo = (nominal - SEEK as isize).max(0);
            let hi = nominal + SEEK as isize;
            let mut cand = lo;
            while cand <= hi {
                // Normalised cross-correlation over the overlap (the window's first half).
                let (mut xy, mut yy) = (0.0f32, 1e-9f32);
                let mut j = 0;
                while j < HS {
                    let a = at(&mono, target + j as isize);
                    let b = at(&mono, cand + j as isize);
                    xy += a * b;
                    yy += b * b;
                    j += STEP * 2;
                }
                let score = xy / yy.sqrt();
                if score > best_score {
                    best_score = score;
                    best = cand;
                }
                cand += STEP as isize;
            }
            best
        };
        for j in 0..N {
            let w = win[j];
            out_l[out_at + j] += at(left, pos + j as isize) * w;
            out_r[out_at + j] += at(right, pos + j as isize) * w;
            norm[out_at + j] += w;
        }
        prev = pos;
        k += 1;
    }
    for i in 0..out_len {
        // Hann at 50% overlap sums to 1 inside; the edges are evened out.
        let g = if norm[i] > 1e-3 { 1.0 / norm[i] } else { 0.0 };
        out_l[i] *= g;
        out_r[i] *= g;
    }
    out_l.truncate(out_len);
    out_r.truncate(out_len);
    (out_l, out_r)
}

/// The tempo of a recording, in beats per minute (between 70 and 180), or `None` when it has no
/// clear beat. Onsets (rises in loudness, mostly above the bass) are autocorrelated, with a mild
/// preference for tempos near 120.
pub fn detect_tempo(left: &[f32], right: &[f32], rate: u32) -> Option<f32> {
    const HOP: usize = 256;
    let len = left.len().min(right.len());
    if len < rate as usize * 4 {
        return None; // too short to tell
    }
    // A first difference takes the bass down; energy per hop; the rises are the onsets.
    let mut energy = Vec::with_capacity(len / HOP);
    let mut last = 0.0f32;
    for h in 0..len / HOP {
        let mut e = 0.0f32;
        for i in h * HOP..(h + 1) * HOP {
            let x = left[i] + right[i];
            let d = x - last;
            last = x;
            e += d * d;
        }
        energy.push((e / HOP as f32 + 1e-10).ln());
    }
    let onset: Vec<f32> = energy.windows(2).map(|w| (w[1] - w[0]).max(0.0)).collect();
    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    let flux: Vec<f32> = onset.iter().map(|x| x - mean).collect();
    let fps = rate as f32 / HOP as f32; // onset frames per second
    let lag_of = |bpm: f32| 60.0 * fps / bpm;
    let (min_lag, max_lag) = (lag_of(180.0).floor() as usize, lag_of(70.0).ceil() as usize);
    let ac = |lag: usize| -> f32 {
        let mut s = 0.0;
        for i in lag..flux.len() {
            s += flux[i] * flux[i - lag];
        }
        s / (flux.len() - lag) as f32
    };
    let zero = ac(0);
    if zero < 0.05 {
        return None; // nothing rises and falls: no beat
    }
    let mut best = (0usize, f32::NEG_INFINITY);
    for lag in min_lag..=max_lag.min(flux.len() / 2) {
        let bpm = 60.0 * fps / lag as f32;
        let prefer = (-(bpm / 120.0).log2().powi(2) / (2.0 * 0.6f32.powi(2))).exp();
        // A beat repeats: count the second and third multiples too.
        let mut v = ac(lag);
        if lag * 2 < flux.len() {
            v += 0.5 * ac(lag * 2);
        }
        let score = v * prefer;
        if score > best.1 {
            best = (lag, score);
        }
    }
    if best.0 == 0 || ac(best.0) / zero < 0.05 {
        return None;
    }
    // Refine between neighbouring lags (parabola through three points).
    let l = best.0;
    let (a, b, c) = (ac(l - 1), ac(l), ac(l + 1));
    let shift = if (a - 2.0 * b + c).abs() > 1e-12 {
        0.5 * (a - c) / (a - 2.0 * b + c)
    } else {
        0.0
    };
    let bpm = 60.0 * fps / (l as f32 + shift.clamp(-0.5, 0.5));
    Some((bpm * 10.0).round() / 10.0)
}

// ---- Warp maps, modes and rendering ----

/// How a warped clip keeps its sound as it is stretched (Ableton's warp modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Cut at the transients, each piece played at its own speed from where it now falls.
    Beats,
    /// WSOLA: good for one voice or instrument.
    Tones,
    /// A phase vocoder with phase locking: whole mixes, chords, pads.
    Complex,
    /// Varispeed: the pitch follows the speed, like a tape.
    Repitch,
}

impl Mode {
    /// 0 Beats, 1 Tones, 2 Complex, 3 Re-Pitch (the codes across the wasm boundary).
    pub fn from_index(i: u32) -> Self {
        match i {
            0 => Mode::Beats,
            1 => Mode::Tones,
            3 => Mode::Repitch,
            _ => Mode::Complex,
        }
    }
}

/// Which source frame each output frame plays: straight lines through (output, source) points,
/// both increasing. Past the ends the end segments go on (one point: one to one).
#[derive(Debug, Clone, PartialEq)]
pub struct WarpMap {
    pts: Vec<(f64, f64)>,
}

impl WarpMap {
    pub fn new(points: &[(f64, f64)]) -> Self {
        let mut pts: Vec<(f64, f64)> = Vec::with_capacity(points.len());
        for &(o, s) in points {
            if !o.is_finite() || !s.is_finite() {
                continue;
            }
            match pts.last() {
                Some(&(lo, ls)) if o <= lo || s < ls => continue,
                _ => pts.push((o, s)),
            }
        }
        if pts.is_empty() {
            pts.push((0.0, 0.0));
        }
        Self { pts }
    }

    /// Stretched by `factor` throughout (2: twice as long).
    pub fn steady(factor: f64) -> Self {
        Self::new(&[(0.0, 0.0), (factor.max(1e-6), 1.0)])
    }

    fn slope(&self, i: usize) -> f64 {
        match (self.pts.get(i), self.pts.get(i + 1)) {
            (Some(a), Some(b)) => (b.1 - a.1) / (b.0 - a.0),
            _ => 1.0,
        }
    }

    /// The segment `x` (an output frame, or a source frame with `by_src`) is in.
    fn seg(&self, x: f64, by_src: bool) -> usize {
        let i = if by_src {
            self.pts.partition_point(|p| p.1 <= x)
        } else {
            self.pts.partition_point(|p| p.0 <= x)
        };
        i.saturating_sub(1).min(self.pts.len().saturating_sub(2))
    }

    /// The source frame output frame `out` plays (fractional).
    pub fn src_at(&self, out: f64) -> f64 {
        let i = self.seg(out, false);
        let p = self.pts[i];
        p.1 + (out - p.0) * self.slope(i)
    }

    /// The output frame where source frame `src` is played.
    pub fn out_at(&self, src: f64) -> f64 {
        let i = self.seg(src, true);
        let p = self.pts[i];
        let k = self.slope(i);
        if k <= 1e-12 {
            return p.0;
        }
        p.0 + (src - p.1) / k
    }
}

/// Renders output frames `from..to` of a warped clip: what `map` says each plays, in `mode`.
/// `marks`: source frames where the hits are (Beats cuts there; Complex starts its phases afresh
/// there, so attacks stay sharp). `envelope` (0..1, Beats only): 1 lets each piece ring to its
/// end, lower fades each one out over its slot.
#[allow(clippy::too_many_arguments)]
pub fn render(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    mode: Mode,
    from: usize,
    to: usize,
    marks: &[f64],
    envelope: f32,
) -> (Vec<f32>, Vec<f32>) {
    let len = left.len().min(right.len());
    let (left, right) = (&left[..len], &right[..len]);
    if to <= from || len == 0 {
        return (
            vec![0.0; to.saturating_sub(from)],
            vec![0.0; to.saturating_sub(from)],
        );
    }
    match mode {
        Mode::Repitch => repitch(left, right, map, from, to),
        Mode::Tones => wsola(left, right, map, from, to),
        Mode::Complex => vocoder(left, right, map, from, to, marks),
        Mode::Beats => slices(left, right, map, from, to, marks, envelope),
    }
}

/// A frame of `x` between samples (cubic Hermite), silence outside.
#[inline]
fn cubic(x: &[f32], t: f64) -> f32 {
    let i = t.floor();
    let f = (t - i) as f32;
    let i = i as isize;
    let at = |k: isize| -> f32 {
        if k < 0 || k as usize >= x.len() {
            0.0
        } else {
            x[k as usize]
        }
    };
    let (y0, y1, y2, y3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * f + c2) * f + c1) * f + y1
}

fn repitch(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut i = map.seg(from as f64, false);
    for o in 0..n {
        let out = (from + o) as f64;
        while i + 2 < map.pts.len() && map.pts[i + 1].0 <= out {
            i += 1;
        }
        let p = map.pts[i];
        let s = p.1 + (out - p.0) * map.slope(i);
        l[o] = cubic(left, s);
        r[o] = cubic(right, s);
    }
    (l, r)
}

/// WSOLA following a map: each window's place in the source is where the map puts its middle,
/// nudged to line up with what the last window would have gone on to.
fn wsola(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let start = from as isize - HS as isize;
    let size = n + HS + N;
    let win = hann(N);
    let mono: Vec<f32> = left.iter().zip(right).map(|(a, b)| a + b).collect();
    let at = |x: &[f32], i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    let (mut ol, mut or, mut norm) = (vec![0.0f32; size], vec![0.0f32; size], vec![0.0f32; size]);
    let mut prev: Option<isize> = None;
    let mut k = 0usize;
    loop {
        let p = start + (k * HS) as isize;
        if p >= to as isize {
            break;
        }
        let nominal = (map.src_at(p as f64 + HS as f64) - HS as f64).round() as isize;
        let pos = match prev {
            None => nominal,
            Some(prev) => {
                let target = prev + HS as isize;
                let mut best = nominal;
                let mut best_score = f32::NEG_INFINITY;
                let lo = (nominal - SEEK as isize).max(0);
                let mut cand = lo;
                while cand <= nominal + SEEK as isize {
                    let (mut xy, mut yy) = (0.0f32, 1e-9f32);
                    let mut j = 0;
                    while j < HS {
                        let a = at(&mono, target + j as isize);
                        let b = at(&mono, cand + j as isize);
                        xy += a * b;
                        yy += b * b;
                        j += STEP * 2;
                    }
                    let score = xy / yy.sqrt();
                    if score > best_score {
                        best_score = score;
                        best = cand;
                    }
                    cand += STEP as isize;
                }
                best
            }
        };
        let o = (p - start) as usize;
        for j in 0..N {
            let w = win[j];
            ol[o + j] += at(left, pos + j as isize) * w;
            or[o + j] += at(right, pos + j as isize) * w;
            norm[o + j] += w;
        }
        prev = Some(pos);
        k += 1;
    }
    finish(ol, or, &norm, HS, n)
}

/// Divides by the windows' sum and keeps `n` frames from `skip`.
fn finish(
    mut l: Vec<f32>,
    mut r: Vec<f32>,
    norm: &[f32],
    skip: usize,
    n: usize,
) -> (Vec<f32>, Vec<f32>) {
    for i in 0..l.len() {
        let g = if norm[i] > 1e-3 { 1.0 / norm[i] } else { 0.0 };
        l[i] *= g;
        r[i] *= g;
    }
    (l[skip..skip + n].to_vec(), r[skip..skip + n].to_vec())
}

/// An FFT of one power-of-two length with its tables made once.
struct Fft {
    n: usize,
    cos: Vec<f32>,
    sin: Vec<f32>,
    rev: Vec<u32>,
}

impl Fft {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let rev = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        let (cos, sin) = (0..n / 2)
            .map(|k| {
                let a = -std::f64::consts::TAU * k as f64 / n as f64;
                (a.cos() as f32, a.sin() as f32)
            })
            .unzip();
        Self { n, cos, sin, rev }
    }

    /// In place, forward (e^-i).
    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for (i, &j) in self.rev.iter().enumerate() {
            let j = j as usize;
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let xr = re[b] * wr - im[b] * wi;
                    let xi = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - xr;
                    im[b] = im[a] - xi;
                    re[a] += xr;
                    im[a] += xi;
                }
            }
            len <<= 1;
        }
    }
}

/// An angle brought into -π..π.
#[inline]
fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    a - TAU * ((a + PI) / TAU).floor()
}

/// The phase vocoder's window, its hop out, and the small hop its frequencies are measured over.
const PN: usize = 4096;
const PH: usize = 1024;
const PD: usize = 256;

/// A phase vocoder following a map, with identity phase locking (each peak's bins keep their
/// phases relative to it, so chords and voices stay whole) and a fresh start at each hit. The
/// phases come from the mid; left and right keep their own differences from it.
fn vocoder(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
    marks: &[f64],
) -> (Vec<f32>, Vec<f32>) {
    use std::f32::consts::TAU;
    let n = to - from;
    let lead = PN - PH;
    let start = from as isize - lead as isize;
    let size = n + lead + PN;
    let win = hann(PN);
    let fft = Fft::new(PN);
    let bins = PN / 2 + 1;
    let at = |x: &[f32], i: isize| -> f32 {
        if i < 0 || i as usize >= x.len() {
            0.0
        } else {
            x[i as usize]
        }
    };
    let (mut ol, mut or, mut norm) = (vec![0.0f32; size], vec![0.0f32; size], vec![0.0f32; size]);
    let (mut are, mut aim) = (vec![0.0f32; PN], vec![0.0f32; PN]);
    let (mut bre, mut bim) = (vec![0.0f32; PN], vec![0.0f32; PN]);
    let mut psi = vec![0.0f32; bins];
    let mut mag = vec![0.0f32; bins];
    let mut phi = vec![0.0f32; bins];
    let mut omega = vec![0.0f32; bins];
    let mut peaks: Vec<usize> = Vec::with_capacity(bins / 2);
    let mut prev_c: Option<f64> = None;
    let mut m = 0usize;
    loop {
        let p = start + (m * PH) as isize;
        if p >= to as isize {
            break;
        }
        let c = map.src_at(p as f64 + (PN / 2) as f64);
        let a = (c - (PN / 2) as f64).round() as isize;
        // The mid at a and PD earlier, as one complex FFT; left and right at a, as another.
        for j in 0..PN {
            let w = win[j];
            let i = a + j as isize;
            are[j] = w * (at(left, i) + at(right, i));
            aim[j] = w * (at(left, i - PD as isize) + at(right, i - PD as isize));
            bre[j] = w * at(left, i);
            bim[j] = w * at(right, i);
        }
        fft.run(&mut are, &mut aim);
        fft.run(&mut bre, &mut bim);
        let reset = match prev_c {
            None => true,
            Some(pc) => c - pc > PN as f64 || c < pc || marks.iter().any(|&t| t > pc && t <= c),
        };
        for k in 0..bins {
            let nk = (PN - k) % PN;
            // Two real signals' spectra out of one: X = (Z[k] + conj Z[-k]) / 2, Y = (Z[k] - conj Z[-k]) / 2i.
            let (xr, xi) = (0.5 * (are[k] + are[nk]), 0.5 * (aim[k] - aim[nk]));
            let (yr, yi) = (0.5 * (aim[k] + aim[nk]), -0.5 * (are[k] - are[nk]));
            mag[k] = (xr * xr + xi * xi).sqrt();
            phi[k] = xi.atan2(xr);
            let before = yi.atan2(yr);
            let wk = TAU * k as f32 / PN as f32;
            omega[k] = wk + wrap(phi[k] - before - wk * PD as f32) / PD as f32;
        }
        if reset {
            psi.copy_from_slice(&phi);
        } else {
            peaks.clear();
            let floor = mag.iter().fold(0.0f32, |m, &x| m.max(x)) * 1e-5;
            for k in 0..bins {
                let lo = k.saturating_sub(2);
                let hi = (k + 2).min(bins - 1);
                if mag[k] > floor
                    && (lo..=hi).all(|j| j == k || mag[j] < mag[k] || (mag[j] == mag[k] && j > k))
                {
                    peaks.push(k);
                }
            }
            if peaks.is_empty() {
                for k in 0..bins {
                    psi[k] = wrap(psi[k] + omega[k] * PH as f32);
                }
            } else {
                let mut lo = 0;
                for (i, &pk) in peaks.iter().enumerate() {
                    let hi = match peaks.get(i + 1) {
                        Some(&next) => (pk + next) / 2 + 1,
                        None => bins,
                    };
                    let pp = wrap(psi[pk] + omega[pk] * PH as f32);
                    for k in lo..hi {
                        psi[k] = wrap(pp + phi[k] - phi[pk]);
                    }
                    lo = hi;
                }
            }
        }
        // Turn left and right by the mid's change of phase, then back to time (both at once).
        for k in 0..bins {
            let nk = (PN - k) % PN;
            let (lr, li) = (0.5 * (bre[k] + bre[nk]), 0.5 * (bim[k] - bim[nk]));
            let (rr, ri) = (0.5 * (bim[k] + bim[nk]), -0.5 * (bre[k] - bre[nk]));
            let d = psi[k] - phi[k];
            let (dc, ds) = (d.cos(), d.sin());
            let (lr, li) = (lr * dc - li * ds, lr * ds + li * dc);
            let (rr, ri) = (rr * dc - ri * ds, rr * ds + ri * dc);
            // Z = L + iR, and its mirror for negative frequencies: conj(L) + i conj(R).
            are[k] = lr - ri;
            aim[k] = li + rr;
            if k != 0 && k != PN / 2 {
                are[nk] = lr + ri;
                aim[nk] = -li + rr;
            }
        }
        // The inverse by the forward transform: ifft(Z) = conj(fft(conj Z)) / N.
        for v in aim.iter_mut() {
            *v = -*v;
        }
        fft.run(&mut are, &mut aim);
        let o = (p - start) as usize;
        let scale = 1.0 / PN as f32;
        for j in 0..PN {
            let w = win[j];
            ol[o + j] += are[j] * scale * w;
            or[o + j] -= aim[j] * scale * w;
            norm[o + j] += w * w;
        }
        prev_c = Some(c);
        m += 1;
    }
    finish(ol, or, &norm, lead, n)
}

/// Beats: the recording cut at `marks`, each piece played at its own speed from where the map
/// puts its start, stopping at its own end or where the next one starts.
fn slices(
    left: &[f32],
    right: &[f32],
    map: &WarpMap,
    from: usize,
    to: usize,
    marks: &[f64],
    envelope: f32,
) -> (Vec<f32>, Vec<f32>) {
    let n = to - from;
    let len = left.len();
    let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
    let mut cuts: Vec<usize> = marks
        .iter()
        .filter(|t| t.is_finite() && **t > 0.0 && **t < len as f64)
        .map(|t| t.round() as usize)
        .collect();
    cuts.push(0);
    cuts.sort_unstable();
    cuts.dedup();
    let envelope = envelope.clamp(0.0, 1.0);
    /// The fades where a piece stops (3 ms) and starts (a third of a millisecond).
    const OUT: f32 = 144.0;
    const IN: f32 = 16.0;
    for (i, &s0) in cuts.iter().enumerate() {
        let s1 = cuts.get(i + 1).copied().unwrap_or(len);
        let o0 = map.out_at(s0 as f64).round();
        let o1 = map.out_at(s1 as f64).round();
        if o1 <= from as f64 || o0 >= to as f64 || o1 <= o0 {
            continue;
        }
        let slot = (o1 - o0) as f32;
        let play = slot.min((s1 - s0) as f32);
        let fade = OUT.min(play * 0.5).max(1.0);
        let lo = (o0 as isize).max(from as isize) as usize;
        let hi = ((o0 + play as f64) as usize).min(to);
        for o in lo..hi {
            let d = (o as f64 - o0) as f32;
            let s = s0 + d as usize;
            if s >= len {
                break;
            }
            let mut g = 1.0 - (1.0 - envelope) * d / slot;
            if play - d < fade {
                g *= (play - d) / fade;
            }
            if s0 > 0 && d < IN {
                g *= (d + 1.0) / IN;
            }
            l[o - from] += left[s] * g;
            r[o - from] += right[s] * g;
        }
    }
    (l, r)
}

/// Where the hits are in a recording, in frames: peaks of spectral flux (how much louder each
/// band got since the last look), over a threshold that follows the music, at least 50 ms
/// apart, each moved to where its sound starts.
pub fn transients(left: &[f32], right: &[f32]) -> Vec<u32> {
    const TN: usize = 1024;
    const TH: usize = 256;
    let len = left.len().min(right.len());
    if len < TN {
        return Vec::new();
    }
    let mono: Vec<f32> = (0..len).map(|i| 0.5 * (left[i] + right[i])).collect();
    let win = hann(TN);
    let fft = Fft::new(TN);
    let bins = TN / 2;
    let (mut re, mut im) = (vec![0.0f32; TN], vec![0.0f32; TN]);
    let mut last = vec![0.0f32; bins];
    let frames = (len - TH) / TH + 1;
    let mut flux = vec![0.0f32; frames];
    let mut level = vec![0.0f32; frames];
    for (f, slot) in flux.iter_mut().enumerate() {
        // Frame f looks at the TN frames ending TH after f·TH: its rises are new sound there.
        let end = (f * TH + TH) as isize;
        let mut e = 0.0f32;
        for j in 0..TN {
            let i = end - TN as isize + j as isize;
            let x = if i >= 0 && (i as usize) < len {
                mono[i as usize]
            } else {
                0.0
            };
            re[j] = x * win[j];
            im[j] = 0.0;
            e += x * x;
        }
        level[f] = e / TN as f32;
        fft.run(&mut re, &mut im);
        let mut sf = 0.0f32;
        for k in 1..bins {
            let m = (1.0 + 1000.0 * (re[k] * re[k] + im[k] * im[k]).sqrt()).ln();
            sf += (m - last[k]).max(0.0);
            last[k] = m;
        }
        *slot = sf;
    }
    let top = flux.iter().fold(0.0f32, |m, &x| m.max(x));
    if top <= 0.0 {
        return Vec::new();
    }
    let mean = flux.iter().sum::<f32>() / frames as f32;
    let loud = level.iter().fold(0.0f32, |m, &x| m.max(x));
    const W: usize = 10; // ±53 ms around
    const GAP: usize = 9; // 48 ms
    let mut out: Vec<u32> = Vec::new();
    let mut last_at: Option<usize> = None;
    for f in 1..frames {
        let lo = f.saturating_sub(W);
        let hi = (f + W).min(frames - 1);
        let local = flux[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
        let peak = (f.saturating_sub(3)..=(f + 3).min(frames - 1)).all(|j| flux[j] <= flux[f]);
        let threshold = 1.5 * local + 0.5 * mean + 0.04 * top;
        // Enough sound to hear (-60 dB of the loudest), not just a quiet bump.
        let heard = level[f].max(level[(f + 1).min(frames - 1)]) > loud * 1e-6;
        if !peak || flux[f] < threshold || !heard || last_at.is_some_and(|l| f - l < GAP) {
            continue;
        }
        last_at = Some(f);
        // Where the sound starts: the 32-frame step that rose most, then the first frame in it
        // that is louder than the step before by a quarter of the rise.
        const B: usize = 32;
        let a = (f * TH + TH).saturating_sub(TN).max(B);
        let b = (f * TH + TH + TH).min(len);
        let env = |s: usize| {
            mono[s..(s + B).min(len)]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()))
        };
        let mut best = (a, f32::NEG_INFINITY);
        let mut s = a;
        while s < b {
            let rise = env(s) - env(s - B);
            if rise > best.1 {
                best = (s, rise);
            }
            s += B;
        }
        let (s, rise) = best;
        let before = env(s - B);
        let mut t = s;
        while t + 1 < (s + B).min(len) && mono[t].abs() <= before + 0.25 * rise {
            t += 1;
        }
        let t = t.saturating_sub(1) as u32;
        if out.last().is_none_or(|&l| t > l) {
            out.push(t);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / 48_000.0).sin() * 0.5)
            .collect()
    }

    fn crossings(x: &[f32]) -> f32 {
        x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32 * 48_000.0
            / x.len() as f32
    }

    #[test]
    fn stretching_keeps_the_pitch_and_sets_the_length() {
        let s = sine(440.0, 48_000);
        for factor in [0.5, 0.8, 1.25, 2.0] {
            let (l, r) = stretch(&s, &s, factor);
            assert_eq!(l.len(), (48_000.0 * factor) as usize);
            assert_eq!(r.len(), l.len());
            let mid = &l[N..l.len() - N];
            let f = crossings(mid);
            assert!((f - 440.0).abs() < 4.0, "factor {factor}: {f} Hz");
            // Level holds (no dips where windows meet).
            let peak = mid.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let low = mid
                .chunks(480)
                .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
                .fold(1.0f32, f32::min);
            assert!(peak < 0.56 && low > 0.4, "factor {factor}: {low}..{peak}");
        }
        let (l, _) = stretch(&s, &s, 1.0);
        assert_eq!(l, s);
    }

    fn clicks(bpm: f32, seconds: f32) -> Vec<f32> {
        let n = (seconds * 48_000.0) as usize;
        let beat = 60.0 / bpm * 48_000.0;
        let mut x = vec![0.0f32; n];
        let mut k = 0.0;
        while (k * beat) as usize + 2000 < n {
            let at = (k * beat) as usize;
            for i in 0..2000 {
                let env = (-(i as f32) / 300.0).exp();
                x[at + i] += env * (std::f32::consts::TAU * 1800.0 * i as f32 / 48_000.0).sin();
            }
            k += 1.0;
        }
        x
    }

    #[test]
    fn finds_the_tempo_of_a_click_track() {
        for bpm in [92.0, 120.0, 128.0, 145.0] {
            let x = clicks(bpm, 20.0);
            let found = detect_tempo(&x, &x, 48_000).unwrap();
            assert!((found - bpm).abs() < 1.0, "{bpm}: found {found}");
        }
    }

    #[test]
    fn no_tempo_in_a_steady_tone_or_a_short_file() {
        let s = sine(220.0, 48_000 * 8);
        assert_eq!(detect_tempo(&s, &s, 48_000), None);
        let c = clicks(120.0, 2.0);
        assert_eq!(detect_tempo(&c, &c, 48_000), None);
    }

    /// Clicks (a decaying 1.8 kHz tone, 40 ms) starting at these frames.
    fn clicks_at(at: &[usize], frames: usize) -> Vec<f32> {
        let mut x = vec![0.0f32; frames];
        for &a in at {
            for i in 0..1920.min(frames - a) {
                let env = (-(i as f32) / 300.0).exp();
                x[a + i] += env * (std::f32::consts::TAU * 1800.0 * i as f32 / 48_000.0).sin();
            }
        }
        x
    }

    #[test]
    fn transients_are_found_where_clicks_start() {
        let at = [4_800, 20_011, 31_500, 52_777, 60_000, 90_123];
        let x = clicks_at(&at, 100_000);
        let found = transients(&x, &x);
        assert_eq!(found.len(), at.len(), "{found:?}");
        for (f, a) in found.iter().zip(at) {
            assert!(
                (*f as i64 - a as i64).abs() <= 48,
                "{f} for {a} (within 1 ms)"
            );
        }
        // Quiet clicks under a steady tone are still hits; the tone alone has none in it.
        let tone = sine(220.0, 100_000);
        let mixed: Vec<f32> = tone.iter().zip(&x).map(|(t, c)| t + 0.5 * c).collect();
        let found = transients(&mixed, &mixed);
        let inside: Vec<_> = found.iter().filter(|&&f| f > 1000).collect();
        assert_eq!(inside.len(), at.len(), "{found:?}");
        let found = transients(&tone, &tone);
        assert!(
            found.iter().all(|&f| f < 1000),
            "only the tone's start: {found:?}"
        );
        assert!(transients(&[0.0; 50_000], &[0.0; 50_000]).is_empty());
        assert!(transients(&[0.5; 100], &[0.5; 100]).is_empty());
    }

    #[test]
    fn a_warp_map_goes_both_ways_and_on_past_its_ends() {
        // Source 0..48000 plays over 0..96000, then 48000..72000 over 96000..108000.
        let m = WarpMap::new(&[(0.0, 0.0), (96_000.0, 48_000.0), (108_000.0, 72_000.0)]);
        assert_eq!(m.src_at(48_000.0), 24_000.0);
        assert_eq!(m.src_at(102_000.0), 60_000.0);
        assert_eq!(m.src_at(120_000.0), 96_000.0, "the last slope goes on");
        assert_eq!(m.src_at(-2.0), -1.0, "and the first");
        for s in [-50.0, 0.0, 100.0, 47_999.0, 48_000.0, 70_000.0, 200_000.0] {
            assert!((m.src_at(m.out_at(s)) - s).abs() < 1e-6);
        }
        let one = WarpMap::new(&[(10.0, 0.0)]);
        assert_eq!(one.src_at(20.0), 10.0);
        // Points out of order are dropped.
        let bad = WarpMap::new(&[
            (0.0, 0.0),
            (10.0, 5.0),
            (5.0, 8.0),
            (20.0, 2.0),
            (30.0, 15.0),
        ]);
        assert_eq!(bad.pts, vec![(0.0, 0.0), (10.0, 5.0), (30.0, 15.0)]);
    }

    #[test]
    fn every_mode_keeps_the_length_and_tones_keep_the_pitch() {
        let s = sine(440.0, 48_000);
        for mode in [Mode::Tones, Mode::Complex, Mode::Repitch] {
            for factor in [0.75, 1.5] {
                let out_len = (48_000.0 * factor) as usize;
                let m = WarpMap::new(&[(0.0, 0.0), (out_len as f64, 48_000.0)]);
                let (l, r) = render(&s, &s, &m, mode, 0, out_len, &[], 1.0);
                assert_eq!(l.len(), out_len);
                assert_eq!(r.len(), out_len);
                let mid = &l[PN..out_len - PN];
                let f = crossings(mid);
                let want = if mode == Mode::Repitch {
                    440.0 / factor as f32
                } else {
                    440.0
                };
                assert!(
                    (f - want).abs() < want * 0.01,
                    "{mode:?} {factor}: {f} Hz, not {want}"
                );
                let peak = mid.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                let low = mid
                    .chunks(480)
                    .map(|c| c.iter().fold(0.0f32, |m, x| m.max(x.abs())))
                    .fold(1.0f32, f32::min);
                assert!(
                    peak < 0.6 && low > 0.4,
                    "{mode:?} {factor}: level {low}..{peak}"
                );
            }
        }
    }

    #[test]
    fn complex_keeps_left_and_right_apart() {
        let l = sine(440.0, 48_000);
        let r: Vec<f32> = sine(660.0, 48_000).iter().map(|x| x * 0.5).collect();
        let m = WarpMap::new(&[(0.0, 0.0), (72_000.0, 48_000.0)]);
        let (ol, or) = render(&l, &r, &m, Mode::Complex, 0, 72_000, &[], 1.0);
        assert!((crossings(&ol[PN..72_000 - PN]) - 440.0).abs() < 4.0);
        assert!((crossings(&or[PN..72_000 - PN]) - 660.0).abs() < 6.0);
        let rp = or[PN..72_000 - PN]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((rp - 0.25).abs() < 0.05, "right keeps its level: {rp}");
    }

    /// The first transient in `x` near `want` (within `tol` frames), if there is one.
    fn hit_near(x: &[f32], want: f64, tol: f64) -> Option<f64> {
        transients(x, x)
            .into_iter()
            .map(|t| t as f64)
            .find(|t| (t - want).abs() <= tol)
    }

    #[test]
    fn a_moved_warp_marker_moves_its_hit_and_stretches_only_its_neighbours() {
        // Hits at source 0.25 s, 0.75 s, 1.25 s and 1.75 s; markers on the first three. The
        // middle one is dragged from 0.75 s to 1.0 s: between its neighbours the audio
        // stretches (first half) and squeezes (second half); outside them nothing moves.
        let at = [12_000usize, 36_000, 60_000, 84_000];
        let x = clicks_at(&at, 96_000);
        let m = WarpMap::new(&[
            (0.0, 0.0),
            (12_000.0, 12_000.0),
            (48_000.0, 36_000.0),
            (60_000.0, 60_000.0),
            (96_000.0, 96_000.0),
        ]);
        assert_eq!(
            m.src_at(30_000.0),
            24_000.0,
            "half way: a 1.5 times stretch"
        );
        assert_eq!(m.src_at(54_000.0), 48_000.0, "then a squeeze");
        assert_eq!(
            m.out_at(84_000.0),
            84_000.0,
            "past the next marker nothing moved"
        );
        let marks: Vec<f64> = at.iter().map(|&a| a as f64).collect();
        for mode in [Mode::Beats, Mode::Tones, Mode::Complex, Mode::Repitch] {
            let (l, _) = render(&x, &x, &m, mode, 0, 96_000, &marks, 1.0);
            for (src, want) in [
                (12_000.0, 12_000.0),
                (36_000.0, 48_000.0),
                (60_000.0, 60_000.0),
                (84_000.0, 84_000.0),
            ] {
                // WSOLA moves a hit by up to its seek; the vocoder's window smears it a little.
                let tol = match mode {
                    Mode::Tones => 1200.0,
                    Mode::Complex => 480.0,
                    _ => 240.0,
                };
                assert!(
                    hit_near(&l, want, tol).is_some(),
                    "{mode:?}: the hit at {src} should sound at {want}: {:?}",
                    transients(&l, &l)
                );
            }
            // Nothing sounds where the hit used to be.
            let (a, b) = (36_000 + 200, 36_000 + 2_000);
            let around = l[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let before = l[12_000 + 200..12_000 + 2_000]
                .iter()
                .fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(
                around < before * 0.5,
                "{mode:?}: {around} where the hit was"
            );
        }
    }

    #[test]
    fn a_part_renders_as_it_does_in_the_whole() {
        let at = [6_000usize, 30_000, 41_000];
        let x = clicks_at(&at, 60_000);
        let s = sine(300.0, 60_000);
        let x: Vec<f32> = x.iter().zip(&s).map(|(a, b)| a + b).collect();
        let m = WarpMap::new(&[(0.0, 0.0), (40_000.0, 30_000.0), (70_000.0, 60_000.0)]);
        let marks: Vec<f64> = at.iter().map(|&a| a as f64).collect();
        for mode in [Mode::Beats, Mode::Repitch] {
            let (whole, _) = render(&x, &x, &m, mode, 0, 70_000, &marks, 0.6);
            let (part, _) = render(&x, &x, &m, mode, 20_000, 50_000, &marks, 0.6);
            assert_eq!(&whole[20_000..50_000], &part[..], "{mode:?}");
        }
        for mode in [Mode::Tones, Mode::Complex] {
            let (whole, _) = render(&x, &x, &m, mode, 0, 70_000, &marks, 1.0);
            let (part, _) = render(&x, &x, &m, mode, 20_000, 50_000, &marks, 1.0);
            // Not sample for sample (each starts its windows afresh), but the same sound.
            let e = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>();
            let (ew, ep) = (e(&whole[25_000..45_000]), e(&part[5_000..25_000]));
            assert!((ew - ep).abs() < 0.1 * ew, "{mode:?}: {ew} {ep}");
        }
    }

    #[test]
    fn beats_cuts_a_slowed_piece_at_its_end_and_the_envelope_fades_it() {
        let at = [0usize, 24_000];
        let x = clicks_at(&at, 48_000);
        let held: Vec<f32> = vec![0.5; 48_000];
        let m = WarpMap::new(&[(0.0, 0.0), (96_000.0, 48_000.0)]); // half speed
        let (l, _) = render(&held, &held, &m, Mode::Beats, 0, 96_000, &[24_000.0], 1.0);
        assert!(
            (l[10_000] - 0.5).abs() < 1e-6,
            "the piece plays at its own speed"
        );
        assert_eq!(
            l[30_000], 0.0,
            "and stops at its end, before the next starts at 48000"
        );
        assert!((l[50_000] - 0.5).abs() < 0.01);
        let (f, _) = render(&held, &held, &m, Mode::Beats, 0, 96_000, &[24_000.0], 0.0);
        assert!(
            f[12_000] < 0.4 && f[12_000] > 0.3,
            "fading over its slot: {}",
            f[12_000]
        );
        let _ = x;
    }
}
