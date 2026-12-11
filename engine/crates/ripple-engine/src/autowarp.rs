//! Auto-warp for long recordings: warp markers on the beats a played (not quantised) recording
//! actually has, so it follows the song's tempo even where the players drifted, as Ableton's
//! auto-warp of long samples does. Worked out off the audio thread (the warp worker).
//!
//! The beats are tracked by dynamic programming over an onset strength envelope (D. P. W.
//! Ellis, "Beat Tracking by Dynamic Programming", Journal of New Music Research 36(1), 2007):
//! each onset frame's best score is its own onset strength plus the best score of an earlier
//! beat, less a penalty for how far the gap is from the tempo's period (log-squared), and the
//! beats are read back from the best last one. The tempo is [`crate::stretch::detect_tempo`]'s
//! (or the one given). A marker goes on every bar's first beat, moved onto the hit there if
//! there is one close by.

/// Hop of the onset envelope, frames (5.3 ms).
const HOP: usize = 256;
/// Recordings shorter than this (seconds) get no markers: a loop warps by its tempo alone.
pub const LONG: f64 = 30.0;
/// How strongly the gap between beats is held to the tempo (Ellis's "tightness").
const TIGHT: f32 = 400.0;

/// The onset strength envelope: the rises in log energy of the first difference (mostly above
/// the bass), one value a [`HOP`], normalised to unit standard deviation.
pub fn onsets(left: &[f32], right: &[f32]) -> Vec<f32> {
    let len = left.len().min(right.len());
    let hops = len / HOP;
    let mut energy = Vec::with_capacity(hops);
    let mut last = 0.0f32;
    for h in 0..hops {
        let mut e = 0.0f32;
        for i in h * HOP..(h + 1) * HOP {
            let x = left[i] + right[i];
            let d = x - last;
            last = x;
            e += d * d;
        }
        energy.push((e / HOP as f32 + 1e-10).ln());
    }
    let mut on: Vec<f32> = (0..hops)
        .map(|i| {
            if i == 0 {
                0.0
            } else {
                (energy[i] - energy[i - 1]).max(0.0)
            }
        })
        .collect();
    let n = on.len().max(1) as f32;
    let mean = on.iter().sum::<f32>() / n;
    let sd = (on.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / n).sqrt();
    if sd > 1e-9 {
        for x in &mut on {
            *x /= sd;
        }
    }
    on
}

/// The beats in an onset envelope at `period` (onset frames a beat), as onset frame indices in
/// order: Ellis's dynamic programme.
pub fn track(on: &[f32], period: f32) -> Vec<usize> {
    let n = on.len();
    if n == 0 || period < 2.0 {
        return Vec::new();
    }
    let mut score = vec![0.0f32; n];
    let mut back = vec![usize::MAX; n];
    let lo = (period * 0.5).round() as usize;
    let hi = (period * 2.0).round() as usize;
    for i in 0..n {
        let mut best = 0.0f32;
        let mut from = usize::MAX;
        if i >= lo {
            let first = i.saturating_sub(hi);
            for (j, &sj) in score.iter().enumerate().take(i - lo + 1).skip(first) {
                let gap = (i - j) as f32 / period;
                let s = sj - TIGHT * gap.ln().powi(2) / 100.0;
                if from == usize::MAX || s > best {
                    best = s;
                    from = j;
                }
            }
        }
        score[i] = on[i] + best.max(0.0);
        back[i] = if best > 0.0 { from } else { usize::MAX };
    }
    // The best beat in the last period, then back.
    let tail = n.saturating_sub(period.ceil() as usize);
    let mut i = (tail..n)
        .max_by(|&a, &b| score[a].total_cmp(&score[b]))
        .unwrap_or(n - 1);
    let mut beats = vec![i];
    while back[i] != usize::MAX {
        i = back[i];
        beats.push(i);
    }
    beats.reverse();
    beats
}

