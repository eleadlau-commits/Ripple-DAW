//! The song's time, as core/lite.js edits it: the tempo and time signatures (the tempo map's
//! changes, ramps and signatures, everything that follows the beat kept on its bars when the
//! beats move: lite.js keepBeats), Flowstate's sections (Workspace's locators) and the loop
//! brace with its punch switches. Each command gives what the JS function returns.

use crate::js::{clamp, finite, max, min, round, to_number, to_string, truthy};
use crate::json::{Obj, Value};
use crate::lite::warp_of;
use crate::model::{add_marker, remove_marker, update_item, update_marker, update_room};
use crate::obj;
use crate::song::{Error, Root, Seg, Tx};
use crate::tempo::TempoMap;

/// The commands this module runs.
pub const NAMES: &[&str] = &[
    "setTempo",
    "addTempoPoint",
    "moveTempoPoint",
    "removeTempoPoint",
    "setTempoRamp",
    "setTimeSig",
    "removeTimeSig",
    "addSection",
    "moveSection",
    "renameSection",
    "setLoop",
];

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
/// lite.js beats16.
pub(crate) fn beats16(b: f64) -> f64 {
    round(b * 16.0) / 16.0
}
pub(crate) const METER_UNITS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
/// lite.js meterUnit.
pub(crate) fn meter_unit(u: Option<&Value>) -> f64 {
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
/// lite.js meterBeats.
pub(crate) fn meter_beats(b: Option<&Value>) -> f64 {
    clamp(round(num(b, 4.0)), 1.0, 32.0)
}
/// lite.js barQuarters of a tempo or a signature.
pub fn bar_quarters(t: Option<&Value>) -> f64 {
    let g = |k: &str| t.and_then(|t| t.get(k));
    (meter_beats(g("beats")) * 4.0) / meter_unit(g("unit"))
}
/// `{ ...a }` of any value (model.js spread).
pub(crate) fn spread(v: Option<&Value>) -> Obj {
    match v {
        Some(Value::Obj(o)) => o.clone(),
        Some(Value::Arr(a)) => a
            .iter()
            .enumerate()
            .map(|(i, x)| (i.to_string(), x.clone()))
            .collect(),
        Some(Value::Str(t)) => t
            .chars()
            .enumerate()
            .map(|(i, c)| (i.to_string(), Value::from(c.to_string())))
            .collect(),
        _ => Obj::new(),
    }
}
/// `Object.entries(x)`.
pub(crate) fn entries(v: Option<&Value>) -> Vec<(String, Value)> {
    spread(v)
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
/// `x?.[i]` of an array or a string (JavaScript's undefined: None).
fn idx(v: Option<&Value>, i: usize) -> Option<Value> {
    match v {
        Some(Value::Arr(a)) => a.get(i).cloned(),
        Some(Value::Str(s)) => s.chars().nth(i).map(|c| Value::from(c.to_string())),
        Some(Value::Obj(o)) => o.get(&i.to_string()).cloned(),
        _ => None,
    }
}
fn cmp(a: f64, b: f64) -> std::cmp::Ordering {
    (a - b)
        .partial_cmp(&0.0)
        .unwrap_or(std::cmp::Ordering::Equal)
}

// ---- The tempo ----

/// lite.js tempoOf, of a room's `tempo` (or `{ ...was, ...changes }`).
pub fn tempo_of(t: Option<&Value>) -> Obj {
    let t = t.filter(|t| truthy(Some(t)));
    let g = |k: &str| t.and_then(|t| t.get(k));
    let mut out = obj![
        ("bpm", clamp(num(g("bpm"), 120.0), 20.0, 999.0)),
        ("beats", meter_beats(g("beats"))),
        ("startOffset", max(0.0, num(g("startOffset"), 0.0)))
    ];
    let unit = meter_unit(g("unit"));
    if unit != 4.0 {
        out.insert("unit", unit);
    }
    let ramp = truthy(g("ramp"));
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
    if ramp && !points.is_empty() {
        out.insert("ramp", true);
    }
    let mut sigs: Vec<(f64, f64, f64)> = match g("sigs") {
        Some(Value::Arr(a)) => a
            .iter()
            .map(|m| {
                (
                    round(num(m.get("bar"), 0.0)),
                    meter_beats(m.get("beats")),
                    meter_unit(m.get("unit")),
                )
            })
            .filter(|m| m.0 >= 2.0)
            .collect(),
        _ => Vec::new(),
    };
    sigs.sort_by(|a, b| cmp(a.0, b.0));
    let sigs: Vec<Value> = sigs
        .iter()
        .enumerate()
        .filter(|(i, m)| *i + 1 == sigs.len() || sigs[i + 1].0 != m.0)
        .map(|(_, m)| {
            let mut o = obj![("bar", m.0), ("beats", m.1)];
            if m.2 != 4.0 {
                o.insert("unit", m.2);
            }
            Value::Obj(o)
        })
        .collect();
    if !points.is_empty() {
        out.insert("points", points);
    }
    if !sigs.is_empty() {
        out.insert("sigs", sigs);
    }
    out
}

/// What decides where the beats fall (lite.js tempoKey).
fn tempo_key(t: &Obj) -> (Option<&Value>, bool, Option<&Value>) {
    (t.get("bpm"), truthy(t.get("ramp")), t.get("points"))
}

fn map_of(tempo: &Obj) -> TempoMap {
    TempoMap::of_room(&obj![("tempo", tempo.clone())])
}

/// Sets the room's tempo to `next` (tempoOf's), keeping what follows the beat on its bars
/// when the beats move (lite.js setTempoMap). Returns it.
fn put_tempo(tx: &mut Tx, was: &Obj, next: Obj, now: f64) -> Result<Value, Error> {
    set_room(tx, "tempo", Value::Obj(next.clone()), now)?;
    if tempo_key(&next) != tempo_key(was) {
        keep_beats(tx, was, &next, now)?;
    }
    Ok(Value::Obj(next))
}

fn tempo_now(tx: &Tx) -> Obj {
    tempo_of(tx.room().get("tempo"))
}

/// model.js updateRoom of one field that it sets as given (not the title or the ruler):
/// without update_room's copy of the room it returns.
pub(crate) fn set_room(tx: &mut Tx, key: &str, value: Value, now: f64) -> Result<(), Error> {
    tx.room_put(key, value)?;
    tx.touch(now)
}

/// Makes the room's field `key` `value` (as [`set_room`]) by the fewest edits: only what
/// differs is put, so a big field (the session) with one slot changed costs one slot, in Rust,
/// in undo and in the page's copy. The result is the same, key order included.
pub(crate) fn set_room_diff(tx: &mut Tx, key: &str, value: Value, now: f64) -> Result<(), Error> {
    let mut plan: Vec<Plan> = Vec::new();
    match tx.room().get(key) {
        Some(old) if keys_fit(old, &value) => diff_plan(&mut plan, &mut vec![], key, old, &value),
        _ => plan.push(Plan::Put(vec![], key.to_string(), value)),
    }
    for p in plan {
        match p {
            Plan::Put(path, k, v) => tx.put(Root::Room, &path, &k, v)?,
            Plan::Del(path, k) => tx.del(Root::Room, &path, &k)?,
            Plan::Set(path, i, v) => tx.arr_set(Root::Room, &path, i, v)?,
        }
    }
    tx.touch(now)
}

/// An edit [`set_room_diff`] makes.
enum Plan {
    Put(Vec<Seg>, String, Value),
    Del(Vec<Seg>, String),
    Set(Vec<Seg>, usize, Value),
}

/// Whether editing `old` key by key gives `new`'s key order (kept keys keep their places, new
/// ones go last), all the way down.
fn keys_fit(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Obj(o), Value::Obj(n)) if same_keys(o, n) => o
            .iter()
            .zip(n.iter())
            .all(|((_, a), (_, b))| keys_fit(a, b)),
        (Value::Obj(o), Value::Obj(n)) => {
            let at: std::collections::HashMap<&str, &Value> =
                o.iter().map(|(k, v)| (k.as_str(), v)).collect();
            let inn: std::collections::HashSet<&str> = n.keys().map(String::as_str).collect();
            let kept = o.keys().filter(|k| inn.contains(k.as_str()));
            let added = n.keys().filter(|k| !at.contains_key(k.as_str()));
            if !kept.chain(added).eq(n.keys()) {
                return false;
            }
            n.iter()
                .all(|(k, v)| at.get(k.as_str()).is_none_or(|ov| keys_fit(ov, v)))
        }
        (Value::Arr(o), Value::Arr(n)) if o.len() == n.len() => {
            o.iter().zip(n).all(|(a, b)| keys_fit(a, b))
        }
        _ => true,
    }
}

