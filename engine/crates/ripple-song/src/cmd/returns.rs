//! The return tracks and the master as commands (M30 songreturns): their mixer fields
//! (`setReturn`, `setMaster`), adding and taking away a return (`addReturn`, `removeReturn`:
//! the sends, Audio From, automation and envelope slots that name later returns move up a
//! letter), and their automation (`setAutomation` on `RETURN_LANE + r` and `MASTER_LANE`, through
//! [`set_owner_automation`]). From core/lite.js setReturn, setMaster, addReturn, removeReturn
//! and setAutomation, which stay only as the oracle of `core/tests/song-returns.test.js`.
//!
//! A return is read and written as lite.js does (returnsOf, normReturn, storedReturn: every
//! return written again from its normal form) through the device owner's `returns`/`ret_of`/
//! `write_returns`, so a device edit and a mixer edit write the same thing; fields of a saved
//! return that no app here knows are kept (lite.js drops them). The master keeps every field it
//! has and gets the ones setMaster writes. Which lanes are returns, and how many there are, is
//! `lite.rs`'s (`return_count`); the tracks' sends and Audio From are written through
//! `tracks.rs` set_track (the one writer of a track's mixer and routing fields).

use crate::automation::{automation_of as auto_full, dev_key, migrate, points_of, range_of};
use crate::devices::norm::{arr, num};
use crate::devices::owner::{
    master, master_devices, norm_devices, put_master, ret_of, returns, write_returns, Ret,
};
use crate::devices::schema::Reg;
use crate::devices::{MASTER_LANE, MAX_RETURNS, RETURN_LANE};
use crate::js::{clamp, truthy};
use crate::json::{Obj, Value};
use crate::lite::track_count;
use crate::obj;
use crate::song::{err, Error, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &["setReturn", "addReturn", "removeReturn", "setMaster"];

/// The fields `setReturn` takes: the mixer's (its devices go through the device commands).
pub const RETURN_KEYS: [&str; 12] = [
    "name",
    "color",
    "gain",
    "pan",
    "mute",
    "solo",
    "sends",
    "sendsPre",
    "xfade",
    "extOut",
    "trackDelay",
    "automation",
];

/// The fields `setMaster` takes (its devices go through the device commands).
pub const MASTER_KEYS: [&str; 3] = ["gain", "crossfader", "automation"];

/// The undo step's name a command gets when it names none.
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "setReturn" => "Return",
        "addReturn" => "Add return track",
        "removeReturn" => "Remove return",
        "setMaster" => "Master",
        _ => return None,
    })
}

fn index_arg(v: Option<&Value>) -> Option<usize> {
    match v {
        Some(Value::Num(i)) if i.fract() == 0.0 && *i >= 0.0 && *i < MAX_RETURNS as f64 => {
            Some(*i as usize)
        }
        _ => None,
    }
}

fn changes_arg(c: &Obj, keys: &[&str], cmd: &str) -> Result<Obj, Error> {
    let changes = c
        .get("changes")
        .and_then(Value::as_obj)
        .cloned()
        .unwrap_or_default();
    if let Some(k) = changes.keys().find(|k| !keys.contains(&k.as_str())) {
        return err(format!(
            "{cmd} takes {}, not {k:?} (devices: the device commands)",
            keys.join(", ")
        ));
    }
    Ok(changes)
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let reg = Reg::get()?;
    match name {
        "setReturn" => {
            let changes = changes_arg(c, &RETURN_KEYS, name)?;
            match index_arg(c.get("index")) {
                Some(i) => set_return(tx, &reg, i, &changes, now),
                None => Ok(Value::Null),
            }
        }
        "addReturn" => add_return(tx, &reg, c.get("kind").and_then(Value::as_str), now),
        "removeReturn" => match index_arg(c.get("index")) {
            Some(i) => remove_return(tx, &reg, i, now),
            None => Ok(Value::Bool(false)),
        },
        "setMaster" => {
            let changes = changes_arg(c, &MASTER_KEYS, name)?;
            set_master(tx, &reg, &changes, now)
        }
        _ => err(format!("unknown command {name:?}")),
    }
}

/// A return as normReturn takes it back: its fields, devices and automation.
fn raw_of(r: &Ret) -> Obj {
    let mut x = r.fields.clone();
    x.insert("devices", Value::Arr(r.owner.devices.clone()));
    x.insert("automation", Value::Obj(r.owner.automation.clone()));
    x
}

fn stored(tx: &Tx, i: usize) -> Value {
    arr(tx.room().get("returns"))
        .get(i)
        .cloned()
        .unwrap_or_default()
}