/// Warp markers for a long recording: (second of the recording, beat from its start) on the
/// first beat of every bar of `beats_per_bar`, the first counted from the recording's start at
/// `bpm` (so the stretch before it plays at that tempo). Each is moved onto a hit within 25 ms
/// (`hits`, frames) when there is one. Empty for a short recording or one with no clear beat.
pub fn markers(
    left: &[f32],
    right: &[f32],
    bpm: Option<f32>,
    beats_per_bar: usize,
    hits: &[u32],
) -> Vec<(f64, f64)> {
    let rate = crate::SAMPLE_RATE as f64;
    let len = left.len().min(right.len());
    if (len as f64) < LONG * rate {
        return Vec::new();
    }
    let Some(bpm) = bpm.or_else(|| crate::stretch::detect_tempo(left, right, crate::SAMPLE_RATE))
    else {
        return Vec::new();
    };
    let fps = rate / HOP as f64;
    let period = (60.0 * fps / bpm as f64) as f32;
    let on = onsets(left, right);
    let beats = track(&on, period);
    if beats.len() < 2 * beats_per_bar {
        return Vec::new();
    }
    let near = (0.025 * rate) as i64;
    let snap = |f: i64| -> i64 {
        let i = hits.partition_point(|&h| (h as i64) < f);
        [i.checked_sub(1), Some(i)]
            .into_iter()
            .flatten()
            .filter_map(|j| hits.get(j).map(|&h| h as i64))
            .filter(|h| (h - f).abs() <= near)
            .min_by_key(|h| (h - f).abs())
            .unwrap_or(f)
    };
    let first = beats[0] as f64 * HOP as f64 / rate;
    let b0 = first * bpm as f64 / 60.0;
    let bar = beats_per_bar.max(1);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (k, &i) in beats.iter().enumerate().step_by(bar) {
        // The onset frame stands for the hop that rose; the hit itself is in or just before it.
        let f = snap((i * HOP) as i64).max(0);
        let s = f as f64 / rate;
        let b = b0 + k as f64;
        if out.last().is_none_or(|&(ls, lb)| s > ls && b > lb) {
            out.push(((s * 1e5).round() / 1e5, (b * 1e5).round() / 1e5));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A click on every beat of a tempo that drifts from `a` to `b` bpm over `seconds`, and the
    /// frames of the clicks.
    fn drifting(a: f64, b: f64, seconds: f64) -> (Vec<f32>, Vec<u32>) {
        let n = (seconds * 48_000.0) as usize;
        let mut x = vec![0.0f32; n];
        let mut at = Vec::new();
        let mut t = 0.5f64;
        let mut seed = 1u32;
        while t < seconds - 0.1 {
            let f = (t * 48_000.0) as usize;
            at.push(f as u32);
            for j in 0..400.min(n - f) {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                x[f + j] += noise * 0.8 * (-(j as f32) / 80.0).exp();
            }
            let bpm = a + (b - a) * t / seconds;
            t += 60.0 / bpm;
        }
        (x, at)
    }

    #[test]
    fn markers_follow_a_drifting_beat_bar_by_bar() {
        let (x, clicks) = drifting(114.0, 126.0, 40.0);
        let m = markers(&x, &x, Some(120.0), 4, &clicks);
        assert!(m.len() >= 15, "a marker a bar: {}", m.len());
        // Each marker sits on a click, and they are 4 beats apart.
        for w in m.windows(2) {
            assert!((w[1].1 - w[0].1 - 4.0).abs() < 1e-6);
        }
        for &(s, _) in &m {
            let f = (s * 48_000.0) as i64;
            let d = clicks.iter().map(|&c| (c as i64 - f).abs()).min().unwrap();
            assert!(d <= 2, "on a click: {s} s is {d} frames off");
        }
        // The bars get shorter as the tempo rises: the markers follow it.
        let first = m[1].0 - m[0].0;
        let last = m[m.len() - 1].0 - m[m.len() - 2].0;
        assert!(first > last * 1.05, "bars {first} s then {last} s");
    }

    #[test]
    fn short_or_beatless_recordings_get_none() {
        let (x, clicks) = drifting(120.0, 120.0, 20.0);
        assert!(markers(&x, &x, Some(120.0), 4, &clicks).is_empty());
        let tone: Vec<f32> = (0..48_000 * 40)
            .map(|i| (i as f32 * 0.05).sin() * 0.3)
            .collect();
        assert!(markers(&tone, &tone, None, 4, &[]).is_empty());
    }

    #[test]
    fn beats_are_tracked_at_their_period() {
        let mut on = vec![0.0f32; 1000];
        for i in (7..1000).step_by(50) {
            on[i] = 3.0;
        }
        let b = track(&on, 50.0);
        assert_eq!(b.first(), Some(&7));
        assert!(b.windows(2).all(|w| w[1] - w[0] == 50));
    }
}
