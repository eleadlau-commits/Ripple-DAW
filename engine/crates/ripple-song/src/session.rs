//! Session View as core/lite.js edits it (`room.session`): scenes (their names, tempo, meter and
//! follow actions), the slots that hold clips (audio, MIDI, envelope clips on returns) with
//! their launch and follow settings, the takes recorded into a slot and their comp, and the
//! global launch quantisation. Every edit writes the session made valid (lite.js sessionOf), as
//! the JS does. Which lanes take which clips is lite.rs's (lane_kind).

use crate::js::{clamp, finite, max, min, round, slice16, to_number, to_string, truthy};
use crate::json::{num_to_string, Obj, Value};
use crate::lite::{
    cc_lanes, clip_envelopes_of, env_loop, groove_id, is_return_lane, lane_kind, note_of, seq,
    warp_of, MAX_TRACKS,
};
use crate::obj;
use crate::song::{err, Error, Tx};
use crate::time::{beats16, meter_beats, meter_unit, spread};

/// The commands this module runs.
pub const NAMES: &[&str] = &[
    "addScene",
    "renameScene",
    "deleteScene",
    "duplicateScene",
    "setSceneTempo",
    "setSceneFollow",
    "setSessionQuant",
    "setSlot",
    "clearSlot",
    "copySlot",
    "moveSlot",
    "updateSlot",
    "setSlotComp",
    "consolidateComp",
    "newSlot",
];

/// A new song's scenes.
pub const SCENES: usize = 8;
const MAX_SCENES: usize = 256;
pub const MAX_SLOT_TAKES: usize = 64;
const SLOT_EPS: f64 = 1e-6;
pub const LAUNCH_QUANTS: [&str; 14] = [
    "none", "8", "4", "2", "1", "1/2", "1/2T", "1/4", "1/4T", "1/8", "1/8T", "1/16", "1/16T",
    "1/32",
];
pub const LAUNCH_MODES: [&str; 4] = ["trigger", "gate", "toggle", "repeat"];
pub const FOLLOW_ACTIONS: [&str; 10] = [
    "none", "stop", "again", "previous", "next", "first", "last", "any", "other", "jump",
];
pub const SCENE_FOLLOWS: [&str; 9] = [
    "none", "stop", "again", "previous", "next", "first", "last", "any", "other",
];

fn num(v: Option<&Value>, d: f64) -> f64 {
    finite(v, d)
}
fn ms(t: f64) -> f64 {
    round(t * 1000.0) / 1000.0
}
fn ms6(t: f64) -> f64 {
    round(t * 1e6) / 1e6
}
fn at<'a>(v: Option<&'a Value>, k: &str) -> Option<&'a Value> {
    v.and_then(|v| v.get(k))
}
fn s(x: &str) -> Value {
    Value::from(x)
}
fn is_in(list: &[&str], v: Option<&Value>) -> bool {
    matches!(v, Some(Value::Str(x)) if list.contains(&x.as_str()))
}
/// lite.js loopBeats.
fn loop_beats(b: Option<&Value>) -> f64 {
    clamp(beats16(num(b, 4.0)), 0.25, 4096.0)
}
fn name_of(v: Option<&Value>, n: usize, d: &str) -> Value {
    match v {
        Some(Value::Str(x)) => s(&slice16(x, n)),
        _ => s(d),
    }
}
fn note_order(a: &Obj, b: &Obj) -> std::cmp::Ordering {
    let d = to_number(a.get("t")) - to_number(b.get("t"));
    let d = if d != 0.0 && !d.is_nan() {
        d
    } else {
        to_number(a.get("p")) - to_number(b.get("p"))
    };
    d.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
}
fn notes_of(v: Option<&Value>) -> Vec<Value> {
    let mut notes: Vec<Obj> = match v {
        Some(Value::Arr(a)) => a.iter().map(|n| note_of(n, false)).collect(),
        _ => Vec::new(),
    };
    notes.sort_by(note_order);
    notes.into_iter().map(Value::Obj).collect()
}

/// lite.js launchOf.
pub fn launch_of(x: Option<&Value>) -> Obj {
    let quant = at(x, "quant");
    obj![
        (
            "mode",
            if is_in(&LAUNCH_MODES, at(x, "mode")) {
                at(x, "mode").cloned().unwrap_or_default()
            } else {
                s("trigger")
            }
        ),
        (
            "quant",
            if quant == Some(&s("global")) || is_in(&LAUNCH_QUANTS, quant) {
                quant.cloned().unwrap_or_default()
            } else {
                s("global")
            }
        ),
        ("legato", truthy(at(x, "legato"))),
        ("velocity", clamp(num(at(x, "velocity"), 0.0), 0.0, 1.0))
    ]
}

