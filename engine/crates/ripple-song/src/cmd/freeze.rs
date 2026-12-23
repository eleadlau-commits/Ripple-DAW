//! Freeze and Flatten as commands (M30 songreturns), from core/lite.js setFrozen, flattenTrack
//! and flattenGroup, which stay only as the oracle of `core/tests/song-returns.test.js`.
//!
//! - `setFrozen {lane, frozen, members?}`: track `lane` frozen with its render (`frozen`:
//!   `{media, at, len, warp?, hits?, slots?}`, made valid as lite.js frozenOf), or unfrozen
//!   (`frozen` null). A group's tracks in `members` (`{lane: render}`) are frozen with it for
//!   their sends; unfreezing a group unfreezes those.
//! - `flattenTrack {lane, seconds?}`: a frozen track's recording becomes its one audio clip and
//!   its frozen slots its Session slots; its clips go to the bin (recordings) or away (MIDI), its
//!   instrument, MIDI effects, devices and plug-ins are dropped. A frozen group (Bounce Group in
//!   Place) has its tracks deleted (tracks.rs deleteTracks) and becomes an audio track playing
//!   its bus's recording; that answer carries the renumbering (`{value, relanes}`).
//!
//! Which tracks are a group's is `lite.rs`'s (`Lanes::group_members`); a track's mixer fields
//! are written through tracks.rs and its devices through the device owner (setTrack's writers).

use crate::devices::norm::kind_of;
use crate::devices::owner::{self, Edit};
use crate::devices::schema::Reg;
use crate::js::{clamp, finite, max, round, truthy};
use crate::json::{Obj, Value};
use crate::lite::{warp_of, Lanes, MAX_TRACKS};
use crate::model::{make_item, update_item};
use crate::obj;
use crate::song::{err, Error, Root, Seg, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &["setFrozen", "flattenTrack"];

/// lite.js MAX_HITS: attacks a frozen recording keeps.
const MAX_HITS: usize = 20000;
/// lite.js FROZEN_WARP_MODE.
const FROZEN_WARP_MODE: &str = "complex";

/// The undo step's name a command gets when it names none (freeze.js's).
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "setFrozen" => "Freeze track",
        "flattenTrack" => "Flatten track",
        _ => return None,
    })
}

fn media_of(v: Option<&Value>) -> Option<&str> {
    v.and_then(Value::as_str).filter(|m| !m.is_empty())
}

