//! The controller surface's song edits (M30 songimport; app/web/lite/surface-app.js): a step
//! pressed on Push's step sequencer (surface-steps.js pressStep, core/steps.js applySeq) and
//! Quantize on Push (notes.js quantize, the piano roll's settings). Duplicate is copyClip,
//! copySlot and duplicateScene (M29). The JS is the oracle of core/tests/song-place.test.js.

use crate::cmd::place::bar_at;
use crate::js::{clamp, finite, max, round, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{add_midi_clip, midi_index, norm_midi_keep, update_midi};
use crate::obj;
use crate::session::{session_slot, update_slot};
use crate::song::{Error, Tx};
use crate::tempo::TempoMap;

/// The commands of this family.
pub const NAMES: &[&str] = &["stepPress", "quantizeNotes"];

pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "stepPress" => "Step (controller)",
        "quantizeNotes" => "Quantize (controller)",
        _ => return None,
    })
}

pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Option<Result<Value, Error>> {
    Some(match name {
        "stepPress" => step_press(tx, c, now),
        "quantizeNotes" => quantize_notes(tx, c, now),
        _ => return None,
    })
}

const MAX_LANES: usize = 16;
const DRUM_LANES: [f64; 4] = [36.0, 38.0, 42.0, 46.0];
const MIN_D: f64 = 1.0 / 64.0;
const EPS: f64 = 1e-5;
const EXPR: [&str; 3] = ["bend", "slide", "pressure"];

fn fine(x: f64) -> f64 {
    round(x * 1e6) / 1e6
}
fn n(o: &Value, k: &str) -> f64 {
    to_number(o.get(k))
}
fn seq_of(v: &Value) -> Option<Value> {
    crate::lite::seq(Some(v), false)
}
fn lanes(seq: &Value) -> &[Value] {
    seq.get("lanes")
        .and_then(Value::as_arr)
        .map_or(&[], |a| a.as_slice())
}
fn with_lanes(seq: &Value, l: Vec<Value>) -> Option<Value> {
    let mut o = seq.as_obj().cloned().unwrap_or_default();
    o.insert("lanes", l);
    seq_of(&Value::Obj(o))
}

/// steps.js newSeq('drum').
fn new_drum_seq() -> Value {
    let l = DRUM_LANES
        .iter()
        .map(|p| {
            Value::Obj(obj![
                ("p", *p),
                ("steps", 16.0),
                ("rate", 0.25),
                ("hits", Vec::<Value>::new())
            ])
        })
        .collect::<Vec<_>>();
    seq_of(&Value::Obj(obj![("mode", "drum"), ("lanes", l)])).expect("a pattern")
}

/// steps.js addSeqLane.
fn add_seq_lane(seq: Value, p: f64) -> Value {
    let ls = lanes(&seq);
    if seq.get("mode").and_then(Value::as_str) != Some("drum") || ls.len() >= MAX_LANES {
        return seq;
    }
    let used: Vec<f64> = ls.iter().map(|l| n(l, "p")).collect();
    let mut q = p;
    while used.contains(&q) && q < 127.0 {
        q += 1.0;
    }
    if used.contains(&q) {
        return seq;
    }
    let like = ls.last().cloned().unwrap_or_default();
    let mut l = ls.to_vec();
    l.push(Value::Obj(obj![
        ("p", q),
        (
            "steps",
            like.get("steps").cloned().unwrap_or(Value::Num(16.0))
        ),
        (
            "rate",
            like.get("rate").cloned().unwrap_or(Value::Num(0.25))
        ),
        ("hits", Vec::<Value>::new())
    ]));
    with_lanes(&seq, l).unwrap_or(seq)
}

