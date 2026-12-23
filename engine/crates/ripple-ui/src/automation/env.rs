//! An envelope's arithmetic, as the page has it (core/lite.js autoY, autoValue, curveShape,
//! valueAt, curveFor, bendSegment, thinPoints, writeAutomation; app/web/lite/automation.js
//! pointY, valueAtY, grabAuto, addPoint, movePoint, moveSegment, autoValueText): plain functions
//! over points `[t, v, curve]` (curve 0: a straight line to the next point) and a lane's band
//! (its top and bottom in points), tested here. ripple-song's `setAutomation` makes what they
//! give valid (in range, to the millisecond, in time order) when it is written.

use ripple_song::json::Value;

use super::params::{KINDS, MIXER};

/// The envelope keeps this far from a lane's top and bottom (automation.js AUTO_PAD).
pub const AUTO_PAD: f32 = 8.0;
/// How near a press must be to grab a point (POINT_PX)...
pub const POINT_PX: f32 = 6.0;
/// ...or a line between two (LINE_PX).
pub const LINE_PX: f32 = 5.0;
/// How strongly a full curve bends (lite.js CURVE_K, the engine's dsp::CURVE_K).
pub const CURVE_K: f64 = 6.0;

/// A point: seconds, value, curve (-1..1; 0 straight).
pub type Point = [f64; 3];

/// What a key names: its name, range, unit and scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Info {
    pub name: &'static str,
    pub min: f64,
    pub max: f64,
    pub unit: &'static str,
    pub log: bool,
    /// The device kind (`dev:` keys), or "".
    pub kind: &'static str,
    pub field: &'static str,
}

/// `plug:<slot>:<id>` (lite.js plugOfKey): (slot, id).
pub fn plug_of(key: &str) -> Option<(i32, u32)> {
    let rest = key.strip_prefix("plug:")?;
    let (slot, id) = rest.split_once(':')?;
    let slot: i32 = match slot {
        "-1" => -1,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => s.parse().ok()?,
        _ => return None,
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((slot, id.parse().ok()?))
}

/// The key of a plug-in's parameter (lite.js plugKey): `plug:<slot>:<id>`.
pub fn plug_key(slot: i32, id: u32) -> String {
    format!("plug:{slot}:{id}")
}

/// `dev:<id>:<field>` (lite.js devOfKey): (device id, field).
pub fn dev_of(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("dev:")?;
    rest.split_once(':')
        .filter(|(id, f)| !id.is_empty() && !f.is_empty())
}

/// The key of a device's parameter (lite.js devKey).
pub fn dev_key(id: &str, field: &str) -> String {
    format!("dev:{id}:{field}")
}

/// The kind a device id names (ids start with their kind: lite.js kindOfId).
pub fn kind_of_id(id: &str) -> &str {
    id.split('-').next().unwrap_or("")
}

/// A device kind's name and parameters.
pub fn kind(kind: &str) -> Option<&'static (&'static str, &'static str, ParamList)> {
    KINDS
        .binary_search_by(|k| k.0.cmp(kind))
        .ok()
        .map(|i| &KINDS[i])
}

/// A kind's parameters: (field, name, min, max, unit, log).
pub type ParamList = &'static [(&'static str, &'static str, f64, f64, &'static str, bool)];