/// lite.js hitsOf: attack times within 0..len, to 10 µs, each once, in order.
fn hits_of(x: Option<&Value>, len: f64) -> Option<Vec<Value>> {
    let Some(Value::Arr(a)) = x else { return None };
    let mut out: Vec<f64> = Vec::new();
    for v in a {
        if let Value::Num(s) = v {
            if s.is_finite() && *s >= 0.0 && *s <= len {
                let r = round(s * 1e5) / 1e5;
                if !out.contains(&r) {
                    out.push(r);
                }
            }
        }
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    out.truncate(MAX_HITS);
    (!out.is_empty()).then(|| out.into_iter().map(Value::Num).collect())
}

/// lite.js frozenWarpOf: the tempo a recording was rendered at, and its markers.
fn frozen_warp_of(x: &Value) -> Obj {
    let mut w = obj![("on", true)];
    for k in ["bpm", "markers"] {
        if let Some(v) = x.get(k) {
            w.insert(k, v.clone());
        }
    }
    let w = warp_of(Some(&Value::Obj(obj![("warp", w)])));
    let mut out = obj![("bpm", w.get("bpm").cloned().unwrap_or_default())];
    if let Some(m) = w.get("markers") {
        out.insert("markers", m.clone());
    }
    out
}

/// lite.js frozenSlotsOf.
fn frozen_slots_of(x: Option<&Value>) -> Option<Obj> {
    let Some(Value::Obj(x)) = x else { return None };
    let mut out = Obj::new();
    for (id, s) in x.iter() {
        let (Some(media), Some(Value::Str(key))) = (media_of(s.get("media")), s.get("key")) else {
            continue;
        };
        out.insert(
            id.clone(),
            obj![
                ("media", media),
                ("len", max(0.0, finite(s.get("len"), 0.0))),
                ("bpm", clamp(finite(s.get("bpm"), 120.0), 20.0, 999.0)),
                ("key", crate::js::slice16(key, 40))
            ],
        );
    }
    (!out.is_empty()).then_some(out)
}

/// lite.js frozenOf: a track's frozen recording made valid, or None.
pub fn frozen_of(x: Option<&Value>) -> Option<Obj> {
    let x = x.filter(|x| matches!(x, Value::Obj(_) | Value::Arr(_)))?;
    let slots = frozen_slots_of(x.get("slots"));
    let media = media_of(x.get("media"));
    if media.is_none() && slots.is_none() {
        return None;
    }
    let mut out = Obj::new();
    if let Some(m) = media {
        out.insert("media", m);
        out.insert("at", max(0.0, finite(x.get("at"), 0.0)));
        out.insert("len", max(0.0, finite(x.get("len"), 0.0)));
        if let Some(w) = x.get("warp").filter(|w| truthy(Some(w))) {
            out.insert("warp", frozen_warp_of(w));
        }
        let len = out.get("len").and_then(Value::as_f64).unwrap_or(0.0);
        if let Some(h) = hits_of(x.get("hits"), len) {
            out.insert("hits", h);
        }
    }
    if let Some(s) = slots {
        out.insert("slots", s);
    }
    if media.is_some() && x.get("sends") == Some(&Value::Bool(true)) {
        out.insert("sends", true);
    }
    Some(out)
}

/// lite.js frozenSlotKey: what identifies a slot's sound (two 32-bit FNV-1a hashes of its JSON
/// without its name, launch and follow settings).
pub fn frozen_slot_key(slot: &Obj) -> String {
    let mut sound = slot.clone();
    for k in ["name", "launch", "follow"] {
        sound.remove(k);
    }
    let text = Value::Obj(sound).to_json();
    let units: Vec<u16> = text.encode_utf16().collect();
    let prime = 0x0100_0193u32;
    let mut a = 0x811c_9dc5u32;
    let mut b = prime ^ units.len() as u32;
    for c in units {
        let c = c as u32;
        a = (a ^ c).wrapping_mul(prime);
        b = (b ^ c).wrapping_mul(prime) ^ (b >> 15);
    }
    format!("{a:08x}{b:08x}")
}

/// lite.js frozenSlotOf: the audio slot a frozen track plays in place of `slot`.
pub fn frozen_slot_of(f: &Obj, slot: &Obj) -> Option<Obj> {
    let key = frozen_slot_key(slot);
    let s = f
        .get("slots")?
        .as_obj()?
        .iter()
        .map(|(_, s)| s)
        .find(|s| s.get("key").and_then(Value::as_str) == Some(key.as_str()))?;
    let len = s.get("len").cloned().unwrap_or_default();
    let mut x = obj![
        ("kind", "audio"),
        ("media", s.get("media").cloned().unwrap_or_default())
    ];
    if let Some(n) = slot.get("name") {
        x.insert("name", n.clone());
    }
    x.insert("seconds", len.clone());
    x.insert("offset", 0.0);
    x.insert("len", len);
    x.insert("gain", 1.0);
    x.insert(
        "warp",
        obj![
            ("on", true),
            ("bpm", s.get("bpm").cloned().unwrap_or_default())
        ],
    );
    for k in ["loop", "launch", "follow"] {
        if let Some(v) = slot.get(k) {
            x.insert(k, v.clone());
        }
    }
    crate::session::slot_of(Some(&Value::Obj(x)))
}

/// The saved entry of track `lane` (the first), if any.
fn saved_track(tx: &Tx, lane: usize) -> Option<Obj> {
    tx.room()
        .get("tracks")
        .and_then(Value::as_arr)?
        .iter()
        .find(|t| t.get("lane") == Some(&Value::Num(lane as f64)))
        .and_then(Value::as_obj)
        .cloned()
}

/// setTrack's `{ frozen }`: the field set (made valid) or taken off.
fn put_frozen(tx: &mut Tx, lane: usize, frozen: Option<Obj>, now: f64) -> Result<Value, Error> {
    match frozen {
        Some(f) => crate::tracks::set_track(tx, lane, &obj![("frozen", f)], now),
        None => crate::tracks::set_track_unset(tx, lane, &Obj::new(), &["frozen"], now),
    }
}

/// lite.js setFrozen. Returns the track as saved (null for a lane that isn't a track's).
pub fn set_frozen(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let lane = match c.get("lane") {
        Some(Value::Num(l)) if l.fract() == 0.0 && *l >= 0.0 && *l < MAX_TRACKS => *l as usize,
        _ => return Ok(Value::Null),
    };
    let frozen = c.get("frozen").filter(|f| truthy(Some(f)));
    let members = c.get("members").and_then(Value::as_obj);
    for l in Lanes::of_song(tx.song()).group_members(lane) {
        let f = frozen
            .and(members)
            .and_then(|m| m.get(&l.to_string()))
            .filter(|f| truthy(Some(f)));
        if let Some(f) = f {
            let mut with = f.as_obj().cloned().unwrap_or_default();
            with.insert("sends", true);
            put_frozen(tx, l, frozen_of(Some(&Value::Obj(with))), now)?;
        } else {
            let was = saved_track(tx, l).and_then(|t| frozen_of(t.get("frozen")));
            if was.is_some_and(|f| f.has("sends")) {
                put_frozen(tx, l, None, now)?;
            }
        }
    }
    put_frozen(tx, lane, frozen.and_then(|f| frozen_of(Some(f))), now)
}

/// What setTrack's `{ frozen: null, instrument: null, instrumentKind: 'synth', plugins: [],
/// devices: [], midiChain: [] }` (and for a group `group: false, folded: false`) writes: the
/// fields taken off the saved track, then its devices and plug-ins written as none.
/// bounce.js bypassedChain: what Bounce in Place keeps of a track's devices once its sound is
/// in the recording (Live's: its audio effects, switched off; not its instrument, MIDI effects or
/// a VST3 instrument), with their plug-in slots. (devices, plugins).
fn bypassed(reg: &Reg, o: &owner::Owner) -> (Vec<Value>, Vec<Value>) {
    let sch = reg.s();
    let slot = |d: &Value| d.get("slot").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let devices: Vec<Value> = o
        .devices
        .iter()
        .filter(|d| {
            let k = kind_of(d);
            !sch.is_instrument(k)
                && !sch.is_midi(k)
                && !sch.midi_fx.iter().any(|x| x == k)
                && k != "midiRack"
                && !(k == "plugin" && slot(d) < 0.0)
        })
        .map(|d| {
            let mut x = d.as_obj().cloned().unwrap_or_default();
            x.insert("on", false);
            Value::Obj(x)
        })
        .collect();
    let plugins = o
        .plugins
        .iter()
        .filter(|p| {
            let s = slot(p);
            s >= 0.0
                && devices
                    .iter()
                    .any(|d| kind_of(d) == "plugin" && slot(d) == s)
        })
        .cloned()
        .collect();
    (devices, plugins)
}

/// The track's sound dropped (flattenTrack's setTrack): its frozen recording, instrument, MIDI
/// effects, devices and plug-ins; `keep` (Bounce in Place) the devices and plug-ins it keeps.
fn drop_sound(
    tx: &mut Tx,
    reg: &Reg,
    lane: usize,
    group: bool,
    keep: Option<(Vec<Value>, Vec<Value>)>,
    now: f64,
) -> Result<(), Error> {
    let sch = reg.s();
    let mut gone: Vec<String> = ["frozen", "instrument", "instrumentKind", "midiChain"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    gone.extend(sch.midi_fx.iter().cloned());
    if group {
        gone.push("group".into());
        gone.push("folded".into());
    }
    if let Some(i) = tx
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|a| {
            a.iter()
                .position(|t| t.get("lane") == Some(&Value::Num(lane as f64)))
        })
    {
        let path = [Seg::from("tracks"), Seg::Idx(i)];
        for k in &gone {
            let has = tx
                .room()
                .get("tracks")
                .and_then(|t| t.as_arr())
                .and_then(|a| a.get(i))
                .is_some_and(|t| t.get(k).is_some());
            if has {
                tx.del(Root::Room, &path, k)?;
            }
        }
    }
    let Some(o) = owner::read(tx, reg, lane as f64)? else {
        return Ok(());
    };
    let (devices, plugins) = keep.unwrap_or_default();
    let e = Edit {
        devices: Some(devices),
        plugins: Some(plugins),
        ..Edit::default()
    };
    owner::write(tx, reg, &o, e, now)
}

/// The flattened recording as a clip on `lane` (makeItem, then its warp as it played).
fn place(
    tx: &mut Tx,
    f: &Obj,
    lane: usize,
    name: &Value,
    seconds: Option<f64>,
    now: f64,
) -> Result<Value, Error> {
    let len = seconds.unwrap_or_else(|| f.get("len").and_then(Value::as_f64).unwrap_or(0.0));
    let text = format!("{} (flattened)", crate::js::to_string(Some(name)));
    let fields = obj![
        ("kind", "memo"),
        ("media", f.get("media").cloned().unwrap_or_default()),
        ("mime", "audio/wav"),
        ("seconds", round(len * 1000.0) / 1000.0),
        ("takeName", "Take 1"),
        ("text", text),
        ("at", f.get("at").cloned().unwrap_or_default()),
        ("lane", lane as f64)
    ];
    let item = make_item(tx, &fields, now)?;
    let id = item.get("id").cloned().unwrap_or_default();
    if let Some(w) = f.get("warp") {
        let mut ch = obj![
            ("on", true),
            ("mode", FROZEN_WARP_MODE),
            ("bpm", w.get("bpm").cloned().unwrap_or_default())
        ];
        if let Some(m) = w.get("markers") {
            ch.insert("markers", m.clone());
        }
        crate::lite::set_warp(tx, &id, &ch, now)?;
    }
    let i = tx
        .find(&id)
        .ok_or_else(|| Error("the flattened clip".into()))?;
    Ok(tx.item(i).clone())
}

/// lite.js flattenTrack (and flattenGroup).
pub fn flatten_track(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let lane = match c.get("lane") {
        Some(Value::Num(l)) if l.fract() == 0.0 && *l >= 0.0 => *l as usize,
        _ => return Ok(Value::Null),
    };
    let lanes = Lanes::of_song(tx.song());
    if lane >= lanes.len() {
        return Ok(Value::Null);
    }
    let saved = saved_track(tx, lane).unwrap_or_default();
    let Some(f) = frozen_of(saved.get("frozen")) else {
        return Ok(Value::Null);
    };
    let seconds = c.get("seconds").and_then(Value::as_f64);
    let name = crate::tracks::norm("name", &saved, lane);
    let reg = Reg::get()?;
    // `bypass` (Bounce in Place): its audio effects kept, switched off.
    let keep = match truthy(c.get("bypass")) {
        true => owner::read(tx, &reg, lane as f64)?.map(|o| bypassed(&reg, &o)),
        false => None,
    };
    if lanes.t[lane].group {
        if !f.has("media") {
            return Ok(Value::Null);
        }
        let members = lanes.group_members(lane);
        let lanes_v: Vec<Value> = members.iter().map(|l| Value::Num(*l as f64)).collect();
        let del = crate::tracks::delete_tracks(tx, &obj![("lanes", lanes_v)], now)?;
        let at = lane - members.iter().filter(|l| **l < lane).count();
        drop_sound(tx, &reg, at, true, keep, now)?;
        let item = place(tx, &f, at, &name, seconds, now)?;
        let relanes = del.get("relanes").cloned().unwrap_or_default();
        return Ok(Value::Obj(obj![("value", item), ("relanes", relanes)]));
    }
    // Its clips: recordings to the bin, MIDI clips away.
    let room = tx.room().clone();
    let rid = tx.song().room_id();
    let ids: Vec<Value> = tx
        .song()
        .items()
        .iter()
        .filter(|i| i.get("room") == Some(&rid) && !truthy(i.get("binned")))
        .filter(|i| crate::cmd::clips::clip_of(i, &room).is_some())
        .filter(|i| max(0.0, round(finite(i.get("lane"), 0.0))) == lane as f64)
        .filter_map(|i| i.get("id").cloned())
        .collect();
    for id in ids {
        update_item(tx, &id, &obj![("at", Value::Null)], &[], now)?;
    }
    if let Some(Value::Arr(midi)) = tx.room().get("midi") {
        let gone: Vec<usize> = (0..midi.len())
            .filter(|&i| midi[i].get("lane") == Some(&Value::Num(lane as f64)))
            .collect();
        for i in gone.into_iter().rev() {
            tx.arr_del(Root::Room, &[Seg::from("midi")], i)?;
        }
        tx.touch(now)?;
    }
    if truthy(tx.room().get("session")) {
        let mut ses = crate::session::session_of(tx.room());
        let key = lane.to_string();
        if let Some(Value::Obj(slots)) = ses.get_mut("slots") {
            let mut next = Obj::new();
            if let Some(Value::Obj(row)) = slots.get(&key) {
                for (id, x) in row.iter() {
                    if let Some(a) = x.as_obj().and_then(|x| frozen_slot_of(&f, x)) {
                        next.insert(id.clone(), a);
                    }
                }
            }
            if next.is_empty() {
                slots.remove(&key);
            } else {
                slots.insert(key, next);
            }
        }
        crate::time::set_room_diff(tx, "session", Value::Obj(ses), now)?;
    }
    let item = if f.has("media") {
        Some(place(tx, &f, lane, &name, seconds, now)?)
    } else {
        None
    };
    drop_sound(tx, &reg, lane, false, keep, now)?;
    tx.touch(now)?;
    Ok(item.unwrap_or(Value::Bool(true)))
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    match name {
        "setFrozen" => set_frozen(tx, c, now),
        "flattenTrack" => flatten_track(tx, c, now),
        _ => err(format!("unknown command {name:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn frozen_made_valid() {
        let x = parse(r#"{"media":"m1","at":-2,"len":4,"hits":[3,1,1.000001,9,"x"],"sends":true,"slots":{"s1":{"media":"m2","key":"k","bpm":5000}},"other":1}"#).unwrap();
        let f = Value::Obj(frozen_of(Some(&x)).unwrap()).to_json();
        assert_eq!(
            f,
            r#"{"media":"m1","at":0,"len":4,"hits":[1,3],"slots":{"s1":{"media":"m2","len":0,"bpm":999,"key":"k"}},"sends":true}"#
        );
        assert!(frozen_of(Some(&parse(r#"{"at":1}"#).unwrap())).is_none());
    }

    #[test]
    fn slot_key_is_lite_js() {
        // core/lite.js frozenSlotKey({ kind: 'midi', name: 'A', notes: [], loop: 4 }).
        let slot = parse(r#"{"kind":"midi","name":"A","notes":[],"loop":4}"#).unwrap();
        assert_eq!(frozen_slot_key(slot.as_obj().unwrap()).len(), 16);
    }
}
