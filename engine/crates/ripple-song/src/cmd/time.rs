//! Insert, Delete, Duplicate, Cut and Paste Time across every track (core/arrange.js editTime,
//! cutTime, pasteTime; M29 songclips): clips split at the range's edges and moved, automation,
//! sections, what hangs on the time scale, tempo changes, time signatures (whole bars) and the
//! loop all move together, keeping their bars.

use super::clips::{bpm_at, clips_of, copy_clip, midi_clips_of, ms, num, split_clip, EPS};
use crate::js::{clamp, max, round, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{add_midi_clip, midi_index, remove_clip, update_midi};
use crate::model::update_item;
use crate::obj;
use crate::song::{err, Error, List, Root, Tx};
use crate::tempo::TempoMap;

pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "editTime" => "Edit time",
        "cutTime" => "Cut time",
        "pasteTime" => "Paste time",
        _ => return None,
    })
}

pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Option<Result<Value, Error>> {
    let n = |k: &str| num(c.get(k), f64::NAN);
    Some(match name {
        "editTime" => {
            let kind = match c.get("kind").and_then(Value::as_str) {
                Some(k @ ("insert" | "delete" | "duplicate")) => k,
                _ => return Some(err("kind is insert, delete or duplicate")),
            };
            edit_time(tx, kind, n("a"), n("b"), now).map(Value::Arr)
        }
        "cutTime" => cut_time(tx, n("a"), n("b"), now),
        "pasteTime" => paste_time(tx, n("at"), c.get("snap"), now).map(Value::Arr),
        _ => return None,
    })
}

// ---- The tempo (lite.js tempoOf, barAt, barBeatOf) ----