/// lite.js autoInfo: what automation can move under `key`, or None.
pub fn info(key: &str) -> Option<Info> {
    if let Some(m) = MIXER.iter().find(|m| m.0 == key) {
        return Some(Info {
            name: m.1,
            min: m.2,
            max: m.3,
            unit: "",
            log: false,
            kind: "",
            field: "",
        });
    }
    if plug_of(key).is_some() {
        return Some(Info {
            name: "Plug-in",
            min: 0.0,
            max: 1.0,
            unit: "",
            log: false,
            kind: "",
            field: "",
        });
    }
    let (id, field) = dev_of(key)?;
    let (k, _, params) = kind(kind_of_id(id))?;
    let p = params.iter().find(|p| p.0 == field)?;
    Some(Info {
        name: p.1,
        min: p.2,
        max: p.3,
        unit: p.4,
        log: p.5,
        kind: k,
        field: p.0,
    })
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

const DB_LO: f64 = -60.0;
const DB_HI: f64 = 6.0;
const LOG_FLOOR: f64 = 20.0;

/// Where a value sits in a lane, 0 (bottom) to 1 (top) (lite.js autoY): volume in dB from -60
/// to +6, frequencies and times on a log scale, the rest linearly.
pub fn auto_y(key: &str, v: f64) -> f64 {
    let Some(a) = info(key) else { return 0.0 };
    if key == "gain" {
        return if v <= 0.0 {
            0.0
        } else {
            clamp((20.0 * v.log10() - DB_LO) / (DB_HI - DB_LO), 0.0, 1.0)
        };
    }
    if a.log {
        let lo = if a.min > 0.0 { a.min } else { LOG_FLOOR };
        if v < lo {
            return 0.0;
        }
        return clamp((v / lo).ln() / (a.max / lo).ln(), 0.0, 1.0);
    }
    if a.max > a.min {
        clamp((v - a.min) / (a.max - a.min), 0.0, 1.0)
    } else {
        0.0
    }
}

/// The value at height `y` (0..1) of a lane (lite.js autoValue).
pub fn auto_value(key: &str, y: f64) -> f64 {
    let Some(a) = info(key) else { return 0.0 };
    let y = clamp(y, 0.0, 1.0);
    if key == "gain" {
        return if y <= 0.002 {
            0.0
        } else {
            10f64.powf((DB_LO + y * (DB_HI - DB_LO)) / 20.0)
        };
    }
    if a.log {
        let lo = if a.min > 0.0 { a.min } else { LOG_FLOOR };
        if a.min <= 0.0 && y <= 0.002 {
            return a.min;
        }
        return lo * (a.max / lo).powf(y);
    }
    a.min + y * (a.max - a.min)
}

/// Where a curved segment is at `u` (0..1 of its time), as 0..1 of the way between its values
/// (lite.js curveShape).
pub fn curve_shape(u: f64, c: f64) -> f64 {
    if u.is_nan() || u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let k = CURVE_K * clamp(if c.is_nan() { 0.0 } else { c }, -1.0, 1.0);
    if k.abs() < 1e-4 {
        return u;
    }
    (1.0 - (-k * u).exp()) / (1.0 - (-k).exp())
}

/// An envelope's value at `t` (lite.js valueAt): None without points.
pub fn value_at(points: &[Point], t: f64) -> Option<f64> {
    let first = points.first()?;
    if t <= first[0] {
        return Some(first[1]);
    }
    let last = points[points.len() - 1];
    if t >= last[0] {
        return Some(last[1]);
    }
    let (mut lo, mut i) = (1usize, points.len() - 1);
    while lo < i {
        let m = (lo + i) >> 1;
        if points[m][0] <= t {
            lo = m + 1;
        } else {
            i = m;
        }
    }
    let [ta, va, c] = points[i - 1];
    let [tb, vb, _] = points[i];
    Some(va + (vb - va) * curve_shape((t - ta) / (tb - ta), c))
}

/// A lane's envelope area: its top and bottom (points), [`AUTO_PAD`] in from the row's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub top: f32,
    pub bottom: f32,
}

impl Band {
    /// The band of a row from `top` to `bottom`.
    pub fn of_row(top: f32, bottom: f32) -> Band {
        let pad = AUTO_PAD.min((bottom - top) / 4.0);
        Band {
            top: top + pad,
            bottom: (bottom - pad).max(top + pad + 1.0),
        }
    }
    /// automation.js pointY.
    pub fn y(&self, key: &str, v: f64) -> f32 {
        self.bottom - auto_y(key, v) as f32 * (self.bottom - self.top)
    }
    /// automation.js valueAtY.
    pub fn value(&self, key: &str, y: f32) -> f64 {
        auto_value(key, ((self.bottom - y) / (self.bottom - self.top)) as f64)
    }
    /// A drag of `dy` points as 0..1 of the band, up positive.
    pub fn frac(&self, dy: f32) -> f64 {
        (-dy / (self.bottom - self.top)) as f64
    }
}

/// What a press grabs (automation.js grabAuto).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    Point(usize),
    /// The line from point i to i + 1.
    Segment(usize),
}