/// surface-steps.js pressStep: the pattern after step `s` of `pitch` is pressed (on at `v` if
/// off, else off); None when nothing can change.
pub fn press_step(seq: Option<Value>, pitch: f64, s: f64, v: f64) -> Option<Value> {
    let mut next = seq.unwrap_or_else(new_drum_seq);
    if next.get("mode").and_then(Value::as_str) != Some("drum") {
        return None;
    }
    let find = |q: &Value| lanes(q).iter().position(|l| n(l, "p") == pitch);
    let li = match find(&next) {
        Some(i) => i,
        None => {
            if lanes(&next).len() >= MAX_LANES {
                return None;
            }
            next = add_seq_lane(next, pitch);
            let li = find(&next)?;
            let first = lanes(&next)[0].clone();
            let mut l = lanes(&next).to_vec();
            let mut lane = l[li].as_obj().cloned().unwrap_or_default();
            lane.insert("steps", first.get("steps").cloned().unwrap_or_default());
            lane.insert("rate", first.get("rate").cloned().unwrap_or_default());
            l[li] = Value::Obj(lane);
            next = with_lanes(&next, l)?;
            li
        }
    };
    let lane = lanes(&next).get(li)?.clone();
    if s >= n(&lane, "steps") {
        return None;
    }
    let hits = lane
        .get("hits")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let has = hits.iter().any(|h| n(h, "s") == s);
    let hits: Vec<Value> = if has {
        hits.into_iter().filter(|h| n(h, "s") != s).collect()
    } else {
        let mut h = hits;
        h.push(Value::Obj(obj![("v", v), ("s", s)]));
        h
    };
    let mut l = lanes(&next).to_vec();
    let mut lo = lane.as_obj().cloned().unwrap_or_default();
    lo.insert("hits", hits);
    l[li] = Value::Obj(lo);
    with_lanes(&next, l)
}

/// steps.js stepIndex.
fn step_index(j: f64, steps: f64, dir: &str) -> f64 {
    if dir == "rev" {
        return steps - 1.0 - (j % steps);
    }
    if dir == "pingpong" && steps > 1.0 {
        let period = 2.0 * steps - 2.0;
        let m = j % period;
        return if m < steps { m } else { period - m };
    }
    j % steps
}

/// steps.js renderSeq: the notes a pattern writes over (from, len) beats of the clip.
pub fn render_seq(seq: Option<&Value>, from: f64, len: f64) -> Vec<Obj> {
    let mut out: Vec<Obj> = Vec::new();
    let Some(seq) = seq else { return out };
    let end = from + len;
    for lane in lanes(seq) {
        let hits = lane
            .get("hits")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default();
        if hits.is_empty() {
            continue;
        }
        let (rate, steps, swing_amt) = (n(lane, "rate"), n(lane, "steps"), n(lane, "swing"));
        let dir = lane.get("dir").and_then(Value::as_str).unwrap_or("fwd");
        let count = (len / rate + EPS).floor();
        let mut j = 0.0;
        while j < count {
            let idx = step_index(j, steps, dir);
            if let Some(h) = hits.iter().find(|h| n(h, "s") == idx) {
                let r = h.get("r").map_or(1.0, |x| to_number(Some(x)));
                let r = if r == 0.0 || r.is_nan() { 1.0 } else { r };
                let g = h
                    .get("g")
                    .filter(|x| !x.is_null())
                    .map_or(1.0, |x| to_number(Some(x)));
                let swing = if j % 2.0 != 0.0 {
                    (swing_amt * rate) / 2.0
                } else {
                    0.0
                };
                let o = h.get("o").map_or(0.0, |x| finite(Some(x), 0.0));
                let t0 = from + (j + o) * rate + swing;
                let d = fine(max(
                    MIN_D,
                    if r > 1.0 {
                        (g.min(1.0) * rate) / r
                    } else {
                        g * rate
                    },
                ));
                let mut i = 0.0;
                while i < r {
                    let t = fine(max(from, t0 + (i * rate) / r));
                    if t >= end - EPS {
                        break;
                    }
                    let p = h
                        .get("p")
                        .filter(|x| !x.is_null())
                        .cloned()
                        .unwrap_or_else(|| lane.get("p").cloned().unwrap_or_default());
                    let mut nn = obj![
                        ("p", p),
                        ("t", t),
                        ("d", d),
                        ("v", h.get("v").cloned().unwrap_or_default())
                    ];
                    if let Some(c) = h.get("c").filter(|c| !c.is_null()) {
                        if to_number(Some(c)) < 1.0 {
                            nn.insert("chance", c.clone());
                        }
                    }
                    if truthy(h.get("vr")) {
                        nn.insert("velRange", h.get("vr").cloned().unwrap_or_default());
                    }
                    out.push(nn);
                    i += 1.0;
                }
            }
            j += 1.0;
        }
    }
    sort_notes(&mut out);
    out
}

