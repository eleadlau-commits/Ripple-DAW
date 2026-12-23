//! Automation round 2's arithmetic, as the page has it (app/web/lite/automation.js
//! shapePoints, insertShape, paintStep, pointAt, nextPoint, enterAt, stepValue, setValue,
//! parseAutoValue, cycleParam; core/arrange.js movedAutomation): Live 12's envelope shapes over
//! a time selection, Draw Mode's steps, the keyboard's breakpoint editing (Live 12.2) and the
//! automation that goes with clips moved while Lock Envelopes is off. Plain functions, tested.

use ripple_song::json::Value;

use super::env::{self, Point};

/// The shapes Insert Shape puts over a time selection: (id, name).
pub const SHAPES: [(&str, &str); 7] = [
    ("rampUp", "Ramp up"),
    ("rampDown", "Ramp down"),
    ("sine", "Sine"),
    ("triangle", "Triangle"),
    ("square", "Square"),
    ("sawUp", "Sawtooth"),
    ("adsr", "ADSR"),
];

const EPS: f64 = 0.001;
/// Points a sine's cycle (the lane draws it smooth, the engine plays the lines).
const SINE_STEPS: usize = 16;
/// A breakpoint this close (s) to the insert marker is the one at it.
pub const AT_EPS: f64 = 0.0015;
/// What Up/Down change a value by, as a part of the lane's height (Shift: a tenth).
pub const VALUE_STEP: f64 = 0.01;

/// Points made valid for `key` as the song keeps them (lite.js pointsOf).
pub fn valid(points: &[Point], key: &str) -> Vec<Point> {
    let v = env::points_value(points);
    let out = ripple_song::automation::points_of(Some(&v), key);
    env::points_from(Some(&Value::Arr(out)))
}

/// A shape's points over a..b (s) for `key`, between `lo` and `hi` (0..1 of the lane): the
/// repeating ones once every `period` seconds (whole cycles, at least one), the ramps and ADSR
/// once across (automation.js shapePoints).
pub fn shape_points(
    kind: &str,
    a: f64,
    b: f64,
    key: &str,
    period: f64,
    lo: f64,
    hi: f64,
) -> Vec<Point> {
    if b <= a || b.is_nan() || a.is_nan() {
        return Vec::new();
    }
    let v = |y: f64| env::auto_value(key, lo + (hi - lo) * y.clamp(0.0, 1.0));
    let p = |t: f64, y: f64| [t, v(y), 0.0];
    let len = b - a;
    let cycles = ((len / period.max(EPS)) + 0.5).floor().max(1.0) as usize;
    let cl = len / cycles as f64;
    let mut pts = Vec::new();
    match kind {
        "rampUp" => return vec![p(a, 0.0), p(b, 1.0)],
        "rampDown" => return vec![p(a, 1.0), p(b, 0.0)],
        "sine" => {
            for k in 0..cycles {
                let s = a + k as f64 * cl;
                for i in 0..SINE_STEPS {
                    let ph = 2.0 * std::f64::consts::PI * i as f64 / SINE_STEPS as f64;
                    pts.push(p(
                        s + (i as f64 / SINE_STEPS as f64) * cl,
                        0.5 + 0.5 * ph.sin(),
                    ));
                }
            }
            pts.push(p(b, 0.5));
        }
        "triangle" => {
            for k in 0..cycles {
                let s = a + k as f64 * cl;
                pts.push(p(s, 0.0));
                pts.push(p(s + cl / 2.0, 1.0));
            }
            pts.push(p(b, 0.0));
        }
        "square" => {
            for k in 0..cycles {
                let s = a + k as f64 * cl;
                pts.push(p(s, 1.0));
                pts.push(p(s + cl / 2.0 - EPS, 1.0));
                pts.push(p(s + cl / 2.0, 0.0));
                pts.push(p(s + cl - EPS, 0.0));
            }
        }
        "sawUp" => {
            for k in 0..cycles {
                let s = a + k as f64 * cl;
                pts.push(p(s, 0.0));
                pts.push(p(s + cl - EPS, 1.0));
                if k == cycles - 1 {
                    pts.push(p(b, 1.0));
                }
            }
        }
        "adsr" => {
            return vec![
                p(a, 0.0),
                p(a + len * 0.1, 1.0),
                p(a + len * 0.3, 0.6),
                p(a + len * 0.8, 0.6),
                p(b, 0.0),
            ]
        }
        _ => {}
    }
    pts
}

