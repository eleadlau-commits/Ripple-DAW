//! Workspace's clip edits and normalisers, as core/lite.js (and core/steps.js) make them: audio
//! clips (memo items on a lane), warp, MIDI clips (room.midi) with their notes, scales, step
//! patterns, controller lanes and envelopes. Unlike the JS normalisers, fields they don't know
//! are kept (after the known ones), so a newer app's additions survive an edit here.

use crate::js::{clamp, finite, max, round, slice16, to_number, to_string, truthy};
use crate::json::{Obj, Value};
use crate::model::{s, update_item};
use crate::obj;
use crate::song::{err, Error, Root, Tx};
use crate::tempo::TempoMap;

pub const MAX_TRACKS: f64 = 512.0;
pub const MIN_TRACKS: f64 = 8.0;
pub const WARP_MODES: [&str; 6] = [
    "beats",
    "tones",
    "complex",
    "repitch",
    "complexpro",
    "texture",
];
pub const SCALES: [&str; 14] = [
    "major",
    "minor",
    "dorian",
    "phrygian",
    "lydian",
    "mixolydian",
    "locrian",
    "harmonic-minor",
    "melodic-minor",
    "major-pentatonic",
    "minor-pentatonic",
    "blues",
    "whole-tone",
    "diminished",
];
const STEP_RATES: [f64; 6] = [0.125, 1.0 / 6.0, 0.25, 1.0 / 3.0, 0.5, 1.0];
const STEP_DIRS: [&str; 3] = ["fwd", "rev", "pingpong"];
const SEQ_MODES: [&str; 2] = ["drum", "melodic"];

/// lite.js GROOVES' ids: swing8-54 ... swing16-71.
fn is_groove(v: Option<&Value>) -> bool {
    let Some(Value::Str(g)) = v else { return false };
    [8, 16].iter().any(|d| {
        [54, 58, 62, 66, 71]
            .iter()
            .any(|p| *g == format!("swing{d}-{p}"))
    })
}

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
fn r5(x: f64) -> f64 {
    round(x * 1e5) / 1e5
}
/// `x?.[k]`.
fn at<'a>(v: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    v.and_then(|v| v.get(k))
}
/// `Number.isFinite(Number(x))`.
fn finite_num(v: Option<&Value>) -> bool {
    to_number(v).is_finite()
}
/// Appends `src`'s fields that the normaliser doesn't know (`known`) to `out`.
fn keep_unknown(out: &mut Obj, src: Option<&Value>, known: &[&str]) {
    if let Some(Value::Obj(o)) = src {
        for (k, v) in o.iter() {
            if !known.contains(&k.as_str()) && !out.has(k) {
                out.insert(k.clone(), v.clone());
            }
        }
    }
}
/// `Object.entries(x)` of an object or an array.
fn entries(v: &Value) -> Vec<(String, Value)> {
    match v {
        Value::Obj(o) => o.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Value::Arr(a) => a
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        Value::Str(t) => t
            .chars()
            .enumerate()
            .map(|(i, c)| (i.to_string(), Value::from(c.to_string())))
            .collect(),
        _ => Vec::new(),
    }
}

// ---- Warp ----

const WARP_KNOWN: [&str; 9] = [
    "on",
    "bpm",
    "mode",
    "envelope",
    "transpose",
    "formants",
    "grain",
    "flux",
    "markers",
];

/// lite.js warpOf (a recording's warp made valid), keeping unknown fields.
pub fn warp_of(item: Option<&Value>) -> Obj {
    let w = at(item, "warp").filter(|w| truthy(Some(w)));
    let mut markers: Vec<(f64, f64)> = Vec::new();
    if let Some(Value::Arr(ms)) = at(w, "markers") {
        for m in ms {
            let sv = r5(max(0.0, num(m.get("s"), f64::NAN)));
            let b = r5(num(m.get("b"), f64::NAN));
            if sv.is_finite() && b.is_finite() {
                markers.push((sv, b));
            }
        }
    }
    markers.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
    let kept: Vec<Value> = markers
        .iter()
        .enumerate()
        .filter(|(i, m)| *i == 0 || (m.0 > markers[i - 1].0 && m.1 > markers[i - 1].1))
        .map(|(_, m)| Value::Obj(obj![("s", m.0), ("b", m.1)]))
        .collect();
    let mut out = obj![
        ("on", truthy(at(w, "on"))),
        ("bpm", clamp(num(at(w, "bpm"), 120.0), 20.0, 999.0))
    ];
    if let Some(Value::Str(m)) = at(w, "mode") {
        if WARP_MODES.contains(&m.as_str()) {
            out.insert("mode", s(m));
        }
    }
    let present = |k: &str| at(w, k).is_some_and(|v| !v.is_null());
    if present("envelope") {
        out.insert(
            "envelope",
            clamp(round(num(at(w, "envelope"), 100.0)), 0.0, 100.0),
        );
    }
    let tr = round(clamp(num(at(w, "transpose"), 0.0), -48.0, 48.0) * 100.0) / 100.0;
    if tr != 0.0 {
        out.insert("transpose", tr);
    }
    if present("formants") {
        out.insert(
            "formants",
            clamp(round(num(at(w, "formants"), 100.0)), 0.0, 100.0),
        );
    }
    if present("grain") {
        out.insert("grain", clamp(round(num(at(w, "grain"), 40.0)), 0.0, 100.0));
    }
    if present("flux") {
        out.insert("flux", clamp(round(num(at(w, "flux"), 0.0)), 0.0, 100.0));
    }
    if !kept.is_empty() {
        out.insert("markers", kept);
    }
    keep_unknown(&mut out, w, &WARP_KNOWN);
    out
}