/// lite.js followOf.
pub fn follow_of(x: Option<&Value>) -> Obj {
    let act = |k: &str, d: &str| {
        let v = match at(x, k) {
            None | Some(Value::Null) => s(d),
            Some(v) => v.clone(),
        };
        if is_in(&FOLLOW_ACTIONS, Some(&v)) {
            v
        } else {
            s("none")
        }
    };
    let scene = |k: &str| match at(x, k) {
        Some(Value::Str(id)) if !id.is_empty() => s(id),
        _ => Value::Null,
    };
    obj![
        ("on", truthy(at(x, "on"))),
        ("linked", at(x, "linked") != Some(&Value::Bool(false))),
        ("times", clamp(round(num(at(x, "times"), 1.0)), 1.0, 999.0)),
        (
            "time",
            clamp(beats16(num(at(x, "time"), 4.0)), 1.0 / 16.0, 4096.0)
        ),
        ("a", act("a", "next")),
        ("b", act("b", "none")),
        (
            "chanceA",
            clamp(round(num(at(x, "chanceA"), 100.0)), 0.0, 100.0)
        ),
        (
            "chanceB",
            clamp(round(num(at(x, "chanceB"), 0.0)), 0.0, 100.0)
        ),
        ("jumpA", scene("jumpA")),
        ("jumpB", scene("jumpB"))
    ]
}

/// lite.js slotEnvelopes, appended to `out`.
fn slot_envelopes(out: &mut Obj, x: Option<&Value>) {
    let env = clip_envelopes_of(at(x, "envelopes"));
    if env.is_empty() {
        return;
    }
    out.insert("envelopes", env);
    if let Some(l) = env_loop(at(x, "envLoop")) {
        out.insert("envLoop", l);
    }
}

/// lite.js slotTakesOf, appended to `out`.
fn slot_takes(out: &mut Obj, x: Option<&Value>, kind: &str) {
    let Some(Value::Arr(list)) = at(x, "takes") else {
        return;
    };
    let mut seen: Vec<String> = Vec::new();
    let mut takes: Vec<Value> = Vec::new();
    for t in list {
        if takes.len() >= MAX_SLOT_TAKES || !truthy(Some(t)) {
            continue;
        }
        let Some(Value::Str(id)) = t.get("id") else {
            continue;
        };
        if id.is_empty() || seen.contains(id) {
            continue;
        }
        let name = match t.get("name") {
            Some(Value::Str(n)) if !n.is_empty() => s(&slice16(n, 60)),
            _ => s(&format!("Take {}", takes.len() + 1)),
        };
        if kind == "audio" {
            let Some(Value::Str(media)) = t.get("media").filter(|m| truthy(Some(m))) else {
                continue;
            };
            takes.push(Value::Obj(obj![
                ("id", id.as_str()),
                ("name", name),
                ("media", media.as_str()),
                ("seconds", ms(max(0.0, num(t.get("seconds"), 0.0))))
            ]));
        } else {
            takes.push(Value::Obj(obj![
                ("id", id.as_str()),
                ("name", name),
                ("notes", notes_of(t.get("notes")))
            ]));
        }
        seen.push(id.clone());
    }
    if takes.is_empty() {
        return;
    }
    let length = take_length(kind, &takes, loop_beats(at(x, "loop")));
    let comp = comp_of(at(x, "comp"), &takes, length);
    out.insert("takes", takes);
    out.insert("comp", comp);
}

/// lite.js slotTakeLength.
fn take_length(kind: &str, takes: &[Value], loop_: f64) -> f64 {
    if takes.is_empty() {
        return 0.0;
    }
    if kind == "midi" {
        return loop_;
    }
    takes
        .iter()
        .map(|t| to_number(t.get("seconds")))
        .fold(f64::INFINITY, min)
}

