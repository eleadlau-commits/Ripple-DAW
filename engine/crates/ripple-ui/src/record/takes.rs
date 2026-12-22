//! Audio takes as they land (the page's takes.js, song.js addRecordings): loop recording's
//! passes, a Session slot's passes, a stretch cut from the engine's recordings. Plain
//! arithmetic, tested.

use ripple_bridge::Take;

/// Frames a pass may start before the loop (the interface's latency, a second at most).
const LATENCY_MOST: u64 = 48_000;
/// A pass with less sound than this (stopped just after a wrap) is let go.
pub const SHORTEST: u64 = 4_800;

/// A track's loop recording's passes: one take each, the loop's length, from `at` (frames).
#[derive(Clone, Debug, PartialEq)]
pub struct PassGroup {
    pub lane: usize,
    pub at: u64,
    pub takes: Vec<(Vec<f32>, Vec<f32>)>,
}

/// takes.js splitPasses: the engine's recordings (in order per track) with the loop on from
/// `start` to `end` (frames): a track that recorded two passes or more becomes a group, a take
/// a pass; everything else (and audio before the loop) stays plain.
pub fn split_passes(recs: Vec<Take>, start: u64, end: u64) -> (Vec<PassGroup>, Vec<Take>) {
    let (s, e) = (start as i64, end as i64);
    let len = (e - s).max(0);
    let mut plain = Vec::new();
    let mut groups = Vec::new();
    // By track, in the order they came.
    let mut by: Vec<(usize, Vec<Take>)> = Vec::new();
    for r in recs {
        match by.iter_mut().find(|(l, _)| *l == r.lane) {
            Some((_, v)) => v.push(r),
            None => by.push((r.lane, vec![r])),
        }
    }
    for (lane, list) in by {
        let n0 = list[0].audio.left.len() as i64;
        let passes = len > 0
            && list.len() > 1
            && list[1..].iter().all(|r| {
                let st = r.start as i64;
                st <= s
                    && st >= s - LATENCY_MOST as i64
                    && r.audio.left.len() as i64 <= len + LATENCY_MOST as i64
            })
            && list[0].start as i64 + n0 <= e + 1
            && list[0].start as i64 + n0 > s;
        if !passes {
            plain.extend(list);
            continue;
        }
        let l = len as usize;
        let mut takes: Vec<(Vec<f32>, Vec<f32>, u64)> = list
            .iter()
            .map(|_| (vec![0.0; l], vec![0.0; l], 0))
            .collect();
        let put = |takes: &mut Vec<(Vec<f32>, Vec<f32>, u64)>,
                   p: usize,
                   at: i64,
                   r: &Take,
                   from: usize,
                   to: usize| {
            let n = (to as i64 - from as i64).min(len - at);
            if n <= 0 || at < 0 {
                return;
            }
            let (n, at) = (n as usize, at as usize);
            let right = if r.audio.right.len() >= to {
                &r.audio.right
            } else {
                &r.audio.left
            };
            takes[p].0[at..at + n].copy_from_slice(&r.audio.left[from..from + n]);
            takes[p].1[at..at + n].copy_from_slice(&right[from..from + n]);
            takes[p].2 += n as u64;
        };
        for (k, r) in list.iter().enumerate() {
            let n = r.audio.left.len();
            // Frames before the loop's start.
            let before = (s - r.start as i64).clamp(0, n as i64) as usize;
            if k == 0 && before > 0 {
                // Recording began before the loop: that part stays a clip of its own (unless
                // it is only the latency's worth from before the first pass).
                if before as u64 >= SHORTEST {
                    plain.push(Take {
                        lane,
                        start: r.start,
                        audio: ripple_bridge::Audio {
                            left: r.audio.left[..before].to_vec(),
                            right: r
                                .audio
                                .right
                                .get(..before)
                                .unwrap_or(&r.audio.left[..before])
                                .to_vec(),
                        },
                    });
                }
            } else if before > 0 {
                // The latency's worth after a wrap was played before it: the end of the last
                // pass.
                put(&mut takes, k - 1, len - before as i64, r, 0, before);
            }
            put(&mut takes, k, (r.start as i64 - s).max(0), r, before, n);
        }
        let kept: Vec<(Vec<f32>, Vec<f32>)> = takes
            .into_iter()
            .filter(|t| t.2 >= SHORTEST)
            .map(|(l, r, _)| (l, r))
            .collect();
        match kept.len() {
            0 => {}
            1 => {
                let (left, right) = kept.into_iter().next().unwrap_or_default();
                plain.push(Take {
                    lane,
                    start,
                    audio: ripple_bridge::Audio { left, right },
                });
            }
            _ => groups.push(PassGroup {
                lane,
                at: start,
                takes: kept,
            }),
        }
    }
    (groups, plain)
}

/// A slot recording's pass: frames `from` to `to`, whole or cut short by stopping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    pub from: u64,
    pub to: u64,
    pub full: bool,
}