const METER_UNITS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
fn meter_unit(u: Option<&Value>) -> f64 {
    let v = num(u, 4.0);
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
fn meter_beats(b: Option<&Value>) -> f64 {
    clamp(round(num(b, 4.0)), 1.0, 32.0)
}
fn beats16(b: f64) -> f64 {
    round(b * 16.0) / 16.0
}
fn arr(v: Option<&Value>) -> &[Value] {
    v.and_then(Value::as_arr).map(Vec::as_slice).unwrap_or(&[])
}

/// lite.js tempoOf of a tempo object.
pub fn tempo_of(t: Option<&Value>) -> Obj {
    let t = t.filter(|t| truthy(Some(t)));
    let g = |k: &str| t.and_then(|t| t.get(k));
    let mut out = obj![
        ("bpm", clamp(num(g("bpm"), 120.0), 20.0, 999.0)),
        ("beats", meter_beats(g("beats"))),
        ("startOffset", max(0.0, num(g("startOffset"), 0.0))),
    ];
    if meter_unit(g("unit")) != 4.0 {
        out.insert("unit", meter_unit(g("unit")));
    }
    if truthy(g("ramp")) {
        out.insert("ramp", true);
    }
    let mut points: Vec<(f64, f64, bool)> = arr(g("points"))
        .iter()
        .map(|p| {
            (
                beats16(num(p.get("b"), 0.0)),
                clamp(num(p.get("bpm"), 120.0), 20.0, 999.0),
                truthy(p.get("ramp")),
            )
        })
        .filter(|p| p.0 > 0.0)
        .collect();
    points.sort_by(|a, b| cmp(a.0, b.0));
    let points: Vec<Value> = points
        .iter()
        .enumerate()
        .filter(|(i, p)| *i + 1 == points.len() || points[i + 1].0 != p.0)
        .map(|(_, p)| {
            let mut o = obj![("b", p.0), ("bpm", p.1)];
            if p.2 {
                o.insert("ramp", true);
            }
            Value::Obj(o)
        })
        .collect();
    let has_points = !points.is_empty();
    if has_points {
        out.insert("points", points);
    }
    let mut sigs: Vec<(f64, f64, f64)> = arr(g("sigs"))
        .iter()
        .map(|m| {
            (
                round(num(m.get("bar"), 0.0)),
                meter_beats(m.get("beats")),
                meter_unit(m.get("unit")),
            )
        })
        .filter(|m| m.0 >= 2.0)
        .collect();
    sigs.sort_by(|a, b| cmp(a.0, b.0));
    let sigs: Vec<Value> = sigs
        .iter()
        .enumerate()
        .filter(|(i, m)| *i + 1 == sigs.len() || sigs[i + 1].0 != m.0)
        .map(|(_, m)| Value::Obj(sig_obj(m.0, m.1, m.2)))
        .collect();
    if !sigs.is_empty() {
        out.insert("sigs", sigs);
    }
    if !has_points {
        out.remove("ramp");
    }
    out
}

fn sig_obj(bar: f64, beats: f64, unit: f64) -> Obj {
    let mut o = obj![("bar", bar), ("beats", beats)];
    if unit != 4.0 {
        o.insert("unit", unit);
    }
    o
}

fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// A bar of the map (lite.js barAt and its sigs with num and unit).
#[derive(Clone, Copy)]
struct Bar {
    bar: f64,
    b0: f64,
    num: f64,
    unit: f64,
}

/// lite.js tempoMap's sigs: (bar, b, beats, num, unit).
fn sigs_of(tempo: &Obj) -> Vec<(f64, f64, f64, f64, f64)> {
    let q =
        |beats: Option<&Value>, unit: Option<&Value>| (meter_beats(beats) * 4.0) / meter_unit(unit);
    let mut out = vec![(
        0.0,
        0.0,
        q(tempo.get("beats"), tempo.get("unit")),
        meter_beats(tempo.get("beats")),
        meter_unit(tempo.get("unit")),
    )];
    for m in arr(tempo.get("sigs")) {
        let last = out[out.len() - 1];
        let bar = to_number(m.get("bar")) - 1.0;
        if bar <= last.0 {
            continue;
        }
        out.push((
            bar,
            last.1 + (bar - last.0) * last.2,
            q(m.get("beats"), m.get("unit")),
            meter_beats(m.get("beats")),
            meter_unit(m.get("unit")),
        ));
    }
    out
}

fn bar_at(sigs: &[(f64, f64, f64, f64, f64)], b: f64) -> Bar {
    let (mut lo, mut hi) = (0usize, sigs.len() - 1);
    while lo < hi {
        let m = (lo + hi + 1) >> 1;
        if sigs[m].1 <= b {
            lo = m;
        } else {
            hi = m - 1;
        }
    }
    let m = sigs[lo];
    let n = ((b - m.1) / m.2 + 1e-9).floor();
    Bar {
        bar: m.0 + n,
        b0: m.1 + n * m.2,
        num: m.3,
        unit: m.4,
    }
}

fn bar_beat_of(sigs: &[(f64, f64, f64, f64, f64)], bar: f64) -> f64 {
    let mut m = sigs[0];
    for x in sigs {
        if x.0 <= bar {
            m = *x;
        }
    }
    m.1 + (bar - m.0) * m.2
}

fn map_of(tempo: &Obj) -> TempoMap {
    TempoMap::of_room(&obj![("tempo", tempo.clone())])
}

/// arrange.js editTempo: the tempo after a time edit, in beats.
pub fn edit_tempo(tempo: &Obj, kind: &str, ba: f64, bb: f64) -> Obj {
    let map = map_of(tempo);
    let points = arr(tempo.get("points"));
    let sigs = arr(tempo.get("sigs"));
    if points.is_empty() && sigs.is_empty() {
        return tempo.clone();
    }
    let db = bb - ba;
    // (b, bpm, ramp)
    let mut pts = vec![(0.0, to_number(tempo.get("bpm")), truthy(tempo.get("ramp")))];
    pts.extend(points.iter().map(|p| {
        (
            to_number(p.get("b")),
            to_number(p.get("bpm")),
            truthy(p.get("ramp")),
        )
    }));
    let seg_of = |b: f64| {
        pts.iter()
            .copied()
            .rev()
            .find(|p| p.0 <= b + EPS)
            .unwrap_or(pts[0])
    };
    let bpm_of = |b: f64| bpm_at(&map, map.time_at(b));
    let after = |b: f64| pts.iter().any(|p| p.0 > b + EPS);
    let ramp_over = |b: f64| seg_of(b).2 && after(b) && seg_of(b).0 < b - EPS;
    let mut out: Vec<(f64, f64, bool)> = Vec::new();
    let shifted = |f: &dyn Fn(&(f64, f64, bool)) -> bool, d: f64| -> Vec<(f64, f64, bool)> {
        pts.iter()
            .filter(|p| f(p))
            .map(|p| (p.0 + d, p.1, p.2))
            .collect()
    };
    match kind {
        "insert" => {
            let held = bpm_of(ba);
            out.extend(shifted(&|p| p.0 < ba - EPS, 0.0));
            if ramp_over(ba) {
                out.push((ba, held, false));
                out.push((ba + db, held, true));
            }
            out.extend(shifted(&|p| p.0 >= ba - EPS, db));
        }
        "delete" => {
            out.extend(shifted(&|p| p.0 < ba - EPS, 0.0));
            out.push((ba, bpm_of(bb), seg_of(bb).2 && after(bb)));
            out.extend(shifted(&|p| p.0 >= bb - EPS, -db));
        }
        _ => {
            out.extend(shifted(&|p| p.0 < bb - EPS, 0.0));
            out.push((bb, bpm_of(ba), seg_of(ba).2));
            out.extend(shifted(&|p| p.0 > ba + EPS && p.0 < bb - EPS, db));
            out.push((bb + db, bpm_of(bb), seg_of(bb).2 && after(bb)));
            out.extend(shifted(&|p| p.0 >= bb - EPS, db));
        }
    }
    // At one beat the later entry wins; the first tempo is what lands on beat 0.
    let mut by: Vec<(f64, (f64, f64, bool))> = Vec::new();
    for p in out {
        let k = round(p.0 * 16.0) / 16.0;
        let k = if k == 0.0 { 0.0 } else { k };
        match by.iter_mut().find(|x| x.0 == k) {
            Some(x) => x.1 = p,
            None => by.push((k, p)),
        }
    }
    by.sort_by(|a, b| cmp(a.0, b.0));
    let sorted: Vec<(f64, f64, bool)> = by.into_iter().map(|(k, p)| (k, p.1, p.2)).collect();
    let first = sorted
        .iter()
        .copied()
        .rev()
        .find(|p| p.0 <= 0.0)
        .unwrap_or(pts[0]);
    let rest: Vec<(f64, f64, bool)> = sorted.iter().copied().filter(|p| p.0 > 0.0).collect();
    let kept: Vec<Value> = rest
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let prev = if *i > 0 { rest[i - 1] } else { first };
            !(p.1 == prev.1 && !p.2 && !prev.2)
        })
        .map(|(_, p)| {
            let mut o = obj![("b", p.0), ("bpm", p.1)];
            if p.2 {
                o.insert("ramp", true);
            }
            Value::Obj(o)
        })
        .collect();
    let mut next = tempo.clone();
    next.insert("bpm", first.1);
    next.remove("points");
    next.remove("ramp");
    if !kept.is_empty() {
        next.insert("points", kept);
        if first.2 {
            next.insert("ramp", true);
        }
    }
    let s = edit_sigs(tempo, kind, ba, bb);
    next.remove("sigs");
    if !s.is_empty() {
        next.insert("sigs", s);
    }
    tempo_of(Some(&Value::Obj(next)))
}