/// lite.js setWarp: the clip's warp with `changes` made, normalised.
pub fn set_warp(tx: &mut Tx, id: &Value, changes: &Obj, now: f64) -> Result<Value, Error> {
    let Some(i) = tx.find(id) else {
        return Ok(Value::Null);
    };
    let mut w = warp_of(Some(tx.item(i)));
    for (k, v) in changes.iter() {
        w.insert(k.clone(), v.clone());
    }
    let next = warp_of(Some(&Value::Obj(obj![("warp", w)])));
    update_item(tx, id, &obj![("warp", next)], &[], now)
}

// ---- Tracks: just what placing a clip needs ----

/// Lanes that are group tracks and where each track sends (lite.js tracksOf's `group` and
/// `output`, with fixRoutes' rules), worked out only when a clip is aimed at a group: (count,
/// [(group, output)]). Session lanes are read from the saved slots.
fn routes(tx: &Tx) -> (usize, Vec<(bool, Option<usize>)>) {
    let room = tx.room();
    let mut saved: std::collections::HashMap<usize, Value> = std::collections::HashMap::new();
    if let Some(Value::Arr(ts)) = room.get("tracks") {
        for t in ts {
            if let Some(Value::Num(l)) = t.get("lane") {
                if l.fract() == 0.0 && l.is_finite() && *l >= 0.0 && *l < 1e9 {
                    saved.insert(*l as usize, t.clone());
                }
            }
        }
    }
    let mut count = MIN_TRACKS;
    let mut used = |l: f64| {
        if l + 1.0 > count {
            count = l + 1.0;
        }
    };
    let rid = tx.song.room_id();
    for it in tx.song.items.iter() {
        if it.get("room") == Some(&rid)
            && it.get("kind") == Some(&s("memo"))
            && it.get("at").is_some_and(|a| !a.is_null())
        {
            let l = it.get("lane");
            used(if truthy(l) { to_number(l) } else { 0.0 });
        }
    }
    if let Some(Value::Arr(ms)) = room.get("midi") {
        for c in ms.iter().filter(|c| truthy(c.get("id"))) {
            used(clamp(round(num(c.get("lane"), 0.0)), 0.0, MAX_TRACKS - 1.0));
        }
    }
    if truthy(room.get("session")) {
        if let Some(Value::Obj(slots)) = at(room.get("session"), "slots") {
            for k in slots.keys() {
                if let Ok(l) = k.parse::<f64>() {
                    if l < MAX_TRACKS {
                        used(l);
                    }
                }
            }
        }
    }
    for l in saved.keys() {
        used(*l as f64);
    }
    let count = clamp(count, MIN_TRACKS, MAX_TRACKS) as usize;
    let mut t: Vec<(bool, Option<usize>)> = (0..count)
        .map(|lane| match saved.get(&lane) {
            Some(x) => {
                let out = match x.get("output") {
                    Some(Value::Num(o)) if o.fract() == 0.0 && *o >= 0.0 && *o < MAX_TRACKS => {
                        Some(*o as usize)
                    }
                    _ => None,
                };
                (truthy(x.get("group")), out)
            }
            None => (false, None),
        })
        .collect();
    for lane in 0..count {
        if let Some(o) = t[lane].1 {
            if o == lane || !t.get(o).is_some_and(|x| x.0) {
                t[lane].1 = None;
            }
        }
    }
    for lane in 0..count {
        let mut seen = vec![lane];
        let mut g = t[lane].1;
        while let Some(x) = g {
            if seen.contains(&x) {
                t[lane].1 = None;
                break;
            }
            seen.push(x);
            g = t.get(x).and_then(|y| y.1);
        }
    }
    (count, t)
}

