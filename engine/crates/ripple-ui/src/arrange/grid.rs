//! Bars and beats on the timeline, from ripple-song's tempo map (tempo changes, ramps and time
//! signatures): the ruler's lines and numbers, snapping, and the position readout. The page's
//! rules (app/web/lite/view.js gridUnit, gridLines, snap; core/lite.js barAt, barBeatOf), in
//! plain numbers so they are tested without a screen.

use ripple_song::tempo::TempoMap;
use ripple_song::time::tempo_of;
use ripple_song::Value;

/// The closest two grid lines are drawn (and snapped to), in points: view.js's default.
pub const GRID_PX: f64 = 14.0;
/// At most this many lines in one call (view.js's cap).
const MAX_LINES: usize = 4000;

/// The song's meter: the tempo map, and each time signature's note value (the map keeps only
/// how many quarter notes a bar lasts).
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    pub map: TempoMap,
    /// The note value of each of `map.sigs` (4: quarters, 8: eighths...).
    units: Vec<f64>,
}

/// One bar (lite.js barAt).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// Counted from 0 (bar one is 0).
    pub bar: f64,
    /// Its first beat (quarter notes from the song's start).
    pub b0: f64,
    /// How many quarter notes it lasts.
    pub beats: f64,
    /// Its time signature's note value.
    pub unit: f64,
}

impl Bar {
    /// Its time signature's upper number (7 in 7/8).
    pub fn count(&self) -> f64 {
        (self.beats * self.unit / 4.0).round()
    }
}

/// The grid's step at a zoom: a fraction or a number of beats (in quarter notes), or bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Beats(f64),
    Bars(f64),
}

/// One grid line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// Seconds.
    pub t: f64,
    /// A bar's first beat.
    pub bar: bool,
    /// The bar's number, from 1.
    pub n: usize,
}

impl Meter {
    /// The meter of a song's room (its `tempo` read as tempoOf reads it).
    pub fn of_room(room: &Value) -> Meter {
        let map = match room.as_obj() {
            Some(o) => TempoMap::of_room(o),
            None => TempoMap::of_room(&Default::default()),
        };
        let tempo = tempo_of(room.get("tempo"));
        let unit_of = |v: Option<&Value>| v.and_then(Value::as_f64).unwrap_or(4.0);
        let first = unit_of(tempo.get("unit"));
        let saved: Vec<(f64, f64)> = match tempo.get("sigs") {
            Some(Value::Arr(a)) => a
                .iter()
                .filter_map(|s| Some((s.get("bar")?.as_f64()?, unit_of(s.get("unit")))))
                .collect(),
            _ => Vec::new(),
        };
        // The map's signatures are tempoOf's (bar counted from 1 there, from 0 in the map).
        let units = map
            .sigs
            .iter()
            .enumerate()
            .map(|(i, s)| {
                if i == 0 {
                    return first;
                }
                saved
                    .iter()
                    .find(|(bar, _)| *bar == s.bar + 1.0)
                    .map_or(4.0, |x| x.1)
            })
            .collect();
        Meter { map, units }
    }

    /// The signature in force at beat `b` (its index in `map.sigs`).
    fn sig_at(&self, b: f64) -> usize {
        let sigs = &self.map.sigs;
        let (mut lo, mut hi) = (0usize, sigs.len() - 1);
        while lo < hi {
            let m = (lo + hi + 1) >> 1;
            if sigs[m].b <= b {
                lo = m;
            } else {
                hi = m - 1;
            }
        }
        lo
    }

    /// lite.js barAt: the bar holding beat `b`.
    pub fn bar_at(&self, b: f64) -> Bar {
        let i = self.sig_at(b);
        let s = self.map.sigs[i];
        let n = ((b - s.b) / s.beats + 1e-9).floor().max(0.0);
        Bar {
            bar: s.bar + n,
            b0: s.b + n * s.beats,
            beats: s.beats,
            unit: self.units[i],
        }
    }

    /// lite.js barBeatOf: the first beat of bar `bar` (from 0).
    pub fn bar_beat(&self, bar: f64) -> f64 {
        let sigs = &self.map.sigs;
        let i = sigs.iter().rposition(|s| s.bar <= bar).unwrap_or(0);
        let s = sigs[i];
        s.b + (bar - s.bar) * s.beats
    }

    /// Seconds a quarter note lasts at time `t` (where the tempo ramps, the one starting there).
    pub fn beat_len(&self, t: f64) -> f64 {
        let b = self.map.beat_at(t.max(0.0));
        self.map.time_at(b + 1.0) - self.map.time_at(b)
    }

