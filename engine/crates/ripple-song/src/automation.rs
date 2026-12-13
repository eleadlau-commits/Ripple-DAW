//! A track's automation as core/lite.js edits it (setAutomation: one envelope of a track
//! replaced; drawing, deleting points, curves, ranges, keyboard edits, capture, simplify and
//! clear all end in it). The envelope is made valid as lite.js pointsOf makes it (in the
//! parameter's range, to the millisecond, in time order, its curves), and the track's
//! automation as lite.js automationOf and migrateAutomation order it. Ranges come from
//! autoparams.rs (generated from core/lite.js).
//!
//! Only the track's `automation` is written, in place: where lite.js setTrack rebuilds the
//! whole track from its normal form, a track saved in that form (every track the page has
//! written) comes out the same, and fields no app here knows are kept. A return's and the
//! master's (M30) are written by cmd/returns.rs as lite.js setReturn and setMaster write them.

use crate::autoparams::{AUTOMATABLE, KIND_PARAMS, TRACK_KEYS_AFTER_AUTOMATION};
use crate::js::{clamp, max, round, to_number};
use crate::json::{Obj, Value};
use crate::lite::{track_count, MAX_TRACKS};
use crate::obj;
use crate::song::{err, Error, Op, Root, Seg, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &["setAutomation"];

/// Points an envelope keeps (lite.js AUTO_POINTS).
const AUTO_POINTS: usize = 4000;

/// lite.js plugOfKey's test: `plug:<slot -1..9>:<id>`.
fn plug_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix("plug:") else {
        return false;
    };
    let Some((slot, id)) = rest.split_once(':') else {
        return false;
    };
    let digit = |s: &str| s.len() == 1 && s.bytes().all(|b| b.is_ascii_digit());
    (slot == "-1" || digit(slot)) && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
}

/// lite.js devOfKey: `dev:<device id>:<field>` → (id, field).
pub(crate) fn dev_key(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("dev:")?;
    let (id, field) = rest.split_once(':')?;
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let ok_id = id.len() <= 48
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && id.bytes().all(|b| word(b) || b == b'.' || b == b'-');
    let ok_field = field.len() <= 32
        && field
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && field.bytes().all(|b| word(b) || b == b'.');
    (ok_id && ok_field).then_some((id, field))
}

/// lite.js autoInfo's range of a key: None if automation can't move it.
pub fn range_of(key: &str) -> Option<(f64, f64)> {
    if let Some(a) = AUTOMATABLE.iter().find(|a| a.0 == key) {
        return Some((a.1, a.2));
    }
    if plug_key(key) {
        return Some((0.0, 1.0));
    }
    let (id, field) = dev_key(key)?;
    let kind = id.split('-').next().unwrap_or("");
    KIND_PARAMS
        .iter()
        .find(|k| k.0 == kind)?
        .1
        .iter()
        .find(|p| p.0 == field)
        .map(|p| (p.1, p.2))
}

fn ms(t: f64) -> f64 {
    round(t * 1000.0) / 1000.0
}