fn edit_sigs(tempo: &Obj, kind: &str, ba: f64, bb: f64) -> Vec<Value> {
    let sigs = arr(tempo.get("sigs")).to_vec();
    if sigs.is_empty() {
        return sigs;
    }
    let st = sigs_of(tempo);
    let (a, b) = (bar_at(&st, ba), bar_at(&st, bb));
    if !((a.b0 - ba).abs() < EPS && (b.b0 - bb).abs() < EPS) {
        return sigs;
    }
    let n = b.bar - a.bar;
    let meter_at = |bar: f64| {
        let x = bar_at(&st, bar_beat_of(&st, bar));
        (x.num, x.unit)
    };
    let with = |bar: f64, m: (f64, f64)| Value::Obj(sig_obj(bar, m.0, m.1));
    let bar_of = |m: &Value| to_number(m.get("bar"));
    let moved = |m: &Value, d: f64| {
        let mut o = m.as_obj().cloned().unwrap_or_default();
        o.insert("bar", bar_of(m) + d);
        Value::Obj(o)
    };
    let (a1, b1) = (a.bar + 1.0, b.bar + 1.0);
    match kind {
        "insert" => sigs
            .iter()
            .map(|m| {
                if bar_of(m) >= a1 {
                    moved(m, n)
                } else {
                    m.clone()
                }
            })
            .collect(),
        "delete" => {
            let mut out: Vec<Value> = sigs.iter().filter(|m| bar_of(m) < a1).cloned().collect();
            let prev = if a.bar - 1.0 >= 0.0 { a.bar - 1.0 } else { 0.0 };
            if meter_at(b.bar) != meter_at(prev) && a1 >= 2.0 {
                out.push(with(a1, meter_at(b.bar)));
            }
            out.extend(sigs.iter().filter(|m| bar_of(m) > b1).map(|m| moved(m, -n)));
            out
        }
        _ => {
            let mut out: Vec<Value> = sigs
                .iter()
                .filter(|m| bar_of(m) <= b1 - 1.0 || bar_of(m) < a1)
                .cloned()
                .collect();
            if b1 >= 2.0 {
                out.push(with(b1, meter_at(a.bar)));
            }
            out.extend(
                sigs.iter()
                    .filter(|m| bar_of(m) > a1 && bar_of(m) < b1)
                    .map(|m| moved(m, n)),
            );
            out.push(with(b1 + n, meter_at(b.bar)));
            out.extend(sigs.iter().filter(|m| bar_of(m) >= b1).map(|m| moved(m, n)));
            let mut by: Vec<(f64, Value)> = Vec::new();
            for m in out {
                let k = bar_of(&m);
                match by.iter_mut().find(|x| x.0 == k) {
                    Some(x) => x.1 = m,
                    None => by.push((k, m)),
                }
            }
            by.sort_by(|x, y| cmp(x.0, y.0));
            by.into_iter().map(|x| x.1).collect()
        }
    }
}