/// takes.js slotPasses: the passes of a slot recording from `at` to `end`, `len` frames each;
/// the last, cut short, kept when it holds `shortest` frames or more.
pub fn slot_passes(at: u64, end: u64, len: u64, shortest: u64) -> Vec<Pass> {
    let mut out = Vec::new();
    if len == 0 || end <= at {
        return out;
    }
    let mut from = at;
    while from < end {
        let to = (from + len).min(end);
        let full = to - from + 1 >= len;
        if full || to - from >= shortest {
            out.push(Pass {
                from,
                to: from + len,
                full,
            });
        }
        from += len;
    }
    out
}

/// takes.js playedPass: the pass a slot plays once landed: the last full one, or the last.
pub fn played_pass(passes: &[Pass]) -> usize {
    passes
        .iter()
        .rposition(|p| p.full)
        .unwrap_or(passes.len().saturating_sub(1))
}

/// session.js cutTakes: track `lane`'s audio from frame `from` to `to`, out of the engine's
/// recordings (a long recording may come in several), silence where none.
pub fn cut_takes(recs: &[Take], lane: usize, from: u64, to: u64) -> (Vec<f32>, Vec<f32>) {
    let n = to.saturating_sub(from) as usize;
    let mut left = vec![0.0; n];
    let mut right = vec![0.0; n];
    for r in recs.iter().filter(|r| r.lane == lane) {
        let len = r.audio.left.len() as u64;
        let a = r.start.max(from);
        let b = (r.start + len).min(to);
        if b <= a {
            continue;
        }
        let (src, dst, k) = (
            (a - r.start) as usize,
            (a - from) as usize,
            (b - a) as usize,
        );
        left[dst..dst + k].copy_from_slice(&r.audio.left[src..src + k]);
        let rr = if r.audio.right.len() as u64 >= len {
            &r.audio.right
        } else {
            &r.audio.left
        };
        right[dst..dst + k].copy_from_slice(&rr[src..src + k]);
    }
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_bridge::Audio;

    fn take(lane: usize, start: u64, n: usize, v: f32) -> Take {
        Take {
            lane,
            start,
            audio: Audio {
                left: vec![v; n],
                right: vec![v; n],
            },
        }
    }

    #[test]
    fn one_recording_without_wraps_stays_plain() {
        let (g, p) = split_passes(vec![take(0, 48_000, 96_000, 0.5)], 48_000, 192_000);
        assert!(g.is_empty());
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].start, 48_000);
    }

    #[test]
    fn three_passes_over_a_loop_are_three_takes() {
        let (s, e) = (48_000u64, 144_000u64);
        let len = (e - s) as usize;
        // The first from the loop's start, the next two a little before it (latency).
        let recs = vec![
            take(1, s, len, 0.1),
            take(1, s - 100, len, 0.2),
            take(1, s - 100, len / 2, 0.3),
        ];
        let (g, p) = split_passes(recs, s, e);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(g.len(), 1);
        let g = &g[0];
        assert_eq!((g.lane, g.at), (1, s));
        assert_eq!(g.takes.len(), 3);
        assert!(g.takes.iter().all(|t| t.0.len() == len));
        // The latency's worth of the second went to the end of the first.
        assert_eq!(g.takes[0].0[len - 1], 0.2);
        assert_eq!(g.takes[1].0[0], 0.2);
        assert_eq!(g.takes[2].0[len / 2], 0.0);
    }

    #[test]
    fn audio_before_the_loop_stays_its_own_clip() {
        let (s, e) = (96_000u64, 192_000u64);
        let len = (e - s) as usize;
        let recs = vec![take(0, 0, 96_000 + len, 0.1), take(0, s, len, 0.2)];
        let (g, p) = split_passes(recs, s, e);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].takes.len(), 2);
        assert_eq!(p.len(), 1);
        assert_eq!((p[0].start, p[0].audio.left.len()), (0, 96_000));
    }

    #[test]
    fn slot_passes_and_the_one_that_plays() {
        let ps = slot_passes(0, 250, 100, 30);
        assert_eq!(ps.len(), 3);
        assert!(ps[0].full && ps[1].full && !ps[2].full);
        assert_eq!(played_pass(&ps), 1);
        assert_eq!(slot_passes(0, 210, 100, 30).len(), 2);
        assert!(slot_passes(0, 0, 100, 30).is_empty());
    }

    #[test]
    fn cut_takes_fills_silence_where_none() {
        let recs = vec![take(0, 100, 50, 1.0), take(1, 0, 500, 2.0)];
        let (l, r) = cut_takes(&recs, 0, 80, 200);
        assert_eq!(l.len(), 120);
        assert_eq!(l[0], 0.0);
        assert_eq!(l[20], 1.0);
        assert_eq!(r[69], 1.0);
        assert_eq!(l[70], 0.0);
    }
}