fn same_keys(o: &Obj, n: &Obj) -> bool {
    o.len() == n.len() && o.keys().zip(n.keys()).all(|(a, b)| a == b)
}

fn diff_plan(plan: &mut Vec<Plan>, path: &mut Vec<Seg>, key: &str, old: &Value, new: &Value) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Obj(o), Value::Obj(n)) if same_keys(o, n) => {
            path.push(Seg::from(key));
            for ((k, ov), (_, v)) in o.iter().zip(n.iter()) {
                diff_plan(plan, path, k, ov, v);
            }
            path.pop();
        }
        (Value::Obj(o), Value::Obj(n)) => {
            path.push(Seg::from(key));
            for k in o.keys().filter(|k| !n.has(k)) {
                plan.push(Plan::Del(path.clone(), k.clone()));
            }
            for (k, v) in n.iter() {
                match o.get(k) {
                    Some(ov) => diff_plan(plan, path, k, ov, v),
                    None => plan.push(Plan::Put(path.clone(), k.clone(), v.clone())),
                }
            }
            path.pop();
        }
        (Value::Arr(o), Value::Arr(n)) if o.len() == n.len() => {
            path.push(Seg::from(key));
            for (i, v) in n.iter().enumerate() {
                if o[i] != *v {
                    plan.push(Plan::Set(path.clone(), i, v.clone()));
                }
            }
            path.pop();
        }
        _ => plan.push(Plan::Put(path.clone(), key.to_string(), new.clone())),
    }
}