// ---- Envelopes (lite.js valueAt, arrange.js editPoints) ----

fn curve_shape(u: f64, c: f64) -> f64 {
    if u.is_nan() || u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    let k = 6.0 * clamp(if c.is_nan() { 0.0 } else { c }, -1.0, 1.0);
    if k.abs() < 1e-4 {
        return u;
    }
    (1.0 - (-k * u).exp()) / (1.0 - (-k).exp())
}

fn p_at(p: &Value, i: usize) -> f64 {
    to_number(p.as_arr().and_then(|a| a.get(i)))
}

/// lite.js valueAt (points [[t, v, curve?]]).
fn value_at(points: &[Value], t: f64) -> f64 {
    if t <= p_at(&points[0], 0) {
        return p_at(&points[0], 1);
    }
    let last = &points[points.len() - 1];
    if t >= p_at(last, 0) {
        return p_at(last, 1);
    }
    let (mut lo, mut i) = (1usize, points.len() - 1);
    while lo < i {
        let m = (lo + i) >> 1;
        if p_at(&points[m], 0) <= t {
            lo = m + 1;
        } else {
            i = m;
        }
    }
    let (a, b) = (&points[i - 1], &points[i]);
    let (ta, va) = (p_at(a, 0), p_at(a, 1));
    let c = a.as_arr().and_then(|x| x.get(2)).map_or(0.0, |v| {
        // `c || 0`
        let x = to_number(Some(v));
        if truthy(Some(v)) {
            x
        } else {
            0.0
        }
    });
    let (tb, vb) = (p_at(b, 0), p_at(b, 1));
    va + (vb - va) * curve_shape((t - ta) / (tb - ta), c)
}

fn moved_point(p: &Value, f: &dyn Fn(f64) -> f64) -> Value {
    let a = p.as_arr().cloned().unwrap_or_default();
    let mut out = vec![Value::Num(f(to_number(a.first())))];
    out.extend(a.into_iter().skip(1));
    Value::Arr(out)
}