fn group_lane_saved(tx: &Tx, lane: f64) -> bool {
    if !(lane.fract() == 0.0 && (0.0..MAX_TRACKS).contains(&lane)) {
        return false;
    }
    let Some(Value::Arr(ts)) = tx.room().get("tracks") else {
        return false;
    };
    // The last saved entry for the lane wins (tracksOf's Map).
    ts.iter()
        .rev()
        .find(|t| t.get("lane") == Some(&Value::Num(lane)))
        .is_some_and(|t| truthy(t.get("group")))
}

/// lite.js isGroupLane.
fn is_group_lane(tx: &Tx, lane: f64) -> bool {
    if !group_lane_saved(tx, lane) {
        return false;
    }
    let (_, t) = routes(tx);
    t.get(lane as usize).is_some_and(|x| x.0)
}

/// lite.js clipLane: where a clip aimed at `lane` goes (never onto a group); None if nowhere.
pub fn clip_lane(tx: &Tx, lane: f64) -> Option<f64> {
    if !group_lane_saved(tx, lane) {
        return Some(lane);
    }
    let (_, t) = routes(tx);
    let l = lane as usize;
    if !t.get(l).is_some_and(|x| x.0) {
        return Some(lane);
    }
    if let Some(c) = t.iter().position(|x| x.1 == Some(l) && !x.0) {
        return Some(c as f64);
    }
    t.iter()
        .enumerate()
        .find(|(i, x)| *i > l && !x.0)
        .map(|(i, _)| i as f64)
}

// ---- Audio clips ----

/// Workspace's Add audio (song.js addAudio): a recording placed on a lane (never a group), as a
/// memo item with its first take, and its warp when given. Fields: lane, at, media, mime,
/// seconds, takeName, text; `warp`: setWarp's changes.
pub fn add_clip(tx: &mut Tx, f: &Obj, warp: Option<&Obj>, now: f64) -> Result<Value, Error> {
    let lane_v = f.get("lane").cloned().unwrap_or_default();
    let lane = match &lane_v {
        Value::Num(l) => clip_lane(tx, *l).map(Value::Num).unwrap_or(lane_v.clone()),
        _ => lane_v,
    };
    let mut fields = obj![("kind", "memo")];
    for k in ["media", "mime", "seconds", "takeName", "text", "at"] {
        if let Some(v) = f.get(k) {
            fields.insert(k, v.clone());
        }
    }
    fields.insert("lane", lane);
    let item = crate::model::make_item(tx, &fields, now)?;
    if let Some(w) = warp {
        let id = item.get("id").cloned().unwrap_or_default();
        return set_warp(tx, &id, w, now);
    }
    Ok(item)
}

/// lite.js moveClip (audio or MIDI).
pub fn move_clip(
    tx: &mut Tx,
    id: &Value,
    a: Option<&Value>,
    lane: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let midi = midi_pos(tx, id);
    let mut lane = lane.filter(|l| !l.is_null()).cloned();
    if let Some(l) = &lane {
        let r = round(num(Some(l), 0.0));
        if is_group_lane(tx, r) {
            let placed = midi.is_some()
                || tx
                    .find(id)
                    .is_some_and(|i| tx.item(i).get("at").is_some_and(|x| !x.is_null()));
            lane = if placed {
                None
            } else {
                clip_lane(tx, r).map(Value::Num)
            };
        }
    }
    if midi.is_some() {
        let mut ch = Obj::new();
        if let Some(a) = a {
            ch.insert("at", a.clone());
        }
        ch.insert("lane", lane.unwrap_or_default());
        return update_midi(tx, id, &ch, now);
    }
    let mut ch = Obj::new();
    if let Some(a) = a.filter(|a| !a.is_null()) {
        // On the beat grid (lite.js gridTime), not the millisecond.
        ch.insert("at", TempoMap::of_room(tx.room()).grid_time(Some(a)));
    }
    if let Some(l) = lane.filter(|l| !l.is_null()) {
        ch.insert(
            "lane",
            clamp(round(num(Some(&l), 0.0)), 0.0, MAX_TRACKS - 1.0),
        );
    }
    update_item(tx, id, &ch, &[], now)
}

pub fn trim_clip(
    tx: &mut Tx,
    id: &Value,
    start: Option<&Value>,
    end: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let t = obj![
        ("start", max(0.0, num(start, 0.0))),
        ("end", max(0.0, num(end, 0.0)))
    ];
    update_item(tx, id, &obj![("trim", t)], &[], now)
}

