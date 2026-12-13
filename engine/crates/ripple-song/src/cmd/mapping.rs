//! MIDI mappings (Ableton's MIDI Map Mode) and what a mapped controller moves, as commands
//! (M31 songlast): `addMapping`, `updateMapping`, `unmapTarget` (core/lite.js addMapping,
//! updateMapping, unmapTarget), `setStaticValue` (lite.js setStaticValue: a track's or a
//! return's fader, pan, send, device setting or macro as its knob sets it; a controller's glide
//! runs it in a live step, `Song::begin_step` .. `end_step`, one undo step a gesture) and the old
//! fixed devices' own fields (`setTrackPart`: lite.js setTrack of `{ eq: {...} }`, `{ comp: ...}`
//! and the other built-in kinds a track's older fields name: the first device of that kind in
//! its chain takes the changes). The JS stays only as the oracle of
//! `core/tests/song-last.test.js`.
//!
//! Saved: `room.midiMap [{ type, channel, number, target, min, max, device?, takeover?,
//! encoder? }]`, each made valid as lite.js mappingOf makes it; fields of a mapping no app here
//! knows are kept after them (lite.js drops them).

use crate::automation::range_of;
use crate::devices::norm::{find_device, id_of, kind_of};
use crate::devices::schema::Reg;
use crate::devices::{owner, MASTER_LANE};
use crate::js::{clamp, finite, round, slice16, to_number};
use crate::json::{Obj, Value};
use crate::lite::{is_int, is_return_lane, MAX_TRACKS, RETURN_LANE};
use crate::obj;
use crate::song::{err, Error, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &[
    "addMapping",
    "updateMapping",
    "unmapTarget",
    "setStaticValue",
    "setTrackPart",
];

/// The undo step's name a command gets when it names none (the page's).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "addMapping" => "MIDI map",
        "updateMapping" => "MIDI map range",
        "unmapTarget" => "Remove MIDI mapping",
        "setStaticValue" => "MIDI",
        "setTrackPart" => "Track",
        _ => return None,
    })
}

/// lite.js MAP_MAX.
const MAP_MAX: usize = 512;
const TRANSPORT: [&str; 11] = [
    "play",
    "stop",
    "record",
    "loop",
    "metronome",
    "punchin",
    "punchout",
    "boxup",
    "boxdown",
    "boxleft",
    "boxright",
];
const BUTTON_KEYS: [&str; 3] = ["mute", "solo", "arm"];
const TAKEOVERS: [&str; 3] = ["none", "pickup", "scale"];
const ENCODERS: [&str; 4] = ["abs", "twos", "sign", "offset"];
const MAP_TYPES: [&str; 3] = ["cc", "note", "bend"];
/// The fields mappingOf writes.
const MAPPING_KEYS: [&str; 9] = [
    "type", "channel", "number", "target", "min", "max", "device", "takeover", "encoder",
];

/// The built-in kinds whose settings a track's own older field holds (lite.js DEVICE_SETTINGS'
/// keys and the MIDI effects'): setTrack `{ [kind]: changes }` lands on the first device of that
/// kind in the chain.
pub const PARTS: [&str; 21] = [
    "eq",
    "comp",
    "saturator",
    "gate",
    "utility",
    "autoFilter",
    "chorus",
    "phaser",
    "multiband",
    "reverb",
    "delay",
    "glue",
    "limiter",
    "eq8",
    "redux",
    "midiArp",
    "midiChord",
    "midiScale",
    "midiLength",
    "midiRandom",
    "midiVelocity",
];

/// `String(target).split(':')` for a string target.
fn parts(t: &str) -> Vec<&str> {
    t.split(':').collect()
}