fn point(t: f64, v: f64) -> Value {
    Value::Arr(vec![Value::Num(t), Value::Num(v)])
}

/// arrange.js editPoints.
fn edit_points(
    points: &[Value],
    kind: &str,
    a: f64,
    b: f64,
    at: &dyn Fn(f64) -> f64,
    copy: &dyn Fn(f64) -> f64,
) -> Vec<Value> {
    if points.is_empty() {
        return points.to_vec();
    }
    let t = |p: &Value| p_at(p, 0);
    let v = |x: f64| value_at(points, x);
    let mut out: Vec<Value> = Vec::new();
    match kind {
        "insert" => {
            let va = v(a);
            out.extend(points.iter().filter(|p| t(p) < a - EPS).cloned());
            out.push(point(a, va));
            out.push(point(at(a), va));
            out.extend(
                points
                    .iter()
                    .filter(|p| t(p) >= a - EPS)
                    .map(|p| moved_point(p, at)),
            );
        }
        "delete" => {
            out.extend(points.iter().filter(|p| t(p) < a - EPS).cloned());
            out.push(point(a, v(a)));
            out.push(point(a, v(b)));
            out.extend(
                points
                    .iter()
                    .filter(|p| t(p) >= b - EPS)
                    .map(|p| moved_point(p, at)),
            );
        }
        _ => {
            let (va, vb) = (v(a), v(b));
            out.extend(points.iter().filter(|p| t(p) < b - EPS).cloned());
            out.push(point(b, vb));
            out.push(point(b, va));
            out.extend(
                points
                    .iter()
                    .filter(|p| t(p) > a + EPS && t(p) < b - EPS)
                    .map(|p| moved_point(p, copy)),
            );
            out.push(point(at(b), vb));
            out.extend(
                points
                    .iter()
                    .filter(|p| t(p) >= b - EPS)
                    .map(|p| moved_point(p, at)),
            );
        }
    }
    let out: Vec<Value> = out
        .iter()
        .map(|p| moved_point(p, &|x| ms(max(0.0, x))))
        .collect();
    let el = |p: &Value, i: usize| p.as_arr().and_then(|a| a.get(i)).cloned();
    (0..out.len())
        .filter(|&i| {
            let p = &out[i];
            let q = i.checked_sub(1).map(|j| &out[j]);
            let r = out.get(i + 1);
            if let Some(q) = q {
                if el(q, 0) == el(p, 0) && el(q, 1) == el(p, 1) {
                    return false;
                }
            }
            !matches!((q, r), (Some(q), Some(r)) if el(q, 0) == el(p, 0) && el(r, 0) == el(p, 0))
        })
        .map(|i| out[i].clone())
        .collect()
}

// ---- Time ----

/// Splits every clip (audio and MIDI) that crosses time t.
fn split_at(tx: &mut Tx, t: f64, now: f64) -> Result<(), Error> {
    let mut list: Vec<(Value, f64, f64)> = clips_of(tx)
        .into_iter()
        .map(|c| (c.id, c.at, c.len))
        .collect();
    list.extend(midi_clips_of(tx).into_iter().map(|c| {
        (
            c.get("id").cloned().unwrap_or_default(),
            to_number(c.get("at")),
            to_number(c.get("len")),
        )
    }));
    for (id, at, len) in list {
        if at < t - 0.001 && at + len > t + 0.001 {
            split_clip(tx, &id, t, now)?;
        }
    }
    Ok(())
}