/// lite.js setReturn: return `index`'s mixer fields changed (`changes` as setReturn merges
/// them), every return written again. Returns the return as saved, or null when there is none.
pub(crate) fn set_return(
    tx: &mut Tx,
    reg: &Reg,
    index: usize,
    changes: &Obj,
    now: f64,
) -> Result<Value, Error> {
    let mut list = returns(tx, reg)?;
    let Some(cur) = list.get(index) else {
        return Ok(Value::Null);
    };
    let mut x = raw_of(cur);
    for (k, v) in changes.iter() {
        x.insert(k.clone(), v.clone());
    }
    list[index] = ret_of(reg, index, &Value::Obj(x))?;
    let from: Vec<Option<usize>> = (0..list.len()).map(Some).collect();
    write_returns(tx, reg, &list, &from, now)?;
    Ok(stored(tx, index))
}

/// lite.js addReturn: a return at the end with the reverb (or `kind` "delay"). Returns its
/// index, or null when there are [`MAX_RETURNS`].
pub(crate) fn add_return(
    tx: &mut Tx,
    reg: &Reg,
    kind: Option<&str>,
    now: f64,
) -> Result<Value, Error> {
    let mut list = returns(tx, reg)?;
    if list.len() >= MAX_RETURNS {
        return Ok(Value::Null);
    }
    let (fx, name) = match kind {
        Some("delay") => ("delay", "Delay"),
        _ => ("reverb", "Reverb"),
    };
    let n = list.len();
    let raw = obj![
        ("chain", vec![Value::from("plugins"), Value::from(fx)]),
        ("name", name)
    ];
    list.push(ret_of(reg, n, &Value::Obj(raw))?);
    let mut from: Vec<Option<usize>> = (0..n).map(Some).collect();
    from.push(None);
    write_returns(tx, reg, &list, &from, now)?;
    Ok(Value::Num(n as f64))
}

/// Send `n`'s automation key (sendA..sendH).
fn send_key(n: usize) -> String {
    format!("send{}", (b'A' + n as u8) as char)
}
/// Which send an automation key moves, if it is one.
fn send_of(k: &str) -> Option<usize> {
    let c = k.strip_prefix("send")?.as_bytes();
    (c.len() == 1 && (b'A'..=b'H').contains(&c[0])).then(|| (c[0] - b'A') as usize)
}

/// removeReturn's `drop`: the entry for the return taken away goes, the rest move up, and the
/// last is a new one's.
fn drop_at(a: Option<&Value>, index: usize, pre: bool) -> Value {
    let mut v: Vec<Value> = arr(a)
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != index)
        .map(|(_, x)| x.clone())
        .collect();
    v.push(if pre {
        Value::Bool(false)
    } else {
        Value::Num(0.0)
    });
    Value::Arr(v)
}