/// lite.js targetKind: "continuous", "button" or None.
pub fn target_kind(target: &str) -> Option<&'static str> {
    let p = parts(target);
    match p[0] {
        "master" => match p.get(1) {
            Some(&"gain") | Some(&"crossfader") => Some("continuous"),
            _ => None,
        },
        "transport" => p.get(1).filter(|a| TRANSPORT.contains(a)).map(|_| "button"),
        "scene" => p.get(1).filter(|s| !s.is_empty()).map(|_| "button"),
        "slot" => {
            let lane = p
                .get(1)
                .map_or(f64::NAN, |s| to_number(Some(&Value::from(*s))));
            (is_int(lane) && p.get(2).is_some_and(|s| !s.is_empty())).then_some("button")
        }
        "track" => {
            let lane = p
                .get(1)
                .map_or(f64::NAN, |s| to_number(Some(&Value::from(*s))));
            if !is_int(lane)
                || lane < 0.0
                || (lane >= MAX_TRACKS && !is_return_lane(Some(&Value::Num(lane))))
            {
                return None;
            }
            let key = p[2.min(p.len())..].join(":");
            if BUTTON_KEYS.contains(&key.as_str()) {
                return Some("button");
            }
            range_of(&key).map(|_| "continuous")
        }
        _ => None,
    }
}

fn str_in<'a>(v: Option<&'a Value>, list: &[&str]) -> Option<&'a str> {
    match v {
        Some(Value::Str(s)) if list.contains(&s.as_str()) => Some(s),
        _ => None,
    }
}

