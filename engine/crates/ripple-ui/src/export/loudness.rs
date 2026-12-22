//! An export's loudness (render.js targetSearch and normalize, desktop): a LUFS target drives a
//! look-ahead limiter after the master (the engine's own, `ripple_engine::master::Limiter`) and
//! keeps the true peak at or under -1 dBTP, a pass at a time until the loudness is within 0.3 LU
//! (at most [`PASSES`]); "Peak" scales the render to a peak of -0.3 dBFS. Measured as the master
//! meter measures (BS.1770 loudness, 4x true peak).

use ripple_bridge::Audio;
use ripple_engine::master::{Limiter, LimiterSettings, Loudness, TruePeak};

/// The most passes a LUFS target takes.
pub const PASSES: usize = 6;

/// What the dialog's Loudness asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// As mixed.
    None,
    /// Integrated loudness, LUFS, with the true peak at or under -1 dBTP.
    Lufs(f32),
    /// Peak at -0.3 dB (normalize).
    Peak,
}

/// What a render measures: integrated loudness (LUFS, -inf when too short or quiet), true and
/// sample peak (gains).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    pub lufs: f32,
    pub true_peak: f32,
    pub peak: f32,
}

pub fn measure(a: &Audio) -> Measure {
    let mut loud = Loudness::default();
    let mut tp = TruePeak::default();
    let mut peak = 0.0f32;
    for (l, r) in a.left.chunks(4096).zip(a.right.chunks(4096)) {
        loud.process(l, r);
        tp.process(l, r);
        for (x, y) in l.iter().zip(r) {
            peak = peak.max(x.abs()).max(y.abs());
        }
    }
    Measure {
        lufs: loud.integrated(),
        true_peak: tp.finish(),
        peak,
    }
}

fn db(g: f32) -> f32 {
    20.0 * g.max(1e-9).log10()
}

/// `a` through a limiter driven by `drive` dB under `ceiling` dB, its look-ahead taken off so
/// it lines up with the render.
fn limited(a: &Audio, drive: f32, ceiling: f32) -> Audio {
    let mut lim = Limiter::default();
    lim.set(&LimiterSettings {
        on: true,
        gain_db: drive,
        ceiling_db: ceiling,
        release_ms: 100.0,
    });
    let ahead = ripple_engine::master::LOOKAHEAD;
    let n = a.left.len();
    let mut left = Vec::with_capacity(n + ahead);
    let mut right = Vec::with_capacity(n + ahead);
    left.extend_from_slice(&a.left);
    right.extend_from_slice(&a.right);
    left.resize(n + ahead, 0.0);
    right.resize(n + ahead, 0.0);
    for (l, r) in left.chunks_mut(4096).zip(right.chunks_mut(4096)) {
        lim.process(l, r, true);
    }
    Audio {
        left: left[ahead..].to_vec(),
        right: right[ahead..].to_vec(),
    }
}

/// Brings `a` to `target`; what the result measures and the passes it took.
pub fn to_target(a: &mut Audio, target: Target) -> (Measure, usize) {
    match target {
        Target::None => (measure(a), 1),
        Target::Peak => {
            let m = measure(a);
            if m.peak > 0.0 {
                let g = 10f32.powf(-0.3 / 20.0) / m.peak;
                for x in a.left.iter_mut().chain(a.right.iter_mut()) {
                    *x *= g;
                }
            }
            (measure(a), 1)
        }
        Target::Lufs(lufs) => {
            let tp_ceiling = -1.0f32;
            let mut ceiling = tp_ceiling;
            let mut drive = 0.0f32;
            let mut passes = 0;
            loop {
                let out = limited(a, drive, ceiling);
                let m = measure(&out);
                passes += 1;
                let short = lufs - m.lufs;
                let over = db(m.true_peak) - tp_ceiling;
                let done =
                    !m.lufs.is_finite() || passes >= PASSES || (short.abs() < 0.3 && over <= 0.05);
                if done {
                    *a = out;
                    return (m, passes);
                }
                drive = (drive + short).clamp(-24.0, 24.0);
                if over > 0.05 {
                    ceiling -= over;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(amp: f32, secs: f32) -> Audio {
        let n = (48_000.0 * secs) as usize;
        let left: Vec<f32> = (0..n)
            .map(|i| amp * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
            .collect();
        Audio {
            right: left.clone(),
            left,
        }
    }

    #[test]
    fn a_lufs_target_lands_within_a_third_of_a_lu_under_the_true_peak() {
        let mut a = tone(0.05, 4.0);
        let (m, passes) = to_target(&mut a, Target::Lufs(-14.0));
        assert!((m.lufs + 14.0).abs() < 0.3, "{m:?} after {passes}");
        assert!(db(m.true_peak) <= -0.95, "{m:?}");
        assert_eq!(a.left.len(), 4 * 48_000);
    }

    #[test]
    fn peak_normalises_to_minus_point_three() {
        let mut a = tone(0.2, 1.0);
        let (m, _) = to_target(&mut a, Target::Peak);
        assert!((db(m.peak) + 0.3).abs() < 0.01, "{m:?}");
        let mut b = tone(0.2, 1.0);
        let (n, _) = to_target(&mut b, Target::None);
        assert!((n.peak - 0.2).abs() < 1e-3);
    }
}