    /// Seconds the bar at `t` lasts.
    pub fn bar_len(&self, t: f64) -> f64 {
        self.map.bar_length(t.max(0.0))
    }

    /// view.js gridUnit: the step at `pps` points a second around time `t`, never closer than
    /// `min_px`: the meter's beat halved while lines stay apart (down to a sixteenth of it), or
    /// bars, doubled until they are apart.
    pub fn unit(&self, pps: f64, t: f64, min_px: f64) -> Unit {
        let t = t.max(0.0);
        let bar = self.bar_at(self.map.beat_at(t));
        let q = 4.0 / bar.unit;
        let beat = self.beat_len(t) * q;
        if beat * pps >= min_px {
            let mut step = 1.0;
            while (step / 2.0) * beat * pps >= min_px * 2.0 && step > 1.0 / 16.0 {
                step /= 2.0;
            }
            return Unit::Beats(step * q);
        }
        let len = self.bar_len(t);
        let mut bars = 1.0;
        while bars * len * pps < min_px && bars < 1e6 {
            bars *= 2.0;
        }
        Unit::Bars(bars)
    }

    /// view.js gridLines: the lines from `t0` to `t1` (seconds) at this zoom, bar by bar (each
    /// counted from its first beat, so a 7/8 bar's eighths start on its downbeat).
    pub fn lines(&self, t0: f64, t1: f64, pps: f64, min_px: f64) -> Vec<Line> {
        let mut out = Vec::new();
        self.lines_into(t0, t1, pps, min_px, &mut out);
        out
    }

    /// [`Meter::lines`] into `out` (cleared first), so a frame reuses one list.
    pub fn lines_into(&self, t0: f64, t1: f64, pps: f64, min_px: f64, out: &mut Vec<Line>) {
        out.clear();
        if t1 < t0 || pps <= 0.0 {
            return;
        }
        let map = &self.map;
        let b1 = map.beat_at(t1.max(0.0));
        match self.unit(pps, t0, min_px) {
            Unit::Beats(step) => {
                let b0 = map.beat_at(t0.max(0.0));
                let mut bar = self.bar_at(b0);
                let lo = bar.b0 + ((b0 - bar.b0) / step + 1e-9).floor() * step - 1e-9;
                while bar.b0 <= b1 && out.len() < MAX_LINES {
                    let mut b = bar.b0;
                    while b < bar.b0 + bar.beats - 1e-9 && b <= b1 && out.len() < MAX_LINES {
                        if b >= lo {
                            let t = map.time_at(b);
                            if t >= 0.0 {
                                out.push(Line {
                                    t,
                                    bar: b == bar.b0,
                                    n: bar.bar as usize + 1,
                                });
                            }
                        }
                        b += step;
                    }
                    bar = self.bar_at(bar.b0 + bar.beats + 1e-9);
                }
            }
            Unit::Bars(n) => {
                let first = self.bar_at(map.beat_at(t0.max(0.0))).bar;
                let mut bar = (first / n).floor() * n;
                while out.len() < MAX_LINES {
                    let b = self.bar_beat(bar);
                    if b > b1 {
                        break;
                    }
                    let t = map.time_at(b);
                    if t >= 0.0 {
                        out.push(Line {
                            t,
                            bar: true,
                            n: bar as usize + 1,
                        });
                    }
                    bar += n;
                }
            }
        }
    }

    /// Snaps `t` to the nearest grid line at this zoom (view.js snap), never before the start.
    pub fn snap(&self, t: f64, pps: f64, min_px: f64) -> f64 {
        let map = &self.map;
        let t = t.max(0.0);
        let b = map.beat_at(t);
        let snapped = match self.unit(pps, t, min_px) {
            Unit::Beats(step) => {
                let bar = self.bar_at(b);
                let k = ((b - bar.b0) / step).round();
                (bar.b0 + k * step).min(bar.b0 + bar.beats)
            }
            Unit::Bars(n) => {
                let bar = self.bar_at(b);
                let lo = (bar.bar / n).floor() * n;
                let (a, z) = (self.bar_beat(lo), self.bar_beat(lo + n));
                if b - a <= z - b {
                    a
                } else {
                    z
                }
            }
        };
        map.time_at(snapped).max(0.0)
    }