/// lite.js mappingOf: one mapping as saved, made valid (None if it maps nothing); the fields
/// it doesn't know kept after its own.
pub fn mapping_of(m: &Value) -> Option<Obj> {
    let Value::Obj(m) = m else { return None };
    let ty = str_in(m.get("type"), &MAP_TYPES)?;
    let target = m.get("target").and_then(Value::as_str)?;
    target_kind(target)?;
    let mut out = Obj::new();
    out.insert("type", ty);
    out.insert(
        "channel",
        clamp(round(finite(m.get("channel"), -1.0)), -1.0, 15.0),
    );
    out.insert(
        "number",
        if ty == "bend" {
            0.0
        } else {
            clamp(round(finite(m.get("number"), 0.0)), 0.0, 127.0)
        },
    );
    out.insert("target", target);
    out.insert("min", clamp(finite(m.get("min"), 0.0), 0.0, 1.0));
    out.insert("max", clamp(finite(m.get("max"), 1.0), 0.0, 1.0));
    if let Some(Value::Str(d)) = m.get("device") {
        if !d.is_empty() {
            out.insert("device", slice16(d, 120));
        }
    }
    if let Some(t) = str_in(m.get("takeover"), &TAKEOVERS).filter(|t| *t != "none") {
        out.insert("takeover", t);
    }
    if let Some(e) = str_in(m.get("encoder"), &ENCODERS).filter(|e| *e != "abs" && ty == "cc") {
        out.insert("encoder", e);
    }
    for (k, v) in m.iter() {
        if !MAPPING_KEYS.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(out)
}

/// lite.js midiMapOf: the song's mappings made valid.
pub fn midi_map_of(room: &Obj) -> Vec<Obj> {
    match room.get("midiMap") {
        Some(Value::Arr(a)) => a.iter().filter_map(mapping_of).take(MAP_MAX).collect(),
        _ => Vec::new(),
    }
}

fn write_map(tx: &mut Tx, list: Vec<Obj>, now: f64) -> Result<(), Error> {
    tx.room_put(
        "midiMap",
        Value::Arr(list.into_iter().map(Value::Obj).collect()),
    )?;
    tx.touch(now)
}

fn num_of(o: &Obj, k: &str) -> f64 {
    o.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

/// lite.js addMapping: a message moves one target, so any mapping of the same message goes; so
/// does any other mapping of a continuous target (one controller each). Returns the mapping.
pub fn add_mapping(tx: &mut Tx, m: &Value, now: f64) -> Result<Value, Error> {
    // mappingOf({ min: 0, max: 1, ...m })
    let mut with = obj![("min", 0.0), ("max", 1.0)];
    if let Value::Obj(o) = m {
        for (k, v) in o.iter() {
            with.insert(k.clone(), v.clone());
        }
    }
    let Some(made) = mapping_of(&Value::Obj(with)) else {
        return Ok(Value::Null);
    };
    let target = made.get("target").and_then(Value::as_str).unwrap_or("");
    let continuous = target_kind(target) == Some("continuous");
    let dev = |x: &Obj| x.get("device").and_then(Value::as_str).map(String::from);
    let made_dev = dev(&made);
    let (ty, number, channel) = (
        made.get("type").cloned(),
        num_of(&made, "number"),
        num_of(&made, "channel"),
    );
    let mut list: Vec<Obj> = midi_map_of(tx.room())
        .into_iter()
        .filter(|x| {
            let same_device = match (dev(x), &made_dev) {
                (Some(a), Some(b)) => a == *b,
                _ => true,
            };
            let xc = num_of(x, "channel");
            let same_msg = x.get("type").cloned() == ty
                && num_of(x, "number") == number
                && same_device
                && (xc == channel || xc < 0.0 || channel < 0.0);
            let same_target = continuous && x.get("target").and_then(Value::as_str) == Some(target);
            !same_msg && !same_target
        })
        .collect();
    list.push(made.clone());
    if list.len() > MAP_MAX {
        list.drain(..list.len() - MAP_MAX);
    }
    write_map(tx, list, now)?;
    Ok(Value::Obj(made))
}

/// lite.js updateMapping: mapping `i` changed (min, max, channel, takeover...), or taken away
/// (`changes` null). Returns it, true when taken away, null when there is none.
pub fn update_mapping(
    tx: &mut Tx,
    i: Option<&Value>,
    changes: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let mut list = midi_map_of(tx.room());
    let i = match i {
        Some(Value::Num(i)) if is_int(*i) && *i >= 0.0 && (*i as usize) < list.len() => *i as usize,
        _ => return Ok(Value::Null),
    };
    match changes {
        None | Some(Value::Null) => {
            list.remove(i);
            write_map(tx, list, now)?;
            Ok(Value::Bool(true))
        }
        Some(c) => {
            let mut m = list[i].clone();
            if let Value::Obj(c) = c {
                for (k, v) in c.iter() {
                    m.insert(k.clone(), v.clone());
                }
            }
            if let Some(made) = mapping_of(&Value::Obj(m)) {
                list[i] = made;
            }
            let out = list[i].clone();
            write_map(tx, list, now)?;
            Ok(Value::Obj(out))
        }
    }
}

/// lite.js unmapTarget: every mapping of `target` taken away. Whether there was one.
pub fn unmap_target(tx: &mut Tx, target: Option<&Value>, now: f64) -> Result<Value, Error> {
    let list = midi_map_of(tx.room());
    let n = list.len();
    let kept: Vec<Obj> = list
        .into_iter()
        .filter(|m| m.get("target") != target)
        .collect();
    if kept.len() == n {
        return Ok(Value::Bool(false));
    }
    write_map(tx, kept, now)?;
    Ok(Value::Bool(true))
}

/// The command that sets a track's, a return's or the master's mixer `changes`.
fn mixer_cmd(lane: f64, changes: Obj) -> Option<Obj> {
    if lane == MASTER_LANE {
        return Some(obj![("cmd", "setMaster"), ("changes", changes)]);
    }
    if is_return_lane(Some(&Value::Num(lane))) {
        return Some(obj![
            ("cmd", "setReturn"),
            ("index", lane - RETURN_LANE),
            ("changes", changes)
        ]);
    }
    (is_int(lane) && (0.0..MAX_TRACKS).contains(&lane))
        .then(|| obj![("cmd", "setTrack"), ("lane", lane), ("changes", changes)])
}

fn run(tx: &mut Tx, c: Option<Obj>) -> Result<Value, Error> {
    match c {
        Some(c) => crate::command::exec(tx, &c),
        None => Ok(Value::Null),
    }
}

/// lite.js pathChange: `{ [k]: ... }` with the value at a dotted path (`bands.2.gain`) set.
fn path_change(d: &Value, path: &str, v: Value) -> Obj {
    let mut segs = path.split('.');
    let k = segs.next().unwrap_or("");
    let rest: Vec<&str> = segs.collect();
    fn inner(o: Option<&Value>, parts: &[&str], v: &Value) -> Value {
        let Some((h, t)) = parts.split_first() else {
            return v.clone();
        };
        match o {
            Some(Value::Arr(a)) => Value::Arr(
                a.iter()
                    .enumerate()
                    .map(|(i, x)| {
                        if i.to_string() == *h {
                            inner(Some(x), t, v)
                        } else {
                            x.clone()
                        }
                    })
                    .collect(),
            ),
            _ => {
                let mut out = match o {
                    Some(Value::Obj(x)) => x.clone(),
                    _ => Obj::new(),
                };
                let next = inner(o.and_then(|x| x.get(h)), t, v);
                out.insert(*h, next);
                Value::Obj(out)
            }
        }
    }
    obj![(k, inner(d.get(k), &rest, &v))]
}

/// A device instance's key (`dev:<id>:<field>`): its id and field, when its kind has that
/// parameter.
fn dev_param(key: &str) -> Option<(&str, &str)> {
    let (id, field) = crate::automation::dev_key(key)?;
    range_of(key).map(|_| (id, field))
}

/// lite.js AUTOMATABLE's device kind and field of a key (`eqLow` → ("eq", "low")), or the send
/// it is (`sendC` → 2).
fn fixed_param(key: &str) -> Option<(&'static str, &'static str)> {
    crate::autoparams::AUTOMATABLE
        .iter()
        .find(|a| a.0 == key && !a.3.is_empty())
        .map(|a| (a.3, a.4))
}
fn send_index(key: &str) -> Option<usize> {
    let k = key.strip_prefix("send")?;
    let b = k.as_bytes();
    (b.len() == 1
        && (b'A'..=b'H').contains(&b[0])
        && crate::autoparams::AUTOMATABLE.iter().any(|a| a.0 == key))
    .then(|| (b[0] - b'A') as usize)
}

/// lite.js setStaticValue: track (or return) `lane`'s value of automation key `key` set as its
/// knob sets it: the fader, pan, a send, a device's setting or a rack's macro. Plug-ins' values
/// live in the plug-in (null).
pub fn set_static_value(
    tx: &mut Tx,
    lane: f64,
    key: &str,
    v: f64,
    now: f64,
) -> Result<Value, Error> {
    let Some((lo, hi)) = range_of(key) else {
        return Ok(Value::Null);
    };
    if key.starts_with("plug:") {
        return Ok(Value::Null);
    }
    if key == "gain" || key == "pan" {
        return run(tx, mixer_cmd(lane, obj![(key, clamp(v, lo, hi))]));
    }
    if let Some(s) = send_index(key) {
        let reg = Reg::get()?;
        let sends: Vec<Value> = if is_return_lane(Some(&Value::Num(lane))) {
            match owner::returns(tx, &reg)?
                .into_iter()
                .nth((lane - RETURN_LANE) as usize)
            {
                Some(r) => r
                    .fields
                    .get("sends")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default(),
                None => return Ok(Value::Null),
            }
        } else if is_int(lane)
            && lane >= 0.0
            && (lane as usize) < crate::lite::track_count(tx.song())
        {
            crate::tracks::mixer_field(tx, lane as usize, "sends")
                .as_arr()
                .cloned()
                .unwrap_or_default()
        } else {
            return Ok(Value::Null);
        };
        let mut sends = sends;
        while sends.len() <= s {
            sends.push(Value::Num(0.0));
        }
        sends[s] = Value::Num(clamp(v, 0.0, 1.0));
        return run(tx, mixer_cmd(lane, obj![("sends", Value::Arr(sends))]));
    }
    if let Some((id, field)) = dev_param(key) {
        let reg = Reg::get()?;
        let Some(o) = owner::read(tx, &reg, lane)? else {
            return Ok(Value::Null);
        };
        let Some(d) = find_device(&o.devices, id).cloned() else {
            return Ok(Value::Null);
        };
        if kind_of(&d) == "rack" {
            let n = to_number(Some(&Value::from(field.get(5..).unwrap_or(""))));
            let c = obj![
                ("cmd", "setMacro"),
                ("lane", lane),
                ("rack", id),
                ("macro", n),
                ("changes", obj![("value", clamp(v, 0.0, 1.0))])
            ];
            return crate::command::exec(tx, &c);
        }
        let changes = path_change(&d, field, Value::Num(clamp(v, lo, hi)));
        let c = obj![
            ("cmd", "setDevice"),
            ("lane", lane),
            ("id", id),
            ("changes", changes)
        ];
        return crate::command::exec(tx, &c);
    }
    match fixed_param(key) {
        Some((kind, field)) => set_part(tx, lane, kind, &obj![(field, clamp(v, lo, hi))], now),
        None => Ok(Value::Null),
    }
}

/// lite.js setTrack `{ [kind]: changes }` for one of [`PARTS`] (setReturn's the same): the
/// first device of that kind in the chain gets them (as setDevice merges); none, nothing.
/// Returns what setDevice returns, or null.
/// The id of the first top-level device of `kind` in track `lane`'s saved devices, when the
/// track has a devices list and that device a plain id.
fn saved_first(tx: &Tx, lane: f64, kind: &str) -> Option<String> {
    let tracks = tx.room().get("tracks")?.as_arr()?;
    let t = tracks
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane))?;
    t.get("devices")?
        .as_arr()?
        .iter()
        .find(|d| d.get("kind").and_then(Value::as_str) == Some(kind))?
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(String::from)
}

