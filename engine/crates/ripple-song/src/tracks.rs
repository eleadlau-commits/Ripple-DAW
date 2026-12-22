//! Workspace's track edits as commands (M29 songtracks): a track's mixer and routing fields
//! (core/lite.js setTrack for those), inserting, moving, deleting and grouping tracks, and the
//! renumbering that follows them (remapLanes, keepLooks). Every lane, group and routing question
//! is asked of crate::lite (`Lanes`), the one place those rules live.
//!
//! A saved track is written as setTrack writes it: `lane`, then the fields that differ from a
//! new track's, in setTrack's order; fields this module doesn't normalise (devices, instruments,
//! automation...) are kept as saved, and fields no app here knows are kept after them.

use crate::js::{clamp, finite, is_space, slice16, str_to_number, to_number, truthy};
use crate::json::{Obj, Value};
use crate::lite::{
    self, is_int, is_rack, is_return_lane, lane_or_null, lane_value, sub_chains, track_count,
    Lanes, MAX_TRACKS, RETURN_LANE, TRACK_COLORS,
};
use crate::model::{s, update_item};
use crate::obj;
use crate::song::{err, Error, Root, Seg, Tx};

/// The fields setTrack takes here: the mixer's and the routes'. (The devices, instruments,
/// sidechains and the rest still go through the page's setTrack.)
pub const MIXER_KEYS: [&str; 18] = [
    "name",
    "color",
    "gain",
    "pan",
    "mute",
    "solo",
    "active",
    "sends",
    "sendsPre",
    "folded",
    "output",
    "extOut",
    "input",
    "midiFrom",
    "midiTo",
    "xfade",
    "monitor",
    "takeLanes",
];

/// The order setTrack writes a saved track's fields in (lite.js setTrack's list).
const ORDER: &[&str] = &[
    "name",
    "color",
    "gain",
    "pan",
    "mute",
    "solo",
    "active",
    "sends",
    "sendsPre",
    "eq",
    "comp",
    "saturator",
    "gate",
    "utility",
    "autoFilter",
    "chorus",
    "phaser",
    "reverb",
    "delay",
    "multiband",
    "glue",
    "limiter",
    "eq8",
    "redux",
    "chain",
    "group",
    "folded",
    "output",
    "extOut",
    "sidechain",
    "input",
    "midiFrom",
    "midiTo",
    "xfade",
    "monitor",
    "instrument",
    "instrumentKind",
    "sampler",
    "drums",
    "wavetable",
    "drift",
    "fm",
    "analog",
    "electric",
    "drumSynth",
    "mallet",
    "granulator",
    "tension",
    "looplet",
    "collision",
    "meld",
    "poli",
    "bass",
    "pdInstrument",
    "externalInstrument",
    "cvInstrument",
    "cvTriggers",
    "plugins",
    "automation",
    "takeLanes",
    "frozen",
    "midiChain",
    "midiArp",
    "midiChord",
    "midiScale",
    "midiLength",
    "midiRandom",
    "midiVelocity",
    "devices",
];
const RETURN_KEYS: usize = 8;
const TAPS: [&str; 3] = ["pre", "post", "mixer"];
const PLUGIN_OUTS: f64 = 15.0;
const EXT_PAIRS: f64 = 8.0;

fn tracks_path() -> [Seg; 1] {
    [Seg::Key("tracks".into())]
}
fn js_trim(x: &str) -> &str {
    x.trim_matches(is_space)
}

/// lite.js inputOf.
pub fn input_of(x: Option<&Value>) -> Obj {
    let f = x.and_then(|x| x.get("from"));
    let from = match f {
        Some(Value::Str(m)) if m == "master" || m == "link" => s(m),
        _ => match lane_or_null(f) {
            Some(l) => Value::Num(l as f64),
            None if is_return_lane(f) => f.cloned().unwrap_or_default(),
            None => Value::Null,
        },
    };
    let tap = match x.and_then(|x| x.get("tap")) {
        Some(Value::Str(t)) if TAPS.contains(&t.as_str()) => t.clone(),
        _ => "mixer".into(),
    };
    let lane = lane_or_null(Some(&from)).is_some();
    let mut out = obj![("from", from), ("tap", tap)];
    if let Some(Value::Num(o)) = x.and_then(|x| x.get("out")) {
        if lane && is_int(*o) && *o >= 0.0 && *o < PLUGIN_OUTS {
            out.insert("out", *o);
        }
    }
    // The audio interface (from none): which input it records, and with `stereo` the pair
    // from it (gaps-found 7). Input 1 mono, as before, is saved as nothing.
    if out.get("from").is_some_and(Value::is_null) {
        let ch = match x.and_then(|x| x.get("channel")) {
            Some(Value::Num(c)) if is_int(*c) && *c >= 0.0 && *c < INPUT_CHANNELS => *c,
            _ => 0.0,
        };
        let stereo = matches!(x.and_then(|x| x.get("stereo")), Some(Value::Bool(true)));
        if ch > 0.0 || stereo {
            out.insert("channel", ch);
        }
        if stereo {
            out.insert("stereo", true);
        }
    }
    out
}

/// The audio interface's input a track's `input` records (0-based channel, stereo pair), or
/// None when it hears something else (another track, a return, the master, Link Audio).
/// For a UI arming the track (ripple-bridge `arm`, as the page's `interfaceInput`).
pub fn interface_input(x: Option<&Value>) -> Option<(u16, bool)> {
    let i = input_of(x);
    if !i.get("from").is_some_and(Value::is_null) {
        return None;
    }
    let ch = match i.get("channel") {
        Some(Value::Num(c)) => *c as u16,
        _ => 0,
    };
    Some((ch, i.get("stereo") == Some(&Value::Bool(true))))
}

/// The most interface inputs a track can name (lite.js INPUT_CHANNELS).
pub const INPUT_CHANNELS: f64 = 64.0;