/// lite.js pointsOf: an envelope's points made valid ([[seconds, value, curve?]]).
pub fn points_of(list: Option<&Value>, key: &str) -> Vec<Value> {
    let (Some((lo, hi)), Some(Value::Arr(list))) = (range_of(key), list) else {
        return Vec::new();
    };
    let mut out: Vec<(f64, Value)> = list
        .iter()
        .filter_map(|p| {
            let p = p.as_arr()?;
            let (t, v) = (to_number(p.first()), to_number(p.get(1)));
            if !t.is_finite() || !v.is_finite() {
                return None;
            }
            let t = ms(max(0.0, t));
            let mut o = vec![Value::Num(t), Value::Num(clamp(v, lo, hi))];
            let c = to_number(p.get(2));
            if c.is_finite() && c.abs() >= 0.001 {
                o.push(Value::Num(round(clamp(c, -1.0, 1.0) * 1000.0) / 1000.0));
            }
            Some((t, Value::Arr(o)))
        })
        .collect();
    out.sort_by(|a, b| {
        (a.0 - b.0)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(AUTO_POINTS);
    out.into_iter().map(|p| p.1).collect()
}

/// lite.js automationOf: the envelopes that have points, the built-in keys first.
pub fn automation_of(saved: Option<&Value>) -> Obj {
    let mut out = Obj::new();
    let Some(Value::Obj(saved)) = saved else {
        return out;
    };
    let keys = AUTOMATABLE.iter().map(|a| a.0.to_string()).chain(
        saved
            .keys()
            .filter(|k| plug_key(k) || (dev_key(k).is_some() && range_of(k).is_some()))
            .cloned(),
    );
    for key in keys {
        let p = points_of(saved.get(&key), &key);
        if !p.is_empty() {
            out.insert(key, p);
        }
    }
    out
}

/// lite.js migrateAutomation: older keys (eqLow...) as keys of the first device of their kind.
pub(crate) fn migrate(auto: Obj, devices: &[Value]) -> Obj {
    let mut out = Obj::new();
    for (k, v) in auto.iter() {
        let a = AUTOMATABLE.iter().find(|a| a.0 == k && !a.3.is_empty());
        let d = a.and_then(|a| {
            devices
                .iter()
                .find(|d| d.get("kind").and_then(Value::as_str) == Some(a.3))
        });
        let key = match (a, d) {
            (Some(a), Some(d)) => format!("dev:{}:{}", crate::js::to_string(d.get("id")), a.4),
            _ => k.clone(),
        };
        if out.get(&key).is_none_or(Value::is_null) {
            out.insert(key, v.clone());
        }
    }
    out
}

/// lite.js setAutomation on a track: envelope `key` of the track on `lane` replaced (no points:
/// none). Returns the track's automation, or null where lite.js does nothing.
pub fn set_automation(
    tx: &mut Tx,
    lane: &Value,
    key: &Value,
    points: Option<&Value>,
    now: f64,
) -> Result<Value, Error> {
    let Value::Num(lane) = *lane else {
        return Ok(Value::Null);
    };
    let Some(key) = key.as_str() else {
        return Ok(Value::Null);
    };
    if lane >= MAX_TRACKS {
        // A return's or the master's (M30): written as setReturn and setMaster write them.
        return crate::cmd::returns::set_owner_automation(tx, lane, key, points, now);
    }
    if lane.fract() != 0.0 || lane < 0.0 || lane as usize >= track_count(tx.song()) {
        return Ok(Value::Null);
    }
    if range_of(key).is_none() {
        return Ok(Value::Null);
    }
    let is_lane = |t: &Value| t.get("lane") == Some(&Value::Num(lane));
    let (at, more, cur) = match tx.room().get("tracks") {
        Some(Value::Arr(a)) => {
            let mine: Vec<usize> = (0..a.len()).filter(|&i| is_lane(&a[i])).collect();
            let cur = mine.first().map(|&i| a[i].clone()).unwrap_or(Value::Null);
            (
                mine.first().copied(),
                mine[mine.len().min(1)..].to_vec(),
                cur,
            )
        }
        _ => (None, Vec::new(), Value::Null),
    };
    let devices: Vec<Value> = match cur.get("devices") {
        Some(Value::Arr(d)) => d.clone(),
        // A track saved without devices has a new track's: the EQ and the compressor.
        _ => vec![
            Value::Obj(obj![("id", "eq"), ("kind", "eq")]),
            Value::Obj(obj![("id", "comp"), ("kind", "comp")]),
        ],
    };
    let mut auto = migrate(automation_of(cur.get("automation")), &devices);
    let pts = points_of(points, key);
    if pts.is_empty() {
        auto.remove(key);
    } else {
        auto.insert(key, pts);
    }
    let auto = migrate(automation_of(Some(&Value::Obj(auto))), &devices);
    let tp = [Seg::from("tracks")];
    if !matches!(tx.room().get("tracks"), Some(Value::Arr(_))) {
        tx.room_put("tracks", Value::Arr(Vec::new()))?;
    }
    // A second entry for the lane goes (setTrack keeps one).
    for &j in more.iter().rev() {
        tx.arr_del(Root::Room, &tp, j)?;
    }
    match (at, cur) {
        (Some(i), Value::Obj(o)) => {
            let path = [Seg::from("tracks"), Seg::from(i)];
            if auto.is_empty() {
                if o.keys().all(|k| k == "lane" || k == "automation") {
                    tx.arr_del(Root::Room, &tp, i)?;
                } else {
                    tx.del(Root::Room, &path, "automation")?;
                }
            } else if o.has("automation") {
                tx.put(Root::Room, &path, "automation", Value::Obj(auto.clone()))?;
            } else {
                let pos = o
                    .keys()
                    .position(|k| TRACK_KEYS_AFTER_AUTOMATION.contains(&k.as_str()))
                    .unwrap_or(o.len());
                tx.op(Op::PutAt {
                    root: Root::Room,
                    path: path.to_vec(),
                    key: "automation".into(),
                    value: Value::Obj(auto.clone()),
                    pos,
                })?;
            }
        }
        (Some(i), _) => {
            // Not a track as saved (lite.js would make one): only the automation it is given.
            if auto.is_empty() {
                tx.arr_del(Root::Room, &tp, i)?;
            } else {
                let t = obj![("lane", lane), ("automation", auto.clone())];
                tx.arr_set(Root::Room, &tp, i, Value::Obj(t))?;
            }
        }
        (None, _) => {
            if !auto.is_empty() {
                let list = tx.room().get("tracks").and_then(Value::as_arr);
                let i = list.map_or(0, |l| {
                    l.iter().filter(|t| to_number(t.get("lane")) < lane).count()
                });
                let t = obj![("lane", lane), ("automation", auto.clone())];
                tx.arr_ins(Root::Room, &tp, i, Value::Obj(t))?;
            }
        }
    }
    tx.touch(now)?;
    Ok(Value::Obj(auto))
}

/// Runs one of [`NAMES`].
pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    let null = Value::Null;
    match name {
        "setAutomation" => set_automation(
            tx,
            c.get("lane").unwrap_or(&null),
            c.get("key").unwrap_or(&null),
            c.get("points"),
            now,
        ),
        _ => err(format!("unknown command {name:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_ranges() {
        assert_eq!(range_of("gain"), Some((0.0, 4.0)));
        assert_eq!(range_of("plug:-1:12"), Some((0.0, 1.0)));
        assert_eq!(range_of("plug:10:1"), None);
        assert_eq!(range_of("dev:eq-2:low"), Some((-24.0, 24.0)));
        assert_eq!(range_of("dev:eq:nope"), None);
        assert!(points_of(None, "gain").is_empty());
    }

    #[test]
    fn points_made_valid() {
        let p = crate::json::parse(r#"[[2,9],[0.0004,-1,0.5],["x",1],[1,0.5,0.0001],[1.5,1,-3]]"#)
            .unwrap();
        let out = Value::Arr(points_of(Some(&p), "gain")).to_json();
        assert_eq!(out, "[[0,0,0.5],[1,0.5],[1.5,1,-1],[2,4]]");
    }
}