/// An envelope with `shape` in place of what it had over a..b: outside kept, and just outside
/// each edge the old line's value (automation.js insertShape).
pub fn insert_shape(points: &[Point], shape: &[Point], a: f64, b: f64, key: &str) -> Vec<Point> {
    if shape.is_empty() {
        return points.to_vec();
    }
    let mut out: Vec<Point> = points
        .iter()
        .filter(|p| p[0] < a - EPS * 1.5)
        .copied()
        .collect();
    if !points.is_empty() && a - EPS >= 0.0 {
        if let Some(v) = env::value_at(points, a - EPS) {
            out.push([a - EPS, v, 0.0]);
        }
    }
    out.extend(shape.iter().map(|p| [p[0].clamp(a, b), p[1], p[2]]));
    if let Some(v) = env::value_at(points, b + EPS) {
        out.push([b + EPS, v, 0.0]);
    }
    out.extend(points.iter().filter(|p| p[0] > b + EPS * 1.5).copied());
    valid(&out, key)
}

/// Draw Mode: the grid cell holding `t` gets value `v` (automation.js paintStep).
pub fn paint_step(points: &[Point], t: f64, grid: f64, v: f64, key: &str) -> Vec<Point> {
    if grid.is_nan() || grid <= 0.0 {
        return points.to_vec();
    }
    let k = (t / grid + 1e-9).floor();
    let a = (k * grid).max(0.0);
    let b = (k + 1.0) * grid;
    insert_shape(points, &[[a, v, 0.0], [b - EPS, v, 0.0]], a, b, key)
}

/// The breakpoint at `t` (within [`AT_EPS`], the nearest).
pub fn point_at(points: &[Point], t: f64) -> Option<usize> {
    let mut best = None;
    let mut d = AT_EPS;
    for (i, p) in points.iter().enumerate() {
        let x = (p[0] - t).abs();
        if x <= d {
            best = Some(i);
            d = x;
        }
    }
    best
}

/// The breakpoint Tab (`dir` 1) or Shift+Tab (-1) selects: after (before) the selected one, or
/// with none the first after (last before) the insert marker at `t`.
pub fn next_point(points: &[Point], t: f64, dir: i32, sel: Option<usize>) -> Option<usize> {
    if let Some(s) = sel {
        let i = s as i64 + dir as i64;
        return (i >= 0 && (i as usize) < points.len()).then_some(i as usize);
    }
    if dir > 0 {
        points.iter().position(|p| p[0] > t + AT_EPS)
    } else {
        points.iter().rposition(|p| p[0] < t - AT_EPS)
    }
}

/// Enter with nothing selected: the breakpoint at `t`, or a new one there on the line (or at
/// `fallback`): (points, index, added).
pub fn enter_at(points: &[Point], t: f64, fallback: f64) -> (Vec<Point>, usize, bool) {
    if let Some(i) = point_at(points, t) {
        return (points.to_vec(), i, false);
    }
    let v = env::value_at(points, t).unwrap_or(fallback);
    let (next, k) = env::add_point(points, t, v);
    (next, k, true)
}

/// Point `i`'s value moved by `dy` of the lane's height (automation.js stepValue).
pub fn step_value(points: &[Point], i: usize, key: &str, dy: f64) -> Vec<Point> {
    let mut out = points.to_vec();
    if let Some(p) = out.get_mut(i) {
        p[1] = env::auto_value(key, env::auto_y(key, p[1]) + dy);
    }
    out
}

/// Point `i`'s value set to `v`, kept in range (automation.js setValue).
pub fn set_value(points: &[Point], i: usize, key: &str, v: f64) -> Vec<Point> {
    let x = valid(&[[0.0, v, 0.0]], key).first().map_or(v, |p| p[1]);
    let mut out = points.to_vec();
    if let Some(p) = out.get_mut(i) {
        p[1] = x;
    }
    out
}