/// One mixer or routing field of a track on `lane` as lite.js normTrackFields reads it from
/// `x` (the saved track with the changes made).
pub(crate) fn norm(k: &str, x: &Obj, lane: usize) -> Value {
    let g = |k: &str| x.get(k);
    match k {
        "name" => match g("name") {
            Some(Value::Str(n)) if !js_trim(n).is_empty() => s(&slice16(js_trim(n), 60)),
            _ => Value::from(format!("Track {}", lane + 1)),
        },
        "color" => match g("color") {
            c if truthy(c) => c.cloned().unwrap_or_default(),
            _ => s(TRACK_COLORS[lane % TRACK_COLORS.len()]),
        },
        "gain" => Value::Num(clamp(finite(g("gain"), 1.0), 0.0, 4.0)),
        "pan" => Value::Num(clamp(finite(g("pan"), 0.0), -1.0, 1.0)),
        "active" => Value::Bool(g("active") != Some(&Value::Bool(false))),
        "sends" | "sendsPre" => {
            let list = g(k).and_then(Value::as_arr);
            Value::Arr(
                (0..RETURN_KEYS)
                    .map(|i| {
                        let v = list.and_then(|a| a.get(i));
                        if k == "sends" {
                            Value::Num(clamp(finite(v.or(Some(&Value::Num(0.0))), 0.0), 0.0, 1.0))
                        } else {
                            Value::Bool(truthy(v))
                        }
                    })
                    .collect(),
            )
        }
        "output" | "midiFrom" | "midiTo" => lane_value(lane_or_null(g(k))),
        "extOut" => match g("extOut") {
            Some(Value::Num(v)) if is_int(*v) && *v >= 1.0 && *v <= EXT_PAIRS => Value::Num(*v),
            _ => Value::Num(0.0),
        },
        "input" => Value::Obj(input_of(g("input"))),
        "xfade" => match g("xfade") {
            Some(Value::Str(v)) if v == "A" || v == "B" => s(v),
            _ => Value::Null,
        },
        "monitor" => match g("monitor") {
            Some(Value::Str(v)) if ["in", "auto", "off"].contains(&v.as_str()) => s(v),
            _ => s("auto"),
        },
        // mute, solo, group, folded, takeLanes
        _ => Value::Bool(truthy(g(k))),
    }
}

/// A new track's track-level sidechain (lite.js normTrackFields with nothing saved).
fn no_sidechain() -> Value {
    Value::Obj(obj![
        ("comp", Value::Null),
        ("gate", Value::Null),
        ("compPre", false),
        ("gatePre", false),
        ("compAlso", Vec::<Value>::new()),
        ("gateAlso", Vec::<Value>::new()),
    ])
}

fn is_norm_key(k: &str) -> bool {
    k == "group" || MIXER_KEYS.contains(&k)
}

/// A saved track as setTrack writes it: `lane`, the normalised fields that differ from a new
/// track's, the other fields setTrack knows as they are, then fields it doesn't know.
fn stored_of(merged: &Obj, lane: usize) -> Obj {
    let base = Obj::new();
    let mut out = obj![("lane", lane as f64)];
    for k in ORDER.iter() {
        if is_norm_key(k) {
            let v = norm(k, merged, lane);
            if v != norm(k, &base, lane) {
                out.insert(*k, v);
            }
        } else if let Some(v) = merged.get(k) {
            // A track-level sidechain that hears nothing is a new track's (setTrack leaves it out).
            if *k == "sidechain" && *v == no_sidechain() {
                continue;
            }
            out.insert(*k, v.clone());
        }
    }
    for (k, v) in merged.iter() {
        if k != "lane" && !ORDER.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn saved_list<'a>(tx: &'a Tx) -> Option<&'a Vec<Value>> {
    tx.song().room().get("tracks").and_then(Value::as_arr)
}

/// Whether the saved tracks are as setTrack leaves them: objects with whole lanes, in order,
/// one per lane (then edits touch just the entry they change).
fn tidy_list(list: &[Value]) -> bool {
    let mut last = -1.0;
    list.iter().all(|t| match t.get("lane") {
        Some(Value::Num(l)) if matches!(t, Value::Obj(_)) && is_int(*l) && *l > last => {
            last = *l;
            true
        }
        _ => false,
    })
}