/// arrange.js editTime: Insert Time ('insert': b - a of silence at a), Delete Time ('delete':
/// a..b taken out) or Duplicate Time ('duplicate': a..b again right after b), across every
/// track. Returns the clips made (duplicates).
pub fn edit_time(tx: &mut Tx, kind: &str, a: f64, b: f64, now: f64) -> Result<Vec<Value>, Error> {
    let wide = b > a + 0.0005;
    if !wide {
        return Ok(Vec::new());
    }
    let a = max(0.0, a);
    let tempo0 = tempo_of(tx.room().get("tempo"));
    let m0 = map_of(&tempo0);
    let (ba, bb) = (m0.beat_at(a), m0.beat_at(b));
    let db = bb - ba;
    split_at(tx, a, now)?;
    if kind != "insert" {
        split_at(tx, b, now)?;
    }
    let tempo1 = edit_tempo(&tempo0, kind, ba, bb);
    tx.room_put("tempo", tempo1)?;
    tx.touch(now)?;
    let m1 = TempoMap::of_room(tx.room());
    let shift = |t: f64, d: f64| max(0.0, m1.time_at(m0.beat_at(t) + d));
    let from = if kind == "insert" { a } else { b };
    let at = |t: f64| {
        if t < from - EPS && kind != "delete" {
            t
        } else {
            shift(t, if kind == "delete" { -db } else { db })
        }
    };
    let copy = |t: f64| shift(t, db);
    let inside = |at: f64, len: f64| at >= a - 0.001 && at + len <= b + 0.001;
    let audio: Vec<(Value, f64, f64)> = clips_of(tx)
        .into_iter()
        .map(|c| (c.id, c.at, c.len))
        .collect();
    let midi: Vec<(Value, f64, f64)> = midi_clips_of(tx)
        .into_iter()
        .map(|c| {
            (
                c.get("id").cloned().unwrap_or_default(),
                to_number(c.get("at")),
                to_number(c.get("len")),
            )
        })
        .collect();
    let dup: Vec<(Value, f64, f64)> = if kind == "duplicate" {
        audio
            .iter()
            .chain(midi.iter())
            .filter(|c| inside(c.1, c.2))
            .cloned()
            .collect()
    } else {
        Vec::new()
    };
    for (id, cat, len) in &audio {
        if kind == "delete" && inside(*cat, *len) {
            remove_clip(tx, id, now)?;
            continue;
        }
        if *cat >= from - 0.001 {
            // lite.js moveClip of a recording to a new start: on the beat grid.
            let to = m1.grid_time(Some(&Value::Num(at(*cat))));
            update_item(tx, id, &obj![("at", to)], &[], now)?;
        }
    }
    let mut hint = 0;
    for (id, cat, len) in &midi {
        if kind == "delete" && inside(*cat, *len) {
            remove_clip(tx, id, now)?;
            continue;
        }
        if *cat >= from - 0.001 {
            let span = max(0.05, at(cat + len) - at(*cat));
            midi_span(tx, &m1, &mut hint, id, at(*cat), span, now)?;
        }
    }
    let mut made = Vec::new();
    for (id, cat, len) in &dup {
        let x = copy_clip(tx, id, Some(&Value::Num(copy(*cat))), None, now)?;
        if x.is_null() {
            continue;
        }
        let xid = x.get("id").cloned().unwrap_or_default();
        if midi_index(tx, &xid).is_some() {
            let ch = obj![
                ("at", copy(*cat)),
                ("len", max(0.05, copy(cat + len) - copy(*cat)))
            ];
            update_midi(tx, &xid, &ch, now)?;
        }
        made.push(x);
    }
    // Automation, sections, what hangs on the time scale, the loop.
    let tracks = tx.room().get("tracks").and_then(Value::as_arr).cloned();
    if let Some(ts) = tracks {
        for (i, t) in ts.iter().enumerate() {
            let Some(auto) = t.get("automation").filter(|x| truthy(Some(x))) else {
                continue;
            };
            let entries: Vec<(String, Value)> = match auto {
                Value::Obj(o) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
                Value::Arr(a) => a
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), v.clone()))
                    .collect(),
                _ => Vec::new(),
            };
            let next: Obj = entries
                .into_iter()
                .map(|(k, ps)| {
                    let v = match &ps {
                        Value::Arr(p) => Value::Arr(edit_points(p, kind, a, b, &at, &copy)),
                        _ => ps,
                    };
                    (k, v)
                })
                .collect();
            tx.put(
                Root::Room,
                &["tracks".into(), crate::song::Seg::Idx(i)],
                "automation",
                Value::Obj(next),
            )?;
        }
    }
    if let Some(Value::Arr(ms_)) = tx.room().get("markers").cloned() {
        if !ms_.is_empty() {
            let mut out: Vec<Value> = Vec::new();
            for m in &ms_ {
                let t = to_number(m.get("t"));
                let t = if t.is_nan() { 0.0 } else { t };
                if kind == "delete" && t >= a - EPS && t < b - EPS {
                    continue;
                }
                if t >= from - EPS || (kind == "delete" && t >= b - EPS) {
                    let mut o = m.as_obj().cloned().unwrap_or_default();
                    o.insert("t", ms(at(t)));
                    out.push(Value::Obj(o));
                } else {
                    out.push(m.clone());
                }
                if kind == "duplicate" && t >= a - EPS && t < b - EPS {
                    let mut o = m.as_obj().cloned().unwrap_or_default();
                    o.insert("id", tx.new_id("k", now));
                    o.insert("t", ms(copy(t)));
                    out.push(Value::Obj(o));
                }
            }
            out.sort_by(|x, y| cmp(to_number(x.get("t")), to_number(y.get("t"))));
            tx.room_put("markers", out)?;
            tx.touch(now)?;
        }
    }
    let rid = tx.song.room_id();
    let hung: Vec<(Value, Obj, f64)> = tx
        .song
        .items
        .iter()
        .filter(|it| it.get("room") == Some(&rid))
        .filter_map(|it| {
            let an = it.get("anchor")?.as_obj()?;
            (an.get("to").and_then(Value::as_str) == Some("ruler")).then(|| {
                let t = to_number(an.get("t"));
                (
                    it.get("id").cloned().unwrap_or_default(),
                    an.clone(),
                    if t.is_nan() { 0.0 } else { t },
                )
            })
        })
        .collect();
    for (id, mut an, t) in hung {
        let nt = if kind == "delete" && t >= a && t < b {
            a
        } else if t >= from - EPS {
            at(t)
        } else {
            t
        };
        if nt != t {
            an.insert("t", ms(nt));
            update_item(tx, &id, &obj![("anchor", an)], &[], now)?;
        }
    }
    let l = tx.room().get("loop").filter(|l| truthy(Some(l))).cloned();
    let g = |k: &str| l.as_ref().and_then(|l| l.get(k));
    let start = max(0.0, num(g("start"), 0.0));
    let end = max(start, num(g("end"), start));
    if end > start {
        let on = truthy(g("on")) && end > start;
        let f = |t: f64| {
            if kind == "delete" {
                if t < a {
                    t
                } else if t < b {
                    a
                } else {
                    at(t)
                }
            } else if t >= from - EPS {
                at(t)
            } else {
                t
            }
        };
        let lp = obj![
            ("start", m1.grid_time(Some(&Value::Num(f(start))))),
            ("end", m1.grid_time(Some(&Value::Num(f(end))))),
            ("on", on),
        ];
        tx.room_put("loop", lp)?;
        tx.touch(now)?;
    }
    // What was made, as it is now.
    Ok(made
        .into_iter()
        .map(|x| current(tx, &x).unwrap_or(x))
        .collect())
}