/// lite.js slotCompOf.
fn comp_of(comp: Option<&Value>, takes: &[Value], length: f64) -> Vec<Value> {
    let ids: Vec<&Value> = takes.iter().filter_map(|t| t.get("id")).collect();
    let mut list: Vec<(f64, f64, Value)> = match comp {
        Some(Value::Arr(a)) => a
            .iter()
            .filter(|c| {
                truthy(Some(c))
                    && c.get("take").is_some_and(|t| ids.contains(&t))
                    && to_number(c.get("from")).is_finite()
                    && to_number(c.get("to")).is_finite()
            })
            .map(|c| {
                (
                    clamp(to_number(c.get("from")), 0.0, length),
                    clamp(to_number(c.get("to")), 0.0, length),
                    c.get("take").cloned().unwrap_or_default(),
                )
            })
            .filter(|c| c.1 - c.0 > SLOT_EPS)
            .collect(),
        _ => Vec::new(),
    };
    list.sort_by(|a, b| {
        (a.0 - b.0)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // (from, to, take): `to` of the last one kept as it comes (JS mutates it, ms6 only on push).
    let mut out: Vec<(f64, f64, Value)> = Vec::new();
    for (_, to, take) in list {
        let from = out.last().map(|l| l.1).unwrap_or(0.0);
        if to <= from + SLOT_EPS {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.2 == take {
                last.1 = to;
                continue;
            }
        }
        out.push((ms6(from), ms6(to), take));
    }
    if out.is_empty() {
        let last = takes
            .last()
            .and_then(|t| t.get("id"))
            .cloned()
            .unwrap_or_default();
        return vec![Value::Obj(obj![
            ("from", 0.0),
            ("to", ms6(length)),
            ("take", last)
        ])];
    }
    if let Some(l) = out.last_mut() {
        l.1 = ms6(length);
    }
    out.into_iter()
        .map(|(f, t, k)| Value::Obj(obj![("from", f), ("to", t), ("take", k)]))
        .collect()
}

/// lite.js slotOf: a slot made valid, or None if it holds nothing playable.
pub fn slot_of(x: Option<&Value>) -> Option<Obj> {
    let kind = at(x, "kind").and_then(Value::as_str).unwrap_or("");
    let mut out = match kind {
        "env" => {
            let mut o = obj![
                ("kind", "env"),
                ("name", name_of(at(x, "name"), 60, "Envelopes")),
                ("loop", loop_beats(at(x, "loop")))
            ];
            slot_envelopes(&mut o, x);
            o
        }
        "midi" => {
            let mut o = obj![
                ("kind", "midi"),
                ("name", name_of(at(x, "name"), 60, "MIDI")),
                ("notes", notes_of(at(x, "notes"))),
                ("loop", loop_beats(at(x, "loop")))
            ];
            let lanes = cc_lanes(at(x, "cc"));
            if !lanes.is_empty() {
                o.insert("cc", lanes);
            }
            if groove_id(at(x, "groove")) {
                o.insert("groove", at(x, "groove").cloned().unwrap_or_default());
            }
            if let Some(q) = seq(at(x, "seq"), false) {
                o.insert("seq", q);
            }
            slot_envelopes(&mut o, x);
            slot_takes(&mut o, x, "midi");
            o
        }
        "audio" => {
            let Some(Value::Str(media)) = at(x, "media").filter(|m| truthy(Some(m))) else {
                return None;
            };
            let seconds = max(
                0.0,
                num(
                    at(x, "seconds"),
                    num(at(x, "offset"), 0.0) + num(at(x, "len"), 0.0),
                ),
            );
            let offset = clamp(num(at(x, "offset"), 0.0), 0.0, seconds);
            let len = clamp(num(at(x, "len"), seconds - offset), 0.0, seconds - offset);
            let mut o = obj![
                ("kind", "audio"),
                ("media", media.as_str()),
                ("name", name_of(at(x, "name"), 80, "Recording")),
                ("offset", ms(offset)),
                ("len", ms(len)),
                ("seconds", ms(seconds)),
                ("gain", clamp(num(at(x, "gain"), 1.0), 0.0, 4.0)),
                ("fadeIn", ms(clamp(num(at(x, "fadeIn"), 0.0), 0.0, len))),
                ("fadeOut", ms(clamp(num(at(x, "fadeOut"), 0.0), 0.0, len))),
                ("warp", warp_of(x)),
                ("loop", loop_beats(at(x, "loop")))
            ];
            slot_envelopes(&mut o, x);
            slot_takes(&mut o, x, "audio");
            o
        }
        _ => return None,
    };
    out.insert("launch", launch_of(at(x, "launch")));
    out.insert("follow", follow_of(at(x, "follow")));
    Some(out)
}

/// lite.js sceneFollowOf.
pub fn scene_follow_of(x: Option<&Value>) -> Obj {
    let act = |k: &str, d: &str| {
        if is_in(&SCENE_FOLLOWS, at(x, k)) {
            at(x, k).cloned().unwrap_or_default()
        } else {
            s(d)
        }
    };
    obj![
        ("on", truthy(at(x, "on"))),
        (
            "time",
            clamp(round(num(at(x, "time"), 16.0) * 4.0) / 4.0, 0.25, 4096.0)
        ),
        ("a", act("a", "next")),
        ("b", act("b", "none")),
        (
            "chanceA",
            clamp(round(num(at(x, "chanceA"), 100.0)), 0.0, 100.0)
        ),
        (
            "chanceB",
            clamp(round(num(at(x, "chanceB"), 0.0)), 0.0, 100.0)
        )
    ]
}

/// lite.js sceneOf.
fn scene_of(sc: &Obj) -> Obj {
    let mut out = obj![
        ("id", sc.get("id").cloned().unwrap_or_default()),
        ("name", name_of(sc.get("name"), 60, ""))
    ];
    let given = |k: &str| {
        sc.get(k)
            .filter(|v| !v.is_null() && to_number(Some(v)).is_finite())
    };
    if let Some(b) = given("bpm") {
        out.insert(
            "bpm",
            clamp(round(to_number(Some(b)) * 100.0) / 100.0, 20.0, 999.0),
        );
    }
    if let Some(b) = given("beats") {
        out.insert("beats", meter_beats(Some(b)));
        let u = meter_unit(sc.get("unit"));
        if u != 4.0 {
            out.insert("unit", u);
        }
    }
    if let Some(f) = sc
        .get("follow")
        .filter(|f| matches!(f, Value::Obj(_) | Value::Arr(_)))
    {
        out.insert("follow", scene_follow_of(Some(f)));
    }
    out
}

fn default_scenes() -> Vec<Value> {
    (0..SCENES)
        .map(|i| Value::Obj(obj![("id", format!("scene-{}", i + 1)), ("name", "")]))
        .collect()
}

/// lite.js slotLane: lanes that hold slots (tracks', and returns' for envelope clips).
fn slot_lane(l: f64) -> bool {
    l.fract() == 0.0 && ((0.0..MAX_TRACKS).contains(&l) || is_return_lane(Some(&Value::Num(l))))
}

/// `for (const [k, v] of Object.entries(x))` of an object or an array, by reference.
fn for_each(x: Option<&Value>, mut f: impl FnMut(&str, &Value)) {
    match x {
        Some(Value::Obj(o)) => o.iter().for_each(|(k, v)| f(k, v)),
        Some(Value::Arr(a)) => a.iter().enumerate().for_each(|(i, v)| f(&i.to_string(), v)),
        _ => {}
    }
}

/// lite.js sessionOf: `{ scenes, slots: { lane: { scene: slot } }, quant }`.
pub fn session_of(room: &Obj) -> Obj {
    let saved = room.get("session");
    let list = match at(saved, "scenes") {
        Some(Value::Arr(a)) => a.clone(),
        _ => default_scenes(),
    };
    let mut seen: Vec<String> = Vec::new();
    let mut scenes: Vec<Value> = Vec::new();
    for sc in &list {
        if scenes.len() >= MAX_SCENES {
            break;
        }
        let Some(Value::Str(id)) = sc.get("id") else {
            continue;
        };
        if id.is_empty() || seen.contains(id) {
            continue;
        }
        seen.push(id.clone());
        scenes.push(Value::Obj(scene_of(sc.as_obj().unwrap_or(&Obj::new()))));
    }
    if scenes.is_empty() {
        scenes.push(default_scenes().swap_remove(0));
    }
    let ids: Vec<&Value> = scenes.iter().filter_map(|s| s.get("id")).collect();
    let mut slots = Obj::new();
    let rows = at(saved, "slots").filter(|v| matches!(v, Value::Obj(_) | Value::Arr(_)));
    for_each(rows, |lane, row| {
        let l = crate::js::str_to_number(lane);
        if !slot_lane(l) || !matches!(row, Value::Obj(_) | Value::Arr(_)) {
            return;
        }
        let key = num_to_string(l);
        for_each(Some(row), |id, x| {
            if !ids.iter().any(|i| i.as_str() == Some(id)) {
                return;
            }
            let Some(slot) = slot_of(Some(x)) else {
                return;
            };
            if (slot.get("kind") == Some(&s("env"))) != is_return_lane(Some(&Value::Num(l))) {
                return;
            }
            if !slots.has(&key) {
                slots.insert(key.clone(), Obj::new());
            }
            if let Some(Value::Obj(r)) = slots.get_mut(&key) {
                r.insert(id.to_string(), slot);
            }
        });
    });
    let quant = at(saved, "quant");
    obj![
        ("scenes", scenes),
        ("slots", slots),
        (
            "quant",
            if is_in(&LAUNCH_QUANTS, quant) {
                quant.cloned().unwrap_or_default()
            } else {
                s("1")
            }
        )
    ]
}

/// What sessionOf says of one lane, without reading the whole session (M30 songrec, additive):
/// the scenes' ids in order, and for each whether lane `lane` has a clip there. A capture into
/// a 500-slot session reads one row, not every slot's notes.
pub(crate) fn scenes_and_row(room: &Obj, lane: f64) -> (Vec<Value>, Vec<bool>) {
    let saved = room.get("session");
    let list = match at(saved, "scenes") {
        Some(Value::Arr(a)) => a.clone(),
        _ => default_scenes(),
    };
    let mut ids: Vec<Value> = Vec::new();
    for sc in &list {
        if ids.len() >= MAX_SCENES {
            break;
        }
        let Some(Value::Str(id)) = sc.get("id") else {
            continue;
        };
        if id.is_empty() || ids.iter().any(|x| x.as_str() == Some(id)) {
            continue;
        }
        ids.push(Value::Str(id.clone()));
    }
    if ids.is_empty() {
        ids.push(
            default_scenes()
                .swap_remove(0)
                .get("id")
                .cloned()
                .unwrap_or_default(),
        );
    }
    let mut full = vec![false; ids.len()];
    if !slot_lane(lane) {
        return (ids, full);
    }
    let ret = is_return_lane(Some(&Value::Num(lane)));
    let rows = at(saved, "slots").filter(|v| matches!(v, Value::Obj(_) | Value::Arr(_)));
    for_each(rows, |key, row| {
        if crate::js::str_to_number(key) != lane || !matches!(row, Value::Obj(_) | Value::Arr(_)) {
            return;
        }
        for_each(Some(row), |id, x| {
            let Some(k) = ids.iter().position(|i| i.as_str() == Some(id)) else {
                return;
            };
            if slot_of(Some(x)).is_some_and(|s| (s.get("kind") == Some(&s_env())) == ret) {
                full[k] = true;
            }
        });
    });
    (ids, full)
}

fn s_env() -> Value {
    Value::Str("env".into())
}

/// lite.js sessionSlot.
pub fn session_slot(room: &Obj, lane: &Value, scene: &Value) -> Option<Obj> {
    let ses = session_of(room);
    let key = match lane {
        Value::Num(l) => num_to_string(*l),
        v => to_string(Some(v)),
    };
    ses.get("slots")?
        .get(&key)?
        .get(&to_string(Some(scene)))?
        .as_obj()
        .cloned()
}

/// lite.js writeSession: `f` edits the session made valid; what it gives (None: nothing
/// written) is returned.
fn write_session(
    tx: &mut Tx,
    now: f64,
    f: impl FnOnce(&mut Tx, &mut Obj) -> Option<Value>,
) -> Result<Value, Error> {
    let mut ses = session_of(tx.room());
    let Some(out) = f(tx, &mut ses) else {
        return Ok(Value::Null);
    };
    crate::time::set_room_diff(tx, "session", Value::Obj(ses), now)?;
    Ok(out)
}

fn scenes_mut(ses: &mut Obj) -> &mut Vec<Value> {
    ses.get_mut("scenes")
        .and_then(Value::as_arr_mut)
        .expect("sessionOf has scenes")
}
fn slots_mut(ses: &mut Obj) -> &mut Obj {
    ses.get_mut("slots")
        .and_then(Value::as_obj_mut)
        .expect("sessionOf has slots")
}
fn scene_pos(ses: &mut Obj, id: &Value) -> Option<usize> {
    scenes_mut(ses).iter().position(|x| x.get("id") == Some(id))
}

/// lite.js addScene: a new scene at `index` (the end if not given).
pub fn add_scene(
    tx: &mut Tx,
    index: Option<&Value>,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let name = match name {
        None => String::new(),
        v => slice16(&to_string(v), 60),
    };
    write_session(tx, now, |tx, ses| {
        let n = scenes_mut(ses).len();
        if n >= MAX_SCENES {
            return None;
        }
        let scene = Value::Obj(obj![("id", tx.new_id("sc", now)), ("name", name)]);
        let at = clamp(round(num(index, n as f64)), 0.0, n as f64) as usize;
        scenes_mut(ses).insert(at, scene.clone());
        Some(scene)
    })
}

/// lite.js renameScene.
pub fn rename_scene(
    tx: &mut Tx,
    id: &Value,
    name: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let name = match name {
        None | Some(Value::Null) => String::new(),
        v => to_string(v),
    };
    let name = slice16(name.trim_matches(crate::js::is_space), 60);
    write_session(tx, now, |_, ses| {
        let i = scene_pos(ses, id)?;
        let sc = scenes_mut(ses)[i].as_obj_mut()?;
        sc.insert("name", name);
        Some(Value::Obj(sc.clone()))
    })
}

/// lite.js deleteScene: the scene and its slots (the last scene stays).
pub fn delete_scene(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let key = to_string(Some(id));
    write_session(tx, now, |_, ses| {
        let i = scene_pos(ses, id)?;
        if scenes_mut(ses).len() <= 1 {
            return None;
        }
        scenes_mut(ses).remove(i);
        let slots = slots_mut(ses);
        for lane in slots.keys().cloned().collect::<Vec<_>>() {
            if let Some(Value::Obj(r)) = slots.get_mut(&lane) {
                r.remove(&key);
            }
        }
        Some(Value::Bool(true))
    })
}

/// lite.js duplicateScene: a copy of a scene and its slots just below it.
pub fn duplicate_scene(tx: &mut Tx, id: &Value, now: f64) -> Result<Value, Error> {
    let key = to_string(Some(id));
    write_session(tx, now, |tx, ses| {
        let i = scene_pos(ses, id)?;
        if scenes_mut(ses).len() >= MAX_SCENES {
            return None;
        }
        let mut scene = spread(Some(&scenes_mut(ses)[i]));
        let nid = tx.new_id("sc", now);
        scene.insert("id", nid.as_str());
        scenes_mut(ses).insert(i + 1, Value::Obj(scene.clone()));
        let slots = slots_mut(ses);
        for lane in slots.keys().cloned().collect::<Vec<_>>() {
            if let Some(Value::Obj(r)) = slots.get_mut(&lane) {
                if let Some(x) = r.get(&key).cloned() {
                    r.insert(nid.clone(), x);
                }
            }
        }
        Some(Value::Obj(scene))
    })
}

/// lite.js setSlot: a clip in a slot (replacing what was there); the slot as stored.
pub fn set_slot(
    tx: &mut Tx,
    lane: &Value,
    scene: &Value,
    slot: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let Some(x) = slot_of(slot) else {
        return Ok(Value::Null);
    };
    let Value::Num(l) = lane else {
        return Ok(Value::Null);
    };
    let l = *l;
    if !slot_lane(l) || (x.get("kind") == Some(&s("env"))) != is_return_lane(Some(&Value::Num(l))) {
        return Ok(Value::Null);
    }
    let key = num_to_string(l);
    let sid = to_string(Some(scene));
    write_session(tx, now, |_, ses| {
        scene_pos(ses, scene)?;
        let slots = slots_mut(ses);
        if !slots.has(&key) {
            slots.insert(key.clone(), Obj::new());
        }
        slots.get_mut(&key)?.as_obj_mut()?.insert(sid, x.clone());
        Some(Value::Obj(x))
    })
}

/// lite.js clearSlot.
pub fn clear_slot(tx: &mut Tx, lane: &Value, scene: &Value, now: f64) -> Result<Value, Error> {
    let key = match lane {
        Value::Num(l) => num_to_string(*l),
        v => to_string(Some(v)),
    };
    let sid = to_string(Some(scene));
    write_session(tx, now, |_, ses| {
        let slots = slots_mut(ses);
        let row = slots.get_mut(&key)?.as_obj_mut()?;
        row.remove(&sid)?;
        if row.is_empty() {
            slots.remove(&key);
        }
        Some(Value::Bool(true))
    })
}

/// lite.js fitsTrack of the track or return on `lane`.
pub(crate) fn fits(tx: &Tx, lane: &Value, slot: &Obj) -> bool {
    let Value::Num(l) = lane else { return false };
    let Some((ret, group, instrument)) = lane_kind(tx, *l) else {
        return false;
    };
    let kind = slot.get("kind").and_then(Value::as_str).unwrap_or("");
    !group
        && if ret {
            kind == "env"
        } else {
            kind != "env" && (kind == "midi") == instrument
        }
}

/// lite.js copySlot: the clip in slot `from` ({ lane, scene }) to slot `to`; `move` empties
/// `from`.
pub fn copy_slot(
    tx: &mut Tx,
    from: &Value,
    to: &Value,
    mv: bool,
    now: f64,
) -> Result<Value, Error> {
    let null = Value::Null;
    let g = |v: &Value, k: &str| v.get(k).cloned().unwrap_or(null.clone());
    let (fl, fs, tl, ts) = (
        g(from, "lane"),
        g(from, "scene"),
        g(to, "lane"),
        g(to, "scene"),
    );
    let Some(x) = session_slot(tx.room(), &fl, &fs) else {
        return Ok(Value::Null);
    };
    if fl == tl && fs == ts {
        return Ok(Value::Null);
    }
    if !fits(tx, &tl, &x) {
        return Ok(Value::Null);
    }
    let made = set_slot(tx, &tl, &ts, Some(&Value::Obj(x)), now)?;
    if truthy(Some(&made)) && mv {
        clear_slot(tx, &fl, &fs, now)?;
    }
    Ok(made)
}

const SLOT_CHANGES: [&str; 9] = [
    "notes",
    "name",
    "loop",
    "gain",
    "cc",
    "groove",
    "envelopes",
    "envLoop",
    "seq",
];

/// lite.js updateSlot.
pub fn update_slot(
    tx: &mut Tx,
    lane: &Value,
    scene: &Value,
    changes: &Obj,
    now: f64,
) -> Result<Value, Error> {
    let Some(mut x) = session_slot(tx.room(), lane, scene) else {
        return Ok(Value::Null);
    };
    let mut defined = Obj::new();
    for (k, v) in changes.iter() {
        if !v.is_null() && SLOT_CHANGES.contains(&k.as_str()) {
            defined.insert(k.clone(), v.clone());
        }
    }
    for k in ["launch", "follow"] {
        if truthy(changes.get(k)) {
            let mut m = spread(x.get(k));
            for (a, b) in spread(changes.get(k)).iter() {
                m.insert(a.clone(), b.clone());
            }
            defined.insert(k, m);
        }
    }
    for (k, v) in defined.iter() {
        x.insert(k.clone(), v.clone());
    }
    set_slot(tx, lane, scene, Some(&Value::Obj(x)), now)
}

/// lite.js setSceneFollow.
pub fn set_scene_follow(tx: &mut Tx, id: &Value, changes: &Obj, now: f64) -> Result<Value, Error> {
    write_session(tx, now, |_, ses| {
        let i = scene_pos(ses, id)?;
        let sc = scenes_mut(ses)[i].as_obj()?.clone();
        let mut f = scene_follow_of(sc.get("follow"));
        for (k, v) in changes.iter() {
            f.insert(k.clone(), v.clone());
        }
        let follow = scene_follow_of(Some(&Value::Obj(f)));
        let mut next = sc;
        next.insert("follow", follow);
        let out = scene_of(&next);
        let f = out.get("follow").cloned();
        scenes_mut(ses)[i] = Value::Obj(out);
        f
    })
}

/// lite.js setSessionQuant.
pub fn set_session_quant(tx: &mut Tx, quant: Option<&Value>, now: f64) -> Result<Value, Error> {
    if !is_in(&LAUNCH_QUANTS, quant) {
        return Ok(Value::Null);
    }
    let q = quant.cloned().unwrap_or_default();
    write_session(tx, now, |_, ses| {
        ses.insert("quant", q.clone());
        Some(q)
    })
}

/// lite.js setSceneTempo: { bpm?, beats?, unit? } (null takes one off; absent leaves it).
pub fn set_scene_tempo(tx: &mut Tx, id: &Value, c: &Obj, now: f64) -> Result<Value, Error> {
    write_session(tx, now, |_, ses| {
        let i = scene_pos(ses, id)?;
        let mut next = scenes_mut(ses)[i].as_obj()?.clone();
        match c.get("bpm") {
            None => {}
            Some(Value::Null) => {
                next.remove("bpm");
            }
            Some(v) => {
                next.insert("bpm", v.clone());
            }
        }
        match c.get("beats") {
            None => {}
            Some(Value::Null) => {
                next.remove("beats");
                next.remove("unit");
            }
            Some(v) => {
                next.insert("beats", v.clone());
            }
        }
        if c.get("beats") != Some(&Value::Null) {
            match c.get("unit") {
                None => {}
                Some(Value::Null) => {
                    next.remove("unit");
                }
                Some(v) => {
                    next.insert("unit", v.clone());
                }
            }
        }
        let out = scene_of(&next);
        scenes_mut(ses)[i] = Value::Obj(out.clone());
        Some(Value::Obj(out))
    })
}

/// lite.js compNotes: each span's notes from its take.
fn comp_notes(slot: &Obj, comp: Option<&Value>) -> Vec<Value> {
    let takes = slot.get("takes").and_then(Value::as_arr);
    let mut out: Vec<Obj> = Vec::new();
    if let Some(Value::Arr(comp)) = comp {
        for c in comp {
            let take = takes.and_then(|ts| ts.iter().rev().find(|t| t.get("id") == c.get("take")));
            let (from, to) = (to_number(c.get("from")), to_number(c.get("to")));
            if let Some(Value::Arr(notes)) = take.and_then(|t| t.get("notes")) {
                for n in notes {
                    let t = to_number(n.get("t"));
                    if t >= from - SLOT_EPS && t < to - SLOT_EPS {
                        out.push(spread(Some(n)));
                    }
                }
            }
        }
    }
    out.sort_by(note_order);
    out.into_iter().map(Value::Obj).collect()
}

/// lite.js slotTakeLength: how long a slot's takes are (their unit: beats for MIDI, seconds of
/// the recording for audio); 0 without takes.
pub fn slot_take_length(slot: &Obj) -> f64 {
    let kind = slot.get("kind").and_then(Value::as_str).unwrap_or("");
    let takes = slot
        .get("takes")
        .and_then(Value::as_arr)
        .map_or(&[][..], |v| v);
    take_length(kind, takes, num(slot.get("loop"), 4.0))
}

/// lite.js compSpans: a slot's comp with `from`..`to` (the takes' unit) played by take
/// `take`; None when nothing would change (or the take isn't the slot's, or the range is too
/// short).
pub fn comp_spans(slot: &Obj, take: &str, from: f64, to: f64) -> Option<Vec<Value>> {
    let takes = slot.get("takes").and_then(Value::as_arr)?;
    if !takes
        .iter()
        .any(|t| t.get("id").and_then(Value::as_str) == Some(take))
    {
        return None;
    }
    let midi = slot.get("kind").and_then(Value::as_str) == Some("midi");
    let length = slot_take_length(slot);
    let a = clamp(from.min(to), 0.0, length);
    let b = clamp(from.max(to), 0.0, length);
    if b - a < if midi { 1.0 / 64.0 } else { 0.005 } {
        return None;
    }
    let now = comp_of(slot.get("comp"), takes, length);
    let mut next = Vec::new();
    for c in &now {
        let (cf, ct) = (to_number(c.get("from")), to_number(c.get("to")));
        if ct <= a + SLOT_EPS || cf >= b - SLOT_EPS {
            next.push(c.clone());
            continue;
        }
        let k = c.get("take").cloned().unwrap_or_default();
        if cf < a - SLOT_EPS {
            next.push(Value::Obj(obj![
                ("from", cf),
                ("to", a),
                ("take", k.clone())
            ]));
        }
        if ct > b + SLOT_EPS {
            next.push(Value::Obj(obj![("from", b), ("to", ct), ("take", k)]));
        }
    }
    next.push(Value::Obj(obj![("from", a), ("to", b), ("take", take)]));
    let out = comp_of(Some(&Value::Arr(next)), takes, length);
    (out != now).then_some(out)
}

/// lite.js compTakeOf: the take that plays at `t` (the takes' unit) of a slot's comp.
pub fn comp_take_of(slot: &Obj, t: f64) -> Option<String> {
    slot.get("comp")?.as_arr()?.iter().find_map(|c| {
        let (f, e) = (to_number(c.get("from")), to_number(c.get("to")));
        (t >= f - SLOT_EPS && t < e)
            .then(|| c.get("take").and_then(Value::as_str).map(String::from))
            .flatten()
    })
}

/// lite.js compNotesIn: a MIDI slot's notes with those starting in `from`..`to` taken from
/// take `take` (the rest kept as they are).
pub fn comp_notes_in(slot: &Obj, take: &str, from: f64, to: f64) -> Vec<Value> {
    let own: Vec<Value> = slot
        .get("notes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let src = slot.get("takes").and_then(Value::as_arr).and_then(|ts| {
        ts.iter()
            .find(|t| t.get("id").and_then(Value::as_str) == Some(take))
    });
    let Some(src) = src else {
        return own;
    };
    let inside = |n: &Value| {
        let t = to_number(n.get("t"));
        t >= from - SLOT_EPS && t < to - SLOT_EPS
    };
    let mut out: Vec<Obj> = own
        .iter()
        .filter(|n| !inside(n))
        .filter_map(|n| n.as_obj().cloned())
        .collect();
    if let Some(Value::Arr(notes)) = src.get("notes") {
        out.extend(
            notes
                .iter()
                .filter(|n| inside(n))
                .filter_map(|n| n.as_obj().cloned()),
        );
    }
    out.sort_by(note_order);
    out.into_iter().map(Value::Obj).collect()
}

/// lite.js setSlotComp: a slot's comp and what plays it ({ comp, media?, seconds? } audio,
/// { comp, notes? } MIDI).
pub fn set_slot_comp(
    tx: &mut Tx,
    lane: &Value,
    scene: &Value,
    c: &Obj,
    now: f64,
) -> Result<Value, Error> {
    let Some(x) = session_slot(tx.room(), lane, scene) else {
        return Ok(Value::Null);
    };
    if !truthy(x.get("takes")) {
        return Ok(Value::Null);
    }
    let comp = c.get("comp").cloned();
    let mut next = x.clone();
    match &comp {
        Some(v) => next.insert("comp", v.clone()),
        None => next.remove("comp").map(|(_, v)| v),
    };
    let kind = x.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "audio" && truthy(c.get("media")) {
        let seconds = c.get("seconds").cloned().unwrap_or(Value::Null);
        let len = take_length(
            "audio",
            x.get("takes").and_then(Value::as_arr).map_or(&[], |v| v),
            0.0,
        );
        next.insert("media", c.get("media").cloned().unwrap_or_default());
        if c.has("seconds") {
            next.insert("seconds", seconds.clone());
        } else {
            next.remove("seconds");
        }
        next.insert("offset", 0.0);
        let sv = if c.has("seconds") {
            to_number(Some(&seconds))
        } else {
            f64::NAN
        };
        next.insert("len", min(sv, len));
    }
    if kind == "midi" {
        let notes = match c.get("notes") {
            None | Some(Value::Null) => Value::Arr(comp_notes(&x, comp.as_ref())),
            Some(v) => v.clone(),
        };
        next.insert("notes", notes);
    }
    set_slot(tx, lane, scene, Some(&Value::Obj(next)), now)
}

/// lite.js emptySlotBelow: the first empty slot of `lane` below the scene (a new scene at the
/// end when there is none).
fn empty_slot_below(tx: &mut Tx, lane: &Value, scene: &Value, now: f64) -> Result<Value, Error> {
    let mut ses = session_of(tx.room());
    let from = scene_pos(&mut ses, scene).unwrap_or(0);
    let key = match lane {
        Value::Num(l) => num_to_string(*l),
        v => to_string(Some(v)),
    };
    let row = ses.get("slots").and_then(|s| s.get(&key)).cloned();
    let hit = scenes_mut(&mut ses).iter().enumerate().find(|(k, sc)| {
        *k > from
            && !row
                .as_ref()
                .and_then(|r| r.get(&to_string(sc.get("id"))))
                .is_some_and(|x| truthy(Some(x)))
    });
    if let Some((_, sc)) = hit {
        return Ok(sc.get("id").cloned().unwrap_or_default());
    }
    let made = add_scene(tx, Some(&Value::Num((from + 1) as f64)), None, now)?;
    Ok(made.get("id").cloned().unwrap_or(Value::Null))
}

/// lite.js consolidateComp: the comp as a clip of its own in the next empty slot below.
pub fn consolidate_comp(
    tx: &mut Tx,
    lane: &Value,
    scene: &Value,
    now: f64,
) -> Result<Value, Error> {
    let Some(x) = session_slot(tx.room(), lane, scene) else {
        return Ok(Value::Null);
    };
    if !truthy(x.get("takes")) {
        return Ok(Value::Null);
    }
    let target = empty_slot_below(tx, lane, scene, now)?;
    let mut plain = x.clone();
    plain.insert(
        "name",
        slice16(&format!("{} comp", to_string(x.get("name"))), 80),
    );
    plain.remove("takes");
    plain.remove("comp");
    let plain = slot_of(Some(&Value::Obj(plain))).map(Value::Obj);
    if !truthy(Some(&target)) {
        return Ok(Value::Null);
    }
    let slot = set_slot(tx, lane, &target, plain.as_ref(), now)?;
    if !truthy(Some(&slot)) {
        return Ok(Value::Null);
    }
    Ok(Value::Obj(obj![("scene", target), ("slot", slot)]))
}

/// lite.js emptyMidiSlot / emptyEnvSlot: an empty clip a bar long (`kind` "midi" or "env").
pub fn empty_slot(room: &Obj, kind: &str, name: Option<&Value>) -> Option<Obj> {
    let tempo = Value::Obj(crate::time::tempo_of(room.get("tempo")));
    let bar = crate::time::bar_quarters(Some(&tempo));
    let d = if kind == "env" { "Envelopes" } else { "MIDI" };
    let name = name.cloned().unwrap_or(s(d));
    let x = match kind {
        "midi" => obj![
            ("kind", "midi"),
            ("name", name),
            ("notes", Vec::<Value>::new()),
            ("loop", bar)
        ],
        "env" => obj![("kind", "env"), ("name", name), ("loop", bar)],
        _ => return None,
    };
    slot_of(Some(&Value::Obj(x)))
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let null = Value::Null;
    let v = |k: &str| c.get(k).unwrap_or(&null);
    let empty = Obj::new();
    let changes = c.get("changes").and_then(Value::as_obj).unwrap_or(&empty);
    match name {
        "addScene" => add_scene(tx, c.get("index"), c.get("name"), now),
        "renameScene" => rename_scene(tx, v("id"), c.get("name"), now),
        "deleteScene" => delete_scene(tx, v("id"), now),
        "duplicateScene" => duplicate_scene(tx, v("id"), now),
        "setSceneTempo" => set_scene_tempo(tx, v("id"), changes, now),
        "setSceneFollow" => set_scene_follow(tx, v("id"), changes, now),
        "setSessionQuant" => set_session_quant(tx, c.get("quant"), now),
        "setSlot" => set_slot(tx, v("lane"), v("scene"), c.get("slot"), now),
        "clearSlot" => clear_slot(tx, v("lane"), v("scene"), now),
        "copySlot" => copy_slot(tx, v("from"), v("to"), truthy(c.get("move")), now),
        "moveSlot" => copy_slot(tx, v("from"), v("to"), true, now),
        "updateSlot" => update_slot(tx, v("lane"), v("scene"), changes, now),
        "setSlotComp" => set_slot_comp(tx, v("lane"), v("scene"), changes, now),
        "consolidateComp" => consolidate_comp(tx, v("lane"), v("scene"), now),
        "newSlot" => {
            let kind = c.get("kind").and_then(Value::as_str).unwrap_or("");
            let x = empty_slot(tx.room(), kind, c.get("name")).map(Value::Obj);
            set_slot(tx, v("lane"), v("scene"), x.as_ref(), now)
        }
        _ => err(format!("unknown command {name:?}")),
    }
}