pub fn fade_clip(
    tx: &mut Tx,
    id: &Value,
    fade_in: Option<&Value>,
    fade_out: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let f = obj![
        ("in", max(0.0, num(fade_in, 0.0))),
        ("out", max(0.0, num(fade_out, 0.0)))
    ];
    update_item(tx, id, &obj![("fade", f)], &[], now)
}

/// lite.js removeClip: a recording goes to the bin (off the time scale), a MIDI clip is deleted.
pub fn remove_clip(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let Some(j) = midi_pos(tx, id) else {
        return update_item(tx, id, &obj![("at", Value::Null)], &[], now);
    };
    tx.arr_del(Root::Room, &["midi".into()], j)?;
    tx.touch(now)?;
    Ok(Value::Bool(true))
}

// ---- MIDI clips ----

fn midi_pos(tx: &Tx, id: &Value) -> Option<usize> {
    tx.room()
        .get("midi")?
        .as_arr()?
        .iter()
        .position(|c| c.get("id") == Some(id))
}

/// lite.js addMidiClip: { lane, at, len, name, notes, offset } (seconds; notes in beats).
/// Both ends land on the beat grid (gridSpan); with no `len`, a bar of the tempo map.
pub fn add_midi_clip(tx: &mut Tx, f: &Obj, now: f64) -> Result<Value, Error> {
    let lane = match f.get("lane") {
        None => Value::Num(0.0),
        Some(Value::Num(l)) => match clip_lane(tx, *l) {
            Some(l) => Value::Num(l),
            None => return Ok(Value::Null),
        },
        Some(v) => v.clone(),
    };
    let d = |k: &str, v: Value| f.get(k).cloned().unwrap_or(v);
    let map = TempoMap::of_room(tx.room());
    let at_v = d("at", Value::Num(0.0));
    let len = match f.get("len").filter(|l| !l.is_null()) {
        Some(l) => l.clone(),
        None => match &at_v {
            Value::Num(a) => Value::Num(map.bar_length(*a)),
            _ => return err("addMidiClip needs len when at isn't a number"),
        },
    };
    let (at, len) = map.grid_span(Some(&at_v), Some(&len));
    let id = tx.new_id("x", now);
    let raw = obj![
        ("id", id),
        ("lane", lane),
        ("at", at),
        ("len", len),
        ("name", d("name", s("MIDI"))),
        ("notes", d("notes", Value::Arr(Vec::new()))),
        ("offset", d("offset", Value::Num(0.0))),
    ];
    let clip = Value::Obj(norm_midi_keep(&Value::Obj(raw)));
    match tx.room().get("midi") {
        Some(Value::Arr(a)) => {
            let n = a.len();
            tx.arr_ins(Root::Room, &["midi".into()], n, clip.clone())?;
        }
        _ => tx.room_put("midi", vec![clip.clone()])?,
    }
    tx.touch(now)?;
    Ok(clip)
}

/// lite.js updateMidi: any of lane, at, len, offset, name, notes, scale, cc, groove ('' none),
/// seq ('' none), envelopes, envLoop (0 none).
pub fn update_midi(tx: &mut Tx, id: &Value, changes: &Obj, now: f64) -> Result<Value, Error> {
    let Some(j) = midi_pos(tx, id) else {
        return Ok(Value::Null);
    };
    let mut c = match &tx
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| a[j].clone())
    {
        Some(Value::Obj(o)) => o.clone(),
        _ => Obj::new(),
    };
    let group = changes
        .get("lane")
        .is_some_and(|l| !l.is_null() && matches!(l, Value::Num(x) if is_group_lane(tx, *x)));
    for (k, v) in changes.iter() {
        if v.is_null() || (group && k == "lane") {
            continue;
        }
        c.insert(k.clone(), v.clone());
    }
    // A new start or length lands on the beat grid (gridSpan): the clip's end keeps its place.
    if ["at", "len"]
        .iter()
        .any(|k| changes.get(k).is_some_and(|v| !v.is_null()))
    {
        let len = max(0.05, num(c.get("len"), 2.0));
        let (a, l) = TempoMap::of_room(tx.room()).grid_span(
            Some(&Value::Num(num(c.get("at"), 0.0))),
            Some(&Value::Num(len)),
        );
        c.insert("at", a);
        c.insert("len", l);
    }
    let mut next = norm_midi_keep(&Value::Obj(c));
    if changes.get("groove") == Some(&s("")) {
        next.remove("groove");
    }
    if changes.get("seq") == Some(&s("")) {
        next.remove("seq");
    }
    if changes.get("envLoop") == Some(&Value::Num(0.0)) {
        next.remove("envLoop");
    }
    let next = Value::Obj(next);
    tx.arr_set(Root::Room, &["midi".into()], j, next.clone())?;
    tx.touch(now)?;
    Ok(next)
}