/// What a press at (`x`, `y`) on an envelope grabs; `xs` turns seconds into x.
pub fn grab(
    points: &[Point],
    band: &Band,
    key: &str,
    xs: impl Fn(f64) -> f32,
    x: f32,
    y: f32,
) -> Option<Grab> {
    let mut best = None;
    let mut best_d = POINT_PX;
    for (i, p) in points.iter().enumerate() {
        let d = (xs(p[0]) - x).hypot(band.y(key, p[1]) - y);
        if d <= best_d {
            best = Some(Grab::Point(i));
            best_d = d;
        }
    }
    if best.is_some() {
        return best;
    }
    for i in 0..points.len().saturating_sub(1) {
        let (xa, xb) = (xs(points[i][0]), xs(points[i + 1][0]));
        if x <= xa || x >= xb {
            continue;
        }
        let [_, va, c] = points[i];
        let vb = points[i + 1][1];
        let at = va + (vb - va) * curve_shape(((x - xa) / (xb - xa)) as f64, c);
        if (band.y(key, at) - y).abs() <= LINE_PX {
            return Some(Grab::Segment(i));
        }
    }
    None
}

/// Points with one added at (t, v), in time order, and its index (automation.js addPoint).
pub fn add_point(points: &[Point], t: f64, v: f64) -> (Vec<Point>, usize) {
    let mut next = points.to_vec();
    let i = next.iter().position(|p| p[0] > t).unwrap_or(next.len());
    next.insert(i, [t, v, 0.0]);
    (next, i)
}

/// Point `i` moved to (t, v), kept between its neighbours in time (automation.js movePoint).
pub fn move_point(points: &[Point], i: usize, t: f64, v: f64) -> Vec<Point> {
    let lo = if i > 0 { points[i - 1][0] } else { 0.0 };
    let hi = points.get(i + 1).map_or(f64::INFINITY, |p| p[0]);
    let mut out = points.to_vec();
    if let Some(p) = out.get_mut(i) {
        p[0] = t.max(0.0).min(hi).max(lo);
        p[1] = v;
    }
    out
}

/// The line from point i to i + 1 moved up or down by `dy` (0..1 of the lane), both ends alike
/// (automation.js moveSegment).
pub fn move_segment(points: &[Point], i: usize, key: &str, dy: f64) -> Vec<Point> {
    let mut out = points.to_vec();
    for k in [i, i + 1] {
        if let Some(p) = out.get_mut(k) {
            p[1] = auto_value(key, auto_y(key, p[1]) + dy);
        }
    }
    out
}

/// Point `i` taken out.
pub fn delete_point(points: &[Point], i: usize) -> Vec<Point> {
    let mut out = points.to_vec();
    if i < out.len() {
        out.remove(i);
    }
    out
}

/// The curve that bends segment `i` so its middle sits `dy` (0..1 of the lane, up positive)
/// above where it is now (lite.js curveFor).
pub fn curve_for(points: &[Point], i: usize, key: &str, dy: f64) -> f64 {
    let (Some(a), Some(b)) = (points.get(i), points.get(i + 1)) else {
        return 0.0;
    };
    let (va, vb) = (a[1], b[1]);
    if (vb - va).abs() < 1e-9 {
        return 0.0;
    }
    let mid = va + (vb - va) * curve_shape(0.5, a[2]);
    let vm = auto_value(key, auto_y(key, mid) + dy);
    let want = clamp((vm - va) / (vb - va), 0.0001, 0.9999);
    if want >= curve_shape(0.5, 1.0) {
        return 1.0;
    }
    if want <= curve_shape(0.5, -1.0) {
        return -1.0;
    }
    let (mut lo, mut hi) = (-1.0f64, 1.0f64);
    for _ in 0..40 {
        let m = (lo + hi) / 2.0;
        if curve_shape(0.5, m) < want {
            lo = m;
        } else {
            hi = m;
        }
    }
    (((lo + hi) / 2.0) * 1000.0).round() / 1000.0
}

/// Segment `i` bent to `curve` (0: straight again) (lite.js bendSegment).
pub fn bend_segment(points: &[Point], i: usize, curve: f64) -> Vec<Point> {
    let mut out = points.to_vec();
    if let Some(p) = out.get_mut(i) {
        p[2] = if curve.abs() >= 0.001 { curve } else { 0.0 };
    }
    out
}