/// `list.sort((a, b) => a.lane - b.lane)` (stable; a NaN compares equal).
fn sort_by_lane(list: &mut [Value]) {
    list.sort_by(|a, b| {
        (to_number(a.get("lane")) - to_number(b.get("lane")))
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

/// Makes the saved tracks `list` (updateRoom's `{ tracks }`), entry by entry where it can.
fn put_tracks(tx: &mut Tx, list: Vec<Value>) -> Result<(), Error> {
    match saved_list(tx).map(|l| l.len()) {
        Some(n) if n == list.len() => {
            for (i, v) in list.into_iter().enumerate() {
                tx.arr_set(Root::Room, &tracks_path(), i, v)?;
            }
            Ok(())
        }
        _ => tx.room_put("tracks", list),
    }
}

/// lite.js setTrack for the mixer and routing fields (`group` too, inside this module): the
/// changes made, the track written as setTrack writes it. Returns the saved track (just its lane
/// when it is a new track's).
pub fn set_track(tx: &mut Tx, lane: usize, changes: &Obj, now: f64) -> Result<Value, Error> {
    set_track_unset(tx, lane, changes, &[], now)
}

/// [`set_track`], and the fields `unset` taken off (setTrack's `{ [k]: null }` for a field
/// a new track doesn't have: `frozen`, `automation`...).
pub fn set_track_unset(
    tx: &mut Tx,
    lane: usize,
    changes: &Obj,
    unset: &[&str],
    now: f64,
) -> Result<Value, Error> {
    let here = Value::Num(lane as f64);
    let empty = Vec::new();
    let list = saved_list(tx).unwrap_or(&empty);
    let at = list.iter().position(|t| t.get("lane") == Some(&here));
    let current = at
        .and_then(|i| list[i].as_obj())
        .cloned()
        .unwrap_or_default();
    // Where a new entry goes in tidy saved tracks (None: they aren't tidy, or there are none).
    let tidy = tx.song().room().get("tracks").is_some() && tidy_list(list);
    let ins = list
        .iter()
        .position(|t| to_number(t.get("lane")) > lane as f64)
        .unwrap_or(list.len());
    let mut merged = current.clone();
    for (k, v) in changes.iter() {
        if k == "input" && truthy(Some(v)) {
            let mut i = input_of(current.get("input"));
            if let Value::Obj(c) = v {
                for (a, b) in c.iter() {
                    i.insert(a.clone(), b.clone());
                }
            }
            merged.insert("input", i);
        } else {
            merged.insert(k.clone(), v.clone());
        }
    }
    for k in unset {
        merged.remove(k);
    }
    let stored = stored_of(&merged, lane);
    let keep = stored.len() > 1;
    let out = Value::Obj(stored.clone());
    if !tidy {
        let mut next: Vec<Value> = list
            .iter()
            .filter(|t| t.get("lane") != Some(&here))
            .cloned()
            .collect();
        if keep {
            next.push(Value::Obj(stored));
        }
        sort_by_lane(&mut next);
        tx.room_put("tracks", next)?;
    } else {
        match (at, keep) {
            (Some(i), true) => tx.arr_set(Root::Room, &tracks_path(), i, Value::Obj(stored))?,
            (Some(i), false) => tx.arr_del(Root::Room, &tracks_path(), i)?,
            (None, true) => tx.arr_ins(Root::Room, &tracks_path(), ins, Value::Obj(stored))?,
            (None, false) => {}
        }
    }
    tx.touch(now)?;
    Ok(out)
}

/// A renumbering (lite.js noteRelane): the track count before it and each old lane's new one
/// (-1: gone).
fn relane_of(n: usize, to: &dyn Fn(f64) -> Option<f64>) -> Value {
    let map: Vec<Value> = (0..n)
        .map(|l| {
            Value::Num(match to(l as f64) {
                Some(t) if is_int(t) && (0.0..MAX_TRACKS).contains(&t) => t,
                _ => -1.0,
            })
        })
        .collect();
    Value::Obj(obj![("n", n as f64), ("map", map)])
}

/// lite.js remapLanes' `move`: a track's lane renumbered (None: gone); anything else as it is.
fn move_lane(v: Option<&Value>, to: &dyn Fn(f64) -> Option<f64>) -> Option<Value> {
    match v {
        Some(Value::Num(l)) if is_int(*l) && *l >= 0.0 && *l < RETURN_LANE => {
            to(*l).map(Value::Num)
        }
        Some(v) => Some(v.clone()),
        None => None,
    }
}
fn move_or_null(v: Option<&Value>, to: &dyn Fn(f64) -> Option<f64>) -> Value {
    move_lane(v, to).unwrap_or(Value::Null)
}
fn move_list(a: &[Value], to: &dyn Fn(f64) -> Option<f64>) -> Vec<Value> {
    a.iter()
        .filter_map(|l| move_lane(Some(l), to).filter(|v| !v.is_null()))
        .collect()
}

/// A chain with every sidechain's lanes renumbered (lite.js mapDevices).
fn map_devices(list: &[Value], f: &dyn Fn(&Value) -> Value) -> Vec<Value> {
    list.iter()
        .map(|d| {
            let n = f(d);
            if !is_rack(&n) {
                return n;
            }
            let chains: Vec<Value> = sub_chains(&n)
                .into_iter()
                .map(|c| {
                    let mut c = match c {
                        Value::Obj(o) => o.clone(),
                        _ => Obj::new(),
                    };
                    let inner = c
                        .get("devices")
                        .and_then(Value::as_arr)
                        .cloned()
                        .unwrap_or_default();
                    c.insert("devices", map_devices(&inner, f));
                    Value::Obj(c)
                })
                .collect();
            let mut o = n.as_obj().cloned().unwrap_or_default();
            if n.get("kind") == Some(&s("drumRack")) {
                let k = n
                    .get("chains")
                    .and_then(Value::as_arr)
                    .map_or(0, |a| a.len());
                o.insert("chains", chains[..k].to_vec());
                o.insert("returns", chains[k..].to_vec());
            } else {
                o.insert("chains", chains);
            }
            Value::Obj(o)
        })
        .collect()
}

fn any_sidechain_list(list: &[Value]) -> bool {
    list.iter().any(|d| {
        matches!(
            d.get("sidechain").and_then(|x| x.get("from")),
            Some(Value::Arr(_))
        ) || (is_rack(d)
            && sub_chains(d).into_iter().any(|c| {
                c.get("devices")
                    .and_then(Value::as_arr)
                    .is_some_and(|l| any_sidechain_list(l))
            }))
    })
}

/// Whether a sidechain in the chain (racks' chains too) hears a lane `to` renumbers or takes
/// away (any_sidechain_list, for those that would change).
fn sidechains_move(list: &[Value], to: &dyn Fn(f64) -> Option<f64>) -> bool {
    list.iter().any(|d| {
        matches!(
            d.get("sidechain").and_then(|x| x.get("from")),
            Some(Value::Arr(a)) if move_list(a, to) != *a
        ) || (is_rack(d)
            && sub_chains(d).into_iter().any(|c| {
                c.get("devices")
                    .and_then(Value::as_arr)
                    .is_some_and(|l| sidechains_move(l, to))
            }))
    })
}

/// A track's (a return's, the master's) routes renumbered (lite.js remapLanes' `routes`): the
/// fields that change, each already on the track (so writing them keeps its key order).
fn route_changes(t: &Obj, to: &dyn Fn(f64) -> Option<f64>) -> Vec<(&'static str, Value)> {
    let mut n: Vec<(&'static str, Value)> = Vec::new();
    if t.has("output") {
        let o = move_or_null(t.get("output"), to);
        if Some(&o) != t.get("output") {
            n.push(("output", o));
        }
    }
    if truthy(t.get("sidechain")) {
        let was = t
            .get("sidechain")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        let mut sc = was.clone();
        sc.insert("comp", move_or_null(was.get("comp"), to));
        sc.insert("gate", move_or_null(was.get("gate"), to));
        for k in ["compAlso", "gateAlso"] {
            if let Some(Value::Arr(a)) = was.get(k) {
                sc.insert(k, move_list(a, to));
            }
        }
        if sc.keys().any(|k| sc.get(k) != was.get(k)) {
            n.push(("sidechain", Value::Obj(sc)));
        }
    }
    if let Some(Value::Num(f)) = t.get("input").and_then(|i| i.get("from")) {
        if is_int(*f) {
            let from = move_or_null(Some(&Value::Num(*f)), to);
            if from != Value::Num(*f) {
                let mut i = t
                    .get("input")
                    .and_then(Value::as_obj)
                    .cloned()
                    .unwrap_or_default();
                i.insert("from", from);
                n.push(("input", Value::Obj(i)));
            }
        }
    }
    for k in ["midiFrom", "midiTo"] {
        if t.has(k) {
            let m = move_or_null(t.get(k), to);
            if Some(&m) != t.get(k) {
                n.push((k, m));
            }
        }
    }
    if let Some(Value::Arr(list)) = t.get("devices") {
        // (Unchanged unless a sidechain moves, or a rack is there to be made whole.)
        if any_sidechain_list(list) && (list.iter().any(is_rack) || sidechains_move(list, to)) {
            let f = |d: &Value| -> Value {
                match d.get("sidechain").and_then(|x| x.get("from")) {
                    Some(Value::Arr(from)) => {
                        let mut o = d.as_obj().cloned().unwrap_or_default();
                        let mut sc = d
                            .get("sidechain")
                            .and_then(Value::as_obj)
                            .cloned()
                            .unwrap_or_default();
                        sc.insert("from", move_list(from, to));
                        o.insert("sidechain", sc);
                        Value::Obj(o)
                    }
                    _ => d.clone(),
                }
            };
            n.push(("devices", Value::Arr(map_devices(list, &f))));
        }
    }
    n
}

/// A track's (a return's, the master's) routes renumbered, whole.
fn routes(t: &Obj, to: &dyn Fn(f64) -> Option<f64>) -> Obj {
    let mut n = t.clone();
    for (k, v) in route_changes(t, to) {
        n.insert(k, v);
    }
    n
}

/// The tracks renumbered field by field (`to` as remap's), when that keeps them in their order:
/// for each saved track, the fields to write (its routes, then its lane). None when a track goes,
/// has no whole lane or isn't an object, or the order changes (remap then rebuilds the list).
fn track_writes(
    ts: Option<&Value>,
    to: &dyn Fn(f64) -> Option<f64>,
) -> Option<Vec<Vec<(&'static str, Value)>>> {
    let ts = ts?.as_arr()?;
    let mut last = f64::NEG_INFINITY;
    let mut out = Vec::with_capacity(ts.len());
    for t in ts {
        let o = t.as_obj()?;
        let l = match o.get("lane") {
            Some(Value::Num(l)) if is_int(*l) => *l,
            _ => return None,
        };
        let n = match move_lane(Some(&Value::Num(l)), to)? {
            Value::Num(n) => n,
            _ => return None,
        };
        if n < last {
            return None;
        }
        last = n;
        let mut w = route_changes(o, to);
        if n != l {
            w.push(("lane", Value::Num(n)));
        }
        out.push(w);
    }
    Some(out)
}

/// lite.js remapLanes: renumbers the tracks (`to`: each old lane's new one, None for a track
/// taken away, whose clips and slots are gone already) and everything that names a lane: clips,
/// MIDI clips, track settings, routes (on tracks, returns and the master), MIDI mappings and
/// Session slots. Returns the renumbering (relane_of).
fn remap(tx: &mut Tx, to: &dyn Fn(f64) -> Option<f64>, now: f64) -> Result<Value, Error> {
    let relane = relane_of(track_count(tx.song()), to);
    let rid = tx.song().room_id();
    let moved: Vec<(Value, Value)> = tx
        .song()
        .items()
        .iter()
        .filter(|i| i.get("room") == Some(&rid))
        .filter_map(|i| match i.get("lane") {
            Some(Value::Num(l)) if is_int(*l) => match move_lane(Some(&Value::Num(*l)), to) {
                Some(n) if !n.is_null() && n != Value::Num(*l) => {
                    Some((i.get("id").cloned().unwrap_or_default(), n))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    for (id, l) in moved {
        update_item(tx, &id, &obj![("lane", l)], &[], now)?;
    }
    // MIDI clips: just the lane of each that moves (a field written in place, so the page's
    // copy hears a number, not the clip).
    let midi: Vec<(usize, Value)> = match tx.song().room().get("midi") {
        Some(Value::Arr(ms)) => ms
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Value::Obj(_)))
            .filter_map(|(i, c)| match move_lane(c.get("lane"), to) {
                Some(l) if !l.is_null() && Some(&l) != c.get("lane") => Some((i, l)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    for (i, l) in midi {
        tx.put(
            Root::Room,
            &[Seg::Key("midi".into()), Seg::Idx(i)],
            "lane",
            l,
        )?;
    }
    // The tracks: where they keep their order (every renumbering but a move or a deletion),
    // only the fields that change are written, each in its place; otherwise the list is
    // rebuilt and sorted (lite.js remapLanes).
    match track_writes(tx.song().room().get("tracks"), to) {
        Some(writes) => {
            for (i, fields) in writes.into_iter().enumerate() {
                for (k, v) in fields {
                    tx.put(Root::Room, &[Seg::Key("tracks".into()), Seg::Idx(i)], k, v)?;
                }
            }
        }
        None => {
            let mut tracks: Vec<Value> = Vec::new();
            if let Some(Value::Arr(ts)) = tx.song().room().get("tracks") {
                for t in ts {
                    let lane = match t.get("lane") {
                        Some(Value::Num(l)) if is_int(*l) => move_lane(Some(&Value::Num(*l)), to),
                        v => v.cloned(),
                    };
                    let Some(lane) = lane.filter(|l| !l.is_null()) else {
                        continue;
                    };
                    let mut r = routes(t.as_obj().unwrap_or(&Obj::new()), to);
                    r.insert("lane", lane);
                    tracks.push(Value::Obj(r));
                }
            }
            sort_by_lane(&mut tracks);
            put_tracks(tx, tracks)?;
        }
    }
    // The rest that names a lane (small: returns, the master, MIDI mappings, Session slots).
    let room = {
        let r = tx.song().room();
        let mut o = Obj::new();
        for k in ["returns", "master", "midiMap", "session"] {
            if let Some(v) = r.get(k) {
                o.insert(k, v.clone());
            }
        }
        Value::Obj(o)
    };
    if let Some(Value::Arr(rs)) = room.get("returns") {
        let next: Vec<Value> = rs
            .iter()
            .map(|r| match r {
                Value::Obj(o) => Value::Obj(routes(o, to)),
                _ => r.clone(),
            })
            .collect();
        put_list(tx, "returns", rs, next)?;
    }
    if let Some(Value::Obj(m)) = room.get("master") {
        if matches!(m.get("devices"), Some(Value::Arr(_))) {
            tx.room_put("master", routes(m, to))?;
        }
    }
    tx.touch(now)?;
    if let Some(Value::Arr(maps)) = room.get("midiMap") {
        let next: Vec<Value> = maps
            .iter()
            .filter_map(|m| {
                let Some(Value::Str(t)) = m.get("target") else {
                    return Some(m.clone());
                };
                let p: Vec<&str> = t.split(':').collect();
                if p.len() < 3 || !(p[0] == "track" || p[0] == "slot") {
                    return Some(m.clone());
                }
                let l = str_to_number(p[1]);
                if !(is_int(l) && (0.0..MAX_TRACKS).contains(&l)) {
                    return Some(m.clone());
                }
                let n = to(l)?;
                if !(0.0..MAX_TRACKS).contains(&n) {
                    return None;
                }
                let mut o = m.as_obj().cloned().unwrap_or_default();
                o.insert("target", format!("{}:{}:{}", p[0], n, p[2..].join(":")));
                Some(Value::Obj(o))
            })
            .collect();
        put_list(tx, "midiMap", maps, next)?;
        tx.touch(now)?;
    }
    if let Some(Value::Obj(slots)) = room.get("session").and_then(|x| x.get("slots")) {
        let mut next = Obj::new();
        for (k, row) in slots.iter() {
            let l = str_to_number(k);
            let n = if is_return_lane(Some(&Value::Num(l))) {
                Some(l)
            } else if is_int(l) && (0.0..RETURN_LANE).contains(&l) {
                to(l)
            } else {
                Some(l)
            };
            if let Some(n) = n.filter(|n| {
                is_int(*n)
                    && ((*n >= 0.0 && *n < MAX_TRACKS) || is_return_lane(Some(&Value::Num(*n))))
            }) {
                next.insert(crate::json::num_to_string(n), row.clone());
            }
        }
        let mut ses = room
            .get("session")
            .and_then(Value::as_obj)
            .cloned()
            .unwrap_or_default();
        ses.insert("slots", next);
        tx.room_put("session", ses)?;
        tx.touch(now)?;
    }
    Ok(relane)
}

/// A room list field made `next` (from `was`), entry by entry when it keeps its length.
fn put_list(tx: &mut Tx, key: &str, was: &[Value], next: Vec<Value>) -> Result<(), Error> {
    if was.len() != next.len() {
        return tx.room_put(key, next);
    }
    for (i, v) in next.into_iter().enumerate() {
        if was[i] != v {
            tx.arr_set(Root::Room, &[Seg::Key(key.into())], i, v)?;
        }
    }
    Ok(())
}

/// lite.js shiftLanes: every lane at or past `at` moved by `by` (-1: the lane before `at` gone).
fn shift(tx: &mut Tx, at: f64, by: f64, now: f64) -> Result<Value, Error> {
    let gone = (by < 0.0).then_some(at + by);
    remap(
        tx,
        &move |l| {
            if Some(l) == gone {
                None
            } else if l >= at {
                Some(l + by)
            } else {
                Some(l)
            }
        },
        now,
    )
}

/// keep_looks' writes when every one of `lanes` has a saved track that is an object: (entry,
/// field, value). None otherwise (keep_looks then adds the entries and sorts).
fn look_writes(
    list: Option<&Vec<Value>>,
    lanes: &[usize],
) -> Option<Vec<(usize, &'static str, Value)>> {
    let list = list?;
    let mut at: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (i, t) in list.iter().enumerate() {
        if let Some(Value::Num(l)) = t.get("lane") {
            if is_int(*l) && *l >= 0.0 {
                at.insert(*l as usize, i);
            }
        }
    }
    let mut out = Vec::new();
    for &l in lanes {
        let i = *at.get(&l)?;
        let t = list[i].as_obj()?;
        if !matches!(t.get("name"), Some(Value::Str(n)) if !js_trim(n).is_empty()) {
            out.push((i, "name", Value::from(format!("Track {}", l + 1))));
        }
        if !truthy(t.get("color")) {
            out.push((
                i,
                "color",
                Value::from(TRACK_COLORS[l % TRACK_COLORS.len()]),
            ));
        }
    }
    Some(out)
}

/// lite.js keepLooks: a name or colour that came from the lane number (Track 3, the third
/// colour) written down for each of `lanes` before they move.
fn keep_looks(tx: &mut Tx, lanes: &[usize], now: f64) -> Result<(), Error> {
    // Each of them saved already (as songs have them): just the name and colour written, in
    // place, on the entries that need them.
    if let Some(writes) = look_writes(saved_list(tx), lanes) {
        let changed = !writes.is_empty();
        for (i, k, v) in writes {
            tx.put(Root::Room, &[Seg::Key("tracks".into()), Seg::Idx(i)], k, v)?;
        }
        if changed {
            tx.touch(now)?;
        }
        return Ok(());
    }
    let mut list: Vec<Value> = saved_list(tx).cloned().unwrap_or_default();
    let mut at: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for (i, t) in list.iter().enumerate() {
        if let Some(Value::Num(l)) = t.get("lane") {
            if is_int(*l) && *l >= 0.0 {
                at.insert(*l as usize, i);
            }
        }
    }
    let mut changed = false;
    for &l in lanes {
        let i = at.get(&l).copied();
        let t = match i {
            Some(i) => list[i].as_obj().cloned().unwrap_or_default(),
            None => obj![("lane", l as f64)],
        };
        let named = matches!(t.get("name"), Some(Value::Str(n)) if !js_trim(n).is_empty());
        let coloured = truthy(t.get("color"));
        if named && coloured {
            continue;
        }
        let mut kept = t;
        if !named {
            kept.insert("name", format!("Track {}", l + 1));
        }
        if !coloured {
            kept.insert("color", TRACK_COLORS[l % TRACK_COLORS.len()]);
        }
        match i {
            Some(i) => list[i] = Value::Obj(kept),
            None => list.push(Value::Obj(kept)),
        }
        changed = true;
    }
    if changed {
        sort_by_lane(&mut list);
        put_tracks(tx, list)?;
        tx.touch(now)?;
    }
    Ok(())
}

/// What a lane-moving command returns: its answer and the renumberings it made (in order).
fn answer(v: Value, relanes: Vec<Value>) -> Value {
    Value::Obj(obj![("value", v), ("relanes", relanes)])
}

fn lane_arg(v: Option<&Value>) -> Option<usize> {
    lane_or_null(v)
}
fn lanes_arg(v: Option<&Value>) -> Vec<f64> {
    v.and_then(Value::as_arr)
        .map(|a| a.iter().map(|x| to_number(Some(x))).collect())
        .unwrap_or_default()
}

/// lite.js insertTrack (Ctrl+T): a track at `lane` (the end if not given), the ones from there
/// moving down; it joins the group the track above it is in, or `group` (a lane, or null for
/// none) when given. `midi`: named MIDI (the page then gives it the synth). Its lane, or null at
/// MAX_TRACKS.
pub fn insert_track(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let count = track_count(tx.song());
    if count as f64 >= MAX_TRACKS {
        return Ok(answer(Value::Null, Vec::new()));
    }
    let at = clamp(
        crate::js::round(finite(c.get("lane"), count as f64)),
        0.0,
        count as f64,
    ) as usize;
    let lanes = Lanes::of_song(tx.song());
    let group = match c.get("group") {
        Some(g) => lane_or_null(Some(g)).filter(|g| lanes.t.get(*g).is_some_and(|t| t.group)),
        None => lanes.group_above(at),
    };
    keep_looks(tx, &(at..count).collect::<Vec<_>>(), now)?;
    let relane = shift(tx, at as f64, 1.0, now)?;
    let name = match c.get("name") {
        n if truthy(n) => n.cloned().unwrap_or_default(),
        _ => s(if truthy(c.get("midi")) {
            "MIDI"
        } else {
            "Audio"
        }),
    };
    let mut fresh = obj![("name", name)];
    if let Some(g) = group {
        fresh.insert("output", if g >= at { g + 1 } else { g } as f64);
    }
    set_track(tx, at, &fresh, now)?;
    // A MIDI track plays the synth (lite.js setInstrument; the device commands' own).
    if truthy(c.get("midi")) {
        crate::devices::set_instrument(tx, at as f64, "synth", now)?;
    }
    Ok(answer(Value::Num(at as f64), vec![relane]))
}

/// lite.js insertTracks: room for `count` new tracks just below `lane`, each going where that
/// track goes (into it, for a group). The first new lane, or null.
pub fn insert_tracks(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let before = Lanes::of_song(tx.song());
    let count = finite(c.get("count"), 1.0);
    let Some(lane) = lane_arg(c.get("lane")).filter(|l| *l < before.len()) else {
        return Ok(answer(Value::Null, Vec::new()));
    };
    if count < 1.0 || before.len() as f64 + count > MAX_TRACKS || !is_int(count) {
        return Ok(answer(Value::Null, Vec::new()));
    }
    let count = count as usize;
    let at = lane + 1;
    let relane = shift(tx, at as f64, count as f64, now)?;
    let src = Lanes::of_song(tx.song()).t[lane].clone();
    let output = if src.group { Some(lane) } else { src.output };
    for l in at..at + count {
        // (Only when an entry is on that lane: rewriting the whole list for nothing cost a
        // 500-track song a full copy per new track: M30 songimport.)
        let here = Value::Num(l as f64);
        if saved_list(tx).is_none_or(|a| a.iter().any(|t| t.get("lane") == Some(&here))) {
            let list: Vec<Value> = saved_list(tx)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .filter(|t| t.get("lane") != Some(&here))
                .collect();
            tx.room_put("tracks", list)?;
        }
        tx.touch(now)?;
        if let Some(o) = output {
            set_track(tx, l, &obj![("output", o as f64)], now)?;
        }
    }
    Ok(answer(Value::Num(at as f64), vec![relane]))
}

/// lite.js deleteTracks: tracks (a group with its tracks) taken away; their recordings go to the
/// bin, their MIDI clips and slots go, the rest close up; tracks that played into a deleted
/// group play where it played. How many went.
pub fn delete_tracks(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let tracks = Lanes::of_song(tx.song());
    let picked = tracks.with_members(&lanes_arg(c.get("lanes")));
    if picked.is_empty() {
        return Ok(answer(Value::Num(0.0), Vec::new()));
    }
    let n = tracks.len();
    let mut gone = vec![false; n];
    for &l in &picked {
        gone[l] = true;
    }
    let is_gone = |v: Option<&Value>| matches!(v, Some(Value::Num(l)) if is_int(*l) && *l >= 0.0 && (*l as usize) < n && gone[*l as usize]);
    let out_of = |l: usize| {
        let mut g = Some(l);
        while let Some(x) = g.filter(|x| gone[*x]) {
            g = tracks.t[x].output;
        }
        g
    };
    for (lane, t) in tracks.t.iter().enumerate() {
        if let Some(o) = t.output.filter(|o| !gone[lane] && gone[*o]) {
            set_track(tx, lane, &obj![("output", lane_value(out_of(o)))], now)?;
        }
    }
    let rid = tx.song().room_id();
    let clips: Vec<Value> = tx
        .song()
        .items()
        .iter()
        .filter(|i| {
            i.get("room") == Some(&rid)
                && i.get("kind") == Some(&s("memo"))
                && i.get("at").is_some_and(|a| !a.is_null())
                && {
                    let l = i.get("lane");
                    is_gone(Some(&if truthy(l) {
                        l.cloned().unwrap_or_default()
                    } else {
                        Value::Num(0.0)
                    }))
                }
        })
        .map(|i| i.get("id").cloned().unwrap_or_default())
        .collect();
    for id in clips {
        lite::remove_clip(tx, &id, now)?;
    }
    let room = tx.song().room().clone();
    if let Some(Value::Arr(ms)) = room.get("midi") {
        let keep: Vec<Value> = ms
            .iter()
            .filter(|c| !is_gone(c.get("lane")))
            .cloned()
            .collect();
        tx.room_put("midi", keep)?;
        tx.touch(now)?;
    }
    if let Some(Value::Obj(slots)) = room.get("session").and_then(|x| x.get("slots")) {
        if truthy(Some(&Value::Obj(slots.clone()))) {
            let next: Obj = slots
                .iter()
                .filter(|(k, _)| !is_gone(Some(&Value::Num(str_to_number(k)))))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let mut ses = room
                .get("session")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            ses.insert("slots", next);
            tx.room_put("session", ses)?;
            tx.touch(now)?;
        }
    }
    let list: Vec<Value> = saved_list(tx)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !is_gone(t.get("lane")))
        .collect();
    tx.room_put("tracks", list)?;
    tx.touch(now)?;
    let keep: Vec<usize> = (0..n).filter(|l| !gone[*l]).collect();
    let mut where_ = vec![None; n];
    for (i, &l) in keep.iter().enumerate() {
        where_[l] = Some(i);
    }
    keep_looks(
        tx,
        &keep
            .iter()
            .copied()
            .filter(|l| where_[*l] != Some(*l))
            .collect::<Vec<_>>(),
        now,
    )?;
    let relane = remap(
        tx,
        &move |l| {
            let i = l as usize;
            if l < n as f64 {
                if gone[i] {
                    None
                } else {
                    where_[i].map(|x| x as f64)
                }
            } else {
                Some(l)
            }
        },
        now,
    )?;
    Ok(answer(Value::Num(picked.len() as f64), vec![relane]))
}

/// lite.js moveTracks: tracks (with their groups' tracks) moved to just before the track now at
/// `to` (past the last: the end), keeping their order; each moved track whose group didn't come
/// along joins the group it lands in (or none). Their new lanes, or null if nothing moved.
pub fn move_tracks(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let tracks = Lanes::of_song(tx.song());
    let picked = tracks.with_members(&lanes_arg(c.get("lanes")));
    if picked.is_empty() {
        return Ok(answer(Value::Null, Vec::new()));
    }
    let to = to_number(c.get("to"));
    let n = tracks.len();
    let rest: Vec<usize> = (0..n).filter(|l| !picked.contains(l)).collect();
    let before = rest.iter().filter(|l| (**l as f64) < to).count();
    let order: Vec<usize> = rest[..before]
        .iter()
        .chain(picked.iter())
        .chain(rest[before..].iter())
        .copied()
        .collect();
    if order.iter().enumerate().all(|(i, l)| i == *l) {
        return Ok(answer(Value::Null, Vec::new()));
    }
    let mut where_ = vec![0usize; n];
    for (i, &l) in order.iter().enumerate() {
        where_[l] = i;
    }
    keep_looks(
        tx,
        &order
            .iter()
            .enumerate()
            .filter(|(i, l)| *i != **l)
            .map(|(_, l)| *l)
            .collect::<Vec<_>>(),
        now,
    )?;
    let w = where_.clone();
    let relane = remap(
        tx,
        &move |l| {
            Some(if l < n as f64 {
                w[l as usize] as f64
            } else {
                l
            })
        },
        now,
    )?;
    let now_t = Lanes::of_song(tx.song());
    let into = now_t.group_above(before);
    for &l in &picked {
        let lane = where_[l];
        let out = now_t.t[lane].output;
        if out.is_some_and(|o| picked.contains(&order[o])) {
            continue;
        }
        if out != into {
            set_track(tx, lane, &obj![("output", lane_value(into))], now)?;
        }
    }
    let lanes: Vec<Value> = picked
        .iter()
        .map(|l| Value::Num(where_[*l] as f64))
        .collect();
    Ok(answer(Value::Arr(lanes), vec![relane]))
}

/// lite.js groupTracks (Ctrl+G): the tracks put into a new group track made just above the first
/// of them. The group's lane, or null.
pub fn group_tracks(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let before = Lanes::of_song(tx.song());
    let n = before.len();
    let mut picked: Vec<usize> = lanes_arg(c.get("lanes"))
        .into_iter()
        .filter(|l| is_int(*l) && *l >= 0.0 && (*l as usize) < n)
        .map(|l| l as usize)
        .collect();
    picked.sort_unstable();
    picked.dedup();
    if picked.is_empty() || n as f64 >= MAX_TRACKS {
        return Ok(answer(Value::Null, Vec::new()));
    }
    let at = picked[0];
    let outs: Vec<Option<usize>> = picked.iter().map(|l| before.t[*l].output).collect();
    let parent = if outs.iter().all(|o| *o == outs[0]) {
        outs[0]
    } else {
        None
    };
    let saved = lite::saved_tracks(tx.song().room());
    let color = norm(
        "color",
        saved
            .get(&at)
            .and_then(|t| t.as_obj())
            .unwrap_or(&Obj::new()),
        at,
    );
    keep_looks(tx, &(at..n).collect::<Vec<_>>(), now)?;
    let relane = shift(tx, at as f64, 1.0, now)?;
    let name = c.get("name").cloned().unwrap_or_else(|| s("Group"));
    let output = lane_value(parent.map(|p| if p >= at { p + 1 } else { p }));
    set_track(
        tx,
        at,
        &obj![
            ("name", name),
            ("color", color),
            ("group", true),
            ("output", output)
        ],
        now,
    )?;
    for l in picked {
        set_track(tx, l + 1, &obj![("output", at as f64)], now)?;
    }
    Ok(answer(Value::Num(at as f64), vec![relane]))
}

/// lite.js ungroup (Ctrl+Shift+G): a group track taken away, its tracks going where it went.
/// Whether it was a group.
pub fn ungroup(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let tracks = Lanes::of_song(tx.song());
    let Some(lane) = lane_arg(c.get("lane")).filter(|l| tracks.t.get(*l).is_some_and(|t| t.group))
    else {
        return Ok(answer(Value::Bool(false), Vec::new()));
    };
    let up = tracks.t[lane].output;
    for (l, t) in tracks.t.iter().enumerate() {
        if t.output == Some(lane) {
            set_track(tx, l, &obj![("output", lane_value(up))], now)?;
        }
    }
    for (l, t) in tracks.t.iter().enumerate() {
        if t.input == lane as i64 {
            set_track(tx, l, &obj![("input", obj![("from", Value::Null)])], now)?;
        }
    }
    // Sidechains that listen to it let it go (the renumbering below would too; this keeps a
    // compressor's other sources in order, as the page's setTrack does).
    for (l, t) in tracks.t.iter().enumerate() {
        if t.holders.iter().any(|h| h.from.contains(&lane)) || t.extra.contains(&lane) {
            drop_sidechain(tx, l, lane, now)?;
        }
    }
    let list: Vec<Value> = saved_list(tx)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.get("lane") != Some(&Value::Num(lane as f64)))
        .collect();
    tx.room_put("tracks", list)?;
    tx.touch(now)?;
    let relane = shift(tx, lane as f64 + 1.0, -1.0, now)?;
    Ok(answer(Value::Bool(true), vec![relane]))
}

/// A track's sidechains no longer hearing `gone`: every device's, and the track-level field (the
/// first compressor's and gate's, when it has them).
fn drop_sidechain(tx: &mut Tx, lane: usize, gone: usize, now: f64) -> Result<(), Error> {
    let Some(i) = saved_list(tx).and_then(|l| {
        l.iter()
            .position(|t| t.get("lane") == Some(&Value::Num(lane as f64)))
    }) else {
        return Ok(());
    };
    let mut t = saved_list(tx).unwrap()[i]
        .as_obj()
        .cloned()
        .unwrap_or_default();
    let g = Value::Num(gone as f64);
    let not_gone = |l: f64| -> Option<f64> { (l != gone as f64).then_some(l) };
    if let Some(Value::Arr(list)) = t.get("devices").cloned() {
        let f = |d: &Value| -> Value {
            match d.get("sidechain").and_then(|x| x.get("from")) {
                Some(Value::Arr(from)) if from.contains(&g) => {
                    let mut o = d.as_obj().cloned().unwrap_or_default();
                    let mut sc = d
                        .get("sidechain")
                        .and_then(Value::as_obj)
                        .cloned()
                        .unwrap_or_default();
                    sc.insert("from", move_list(from, &not_gone));
                    o.insert("sidechain", sc);
                    Value::Obj(o)
                }
                _ => d.clone(),
            }
        };
        let list = map_devices(&list, &f);
        t.insert("devices", list);
    }
    if let Some(Value::Obj(mut sc)) = t.get("sidechain").cloned() {
        for k in ["comp", "gate"] {
            let dev = t
                .get("devices")
                .and_then(Value::as_arr)
                .and_then(|l| l.iter().find(|d| d.get("kind") == Some(&s(k))))
                .and_then(|d| d.get("sidechain"))
                .cloned();
            if let Some(d) = dev.filter(|d| truthy(Some(d))) {
                let from = d
                    .get("from")
                    .and_then(Value::as_arr)
                    .cloned()
                    .unwrap_or_default();
                sc.insert(k, from.first().cloned().unwrap_or(Value::Null));
                sc.insert(
                    format!("{k}Also"),
                    from.get(1..).map(|x| x.to_vec()).unwrap_or_default(),
                );
                sc.insert(format!("{k}Pre"), Value::Bool(truthy(d.get("pre"))));
            } else {
                if sc.get(k) == Some(&g) {
                    sc.insert(k, Value::Null);
                }
                let also = format!("{k}Also");
                if let Some(Value::Arr(a)) = sc.get(&also).cloned() {
                    sc.insert(also, a.into_iter().filter(|x| *x != g).collect::<Vec<_>>());
                }
            }
        }
        t.insert("sidechain", sc);
    }
    let stored = Value::Obj(stored_of(&t, lane));
    tx.arr_set(Root::Room, &tracks_path(), i, stored)?;
    tx.touch(now)
}

/// Runs a track command; None if `name` isn't one.
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Option<Result<Value, Error>> {
    Some(match name {
        "setTrack" => (|| {
            let Some(lane) = lane_arg(c.get("lane")) else {
                return err("setTrack: a track's lane (returns and the master: the page's setReturn, setMaster)");
            };
            let changes = c
                .get("changes")
                .and_then(Value::as_obj)
                .cloned()
                .unwrap_or_default();
            if let Some(k) = changes.keys().find(|k| !MIXER_KEYS.contains(&k.as_str())) {
                return err(format!(
                    "setTrack takes the mixer and routing fields, not {k:?}"
                ));
            }
            set_track(tx, lane, &changes, now)
        })(),
        "insertTrack" => insert_track(tx, c, now),
        "insertTracks" => insert_tracks(tx, c, now),
        "deleteTracks" => delete_tracks(tx, c, now),
        "moveTracks" => move_tracks(tx, c, now),
        "groupTracks" => group_tracks(tx, c, now),
        "ungroup" => ungroup(tx, c, now),
        _ => return None,
    })
}

/// A saved track's field `k` as setTrack stores it (the mixer's and the routes' made valid), or
/// None where a new track has the same (setTrack leaves it out). Other fields as saved.
pub fn stored_field(k: &str, saved: &Obj, lane: usize) -> Option<Value> {
    if !is_norm_key(k) {
        return saved.get(k).cloned();
    }
    let v = norm(k, saved, lane);
    (v != norm(k, &Obj::new(), lane)).then_some(v)
}

/// A saved track's (`saved`: its entry in `room.tracks`, none for a new track) mixer or routing
/// field `k` (one of [`MIXER_KEYS`], or `group`) as lite.js tracksOf reads it: what a client that
/// plays the song (ripple-bridge's engine sync) reads, without a transaction.
pub fn field_of(saved: Option<&Value>, lane: usize, k: &str) -> Value {
    match saved.and_then(Value::as_obj) {
        Some(o) => norm(k, o, lane),
        None => norm(k, &Obj::new(), lane),
    }
}

/// The same as [`field_of`], under the name the native UI's track list uses.
pub fn track_field(saved: Option<&Value>, lane: usize, k: &str) -> Value {
    field_of(saved, lane, k)
}

/// Track `lane`'s mixer or routing field `k` (one of [`MIXER_KEYS`]) as lite.js tracksOf reads
/// it from the saved track (M30 songimport: what a bounce copies to its new track).
pub fn mixer_field(tx: &Tx, lane: usize, k: &str) -> Value {
    let here = Value::Num(lane as f64);
    let saved = saved_list(tx)
        .and_then(|l| l.iter().find(|t| t.get("lane") == Some(&here)))
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    norm(k, &saved, lane)
}