/// removeReturn's `moveAuto`: the taken return's send envelopes go, later ones move up a letter.
fn move_auto(auto: &Obj, index: usize) -> Obj {
    let mut out = Obj::new();
    for (k, v) in auto.iter() {
        match send_of(k) {
            Some(s) if s > index => {
                out.insert(send_key(s - 1), v.clone());
            }
            Some(s) if s == index => {}
            _ => {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    out
}

/// A saved track's devices as its automation's keys are migrated to (a track saved without
/// any has a new track's: the EQ and the compressor).
fn track_devices(t: Option<&Value>) -> Vec<Value> {
    match t.and_then(|t| t.get("devices")) {
        Some(Value::Arr(d)) => d.clone(),
        _ => vec![
            Value::Obj(obj![("id", "eq"), ("kind", "eq")]),
            Value::Obj(obj![("id", "comp"), ("kind", "comp")]),
        ],
    }
}

/// lite.js removeReturn: return `index` taken away. The tracks' and the later returns' sends to
/// it go and those to later returns move up a letter (with their automation); a track's Audio
/// From it is let go and from a later one moves up; its envelope slots go and later returns'
/// move up a lane. Returns whether there was one.
pub(crate) fn remove_return(
    tx: &mut Tx,
    reg: &Reg,
    index: usize,
    now: f64,
) -> Result<Value, Error> {
    let list = returns(tx, reg)?;
    if index >= list.len() {
        return Ok(Value::Bool(false));
    }
    let gone = RETURN_LANE + index as f64;
    // The tracks (tracksOf's, in lane order: those with nothing saved send nothing).
    let count = track_count(tx.song());
    let saved = crate::lite::saved_tracks(&Value::Obj(tx.room().clone()))
        .into_iter()
        .filter(|(l, _)| *l < count)
        .map(|(l, t)| (l, t.clone()))
        .collect::<std::collections::BTreeMap<usize, Value>>();
    for (lane, t) in saved {
        let o = t.as_obj().cloned().unwrap_or_default();
        let sends = crate::tracks::norm("sends", &o, lane);
        let pres = crate::tracks::norm("sendsPre", &o, lane);
        let input = crate::tracks::input_of(o.get("input"));
        let devices = track_devices(Some(&t));
        let auto = migrate(auto_full(o.get("automation")), &devices);
        let mut changes = Obj::new();
        let uses = arr(Some(&sends)).iter().any(|v| v.as_f64() > Some(0.0))
            || arr(Some(&pres)).iter().any(|v| truthy(Some(v)))
            || auto.keys().any(|k| send_of(k).is_some());
        if uses {
            changes.insert("sends", drop_at(Some(&sends), index, false));
            changes.insert("sendsPre", drop_at(Some(&pres), index, true));
        }
        if let Some(Value::Num(f)) = input.get("from") {
            if *f >= gone && crate::lite::is_return_lane(input.get("from")) {
                let to = if *f == gone {
                    Value::Null
                } else {
                    Value::Num(f - 1.0)
                };
                changes.insert("input", obj![("from", to)]);
            }
        }
        if changes.is_empty() {
            continue;
        }
        let mut unset: &[&str] = &[];
        if uses {
            let moved = migrate(
                auto_full(Some(&Value::Obj(move_auto(&auto, index)))),
                &devices,
            );
            if moved.is_empty() {
                unset = &["automation"];
            } else {
                changes.insert("automation", moved);
            }
        }
        crate::tracks::set_track_unset(tx, lane, &changes, unset, now)?;
    }
    // The returns after it, each a letter up.
    let mut rest = Vec::new();
    let mut from = Vec::new();
    for (j, r) in list.iter().enumerate().filter(|(j, _)| *j != index) {
        let mut x = raw_of(r);
        x.insert("sends", drop_at(r.fields.get("sends"), index, false));
        x.insert("sendsPre", drop_at(r.fields.get("sendsPre"), index, true));
        x.insert("automation", move_auto(&r.owner.automation, index));
        rest.push(ret_of(reg, rest.len(), &Value::Obj(x))?);
        from.push(Some(j));
    }
    write_returns(tx, reg, &rest, &from, now)?;
    // Its envelope slots go; later returns' move up a lane.
    if truthy(tx.room().get("session").and_then(|s| s.get("slots"))) {
        let mut ses = crate::session::session_of(tx.room());
        if let Some(Value::Obj(slots)) = ses.get("slots") {
            let mut next = Obj::new();
            for (k, row) in slots.iter() {
                let l = crate::js::str_to_number(k);
                let key = if !crate::lite::is_return_lane(Some(&Value::Num(l))) || l < gone {
                    Some(k.clone())
                } else if l > gone {
                    Some(crate::json::num_to_string(l - 1.0))
                } else {
                    None
                };
                if let Some(key) = key {
                    next.insert(key, row.clone());
                }
            }
            ses.insert("slots", next);
        }
        crate::time::set_room_diff(tx, "session", Value::Obj(ses), now)?;
    }
    Ok(Value::Bool(true))
}

/// lite.js masterAutomationOf: the master's envelopes (its fader's and its devices').
fn master_automation(saved: Option<&Value>, devices: &[Value]) -> Obj {
    let all = migrate(auto_full(saved), devices);
    let mut out = Obj::new();
    for (k, v) in all.iter() {
        if k == "gain" || dev_key(k).is_some() {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// lite.js setMaster for its fader, the crossfader and its automation. Its devices (and the
/// fixed chain's fields written from them) are written again when it has a devices list, as
/// setMaster does. Returns the master as saved.
pub(crate) fn set_master(tx: &mut Tx, reg: &Reg, changes: &Obj, now: f64) -> Result<Value, Error> {
    let m = master(tx, reg)?;
    let mut next = m.saved.clone();
    if let Some(g) = changes.get("gain").filter(|v| !v.is_null()) {
        next.insert("gain", clamp(num(Some(g), 1.0), 0.0, 4.0));
    }
    if let Some(x) = changes.get("crossfader").filter(|v| !v.is_null()) {
        next.insert("crossfader", clamp(num(Some(x), 0.0), -1.0, 1.0));
    }
    let devices = norm_devices(reg, &m.owner.devices, false, false, &[], &m.owner.devices)?;
    if matches!(m.saved.get("devices"), Some(Value::Arr(_))) {
        master_devices(&mut next, devices.clone());
    }
    if truthy(changes.get("automation")) {
        let a = master_automation(changes.get("automation"), &devices);
        if a.is_empty() {
            next.remove("automation");
        } else {
            next.insert("automation", a);
        }
    }
    put_master(tx, next, now)?;
    Ok(tx.room().get("master").cloned().unwrap_or_default())
}

/// lite.js setAutomation on a return (`RETURN_LANE + r`) or the master: envelope `key`
/// replaced (no points: none), written as setReturn and setMaster write it. Returns the
/// owner's automation, or null where lite.js does nothing.
pub fn set_owner_automation(
    tx: &mut Tx,
    lane: f64,
    key: &str,
    points: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    if range_of(key).is_none() {
        return Ok(Value::Null);
    }
    let reg = Reg::get()?;
    let pts = points_of(points, key);
    let put = |mut auto: Obj| {
        if pts.is_empty() {
            auto.remove(key);
        } else {
            auto.insert(key, pts.clone());
        }
        auto
    };
    if lane == MASTER_LANE {
        let m = master(tx, &reg)?;
        let auto = put(master_automation(
            m.saved.get("automation"),
            &m.owner.devices,
        ));
        set_master(tx, &reg, &obj![("automation", auto)], now)?;
        let saved = tx.room().get("master").and_then(|m| m.get("automation"));
        return Ok(saved.cloned().unwrap_or(Value::Obj(Obj::new())));
    }
    let i = lane - RETURN_LANE;
    if i.fract() != 0.0 || !(0.0..MAX_RETURNS as f64).contains(&i) {
        return Ok(Value::Null);
    }
    let list = returns(tx, &reg)?;
    let Some(r) = list.get(i as usize) else {
        return Ok(Value::Null);
    };
    let auto = put(r.owner.automation.clone());
    set_return(tx, &reg, i as usize, &obj![("automation", auto)], now)?;
    let saved = stored(tx, i as usize);
    Ok(saved
        .get("automation")
        .cloned()
        .unwrap_or(Value::Obj(Obj::new())))
}

#[cfg(test)]
mod tests {
    use crate::json::parse;
    use crate::Song;

    fn run(s: &mut Song, c: &str) -> crate::Value {
        s.apply(&parse(c).unwrap()).unwrap()
    }

    #[test]
    fn a_return_taken_away_moves_the_sends_and_undoes_exactly() {
        crate::devices::set_registry(std::rc::Rc::new(crate::devices::simple::Simple::default()));
        let mut s = Song::new_song("Returns", 1_765_000_000_000.0, 1);
        let start = s.snapshot();
        run(
            &mut s,
            r#"{"cmd":"setTrack","lane":0,"changes":{"sends":[0.1,0.2,0.3]}}"#,
        );
        run(
            &mut s,
            r#"{"cmd":"setTrack","lane":1,"changes":{"input":{"from":4098}}}"#,
        );
        assert_eq!(
            run(&mut s, r#"{"cmd":"addReturn","kind":"delay"}"#),
            crate::Value::Num(2.0)
        );
        run(&mut s, r#"{"cmd":"setTrackDelay","lane":4098,"ms":7}"#);
        run(
            &mut s,
            r#"{"cmd":"setAutomation","lane":4098,"key":"gain","points":[[0,1]]}"#,
        );
        run(
            &mut s,
            r#"{"cmd":"setAutomation","lane":65535,"key":"gain","points":[[0,0.5]]}"#,
        );
        let before = s.snapshot();
        assert_eq!(
            run(&mut s, r#"{"cmd":"removeReturn","index":1}"#),
            crate::Value::Bool(true)
        );
        let room = s.room();
        let t = &room.get("tracks").unwrap().as_arr().unwrap();
        assert_eq!(
            t[0].get("sends").unwrap().to_json(),
            "[0.1,0.3,0,0,0,0,0,0]"
        );
        assert_eq!(
            t[1].get("input").unwrap().get("from").unwrap().to_json(),
            "4097"
        );
        let r = room.get("returns").unwrap().as_arr().unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].get("trackDelay").unwrap().to_json(), "7");
        assert_eq!(r[1].get("name").unwrap().to_json(), r#""Delay""#);
        s.undo();
        assert_eq!(s.snapshot(), before, "undone exactly");
        while s.undo().is_some() {}
        assert_eq!(s.snapshot(), start, "back to the new song");
    }
}