/// lite.js setTempo: `{ ...tempo, ...changes }`.
pub fn set_tempo(tx: &mut Tx, changes: &Obj, now: f64) -> Result<Value, Error> {
    let was = tempo_now(tx);
    let mut t = was.clone();
    for (k, v) in changes.iter() {
        t.insert(k.clone(), v.clone());
    }
    let next = tempo_of(Some(&Value::Obj(t)));
    put_tempo(tx, &was, next, now)
}

/// lite.js setTempoMap: `f` edits a copy of the tempo (tempoOf's).
fn set_tempo_map(tx: &mut Tx, now: f64, f: impl FnOnce(Obj) -> Obj) -> Result<Value, Error> {
    let was = tempo_now(tx);
    let next = tempo_of(Some(&Value::Obj(f(was.clone()))));
    put_tempo(tx, &was, next, now)
}

fn points_of(t: &Obj) -> Vec<Value> {
    t.get("points")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default()
}

/// lite.js addTempoPoint: a change at beat b (beat 0 sets the first tempo).
pub fn add_tempo_point(
    tx: &mut Tx,
    b: Option<&Value>,
    bpm: Option<&Value>,
    ramp: bool,
    now: f64,
) -> Result<Value, Error> {
    let b = beats16(max(0.0, num(b, 0.0)));
    let bpm = bpm.cloned().unwrap_or(Value::Null);
    set_tempo_map(tx, now, |mut t| {
        if b <= 0.0 {
            t.insert("bpm", bpm);
            return t;
        }
        let mut points: Vec<Value> = points_of(&t)
            .into_iter()
            .filter(|p| p.get("b") != Some(&Value::Num(b)))
            .collect();
        points.push(Value::Obj(obj![("b", b), ("bpm", bpm), ("ramp", ramp)]));
        t.insert("points", points);
        t
    })
}

/// The tempo change a command names (`i`, 1 is the first after the song's own tempo): None if
/// `i` isn't a whole number.
fn index(i: Option<&Value>) -> Option<f64> {
    let x = to_number(i);
    (x <= 0.0 || x.fract() == 0.0).then_some(x)
}

/// lite.js moveTempoPoint: change i to beat b (between its neighbours) and bpm.
pub fn move_tempo_point(
    tx: &mut Tx,
    i: Option<&Value>,
    b: Option<&Value>,
    bpm: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let i = index(i);
    let b = b.filter(|v| !v.is_null()).map(|v| to_number(Some(v)));
    let bpm = bpm.filter(|v| !v.is_null()).cloned();
    set_tempo_map(tx, now, |mut t| {
        let Some(i) = i else { return t };
        if i <= 0.0 {
            if let Some(bpm) = bpm {
                t.insert("bpm", bpm);
            }
            return t;
        }
        let mut points = points_of(&t);
        let k = i as usize - 1;
        if k >= points.len() {
            return t;
        }
        let lo = if k > 0 {
            to_number(points[k - 1].get("b")) + 1.0 / 16.0
        } else {
            1.0 / 16.0
        };
        let hi = if k + 1 < points.len() {
            to_number(points[k + 1].get("b")) - 1.0 / 16.0
        } else {
            f64::INFINITY
        };
        if let Some(p) = points[k].as_obj_mut() {
            if let Some(b) = b {
                p.insert("b", clamp(beats16(b), lo, hi));
            }
            if let Some(bpm) = bpm {
                p.insert("bpm", bpm);
            }
        }
        t.insert("points", points);
        t
    })
}