pub fn set_part(
    tx: &mut Tx,
    lane: f64,
    kind: &str,
    changes: &Obj,
    _now: f64,
) -> Result<Value, Error> {
    if !PARTS.contains(&kind) || lane == MASTER_LANE {
        return Ok(Value::Null);
    }
    // A track's saved devices name it as they are (the first of the kind, its id kept), so a
    // long song is not read whole for it; otherwise (a return, an older track) as ownerOf has it.
    let saved =
        (is_int(lane) && lane >= 0.0 && (lane as usize) < crate::lite::track_count(tx.song()))
            .then(|| saved_first(tx, lane, kind))
            .flatten();
    let id = match saved {
        Some(id) => id,
        None => {
            let reg = Reg::get()?;
            let Some(o) = owner::read(tx, &reg, lane)? else {
                return Ok(Value::Null);
            };
            match o.devices.iter().find(|d| kind_of(d) == kind) {
                Some(d) => id_of(d).to_string(),
                None => return Ok(Value::Null),
            }
        }
    };
    let c = obj![
        ("cmd", "setDevice"),
        ("lane", lane),
        ("id", id),
        ("changes", changes.clone())
    ];
    crate::command::exec(tx, &c)
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    match name {
        "addMapping" => add_mapping(tx, c.get("mapping").unwrap_or(&Value::Null), now),
        "updateMapping" => update_mapping(tx, c.get("index"), c.get("changes"), now),
        "unmapTarget" => unmap_target(tx, c.get("target"), now),
        "setStaticValue" => {
            let lane = c.get("lane").and_then(Value::as_f64).unwrap_or(f64::NAN);
            let key = c.get("key").and_then(Value::as_str).unwrap_or("");
            let v = to_number(c.get("value"));
            set_static_value(tx, lane, key, v, now)
        }
        "setTrackPart" => {
            let lane = c.get("lane").and_then(Value::as_f64).unwrap_or(f64::NAN);
            let changes = c
                .get("changes")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            let mut out = Value::Null;
            for (k, v) in changes.iter() {
                if !PARTS.contains(&k.as_str()) {
                    return err(format!(
                        "setTrackPart takes a built-in device's fields, not {k:?}"
                    ));
                }
                let Value::Obj(ch) = v else { continue };
                let r = set_part(tx, lane, k, ch, now)?;
                if !r.is_null() {
                    out = r;
                }
            }
            Ok(out)
        }
        _ => err(format!("unknown command {name:?}")),
    }
}
