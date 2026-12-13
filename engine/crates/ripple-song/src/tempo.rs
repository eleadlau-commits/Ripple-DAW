//! The tempo map as core/lite.js has it (tempoOf, tempoMap, beatAt, timeAt): beats and seconds
//! both ways through steady stretches and ramps, and gridTime / gridSpan, which keep a clip's
//! place on the beat grid (to a millionth of a beat) instead of the millisecond, and barLength
//! (a new MIDI clip's length when none is given).

use crate::js::{clamp, finite, max, round, truthy};
use crate::json::{Obj, Value};

/// One stretch of tempo: from beat `b` at time `t` (s), `bpm`, changing by `k` bpm a beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seg {
    pub b: f64,
    pub t: f64,
    pub bpm: f64,
    pub k: f64,
}

/// A time signature from bar `bar` (0 is bar one), starting on beat `b`, `beats` quarter notes
/// a bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sig {
    pub bar: f64,
    pub b: f64,
    pub beats: f64,
}

/// A room's tempo map (lite.js tempoMapOf's `segs` and `sigs`).
#[derive(Clone, Debug, PartialEq)]
pub struct TempoMap {
    pub segs: Vec<Seg>,
    pub sigs: Vec<Sig>,
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
/// lite.js beats16.
fn beats16(b: f64) -> f64 {
    round(b * 16.0) / 16.0
}

const METER_UNITS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
/// lite.js meterUnit: 1, 2, 4, 8 or 16 (the nearest; none is 4).
fn meter_unit(u: Option<&Value>) -> f64 {
    let v = num(u, 4.0);
    // (NaN can't come from num, but `!(v > 0)` as the JS has it.)
    if v.is_nan() || v <= 0.0 {
        return 4.0;
    }
    METER_UNITS.iter().fold(4.0, |best, &x| {
        if (x / v).log2().abs() < (best / v).log2().abs() {
            x
        } else {
            best
        }
    })
}
/// lite.js meterBeats: 1 to 32.
fn meter_beats(b: Option<&Value>) -> f64 {
    clamp(round(num(b, 4.0)), 1.0, 32.0)
}
/// lite.js barQuarters of a tempo or a time signature.
fn bar_quarters(t: Option<&Value>) -> f64 {
    let g = |k: &str| t.and_then(|t| t.get(k));
    (meter_beats(g("beats")) * 4.0) / meter_unit(g("unit"))
}

/// lite.js rampSeconds: seconds `x` beats last from `bpm`, changing by `k` bpm a beat.
pub fn ramp_seconds(bpm: f64, k: f64, x: f64) -> f64 {
    if k.abs() < 1e-12 {
        return (x * 60.0) / bpm;
    }
    (60.0 / k) * crate::fdlibm::log1p(max(1e-6 / bpm - 1.0, (k * x) / bpm))
}
/// lite.js rampBeats: beats in `sec` seconds from `bpm`, changing by `k` bpm a beat.
pub fn ramp_beats(bpm: f64, k: f64, sec: f64) -> f64 {
    if k.abs() < 1e-12 {
        return (sec * bpm) / 60.0;
    }
    (bpm / k) * crate::fdlibm::expm1((k * sec) / 60.0)
}

impl TempoMap {
    /// lite.js tempoMapOf(room) (tempoOf, then tempoMap).
    pub fn of_room(room: &Obj) -> TempoMap {
        let tempo = room.get("tempo").filter(|t| truthy(Some(t)));
        let g = |k: &str| tempo.and_then(|t| t.get(k));
        let bpm = clamp(num(g("bpm"), 120.0), 20.0, 999.0);
        let start = max(0.0, num(g("startOffset"), 0.0));
        let mut points: Vec<(f64, f64, bool)> = match g("points") {
            Some(Value::Arr(a)) => a
                .iter()
                .map(|p| {
                    (
                        beats16(num(p.get("b"), 0.0)),
                        clamp(num(p.get("bpm"), 120.0), 20.0, 999.0),
                        truthy(p.get("ramp")),
                    )
                })
                .filter(|p| p.0 > 0.0)
                .collect(),
            _ => Vec::new(),
        };
        points.sort_by(|a, b| {
            (a.0 - b.0)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // Of points on the same beat, the last.
        let points: Vec<(f64, f64, bool)> = points
            .iter()
            .enumerate()
            .filter(|(i, p)| *i + 1 == points.len() || points[i + 1].0 != p.0)
            .map(|(_, p)| *p)
            .collect();
        let ramp = truthy(g("ramp")) && !points.is_empty();
        let mut pts = vec![(0.0, bpm, ramp)];
        pts.extend(points);
        let mut segs = Vec::with_capacity(pts.len());
        let mut t = start;
        for (i, p) in pts.iter().enumerate() {
            let next = pts.get(i + 1);
            let k = match next {
                Some(n) if p.2 => (n.1 - p.1) / (n.0 - p.0),
                _ => 0.0,
            };
            segs.push(Seg {
                b: p.0,
                t,
                bpm: p.1,
                k,
            });
            if let Some(n) = next {
                t += ramp_seconds(p.1, k, n.0 - p.0);
            }
        }
        // Time signatures from a bar on (tempoOf's sigs, then tempoMap's).
        let mut ms: Vec<(f64, &Value)> = match g("sigs") {
            Some(Value::Arr(a)) => a
                .iter()
                .map(|m| (round(num(m.get("bar"), 0.0)), m))
                .filter(|m| m.0 >= 2.0)
                .collect(),
            _ => Vec::new(),
        };
        ms.sort_by(|a, b| {
            (a.0 - b.0)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut sigs = vec![Sig {
            bar: 0.0,
            b: 0.0,
            beats: bar_quarters(tempo),
        }];
        for (i, m) in ms.iter().enumerate() {
            if i + 1 < ms.len() && ms[i + 1].0 == m.0 {
                continue;
            }
            let last = sigs[sigs.len() - 1];
            let bar = m.0 - 1.0;
            if bar <= last.bar {
                continue;
            }
            sigs.push(Sig {
                bar,
                b: last.b + (bar - last.bar) * last.beats,
                beats: bar_quarters(Some(m.1)),
            });
        }
        TempoMap { segs, sigs }
    }

    /// lite.js barLength: seconds the bar at time t lasts.
    pub fn bar_length(&self, t: f64) -> f64 {
        let b = self.beat_at(t);
        let (mut lo, mut hi) = (0usize, self.sigs.len() - 1);
        while lo < hi {
            let m = (lo + hi + 1) >> 1;
            if self.sigs[m].b <= b {
                lo = m;
            } else {
                hi = m - 1;
            }
        }
        let m = self.sigs[lo];
        let n = ((b - m.b) / m.beats + 1e-9).floor();
        let b0 = m.b + n * m.beats;
        self.time_at(b0 + m.beats) - self.time_at(b0)
    }

    /// lite.js segAt: the last stretch whose `key` is at or before `v`.
    fn seg_at(&self, key: impl Fn(&Seg) -> f64, v: f64) -> Seg {
        let (mut lo, mut hi) = (0usize, self.segs.len() - 1);
        while lo < hi {
            let m = (lo + hi + 1) >> 1;
            if key(&self.segs[m]) <= v {
                lo = m;
            } else {
                hi = m - 1;
            }
        }
        self.segs[lo]
    }

    /// lite.js beatAt: the beat at time t (s).
    pub fn beat_at(&self, t: f64) -> f64 {
        let s = self.seg_at(|s| s.t, t);
        let sec = t - s.t;
        s.b + ramp_beats(s.bpm, if sec < 0.0 { 0.0 } else { s.k }, sec)
    }

    /// lite.js timeAt: the time (s) beat b falls on.
    pub fn time_at(&self, b: f64) -> f64 {
        let s = self.seg_at(|s| s.b, b);
        let x = b - s.b;
        s.t + ramp_seconds(s.bpm, if x < 0.0 { 0.0 } else { s.k }, x)
    }

    /// lite.js gridTime: a time (s) kept on the beat grid, to a millionth of a beat.
    pub fn grid_time(&self, t: Option<&Value>) -> f64 {
        self.grid(num(t, 0.0))
    }

    fn grid(&self, t: f64) -> f64 {
        let b = round(self.beat_at(max(0.0, t)) * 1e6) / 1e6;
        max(0.0, self.time_at(b))
    }

    /// lite.js gridSpan: (at, len) with both ends on the beat grid.
    pub fn grid_span(&self, at: Option<&Value>, len: Option<&Value>) -> (f64, f64) {
        let a = self.grid_time(at);
        (a, self.grid(num(at, 0.0) + num(len, 0.0)) - a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn steady_grid() {
        let m = TempoMap::of_room(parse(r#"{"tempo":{"bpm":124}}"#).unwrap().as_obj().unwrap());
        // A bar line comes back as exactly that bar's time.
        let bar = 4.0 * 60.0 / 124.0;
        assert_eq!(m.grid(bar * 32.0), m.time_at(128.0));
        assert!((m.grid(9.914660891517997) - 9.914660891517997).abs() < 1e-6);
        assert_eq!(m.grid(-3.0), 0.0);
    }

    #[test]
    fn ramps_both_ways() {
        let m = TempoMap::of_room(
            parse(r#"{"tempo":{"bpm":100,"ramp":true,"startOffset":0.5,"points":[{"b":8,"bpm":140,"ramp":true},{"b":16,"bpm":90},{"b":16,"bpm":80}]}}"#)
                .unwrap().as_obj().unwrap(),
        );
        assert_eq!(m.segs.len(), 3);
        assert_eq!(m.segs[2].bpm, 80.0);
        for b in [0.0, 3.3, 8.0, 12.5, 20.0] {
            assert!((m.beat_at(m.time_at(b)) - b).abs() < 1e-9);
        }
        assert_eq!(m.time_at(0.0), 0.5);
    }

    #[test]
    fn bars_with_signatures() {
        let m = TempoMap::of_room(
            parse(r#"{"tempo":{"bpm":120,"beats":3,"sigs":[{"bar":3,"beats":7,"unit":8},{"bar":1,"beats":5}]}}"#)
                .unwrap().as_obj().unwrap(),
        );
        assert_eq!(m.sigs.len(), 2);
        assert_eq!(m.bar_length(0.1), 1.5);
        assert_eq!(m.bar_length(3.2), 1.75);
        assert_eq!(TempoMap::of_room(&Obj::new()).bar_length(5.0), 2.0);
    }
}