/// lite.js removeTempoPoint.
pub fn remove_tempo_point(tx: &mut Tx, i: Option<&Value>, now: f64) -> Result<Value, Error> {
    let i = index(i);
    set_tempo_map(tx, now, |mut t| {
        let Some(i) = i.filter(|i| *i > 0.0) else {
            return t;
        };
        let mut points = points_of(&t);
        let k = i as usize - 1;
        if k < points.len() {
            points.remove(k);
            t.insert("points", points);
        }
        t
    })
}

/// lite.js setTempoRamp: whether the stretch from change i glides to the next.
pub fn set_tempo_ramp(
    tx: &mut Tx,
    i: Option<&Value>,
    ramp: bool,
    now: f64,
) -> Result<Value, Error> {
    let i = index(i);
    set_tempo_map(tx, now, |mut t| {
        let Some(i) = i else { return t };
        if i <= 0.0 {
            t.insert("ramp", ramp);
            return t;
        }
        let mut points = points_of(&t);
        let k = i as usize - 1;
        if let Some(p) = points.get_mut(k).and_then(Value::as_obj_mut) {
            p.insert("ramp", ramp);
            t.insert("points", points);
        }
        t
    })
}

/// lite.js setTimeSig: beats/unit from bar `bar` (1 is the song's own); no beats takes a
/// change off.
pub fn set_time_sig(
    tx: &mut Tx,
    bar: Option<&Value>,
    beats: Option<&Value>,
    unit: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let bar = max(1.0, round(num(bar, 1.0)));
    let u = meter_unit(unit.or(Some(&Value::Num(4.0))));
    let beats = beats.cloned().unwrap_or(Value::Null);
    set_tempo_map(tx, now, |mut t| {
        if bar == 1.0 {
            t.insert("beats", beats);
            if u != 4.0 {
                t.insert("unit", u);
            } else {
                t.remove("unit");
            }
            return t;
        }
        let mut sigs: Vec<Value> = t
            .get("sigs")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.get("bar") != Some(&Value::Num(bar)))
            .collect();
        if !beats.is_null() {
            let mut m = obj![("bar", bar), ("beats", beats)];
            if u != 4.0 {
                m.insert("unit", u);
            }
            sigs.push(Value::Obj(m));
        }
        t.insert("sigs", sigs);
        t
    })
}