/// What a typed value means in the readout's units (automation.js parseAutoValue): dB for
/// volume and sends, -50..50 for pan (12L, 12R, C), per cent where the readout is one, else the
/// setting's unit ("1.2k" is 1200). None when it isn't a number.
pub fn parse_value(key: &str, text: &str) -> Option<f64> {
    let s: String = text
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty() {
        return None;
    }
    let send =
        key.len() == 5 && key.starts_with("send") && (b'A'..=b'H').contains(&key.as_bytes()[4]);
    if key == "gain" || send {
        if s == "-" || s.trim_start_matches('-').starts_with("inf") {
            return Some(0.0);
        }
        let db: f64 = s.trim_end_matches("db").parse().ok()?;
        return db.is_finite().then(|| 10f64.powf(db / 20.0));
    }
    if key == "pan" {
        if s == "c" {
            return Some(0.0);
        }
        let (num, side) = match s.chars().last() {
            Some('l') => (&s[..s.len() - 1], -1.0),
            Some('r') => (&s[..s.len() - 1], 1.0),
            _ => (&s[..], 1.0),
        };
        let n: f64 = number_prefix(num).filter(|(_, rest)| rest.is_empty())?.0;
        return Some(n * side / 50.0);
    }
    let (n, rest) = number_prefix(&s)?;
    let n = if rest.starts_with('k') { n * 1000.0 } else { n };
    let hi = env::auto_value(key, 1.0);
    let percent = env::plug_of(key).is_some() || env::value_text(key, hi).ends_with('%');
    Some(if percent { n / 100.0 } else { n })
}

/// A number at the start of `s` (`-?\d*\.?\d+`), and what follows.
fn number_prefix(s: &str) -> Option<(f64, &str)> {
    let b = s.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i = 1;
    }
    let start_digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut end = i;
    if i < b.len() && b[i] == b'.' {
        let mut j = i + 1;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        if j > i + 1 {
            end = j;
        }
    }
    if end == start_digits {
        return None;
    }
    Some((s[..end].parse().ok()?, &s[end..]))
}

/// Alt+Up/Down: the next (`dir` 1) or previous (-1) of `keys` (the lane's parameters in the
/// picker's order) after `current`, among the automated ones unless `all`; round and round.
pub fn cycle_param(keys: &[(String, bool)], current: &str, dir: i32, all: bool) -> String {
    let list: Vec<&str> = keys
        .iter()
        .filter(|(k, auto)| all || *auto || k == current)
        .map(|(k, _)| k.as_str())
        .collect();
    if list.len() < 2 {
        return current.to_string();
    }
    let n = list.len() as i64;
    let at = match list.iter().position(|k| *k == current) {
        Some(i) => i as i64,
        None if dir > 0 => -1,
        None => 0,
    };
    list[((at + dir as i64 + n) % n) as usize].to_string()
}

/// A lane's envelopes: (key, points).
pub type Envelopes = Vec<(String, Vec<Point>)>;

/// A clip moved: lane, start, length (s).
#[derive(Clone, Copy, Debug)]
pub struct Moved {
    pub lane: usize,
    pub at: f64,
    pub len: f64,
}