    /// A position as bars, beats and sixteenths, each from 1 (`3.2.1`), Live's readout: the
    /// meter's beats (eighths in 7/8).
    pub fn position(&self, t: f64) -> String {
        let b = self.map.beat_at(t.max(0.0)) + 1e-9;
        let bar = self.bar_at(b);
        let q = 4.0 / bar.unit;
        let into = (b - bar.b0).max(0.0);
        let beat = (into / q).floor();
        let six = ((into - beat * q) / 0.25).floor();
        format!(
            "{}.{}.{}",
            bar.bar as i64 + 1,
            beat as i64 + 1,
            six as i64 + 1
        )
    }

    /// The bars where the time signature changes after the first, with where they start (s):
    /// `(t, upper, lower)`.
    pub fn sig_changes(&self) -> Vec<(f64, f64, f64)> {
        self.map
            .sigs
            .iter()
            .zip(&self.units)
            .skip(1)
            .map(|(s, u)| (self.map.time_at(s.b), (s.beats * u / 4.0).round(), *u))
            .collect()
    }

    /// The grid step at `t` in seconds (the page's gridStep: Draw Mode's cells, a shape's
    /// period).
    pub fn grid_seconds(&self, t: f64, pps: f64, min_px: f64) -> f64 {
        match self.unit(pps, t, min_px) {
            Unit::Beats(step) => {
                let b = self.map.beat_at(t.max(0.0));
                self.map.time_at(b + step) - self.map.time_at(b)
            }
            Unit::Bars(n) => self.bar_len(t) * n,
        }
    }

    /// The next grid line from `t` towards `dir` (±1), seconds (automation.js gridMove): the
    /// grid at this zoom, or `bar` (Shift) a bar. A time on a line goes to the next; one between
    /// lines to the nearer line that way. Never before 0.
    pub fn grid_move(&self, t: f64, dir: f64, pps: f64, min_px: f64, bar: bool) -> f64 {
        let map = &self.map;
        let b = map.beat_at(t.max(0.0));
        let unit = if bar {
            Unit::Bars(1.0)
        } else {
            self.unit(pps, t, min_px)
        };
        let nb = match unit {
            Unit::Bars(n) => {
                let ub = n.round().max(1.0);
                let here = self.bar_at(b + 1e-9).bar;
                let lo = (here / ub).floor() * ub;
                if dir > 0.0 {
                    self.bar_beat(lo + ub)
                } else if b > self.bar_beat(lo) + 1e-6 {
                    self.bar_beat(lo)
                } else {
                    self.bar_beat(lo - ub)
                }
            }
            Unit::Beats(step) => {
                let step = if step > 0.0 { step } else { 1.0 };
                let here = self.bar_at(b + 1e-9);
                let k = (b - here.b0) / step;
                if dir > 0.0 {
                    (here.b0 + here.beats).min(here.b0 + ((k + 1e-6).floor() + 1.0) * step)
                } else if k > 1e-6 {
                    here.b0 + ((k - 1e-6).ceil() - 1.0) * step
                } else if here.b0 <= 1e-9 {
                    0.0
                } else {
                    let prev = self.bar_at(here.b0 - 1e-6);
                    prev.b0 + ((prev.beats - 1e-6) / step).floor() * step
                }
            }
        };
        map.time_at(nb.max(0.0)).max(0.0)
    }