/// lite.js keepBeats: what follows the tempo keeps its place in bars (warped recordings,
/// lyrics hung on the time scale, sections, MIDI clips, the tracks' automation, the loop).
fn keep_beats(tx: &mut Tx, was: &Obj, now_tempo: &Obj, now: f64) -> Result<(), Error> {
    let a = map_of(was);
    let b = map_of(now_tempo);
    let at = |t: f64| b.grid_time(Some(&Value::Num(b.time_at(a.beat_at(t)))));
    let rid = tx.song.room_id();
    let ids: Vec<Value> = tx
        .song
        .items
        .iter()
        .filter(|i| i.get("room") == Some(&rid))
        .filter_map(|i| i.get("id").cloned())
        .collect();
    for id in ids {
        let Some(item) = tx.song.items.iter().find(|i| i.get("id") == Some(&id)) else {
            continue;
        };
        let item = item.clone();
        if item.get("kind") == Some(&Value::from("memo"))
            && item.get("at").is_some_and(|x| !x.is_null())
            && truthy(warp_of(Some(&item)).get("on"))
        {
            let t = at(to_number(item.get("at")));
            update_item(tx, &id, &obj![("at", t)], &[], now)?;
        }
        if item.get("anchor").and_then(|x| x.get("to")) == Some(&Value::from("ruler")) {
            let anchor = item.get("anchor");
            let mut x = spread(anchor);
            x.insert("t", at(num(anchor.and_then(|x| x.get("t")), 0.0)));
            update_item(tx, &id, &obj![("anchor", x)], &[], now)?;
        }
    }
    let room = tx.room().clone();
    if let Some(Value::Arr(ms)) = room.get("markers") {
        if !ms.is_empty() {
            let ms: Vec<Value> = ms
                .iter()
                .map(|m| {
                    let mut o = spread(Some(m));
                    o.insert("t", at(num(m.get("t"), 0.0)));
                    Value::Obj(o)
                })
                .collect();
            set_room(tx, "markers", Value::Arr(ms), now)?;
        }
    }
    if let Some(Value::Arr(cs)) = room.get("midi") {
        // Each clip's place in place (the same song as lite.js's new list).
        for (i, c) in cs.iter().enumerate() {
            if !truthy(c.get("id")) {
                continue;
            }
            let st = num(c.get("at"), 0.0);
            let a0 = at(st);
            let len = at(st + num(c.get("len"), 0.0)) - a0;
            if matches!(c, Value::Obj(_)) {
                let path = [Seg::from("midi"), Seg::from(i)];
                tx.put(Root::Room, &path, "at", Value::Num(a0))?;
                tx.put(Root::Room, &path, "len", Value::Num(len))?;
            } else {
                let mut o = spread(Some(c));
                o.insert("at", a0);
                o.insert("len", len);
                tx.arr_set(Root::Room, &[Seg::from("midi")], i, Value::Obj(o))?;
            }
        }
        tx.touch(now)?;
    }
    if let Some(Value::Arr(ts)) = room.get("tracks") {
        if ts.iter().any(|t| truthy(t.get("automation"))) {
            // Each track's automation in place (the same song as lite.js's new list).
            for (i, t) in ts.iter().enumerate() {
                let Some(auto) = t.get("automation").filter(|x| truthy(Some(x))) else {
                    continue;
                };
                let mut moved = Obj::new();
                for (k, ps) in entries(Some(auto)) {
                    let v = match &ps {
                        Value::Arr(list) => Value::Arr(
                            list.iter()
                                .map(|p| {
                                    let p = Some(p);
                                    let mut out = vec![
                                        Value::Num(at(num(idx(p, 0).as_ref(), 0.0))),
                                        idx(p, 1).unwrap_or(Value::Null),
                                    ];
                                    if let Some(c) = idx(p, 2).filter(|c| truthy(Some(c))) {
                                        out.push(c);
                                    }
                                    Value::Arr(out)
                                })
                                .collect(),
                        ),
                        v => v.clone(),
                    };
                    moved.insert(k, v);
                }
                if matches!(t, Value::Obj(_)) {
                    tx.put(
                        Root::Room,
                        &[Seg::from("tracks"), Seg::from(i)],
                        "automation",
                        Value::Obj(moved),
                    )?;
                } else {
                    let mut o = spread(Some(t));
                    o.insert("automation", moved);
                    tx.arr_set(Root::Room, &[Seg::from("tracks")], i, Value::Obj(o))?;
                }
            }
            tx.touch(now)?;
        }
    }
    let l = loop_of(tx.room());
    let (s, e) = (to_number(l.get("start")), to_number(l.get("end")));
    if e > s {
        let lp = obj![
            ("start", at(s)),
            ("end", at(e)),
            ("on", truthy(l.get("on")))
        ];
        set_room(tx, "loop", Value::Obj(lp), now)?;
    }
    Ok(())
}

// ---- Sections ----

/// lite.js reach: the time scale reaches past t.
fn reach(tx: &mut Tx, t: f64, now: f64) -> Result<(), Error> {
    let r = spread(tx.room().get("ruler").filter(|r| truthy(Some(r))));
    let seconds = match r.get("seconds") {
        None | Some(Value::Null) => 120.0,
        v => to_number(v),
    };
    if t > seconds - 1.0 {
        let s = min(3600.0, (t + 30.0).ceil());
        let mut ruler = r.clone();
        ruler.insert("seconds", s);
        update_room(tx, &obj![("ruler", ruler)], &[], now)?;
    }
    Ok(())
}

/// lite.js addSection.
pub fn add_section(
    tx: &mut Tx,
    t: Option<&Value>,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let t = to_number(t);
    reach(tx, t, now)?;
    let name = name.cloned().unwrap_or(Value::from("Section"));
    add_marker(tx, Some(&Value::Num(max(0.0, t))), Some(&name), now)
}

/// lite.js moveSection.
pub fn move_section(tx: &mut Tx, id: &Value, t: Option<&Value>, now: f64) -> Result<Value, Error> {
    let t = to_number(t);
    reach(tx, t, now)?;
    update_marker(tx, id, &obj![("t", max(0.0, t))], now)
}