/// Lock Envelopes off: the envelopes under clips moved by `dt` s and `dl` tracks go with them
/// (core/arrange.js movedAutomation). `env_of(lane)` is a lane's automation (key, points), None
/// when there is no such track. Returns (lane, key, points) to set.
pub fn moved_automation(
    env_of: &dyn Fn(usize) -> Option<Envelopes>,
    moves: &[Moved],
    dt: f64,
    dl: i64,
    copy: bool,
) -> Vec<(usize, String, Vec<Point>)> {
    let mut out: Vec<(usize, String, Vec<Point>)> = Vec::new();
    if dt == 0.0 && dl == 0 {
        return out;
    }
    let get = |out: &Vec<(usize, String, Vec<Point>)>, lane: usize, key: &str| -> Vec<Point> {
        if let Some(x) = out.iter().find(|x| x.0 == lane && x.1 == key) {
            return x.2.clone();
        }
        env_of(lane)
            .and_then(|e| e.into_iter().find(|(k, _)| k == key).map(|(_, p)| p))
            .unwrap_or_default()
    };
    let set =
        |out: &mut Vec<(usize, String, Vec<Point>)>, lane: usize, key: &str, p: Vec<Point>| {
            match out.iter_mut().find(|x| x.0 == lane && x.1 == key) {
                Some(x) => x.2 = p,
                None => out.push((lane, key.to_string(), p)),
            }
        };
    // Ranges are taken first from what was there, so moves don't feed each other.
    let taken: Vec<(Moved, Envelopes)> = moves
        .iter()
        .map(|m| (*m, env_of(m.lane).unwrap_or_default()))
        .collect();
    for (m, envs) in taken {
        let (a, b) = (m.at, m.at + m.len);
        for (key, ps) in envs {
            if ps.is_empty() {
                continue;
            }
            let mut edge = vec![[a, env::value_at(&ps, a).unwrap_or(0.0), 0.0]];
            edge.extend(
                ps.iter()
                    .filter(|p| p[0] > a + EPS && p[0] < b - EPS)
                    .copied(),
            );
            edge.push([b, env::value_at(&ps, b).unwrap_or(0.0), 0.0]);
            if !copy {
                let from = get(&out, m.lane, &key);
                let va = env::value_at(&from, a).unwrap_or(0.0);
                let vb = env::value_at(&from, b).unwrap_or(0.0);
                let mut next: Vec<Point> =
                    from.iter().filter(|p| p[0] < a - EPS).copied().collect();
                next.push([a, va, 0.0]);
                next.push([b, vb, 0.0]);
                next.extend(from.iter().filter(|p| p[0] > b + EPS).copied());
                set(&mut out, m.lane, &key, next);
            }
            let to = m.lane as i64 + dl;
            if to < 0 || env_of(to as usize).is_none() {
                continue;
            }
            let to = to as usize;
            let dest = get(&out, to, &key);
            let (na, nb) = (a + dt, b + dt);
            let mut next: Vec<Point> = dest.iter().filter(|p| p[0] < na - EPS).copied().collect();
            if let Some(v) = env::value_at(&dest, na - 2.0 * EPS) {
                next.push([na - 2.0 * EPS, v, 0.0]);
            }
            next.extend(edge.iter().map(|p| [(p[0] + dt).max(0.0), p[1], p[2]]));
            if let Some(v) = env::value_at(&dest, nb + 2.0 * EPS) {
                next.push([nb + 2.0 * EPS, v, 0.0]);
            }
            next.extend(dest.iter().filter(|p| p[0] > nb + EPS).copied());
            set(&mut out, to, &key, next);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn shapes_over_a_range() {
        let up = shape_points("rampUp", 1.0, 3.0, "pan", 2.0, 0.0, 1.0);
        assert_eq!(up, vec![[1.0, -1.0, 0.0], [3.0, 1.0, 0.0]]);
        // A sine, two cycles of a second: 16 points each, and the end.
        let s = shape_points("sine", 0.0, 2.0, "pan", 1.0, 0.0, 1.0);
        assert_eq!(s.len(), 33);
        assert!(close(s[4][1], 1.0) && close(s[12][1], -1.0));
        let sq = shape_points("square", 0.0, 2.0, "pan", 2.0, 0.0, 1.0);
        assert_eq!(sq.len(), 4);
        assert!(close(sq[2][0], 1.0) && close(sq[2][1], -1.0));
        let saw = shape_points("sawUp", 0.0, 1.0, "pan", 0.5, 0.0, 1.0);
        assert_eq!(saw.len(), 5);
        assert_eq!(
            shape_points("adsr", 0.0, 10.0, "pan", 1.0, 0.0, 1.0)[1][0],
            1.0
        );
        assert!(shape_points("rampUp", 2.0, 1.0, "pan", 1.0, 0.0, 1.0).is_empty());
    }

    #[test]
    fn a_shape_replaces_its_stretch_and_keeps_the_rest() {
        let old = vec![[0.0, 0.0, 0.0], [10.0, 1.0, 0.0]];
        let sh = shape_points("rampDown", 4.0, 6.0, "pan", 2.0, 0.0, 1.0);
        let out = insert_shape(&old, &sh, 4.0, 6.0, "pan");
        let ts: Vec<f64> = out.iter().map(|p| p[0]).collect();
        assert_eq!(ts, vec![0.0, 3.999, 4.0, 6.0, 6.001, 10.0]);
        assert!(close(out[1][1], 0.3999));
        // Painting a cell twice adds nothing.
        let a = paint_step(&old, 4.2, 0.5, 0.5, "pan");
        let b = paint_step(&a, 4.3, 0.5, 0.5, "pan");
        assert_eq!(a, b);
        assert!(a.iter().any(|p| p[0] == 4.0 && p[1] == 0.5));
    }

    #[test]
    fn the_keyboard_finds_selects_and_steps_points() {
        let p = vec![[1.0, 0.5, 0.0], [2.0, 1.0, 0.0], [3.0, 0.0, 0.0]];
        assert_eq!(point_at(&p, 2.001), Some(1));
        assert_eq!(point_at(&p, 2.01), None);
        assert_eq!(next_point(&p, 1.5, 1, None), Some(1));
        assert_eq!(next_point(&p, 1.5, -1, None), Some(0));
        assert_eq!(next_point(&p, 0.0, 1, Some(2)), None);
        let (n, i, added) = enter_at(&p, 1.5, 0.0);
        assert!(added && i == 1 && close(n[1][1], 0.75));
        let (_, i, added) = enter_at(&p, 3.0, 0.0);
        assert!(!added && i == 2);
        let up = step_value(&p, 0, "pan", VALUE_STEP);
        assert!(close(up[0][1], 0.52));
        assert_eq!(set_value(&p, 0, "pan", 5.0)[0][1], 1.0);
    }

    #[test]
    fn typed_values_read_in_the_readouts_units() {
        assert!(close(parse_value("gain", "-6").unwrap(), 10f64.powf(-0.3)));
        assert_eq!(parse_value("gain", "-inf"), Some(0.0));
        assert_eq!(parse_value("pan", "25L"), Some(-0.5));
        assert_eq!(parse_value("pan", "c"), Some(0.0));
        assert_eq!(parse_value("pan", "-50"), Some(-1.0));
        assert_eq!(parse_value("plug:0:3", "40"), Some(0.4));
        assert_eq!(parse_value("pan", "x"), None);
        assert_eq!(parse_value("gain", ""), None);
    }

    #[test]
    fn alt_up_down_cycles_the_automated_parameters() {
        let keys = vec![
            ("gain".to_string(), true),
            ("pan".to_string(), false),
            ("sendA".to_string(), true),
        ];
        assert_eq!(cycle_param(&keys, "gain", 1, false), "sendA");
        assert_eq!(cycle_param(&keys, "sendA", 1, false), "gain");
        assert_eq!(cycle_param(&keys, "gain", 1, true), "pan");
        assert_eq!(cycle_param(&keys, "gain", -1, true), "sendA");
    }

    #[test]
    fn automation_goes_with_moved_clips() {
        let env_of = |lane: usize| -> Option<Envelopes> {
            match lane {
                0 => Some(vec![(
                    "pan".into(),
                    vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [2.0, 0.0, 0.0]],
                )]),
                1 => Some(Vec::new()),
                _ => None,
            }
        };
        let m = [Moved {
            lane: 0,
            at: 0.5,
            len: 1.0,
        }];
        let out = moved_automation(&env_of, &m, 0.0, 1, false);
        // The old lane keeps its line across the gap; the new one has the stretch.
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, 0);
        assert_eq!(
            out[0].2,
            vec![
                [0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0],
                [1.5, 0.5, 0.0],
                [2.0, 0.0, 0.0]
            ]
        );
        assert_eq!(out[1].0, 1);
        assert_eq!(
            out[1].2,
            vec![[0.5, 0.5, 0.0], [1.0, 1.0, 0.0], [1.5, 0.5, 0.0]]
        );
        assert!(moved_automation(&env_of, &m, 0.0, 0, false).is_empty());
    }
}