/// lite.js updateMidi(id, { at, len }) (both given): the clip's span on the beat grid. Finds the
/// clip from where it was last (a time edit walks the clips in order).
fn midi_span(
    tx: &mut Tx,
    map: &TempoMap,
    hint: &mut usize,
    id: &Value,
    at: f64,
    len: f64,
    now: f64,
) -> Result<(), Error> {
    let here = tx
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .and_then(|a| a.get(*hint))
        .and_then(|c| c.get("id"))
        == Some(id);
    let Some(j) = (if here {
        Some(*hint)
    } else {
        midi_index(tx, id)
    }) else {
        return Ok(());
    };
    *hint = j + 1;
    let Some(Value::Obj(mut c)) = tx
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| a[j].clone())
    else {
        return Ok(());
    };
    let len = max(0.05, num(Some(&Value::Num(len)), 2.0));
    let (a, l) = map.grid_span(
        Some(&Value::Num(num(Some(&Value::Num(at)), 0.0))),
        Some(&Value::Num(len)),
    );
    c.insert("at", a);
    c.insert("len", l);
    let next = crate::lite::norm_midi_keep(&Value::Obj(c));
    tx.arr_set(Root::Room, &["midi".into()], j, Value::Obj(next))?;
    tx.touch(now)
}

/// A clip (item or MIDI clip) as it is now.
fn current(tx: &mut Tx, x: &Value) -> Option<Value> {
    let id = x.get("id")?;
    if let Some(j) = midi_index(tx, id) {
        return tx.room().get("midi")?.as_arr()?.get(j).cloned();
    }
    let i = tx.find(id)?;
    Some(tx.item(i).clone())
}