/// lite.js renameSection: an empty name removes the section.
pub fn rename_section(
    tx: &mut Tx,
    id: &Value,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let text = match name {
        None | Some(Value::Null) => String::new(),
        v => to_string(v),
    };
    if text.trim_matches(crate::js::is_space).is_empty() {
        return remove_marker(tx, id, now);
    }
    update_marker(
        tx,
        id,
        &obj![("name", name.cloned().unwrap_or_default())],
        now,
    )
}

// ---- The loop brace ----

/// lite.js loopOf.
pub fn loop_of(room: &Obj) -> Obj {
    let l = room.get("loop").filter(|l| truthy(Some(l)));
    let g = |k: &str| l.and_then(|l| l.get(k));
    let start = max(0.0, num(g("start"), 0.0));
    let end = max(start, num(g("end"), start));
    let mut out = obj![
        ("start", start),
        ("end", end),
        ("on", truthy(g("on")) && end > start)
    ];
    if truthy(g("punchIn")) {
        out.insert("punchIn", true);
    }
    if truthy(g("punchOut")) {
        out.insert("punchOut", true);
    }
    out
}

/// lite.js setLoop: `{ ...loop, ...changes }`, both ends on the beat grid.
pub fn set_loop(tx: &mut Tx, changes: &Obj, now: f64) -> Result<Value, Error> {
    let mut next = loop_of(tx.room());
    for (k, v) in changes.iter() {
        next.insert(k.clone(), v.clone());
    }
    let map = TempoMap::of_room(tx.song.room_obj());
    let start = map.grid_time(next.get("start"));
    let end = max(
        start,
        map.grid_time(Some(&Value::Num(max(
            num(next.get("start"), 0.0),
            num(next.get("end"), 0.0),
        )))),
    );
    let mut l = obj![
        ("start", start),
        ("end", end),
        ("on", truthy(next.get("on")) && end > start)
    ];
    if truthy(next.get("punchIn")) {
        l.insert("punchIn", true);
    }
    if truthy(next.get("punchOut")) {
        l.insert("punchOut", true);
    }
    set_room(tx, "loop", Value::Obj(l), now)?;
    Ok(Value::Obj(loop_of(tx.room())))
}

// ---- Queries ----

/// lite.js tempoPoints: the song's tempo changes, [{ i, b, bpm, ramp, t }] (i 0: the first).
pub fn tempo_points(room: &Obj) -> Value {
    let tempo = tempo_of(room.get("tempo"));
    let map = map_of(&tempo);
    let mut all = vec![Value::Obj(obj![
        ("b", 0.0),
        ("bpm", tempo.get("bpm").cloned().unwrap_or_default()),
        ("ramp", truthy(tempo.get("ramp")))
    ])];
    all.extend(points_of(&tempo));
    Value::Arr(
        all.iter()
            .enumerate()
            .map(|(i, p)| {
                let b = to_number(p.get("b"));
                Value::Obj(obj![
                    ("i", i as f64),
                    ("b", b),
                    ("bpm", p.get("bpm").cloned().unwrap_or_default()),
                    ("ramp", truthy(p.get("ramp"))),
                    ("t", map.time_at(b))
                ])
            })
            .collect(),
    )
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let null = Value::Null;
    let id = c.get("id").unwrap_or(&null);
    let empty = Obj::new();
    let changes = c.get("changes").and_then(Value::as_obj).unwrap_or(&empty);
    match name {
        "setTempo" => set_tempo(tx, changes, now),
        "addTempoPoint" => {
            add_tempo_point(tx, c.get("b"), c.get("bpm"), truthy(c.get("ramp")), now)
        }
        "moveTempoPoint" => move_tempo_point(tx, c.get("i"), c.get("b"), c.get("bpm"), now),
        "removeTempoPoint" => remove_tempo_point(tx, c.get("i"), now),
        "setTempoRamp" => set_tempo_ramp(tx, c.get("i"), truthy(c.get("ramp")), now),
        "setTimeSig" => set_time_sig(tx, c.get("bar"), c.get("beats"), c.get("unit"), now),
        "removeTimeSig" => set_time_sig(tx, c.get("bar"), None, None, now),
        "addSection" => add_section(tx, c.get("t"), c.get("name"), now),
        "moveSection" => move_section(tx, id, c.get("t"), now),
        "renameSection" => rename_section(tx, id, c.get("name"), now),
        "setLoop" => set_loop(tx, changes, now),
        _ => crate::song::err(format!("unknown command {name:?}")),
    }
}