fn sort_notes(v: &mut [Obj]) {
    v.sort_by(|a, b| {
        let d = to_number(a.get("t")) - to_number(b.get("t"));
        let d = if d != 0.0 && !d.is_nan() {
            d
        } else {
            to_number(a.get("p")) - to_number(b.get("p"))
        };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
}

fn same(a: &Obj, b: &Obj) -> bool {
    a.get("p") == b.get("p")
        && (to_number(a.get("t")) - to_number(b.get("t"))).abs() < EPS
        && (to_number(a.get("d")) - to_number(b.get("d"))).abs() < EPS
}

/// steps.js applySeq: a clip's notes after its pattern changes from `before` to `after`.
pub fn apply_seq(
    notes: &[Value],
    before: Option<&Value>,
    after: Option<&Value>,
    from: f64,
    len: f64,
) -> Vec<Value> {
    let mut left = render_seq(before, from, len);
    let mut kept: Vec<Obj> = Vec::new();
    let mut taken: Vec<Obj> = Vec::new();
    for nv in notes {
        let no = nv.as_obj().cloned().unwrap_or_default();
        match left.iter().position(|m| same(m, &no)) {
            Some(i) => {
                left.remove(i);
                taken.push(no);
            }
            None => kept.push(no),
        }
    }
    let made = render_seq(after, from, len).into_iter().map(|nn| {
        let Some(old) = taken.iter().find(|m| same(m, &nn)) else {
            return nn;
        };
        let mut x = nn.clone();
        for k in EXPR {
            if truthy(old.get(k)) {
                x.insert(k, old.get(k).cloned().unwrap_or_default());
            }
        }
        x
    });
    kept.extend(made);
    sort_notes(&mut kept);
    kept.into_iter().map(Value::Obj).collect()
}

/// lite.js midiClipsOf on one lane: its MIDI clips, normalised (only those: a song's other
/// clips aren't read).
fn lane_clips(tx: &Tx, lane: f64) -> Vec<Obj> {
    let Some(Value::Arr(a)) = tx.room().get("midi") else {
        return Vec::new();
    };
    a.iter()
        .filter(|c| truthy(c.get("id")))
        .filter(|c| {
            clamp(
                round(finite(c.get("lane"), 0.0)),
                0.0,
                crate::lite::MAX_TRACKS - 1.0,
            ) == lane
        })
        .map(norm_midi_keep)
        .collect()
}

/// `stepPress {lane, open?, t, pitch, step, v}` (surface-app.js steps.press): step `step` of
/// `pitch` pressed on track `lane`'s clip (the one open in the piano roll, `open`, if it is
/// that track's; else the one under the playhead at `t` seconds; else a new one-bar clip
/// "Steps" at the playhead's bar). Returns the clip, or null when nothing could change.
pub fn step_press(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let lane = to_number(c.get("lane"));
    let t = to_number(c.get("t"));
    let open = c.get("open").filter(|o| truthy(Some(o)));
    let clips = lane_clips(tx, lane);
    let mut clip = open
        .and_then(|o| clips.iter().find(|m| m.get("id") == Some(o)))
        .or_else(|| {
            clips.iter().find(|m| {
                let (at, len) = (to_number(m.get("at")), to_number(m.get("len")));
                at <= t + 1e-6 && t < at + len
            })
        })
        .cloned();
    if clip.is_none() {
        let map = TempoMap::of_room(tx.room());
        let (b0, beats) = bar_at(&map, map.beat_at(max(0.0, t)));
        let at = map.time_at(b0);
        let f = obj![
            ("lane", lane),
            ("at", at),
            ("len", map.time_at(b0 + beats) - at),
            ("name", "Steps")
        ];
        match add_midi_clip(tx, &f, now)? {
            Value::Obj(o) => clip = Some(o),
            _ => return Ok(Value::Null),
        }
    }
    let clip = clip.expect("a clip");
    let before = clip.get("seq").and_then(seq_of);
    let Some(next) = press_step(
        before.clone(),
        to_number(c.get("pitch")),
        to_number(c.get("step")),
        to_number(c.get("v")),
    ) else {
        return Ok(Value::Null);
    };
    let map = TempoMap::of_room(tx.room());
    let (at, len) = (to_number(clip.get("at")), to_number(clip.get("len")));
    let from = {
        let o = to_number(clip.get("offset"));
        if o != 0.0 && !o.is_nan() {
            o
        } else {
            0.0
        }
    };
    let span = map.beat_at(at + len) - map.beat_at(at);
    let notes = clip
        .get("notes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let notes = apply_seq(&notes, before.as_ref(), Some(&next), from, span);
    let id = clip.get("id").cloned().unwrap_or_default();
    update_midi(tx, &id, &obj![("seq", next), ("notes", notes)], now)
}

/// notes.js quantize (every note): starts (and/or ends) pulled toward the grid by `amount`.
pub fn quantize(notes: &[Value], grid: f64, amount: f64, start: bool, end: bool) -> Vec<Value> {
    let a = clamp(amount, 0.0, 1.0);
    let snap = |t: f64| round(t / grid) * grid;
    notes
        .iter()
        .map(|nv| {
            let mut o = nv.as_obj().cloned().unwrap_or_default();
            let (nt, nd) = (to_number(o.get("t")), to_number(o.get("d")));
            let t = if start {
                max(0.0, nt + a * (snap(nt) - nt))
            } else {
                nt
            };
            o.insert("t", t);
            if end {
                let old_end = nt + nd;
                let mut target = snap(old_end);
                if target <= t + 1e-9 {
                    target = (if start { snap(t) } else { t }) + grid;
                }
                let e = old_end + a * (target - old_end);
                o.insert("d", max(MIN_D, e - t));
            }
            Value::Obj(o)
        })
        .collect()
}

/// `quantizeNotes {id | lane + scene, grid?, amount?, start?, end?}` (surface-app.js
/// quantizeClip, the piano roll's Quantise settings: `grid` beats (0: a 16th), `amount`
/// 0..100): a MIDI clip's or a MIDI slot's notes quantized. Null when it has none, or they are
/// on the grid already.
pub fn quantize_notes(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let slot = c.get("scene").filter(|x| !x.is_null()).cloned();
    let lane = c.get("lane").cloned().unwrap_or_default();
    let notes: Vec<Value> = match &slot {
        Some(scene) => {
            let Some(x) = session_slot(tx.room(), &lane, scene) else {
                return Ok(Value::Null);
            };
            if x.get("kind").and_then(Value::as_str) != Some("midi") {
                return Ok(Value::Null);
            }
            match x.get("notes") {
                Some(Value::Arr(a)) => a.clone(),
                _ => return Ok(Value::Null),
            }
        }
        None => {
            let id = c.get("id").cloned().unwrap_or_default();
            let one = midi_index(tx, &id)
                .and_then(|j| tx.room().get("midi")?.as_arr()?.get(j).map(norm_midi_keep));
            match one {
                Some(m) => m
                    .get("notes")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default(),
                None => return Ok(Value::Null),
            }
        }
    };
    let g = to_number(c.get("grid"));
    let grid = if g > 0.0 { g } else { 0.25 };
    let amount = c
        .get("amount")
        .filter(|x| !x.is_null())
        .map_or(100.0, |x| to_number(Some(x)))
        / 100.0;
    let start = c
        .get("start")
        .filter(|x| !x.is_null())
        .is_none_or(|x| truthy(Some(x)));
    let end = truthy(c.get("end"));
    let next = quantize(&notes, grid, amount, start, end);
    let unchanged = next.len() == notes.len()
        && notes.iter().zip(&next).all(|(a, b)| {
            (n(a, "t") - n(b, "t")).abs() < 1e-9 && (n(a, "d") - n(b, "d")).abs() < 1e-9
        });
    if unchanged {
        return Ok(Value::Null);
    }
    let ch = obj![("notes", next)];
    match slot {
        Some(scene) => update_slot(tx, &lane, &scene, &ch, now),
        None => update_midi(tx, c.get("id").unwrap_or(&Value::Null), &ch, now),
    }
}