const MIDI_KNOWN: [&str; 13] = [
    "scale",
    "groove",
    "seq",
    "id",
    "lane",
    "at",
    "len",
    "offset",
    "name",
    "notes",
    "cc",
    "envelopes",
    "envLoop",
];

/// lite.js normMidi exactly (what it drops, it drops).
pub fn norm_midi(c: &Value) -> Obj {
    norm_midi_with(c, false)
}

/// normMidi, keeping the fields it doesn't know (on the clip, its notes, scale and pattern).
pub fn norm_midi_keep(c: &Value) -> Obj {
    norm_midi_with(c, true)
}

fn norm_midi_with(c: &Value, keep: bool) -> Obj {
    let g = |k: &str| c.get(k);
    let mut out = Obj::new();
    if truthy(g("scale")) {
        out.insert("scale", scale_of(g("scale"), keep));
    }
    if is_groove(g("groove")) {
        out.insert("groove", g("groove").cloned().unwrap_or_default());
    }
    if let Some(seq) = seq_of(g("seq"), keep) {
        out.insert("seq", seq);
    }
    out.insert("id", to_string(g("id")));
    out.insert(
        "lane",
        clamp(round(num(g("lane"), 0.0)), 0.0, MAX_TRACKS - 1.0),
    );
    out.insert("at", max(0.0, num(g("at"), 0.0)));
    out.insert("len", max(0.05, num(g("len"), 2.0)));
    out.insert("offset", max(0.0, num(g("offset"), 0.0)));
    out.insert(
        "name",
        match g("name") {
            Some(Value::Str(n)) => s(&slice16(n, 60)),
            _ => s("MIDI"),
        },
    );
    let mut notes: Vec<Obj> = match g("notes") {
        Some(Value::Arr(a)) => a.iter().map(|n| note_of(n, keep)).collect(),
        _ => Vec::new(),
    };
    notes.sort_by(|a, b| {
        let d = to_number(a.get("t")) - to_number(b.get("t"));
        let d = if d != 0.0 && !d.is_nan() {
            d
        } else {
            to_number(a.get("p")) - to_number(b.get("p"))
        };
        d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
    });
    out.insert(
        "notes",
        notes.into_iter().map(Value::Obj).collect::<Vec<_>>(),
    );
    let lanes = cc_lanes_of(g("cc"));
    if !lanes.is_empty() {
        out.insert("cc", lanes);
    }
    let env = clip_envelopes_of(g("envelopes"));
    if !env.is_empty() {
        out.insert("envelopes", env);
    }
    if truthy(g("envelopes")) {
        if let Some(l) = env_loop_of(g("envLoop")) {
            out.insert("envLoop", l);
        }
    }
    if keep {
        keep_unknown(&mut out, Some(c), &MIDI_KNOWN);
    }
    out
}

/// lite.js scaleOf.
pub fn scale_of(sv: Option<&Value>, keep: bool) -> Obj {
    let mode = match at(sv, "mode") {
        Some(Value::Str(m)) if SCALES.contains(&m.as_str()) => m.clone(),
        _ => "major".into(),
    };
    let mut out = obj![
        ("on", truthy(at(sv, "on"))),
        ("root", clamp(round(num(at(sv, "root"), 0.0)), 0.0, 11.0)),
        ("mode", mode)
    ];
    if keep {
        keep_unknown(&mut out, sv, &["on", "root", "mode"]);
    }
    out
}

const NOTE_KNOWN: [&str; 9] = [
    "p", "t", "d", "v", "chance", "velRange", "bend", "slide", "pressure",
];

