//! Warping, worked out ahead of playback (never on the audio thread): time-stretching that keeps
//! the pitch (WSOLA: overlap-add of windows from the source, each nudged to where it lines up best
//! with what came before), and finding a recording's tempo.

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
}