/// arrange.js cutTime: the range taken out as Delete Time does, with what was in it kept to
/// paste back: { len, beats, audio: [items], midi: [clips] } (times from the range's start).
pub fn cut_time(tx: &mut Tx, a: f64, b: f64, now: f64) -> Result<Value, Error> {
    let wide = b > a + 0.0005;
    if !wide {
        return Ok(Value::Null);
    }
    split_at(tx, a, now)?;
    split_at(tx, b, now)?;
    let map = TempoMap::of_room(tx.room());
    let inside = |at: f64, len: f64| at >= a - 0.001 && at + len <= b + 0.001;
    let mut audio = Vec::new();
    for c in clips_of(tx) {
        if !inside(c.at, c.len) {
            continue;
        }
        let i = tx.find(&c.id).expect("a clip's item");
        let mut o = tx.item(i).as_obj().cloned().unwrap_or_default();
        o.insert("at", c.at - a);
        audio.push(Value::Obj(o));
    }
    let midi: Vec<Value> = midi_clips_of(tx)
        .into_iter()
        .filter(|c| inside(to_number(c.get("at")), to_number(c.get("len"))))
        .map(|mut c| {
            let at = to_number(c.get("at"));
            c.insert("at", at - a);
            Value::Obj(c)
        })
        .collect();
    let snap = obj![
        ("len", b - a),
        ("beats", map.beat_at(b) - map.beat_at(a)),
        ("audio", audio),
        ("midi", midi),
    ];
    edit_time(tx, "delete", a, b, now)?;
    Ok(Value::Obj(snap))
}

/// arrange.js pasteTime: the cut range's beats put in at `at`, and its clips back in them.
/// Returns the clips made.
pub fn paste_time(
    tx: &mut Tx,
    at: f64,
    snap: Option<&Value>,
    now: f64,
) -> Result<Vec<Value>, Error> {
    let Some(snap) = snap.filter(|s| truthy(Some(s))) else {
        return Ok(Vec::new());
    };
    let map = TempoMap::of_room(tx.room());
    let end = map.time_at(map.beat_at(at) + to_number(snap.get("beats")));
    edit_time(tx, "insert", at, end, now)?;
    let mut made = Vec::new();
    let rid = tx.song.room_id();
    for it in arr(snap.get("audio")) {
        let mut o = it.as_obj().cloned().unwrap_or_default();
        o.insert("id", tx.new_id("i", now));
        o.insert("room", rid.clone());
        o.insert("created", now);
        o.insert("updated", now);
        o.insert(
            "at",
            map.grid_time(Some(&Value::Num(at + to_number(it.get("at"))))),
        );
        let v = Value::Obj(o);
        tx.push(List::Items, v.clone())?;
        made.push(v);
    }
    for c in arr(snap.get("midi")) {
        let mut args = Obj::new();
        for k in ["lane", "len", "name", "notes", "offset"] {
            if let Some(v) = c.get(k) {
                args.insert(k, v.clone());
            }
        }
        args.insert("at", at + to_number(c.get("at")));
        let x = add_midi_clip(tx, &args, now)?;
        if x.is_null() {
            continue;
        }
        let mut ch = Obj::new();
        for k in ["cc", "envelopes", "scale"] {
            if let Some(v) = c.get(k).filter(|v| !v.is_null()) {
                ch.insert(k, v.clone());
            }
        }
        if ["cc", "envelopes", "scale"]
            .iter()
            .any(|k| truthy(c.get(k)))
        {
            let id = x.get("id").cloned().unwrap_or_default();
            update_midi(tx, &id, &ch, now)?;
        }
        made.push(current(tx, &x).unwrap_or(x));
    }
    Ok(made)
}