    /// Seconds from `t` to the next beat (`bar`: the bar) forward or back (`dir` +1 or -1): the
    /// arrow keys' step.
    pub fn step(&self, t: f64, dir: f64, bar: bool) -> f64 {
        let b = self.map.beat_at(t.max(0.0));
        let target = if bar {
            let here = self.bar_at(b + 1e-9);
            if dir > 0.0 {
                here.b0 + here.beats
            } else if b - here.b0 > 1e-6 {
                here.b0
            } else {
                self.bar_at((here.b0 - 1e-6).max(0.0)).b0
            }
        } else if dir > 0.0 {
            (b + 1e-6).floor() + 1.0
        } else {
            (b - 1e-6).ceil() - 1.0
        };
        self.map.time_at(target.max(0.0)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    fn meter(tempo: &str) -> Meter {
        Meter::of_room(&parse(&format!(r#"{{"tempo":{tempo}}}"#)).unwrap())
    }

    #[test]
    fn four_four_at_120() {
        let m = meter(r#"{"bpm":120}"#);
        assert_eq!(m.beat_len(3.0), 0.5);
        assert_eq!(m.bar_len(3.0), 2.0);
        // 60 points a second: a beat is 30 points, an eighth 15 (twice 14 is more than 15).
        assert_eq!(m.unit(60.0, 0.0, GRID_PX), Unit::Beats(1.0));
        assert_eq!(m.unit(120.0, 0.0, GRID_PX), Unit::Beats(0.5));
        // Zoomed out: bars, doubled until 14 points apart.
        assert_eq!(m.unit(4.0, 0.0, GRID_PX), Unit::Bars(2.0));
        let lines = m.lines(0.0, 4.0, 60.0, GRID_PX);
        assert_eq!(lines.len(), 9);
        assert!(lines[0].bar && lines[0].n == 1);
        assert!(!lines[1].bar && lines[1].t == 0.5);
        assert!(lines[4].bar && lines[4].n == 2 && lines[4].t == 2.0);
        let bars = m.lines(0.0, 40.0, 4.0, GRID_PX);
        assert!(bars.iter().all(|l| l.bar));
        assert_eq!(bars[1].n, 3);
        assert_eq!(m.position(0.0), "1.1.1");
        assert_eq!(m.position(2.75), "2.2.3");
    }

    #[test]
    fn signatures_count_their_own_beats() {
        // 4/4, then 7/8 from bar 3, then 3/4 from bar 5.
        let m = meter(r#"{"bpm":120,"sigs":[{"bar":3,"beats":7,"unit":8},{"bar":5,"beats":3}]}"#);
        assert_eq!(m.sig_changes(), vec![(4.0, 7.0, 8.0), (7.5, 3.0, 4.0)]);
        let b = m.bar_at(8.0);
        assert_eq!(
            (b.bar, b.b0, b.beats, b.unit, b.count()),
            (2.0, 8.0, 3.5, 8.0, 7.0)
        );
        // Bar 4 starts 3.5 quarters (1.75 s) after bar 3.
        assert_eq!(m.bar_beat(3.0), 11.5);
        assert_eq!(m.map.time_at(m.bar_beat(4.0)), 7.5);
        // In 7/8 the meter's beat is an eighth: at 60 points a second, 15 points apart.
        assert_eq!(m.unit(60.0, 4.5, GRID_PX), Unit::Beats(0.5));
        let lines = m.lines(4.0, 7.49, 60.0, GRID_PX);
        let bar_lines: Vec<_> = lines.iter().filter(|l| l.bar).map(|l| (l.t, l.n)).collect();
        assert_eq!(bar_lines, vec![(4.0, 3), (5.75, 4)]);
        assert_eq!(lines.len(), 14, "two bars of seven eighths");
        assert_eq!(m.position(4.25), "3.2.1");
        assert_eq!(m.position(7.5), "5.1.1");
    }

    #[test]
    fn tempo_changes_move_the_lines() {
        // 120 bpm, then 60 from beat 8 (bar 3).
        let m = meter(r#"{"bpm":120,"points":[{"b":8,"bpm":60}]}"#);
        assert_eq!(m.beat_len(1.0), 0.5);
        assert_eq!(m.beat_len(5.0), 1.0);
        let bars: Vec<f64> = m
            .lines(0.0, 13.0, 4.0, 1.0)
            .iter()
            .filter(|l| l.bar)
            .map(|l| l.t)
            .collect();
        assert_eq!(bars, vec![0.0, 2.0, 4.0, 8.0, 12.0]);
        // Snapping follows: a beat is a second long after the change.
        assert_eq!(m.snap(5.4, 30.0, GRID_PX), 5.0);
        assert_eq!(m.snap(0.3, 60.0, GRID_PX), 0.5);
        assert_eq!(m.snap(-1.0, 60.0, GRID_PX), 0.0);
        // Zoomed out to bars: the nearest bar line.
        assert_eq!(m.snap(2.9, 2.0, GRID_PX), 0.0);
        assert_eq!(m.snap(6.5, 2.0, GRID_PX), 4.0);
        assert_eq!(m.snap(9.0, 2.0, GRID_PX), 12.0);
    }

    #[test]
    fn steps_a_beat_or_a_bar() {
        let m = meter(r#"{"bpm":120}"#);
        assert_eq!(m.step(0.0, 1.0, false), 0.5);
        assert_eq!(m.step(0.6, -1.0, false), 0.5);
        assert_eq!(m.step(0.5, -1.0, false), 0.0);
        assert_eq!(m.step(0.0, -1.0, false), 0.0);
        assert_eq!(m.step(0.3, 1.0, true), 2.0);
        assert_eq!(m.step(2.0, 1.0, true), 4.0);
        assert_eq!(m.step(2.5, -1.0, true), 2.0);
        assert_eq!(m.step(2.0, -1.0, true), 0.0);
    }
}