/// Fewer points for the same line (lite.js thinPoints: Ramer-Douglas-Peucker, Ramer 1972 /
/// Douglas & Peucker 1973), `tol` 0..1 of the lane; curved segments' points kept.
pub fn thin(points: &[Point], key: &str, tol: f64) -> Vec<Point> {
    let n = points.len();
    if n <= 2 {
        return points.to_vec();
    }
    let y: Vec<f64> = points.iter().map(|p| auto_y(key, p[1])).collect();
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    for i in 0..n {
        if points[i][2] != 0.0 || (i > 0 && points[i - 1][2] != 0.0) {
            keep[i] = true;
        }
    }
    let mut stack = Vec::new();
    let mut last = 0;
    for (i, k) in keep.iter().enumerate() {
        if *k && i > last {
            stack.push((last, i));
            last = i;
        }
    }
    while let Some((a, b)) = stack.pop() {
        if b - a < 2 {
            continue;
        }
        let (ta, tb) = (points[a][0], points[b][0]);
        let mut worst = None;
        let mut far = tol;
        for i in a + 1..b {
            let u = if tb > ta {
                (points[i][0] - ta) / (tb - ta)
            } else {
                0.0
            };
            let d = (y[i] - (y[a] + (y[b] - y[a]) * u)).abs();
            if d > far {
                far = d;
                worst = Some(i);
            }
        }
        if let Some(w) = worst {
            keep[w] = true;
            stack.push((a, w));
            stack.push((w, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}

/// Automation written by a control moved while recording (lite.js writeAutomation, Live's touch
/// writing): `base` with the stretch from `t0` to `t1` replaced by `written` ([t, v], thinned):
/// just before t0 the old line's value, the written values, the last held to t1, then back to
/// the old line just after. With no old envelope it starts from `before`.
pub fn write_pass(
    base: &[Point],
    written: &[(f64, f64)],
    key: &str,
    t0: f64,
    t1: f64,
    before: Option<f64>,
) -> Vec<Point> {
    let Some(&(lt, lv)) = written.last() else {
        return base.to_vec();
    };
    const EPS: f64 = 0.001;
    let t1b = t1.max(lt);
    let old = !base.is_empty();
    let start_v = if old {
        value_at(base, t0 - EPS)
    } else {
        before
    };
    let mut out: Vec<Point> = base
        .iter()
        .filter(|p| p[0] < t0 - EPS * 1.5)
        .copied()
        .collect();
    if let Some(v) = start_v.filter(|_| t0 - EPS >= 0.0) {
        out.push([t0 - EPS, v, 0.0]);
    }
    let mut rec: Vec<Point> = written.iter().map(|&(t, v)| [t, v, 0.0]).collect();
    rec.push([t1b, lv, 0.0]);
    out.extend(thin(&rec, key, 0.004));
    if old {
        if let Some(v) = value_at(base, t1b + EPS) {
            out.push([t1b + EPS, v, 0.0]);
        }
    }
    out.extend(base.iter().filter(|p| p[0] > t1b + EPS * 1.5).copied());
    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
    out
}

/// An envelope as saved (`[[t, v, curve?], ...]`) read into points.
pub fn points_from(v: Option<&Value>) -> Vec<Point> {
    let Some(Value::Arr(list)) = v else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|p| {
            let a = p.as_arr()?;
            let t = a.first()?.as_f64()?;
            let v = a.get(1)?.as_f64()?;
            let c = a.get(2).and_then(Value::as_f64).unwrap_or(0.0);
            (t.is_finite() && v.is_finite()).then_some([t, v, c])
        })
        .collect()
}

/// Points as `setAutomation` takes them.
pub fn points_value(points: &[Point]) -> Value {
    Value::Arr(
        points
            .iter()
            .map(|p| {
                let mut a = vec![Value::Num(p[0]), Value::Num(p[1])];
                if p[2].abs() >= 0.001 {
                    a.push(Value::Num(p[2]));
                }
                Value::Arr(a)
            })
            .collect(),
    )
}

/// A value as the lane's readout shows it (automation.js autoValueText): volume and sends in
/// dB, pan as 50L..C..50R, a plug-in's 0..1 as a percentage, a device setting in its unit.
pub fn value_text(key: &str, v: f64) -> String {
    let send =
        key.len() == 5 && key.starts_with("send") && (b'A'..=b'H').contains(&key.as_bytes()[4]);
    if key == "gain" || send {
        return if v <= 0.0 {
            "-inf dB".into()
        } else {
            format!("{:.1} dB", 20.0 * v.log10())
        };
    }
    if key == "pan" {
        let p = (v * 50.0).round() as i64;
        return match p {
            0 => "C".into(),
            p if p < 0 => format!("{}L", -p),
            p => format!("{p}R"),
        };
    }
    if plug_of(key).is_some() {
        return format!("{}%", (v * 100.0).round());
    }
    let Some(a) = info(key).filter(|a| !a.kind.is_empty()) else {
        return trim(v, 3);
    };
    match a.unit {
        "Hz" if v >= 1000.0 => format!("{:.2} kHz", v / 1000.0),
        "Hz" if v > 0.0 && v < 20.0 => format!("{v:.2} Hz"),
        "Hz" => format!("{} Hz", v.round()),
        "dB" => format!("{v:.1} dB"),
        "ms" if v < 10.0 => format!("{v:.1} ms"),
        "ms" => format!("{} ms", v.round()),
        ":1" => format!("{v:.1}:1"),
        "beats" => format!("{} beats", trim(v, 3)),
        "st" => format!("{}{v:.1} st", if v > 0.0 { "+" } else { "" }),
        _ if a.field.starts_with("macro") && a.field[5..].bytes().all(|b| b.is_ascii_digit()) => {
            format!("{}%", (v * 100.0).round())
        }
        _ if PERCENT.contains(&a.field) => format!("{}%", (v * 100.0).round()),
        _ => format!("{v:.2}"),
    }
}

/// The fields lite.js autoText shows as a percentage.
const PERCENT: [&str; 22] = [
    "mix",
    "depth",
    "amount",
    "lfoAmount",
    "feedback",
    "envAmount",
    "size",
    "damp",
    "resonance",
    "chance",
    "gate",
    "low",
    "high",
    "random",
    "wow",
    "reverb",
    "drive",
    "crunch",
    "boom",
    "blend",
    "transients",
    "width",
];

/// `+v.toFixed(d)`: at most `d` decimals, no trailing zeros.
pub fn trim(v: f64, d: usize) -> String {
    let s = format!("{v:.d$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn heights_and_values_go_both_ways() {
        // Volume in dB: 0 dB sits at 60/66 of the lane, silence at the bottom.
        assert!(close(auto_y("gain", 1.0), 60.0 / 66.0));
        assert_eq!(auto_y("gain", 0.0), 0.0);
        assert!(close(auto_value("gain", 60.0 / 66.0), 1.0));
        assert_eq!(auto_value("gain", 0.001), 0.0);
        // Pan linearly.
        assert!(close(auto_y("pan", 0.0), 0.5));
        assert!(close(auto_value("pan", 1.0), 1.0));
        // A frequency on a log scale (EQ mid frequency, 50 Hz .. 18 kHz).
        let k = "dev:eq-1:midFreq";
        assert!(info(k).is_some_and(|i| i.log && i.unit == "Hz"));
        let y = auto_y(k, 1000.0);
        assert!(close(auto_value(k, y), 1000.0));
        assert!(close(y, (1000.0f64 / 50.0).ln() / (18000.0f64 / 50.0).ln()));
        // Plug-ins 0..1.
        assert!(close(auto_value("plug:0:12", 0.25), 0.25));
        assert!(info("nope").is_none() && info("dev:eq-1:nope").is_none());
    }

    #[test]
    fn values_between_points_follow_lines_and_curves() {
        let pts = [[0.0, 0.0, 0.0], [2.0, 1.0, 0.5], [4.0, 0.0, 0.0]];
        assert_eq!(value_at(&pts, -1.0), Some(0.0));
        assert_eq!(value_at(&pts, 1.0), Some(0.5));
        assert!(
            value_at(&pts, 3.0).unwrap() < 0.5,
            "a curve above 0 moves early"
        );
        assert_eq!(value_at(&pts, 9.0), Some(0.0));
        assert_eq!(value_at(&[], 1.0), None);
        assert_eq!(curve_shape(0.5, 0.0), 0.5);
        assert!(curve_shape(0.5, 1.0) > 0.9);
    }

    #[test]
    fn a_press_grabs_points_then_lines() {
        let band = Band::of_row(0.0, 116.0); // 8..108: 100 points tall
        let pts = [[0.0, 0.0, 0.0], [10.0, 1.0, 0.0]];
        let xs = |t: f64| (t * 10.0) as f32;
        let key = "pan"; // -1..1: 0 is the middle
        assert_eq!(band.y(key, -1.0), 108.0);
        assert_eq!(band.y(key, 1.0), 8.0);
        assert_eq!(grab(&pts, &band, key, xs, 1.0, 57.0), Some(Grab::Point(0)));
        // Half way along the line: 0.5, a quarter down from the top... at y 33.
        assert_eq!(
            grab(&pts, &band, key, xs, 50.0, 33.0),
            Some(Grab::Segment(0))
        );
        assert_eq!(grab(&pts, &band, key, xs, 50.0, 90.0), None);
        assert!(close(band.value(key, 58.0), 0.0));
    }

    #[test]
    fn points_are_added_moved_bent_and_deleted() {
        let pts = vec![[1.0, 0.2, 0.0], [3.0, 0.8, 0.0]];
        let (p, i) = add_point(&pts, 2.0, 0.5);
        assert_eq!(i, 1);
        assert_eq!(p[1], [2.0, 0.5, 0.0]);
        // Kept between its neighbours.
        let m = move_point(&p, 1, 9.0, 0.1);
        assert_eq!(m[1], [3.0, 0.1, 0.0]);
        let m = move_point(&p, 0, -5.0, 0.1);
        assert_eq!(m[0][0], 0.0);
        let s = move_segment(&pts, 0, "pan", 0.1);
        assert!(close(s[0][1], 0.4) && close(s[1][1], 1.0));
        let c = curve_for(&pts, 0, "pan", 0.1);
        assert!(c > 0.0 && c <= 1.0);
        let b = bend_segment(&pts, 0, c);
        let mid = value_at(&b, 2.0).unwrap();
        assert!((auto_y("pan", mid) - auto_y("pan", 0.5) - 0.1).abs() < 0.01);
        assert_eq!(bend_segment(&b, 0, 0.0)[0][2], 0.0);
        assert_eq!(delete_point(&pts, 0), vec![[3.0, 0.8, 0.0]]);
        assert_eq!(
            curve_for(&[[0.0, 0.5, 0.0], [1.0, 0.5, 0.0]], 0, "pan", 0.2),
            0.0
        );
    }

    #[test]
    fn a_pass_replaces_its_stretch_and_thins() {
        let written: Vec<(f64, f64)> = (0..=100).map(|i| (1.0 + i as f64 * 0.01, 0.5)).collect();
        let out = write_pass(&[], &written, "pan", 1.0, 2.0, Some(0.0));
        // Before it the control's value, then the flat pass thinned to its ends.
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], [0.999, 0.0, 0.0]);
        assert_eq!(out[2], [2.0, 0.5, 0.0]);
        // Over an envelope: back to its line after the pass.
        let base = [[0.0, -1.0, 0.0], [4.0, 1.0, 0.0]];
        let out = write_pass(&base, &written, "pan", 1.0, 2.0, None);
        assert_eq!(out.first().unwrap()[0], 0.0);
        assert_eq!(out.last().unwrap()[0], 4.0);
        let after = out.iter().find(|p| p[0] > 2.0 && p[0] < 2.01).unwrap();
        assert!(close(after[1], -1.0 + 2.0 * 2.001 / 4.0));
    }

    #[test]
    fn readouts_read_as_the_page_s() {
        assert_eq!(value_text("gain", 1.0), "0.0 dB");
        assert_eq!(value_text("gain", 0.0), "-inf dB");
        assert_eq!(value_text("pan", -0.5), "25L");
        assert_eq!(value_text("pan", 0.0), "C");
        assert_eq!(value_text("plug:0:3", 0.35), "35%");
        assert_eq!(value_text("dev:eq-2:midFreq", 1200.0), "1.20 kHz");
        assert_eq!(value_text("dev:comp-1:ratio", 4.0), "4.0:1");
        assert_eq!(plug_of("plug:-1:42"), Some((-1, 42)));
        assert_eq!(plug_of("plug:10:42"), None);
        assert_eq!(dev_of("dev:eq-1:low"), Some(("eq-1", "low")));
    }

    #[test]
    fn saved_points_read_and_write_back() {
        let v = ripple_song::json::parse("[[0,1],[2,0.5,0.25]]").unwrap();
        let p = points_from(Some(&v));
        assert_eq!(p, vec![[0.0, 1.0, 0.0], [2.0, 0.5, 0.25]]);
        assert_eq!(points_value(&p).to_json(), "[[0,1],[2,0.5,0.25]]");
    }
}