/// lite.js noteOf (with noteOdds and noteExpr).
pub fn note_of(n: &Value, keep: bool) -> Obj {
    let n = Some(n);
    let mut out = obj![
        ("p", clamp(round(num(at(n, "p"), 60.0)), 0.0, 127.0)),
        ("t", max(0.0, num(at(n, "t"), 0.0))),
        ("d", max(1.0 / 64.0, num(at(n, "d"), 1.0))),
        ("v", clamp(round(num(at(n, "v"), 100.0)), 1.0, 127.0)),
    ];
    let c = to_number(at(n, "chance"));
    if c.is_finite() && c < 1.0 {
        out.insert("chance", clamp(round(c * 100.0), 0.0, 100.0) / 100.0);
    }
    let r = round(to_number(at(n, "velRange")));
    if r.is_finite() && r != 0.0 {
        out.insert("velRange", clamp(r, -127.0, 127.0));
    }
    for (key, lo, hi) in [
        ("bend", -48.0, 48.0),
        ("slide", 0.0, 1.0),
        ("pressure", 0.0, 1.0),
    ] {
        let Some(Value::Arr(list)) = at(n, key) else {
            continue;
        };
        let mut pts: Vec<(f64, f64)> = list
            .iter()
            .filter_map(|p| {
                let a = p.as_arr()?;
                let (x, y) = (to_number(a.first()), to_number(a.get(1)));
                (x.is_finite() && y.is_finite()).then(|| {
                    (
                        max(0.0, round(x * 10000.0) / 10000.0),
                        clamp(round(y * 1000.0) / 1000.0, lo, hi),
                    )
                })
            })
            .collect();
        pts.sort_by(|a, b| {
            (a.0 - b.0)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        pts.truncate(512);
        if !pts.is_empty() {
            out.insert(
                key,
                pts.into_iter()
                    .map(|(a, b)| Value::Arr(vec![Value::Num(a), Value::Num(b)]))
                    .collect::<Vec<_>>(),
            );
        }
    }
    if keep {
        keep_unknown(&mut out, n, &NOTE_KNOWN);
    }
    out
}

/// lite.js ccLanesOf: { [bend | press | ccN]: [[t, v]] } made valid.
fn cc_lanes_of(cc: Option<&Value>) -> Obj {
    let mut out = Obj::new();
    let Some(cc) = cc.filter(|c| matches!(c, Value::Obj(_) | Value::Arr(_))) else {
        return out;
    };
    for (k, list) in entries(cc) {
        let range = match k.as_str() {
            "bend" => Some((-8192.0, 8191.0)),
            "press" => Some((0.0, 127.0)),
            k => k
                .strip_prefix("cc")
                .filter(|d| !d.is_empty() && d.len() <= 3 && d.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|d| d.parse::<u32>().ok())
                .filter(|n| *n <= 127)
                .map(|_| (0.0, 127.0)),
        };
        let (Some((lo, hi)), Value::Arr(list)) = (range, &list) else {
            continue;
        };
        let mut pts: Vec<(f64, f64)> = list
            .iter()
            .filter_map(|p| {
                let a = p.as_arr()?;
                let (x, y) = (to_number(a.first()), to_number(a.get(1)));
                (x.is_finite() && y.is_finite()).then(|| {
                    (
                        max(0.0, round(x * 10000.0) / 10000.0),
                        clamp(round(y), lo, hi),
                    )
                })
            })
            .collect();
        pts.sort_by(|a, b| {
            (a.0 - b.0)
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        pts.truncate(4000);
        if !pts.is_empty() {
            out.insert(
                k,
                pts.into_iter()
                    .map(|(a, b)| Value::Arr(vec![Value::Num(a), Value::Num(b)]))
                    .collect::<Vec<_>>(),
            );
        }
    }
    out
}

/// lite.js clipEnvelopesOf.
pub fn clip_envelopes_of(e: Option<&Value>) -> Obj {
    let mut out = Obj::new();
    let Some(e) = e.filter(|c| matches!(c, Value::Obj(_) | Value::Arr(_))) else {
        return out;
    };
    for (k, list) in entries(e) {
        let good = !k.is_empty()
            && k.len() <= 40
            && k.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b':' || b == b'-');
        let (true, Value::Arr(list)) = (good, &list) else {
            continue;
        };
        let mut pts: Vec<Vec<Value>> = list
            .iter()
            .filter_map(|p| {
                let a = p.as_arr()?;
                let (Some(Value::Num(x)), Some(Value::Num(y))) = (a.first(), a.get(1)) else {
                    return None;
                };
                if !x.is_finite() || !y.is_finite() {
                    return None;
                }
                let mut v = vec![Value::Num(max(0.0, *x)), Value::Num(*y)];
                v.extend(a[2..].iter().cloned());
                Some(v)
            })
            .collect();
        pts.sort_by(|a, b| {
            (to_number(a.first()) - to_number(b.first()))
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        pts.truncate(2000);
        if !pts.is_empty() {
            out.insert(k, pts.into_iter().map(Value::Arr).collect::<Vec<_>>());
        }
    }
    out
}

/// lite.js envLoopOf.
fn env_loop_of(v: Option<&Value>) -> Option<f64> {
    let x = to_number(v);
    (x.is_finite() && x > 0.0).then(|| round(clamp(x, 1.0 / 16.0, 1024.0) * 1000.0) / 1000.0)
}

// ---- Step patterns (core/steps.js) ----

fn fine(x: f64) -> f64 {
    round(x * 1e6) / 1e6
}

fn hit_of(x: &Value, steps: f64, keep: bool) -> Option<Obj> {
    let x = Some(x);
    let sv = round(num(at(x, "s"), -1.0));
    if sv < 0.0 || sv >= steps {
        return None;
    }
    let mut h = obj![
        ("s", sv),
        ("v", clamp(round(num(at(x, "v"), 100.0)), 1.0, 127.0))
    ];
    let c = clamp(round(num(at(x, "c"), 1.0) * 100.0) / 100.0, 0.0, 1.0);
    if c < 1.0 {
        h.insert("c", c);
    }
    let vr = clamp(round(num(at(x, "vr"), 0.0)), -127.0, 127.0);
    if vr != 0.0 {
        h.insert("vr", vr);
    }
    let g = clamp(fine(num(at(x, "g"), 1.0)), 0.05, 8.0);
    if g != 1.0 {
        h.insert("g", g);
    }
    let r = clamp(round(num(at(x, "r"), 1.0)), 1.0, 8.0);
    if r > 1.0 {
        h.insert("r", r);
    }
    let o = clamp(round(num(at(x, "o"), 0.0) * 100.0) / 100.0, -0.5, 0.5);
    if o != 0.0 {
        h.insert("o", o);
    }
    if at(x, "p").is_some_and(|p| !p.is_null()) && finite_num(at(x, "p")) {
        h.insert("p", clamp(round(to_number(at(x, "p"))), 0.0, 127.0));
    }
    if keep {
        keep_unknown(&mut h, x, &["s", "v", "c", "vr", "g", "r", "o", "p"]);
    }
    Some(h)
}

fn rate_of(r: Option<&Value>) -> f64 {
    let x = num(r, 0.25);
    STEP_RATES.iter().copied().fold(STEP_RATES[0], |a, b| {
        if (b - x).abs() < (a - x).abs() {
            b
        } else {
            a
        }
    })
}

fn seq_lane_of(x: &Value, mode: &str, keep: bool) -> Obj {
    let xs = Some(x);
    let steps = clamp(round(num(at(xs, "steps"), 16.0)), 1.0, 128.0);
    let p = clamp(
        round(num(at(xs, "p"), if mode == "drum" { 36.0 } else { 60.0 })),
        0.0,
        127.0,
    );
    let mut seen: Vec<f64> = Vec::new();
    let mut hits: Vec<Obj> = Vec::new();
    if let Some(Value::Arr(a)) = at(xs, "hits") {
        for h in a {
            if let Some(h) = hit_of(h, steps, keep) {
                let sv = to_number(h.get("s"));
                if !seen.contains(&sv) {
                    seen.push(sv);
                    hits.push(h);
                }
            }
        }
    }
    hits.sort_by(|a, b| {
        (to_number(a.get("s")) - to_number(b.get("s")))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if mode == "drum" {
        for h in hits.iter_mut() {
            h.remove("p");
        }
    }
    let dir = match at(xs, "dir") {
        Some(Value::Str(d)) if STEP_DIRS.contains(&d.as_str()) => d.clone(),
        _ => "fwd".into(),
    };
    let mut out = obj![
        ("p", p),
        ("steps", steps),
        ("rate", rate_of(at(xs, "rate"))),
        ("dir", dir),
        (
            "swing",
            clamp(round(num(at(xs, "swing"), 0.0) * 100.0) / 100.0, 0.0, 1.0)
        ),
        ("hits", hits.into_iter().map(Value::Obj).collect::<Vec<_>>()),
    ];
    if keep {
        keep_unknown(
            &mut out,
            xs,
            &["p", "steps", "rate", "dir", "swing", "hits"],
        );
    }
    out
}

/// steps.js seqOf: a clip's step pattern made valid; None when it has none.
fn seq_of(x: Option<&Value>, keep: bool) -> Option<Value> {
    let Some(Value::Obj(o)) = x else { return None };
    let Some(Value::Arr(lanes)) = o.get("lanes") else {
        return None;
    };
    let mode = match o.get("mode") {
        Some(Value::Str(m)) if SEQ_MODES.contains(&m.as_str()) => m.clone(),
        _ => "drum".into(),
    };
    let most = if mode == "melodic" { 1 } else { 16 };
    let mut out: Vec<Obj> = lanes
        .iter()
        .take(most)
        .map(|l| seq_lane_of(l, &mode, keep))
        .collect();
    if mode == "drum" {
        let mut seen: Vec<f64> = Vec::new();
        out.retain(|l| {
            let p = to_number(l.get("p"));
            if seen.contains(&p) {
                false
            } else {
                seen.push(p);
                true
            }
        });
    }
    if out.is_empty() {
        return None;
    }
    let mut seq = obj![
        ("mode", mode),
        ("lanes", out.into_iter().map(Value::Obj).collect::<Vec<_>>())
    ];
    if keep {
        keep_unknown(&mut seq, x, &["mode", "lanes"]);
    }
    Some(Value::Obj(seq))
}

// ---- For the other command families (added by M29 songtime; additive) ----

/// lite.js RETURN_LANE: return r is lane RETURN_LANE + r.
pub const RETURN_LANE: f64 = 4096.0;
/// lite.js MAX_RETURNS.
pub const MAX_RETURNS: f64 = 8.0;
/// lite.js isReturnLane.
pub fn is_return_lane(lane: f64) -> bool {
    lane.fract() == 0.0 && (RETURN_LANE..RETURN_LANE + MAX_RETURNS).contains(&lane)
}
/// How many tracks the song shows (lite.js tracksOf's length; routes' count, without copying
/// the tracks).
pub fn track_count(tx: &Tx) -> usize {
    let room = tx.room();
    let mut count = MIN_TRACKS;
    let mut used = |l: f64| {
        if l + 1.0 > count {
            count = l + 1.0;
        }
    };
    let rid = tx.song.room_id();
    for it in tx.song.items.iter() {
        if it.get("room") == Some(&rid)
            && it.get("kind") == Some(&s("memo"))
            && it.get("at").is_some_and(|a| !a.is_null())
        {
            let l = it.get("lane");
            used(if truthy(l) { to_number(l) } else { 0.0 });
        }
    }
    if let Some(Value::Arr(ms)) = room.get("midi") {
        for c in ms.iter().filter(|c| truthy(c.get("id"))) {
            used(clamp(round(num(c.get("lane"), 0.0)), 0.0, MAX_TRACKS - 1.0));
        }
    }
    if truthy(room.get("session")) {
        if let Some(Value::Obj(slots)) = at(room.get("session"), "slots") {
            for k in slots.keys() {
                if let Ok(l) = k.parse::<f64>() {
                    if l < MAX_TRACKS {
                        used(l);
                    }
                }
            }
        }
    }
    if let Some(Value::Arr(ts)) = room.get("tracks") {
        for t in ts {
            if let Some(Value::Num(l)) = t.get("lane") {
                if l.fract() == 0.0 && l.is_finite() && *l >= 0.0 && *l < 1e9 {
                    used(*l);
                }
            }
        }
    }
    clamp(count, MIN_TRACKS, MAX_TRACKS) as usize
}
/// How many return tracks the song has (lite.js returnsOf's length).
pub fn return_count(room: &Obj) -> usize {
    match room.get("returns") {
        Some(Value::Arr(a)) => a.len().min(MAX_RETURNS as usize),
        _ => 2,
    }
}
/// What lite.js fitsTrack asks of the track or return on `lane` (slotOwner): None if there is
/// none; else (return track, group track, instrument track).
pub fn lane_kind(tx: &Tx, lane: f64) -> Option<(bool, bool, bool)> {
    if is_return_lane(lane) {
        let r = (lane - RETURN_LANE) as usize;
        return (r < return_count(tx.room())).then_some((true, false, false));
    }
    if !(lane.fract() == 0.0 && lane >= 0.0 && (lane as usize) < track_count(tx)) {
        return None;
    }
    // The last saved entry for the lane wins (tracksOf's Map).
    let saved = match tx.room().get("tracks") {
        Some(Value::Arr(ts)) => ts
            .iter()
            .rev()
            .find(|t| t.get("lane") == Some(&Value::Num(lane))),
        _ => None,
    };
    let group = saved.is_some_and(|t| truthy(t.get("group")));
    let instrument = saved.is_some_and(|t| truthy(t.get("instrument")));
    Some((false, group, instrument))
}
/// lite.js ccLanesOf.
pub fn cc_lanes(cc: Option<&Value>) -> Obj {
    cc_lanes_of(cc)
}
/// Whether `v` is one of lite.js GROOVES' ids.
pub fn groove_id(v: Option<&Value>) -> bool {
    is_groove(v)
}
/// lite.js seqOf (`keep`: fields it doesn't know kept).
pub fn seq(x: Option<&Value>, keep: bool) -> Option<Value> {
    seq_of(x, keep)
}
/// lite.js envLoopOf.
pub fn env_loop(v: Option<&Value>) -> Option<f64> {
    env_loop_of(v)
}
