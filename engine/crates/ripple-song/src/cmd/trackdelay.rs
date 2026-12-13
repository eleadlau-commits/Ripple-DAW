//! `setTrackDelay {lane, ms}`: a track's Track Delay, as Live's mixer has it (M28 referee W1).
//!
//! The field is `trackDelay` on the track's entry in `room.tracks`: milliseconds, positive
//! later and negative earlier, within ±[`MAX_MS`], and not stored at 0 (songs without it
//! read 0, so they save as they were). It is what `core/lite.js` setTrack writes for
//! `{ trackDelay }` (its normaliser's `trackDelayOf`), checked against it in
//! `core/tests/trackdelay-rs.test.js`; unlike setTrack, nothing else of the entry is touched
//! (fields a newer app wrote are kept). The engine takes it as frames
//! (`ripple_engine::trackdelay`, `Command::SetTrackDelay`).

use crate::js::clamp;
use crate::json::{Obj, Value};
use crate::lite::MAX_TRACKS;
use crate::song::{Error, Root, Seg, Tx};

/// The longest Track Delay either way, milliseconds (`ripple_engine::trackdelay::MAX_MS`).
pub const MAX_MS: f64 = 1000.0;

/// lite.js trackDelayOf: a finite number within ±[`MAX_MS`], anything else 0.
pub fn delay_of(v: Option<&Value>) -> f64 {
    match v {
        Some(Value::Num(x)) if x.is_finite() && *x != 0.0 => clamp(*x, -MAX_MS, MAX_MS),
        _ => 0.0,
    }
}

/// Sets track `lane`'s delay (`ms`; 0 or anything that isn't a number takes it off). A lane
/// that isn't a track's changes nothing. Returns the delay now set.
pub fn set_track_delay(tx: &mut Tx, c: &Obj, now: f64) -> Result<Value, Error> {
    let ms = delay_of(c.get("ms"));
    let lane = match c.get("lane") {
        Some(Value::Num(l)) if l.fract() == 0.0 && *l >= 0.0 && *l < MAX_TRACKS => *l,
        // A return's (M30): its entry in room.returns, as setReturn writes it.
        Some(Value::Num(l)) if crate::lite::is_return_lane(c.get("lane")) => {
            let reg = crate::devices::schema::Reg::get()?;
            let i = (*l - crate::devices::RETURN_LANE) as usize;
            let ch = crate::obj![("trackDelay", ms)];
            let r = crate::cmd::returns::set_return(tx, &reg, i, &ch, now)?;
            return Ok(if r.is_null() { r } else { Value::Num(ms) });
        }
        _ => return Ok(Value::Null),
    };
    let list: Option<Vec<Option<f64>>> = tx.room().get("tracks").and_then(Value::as_arr).map(|a| {
        a.iter()
            .map(|t| match t.get("lane") {
                Some(Value::Num(l)) => Some(*l),
                _ => None,
            })
            .collect()
    });
    let tracks = [Seg::from("tracks")];
    match list {
        // No list yet (lite.js setTrack starts one).
        None => {
            let mut l = Vec::new();
            if ms != 0.0 {
                l.push(entry(lane, ms));
            }
            tx.room_put("tracks", Value::Arr(l))?;
        }
        Some(lanes) => match lanes.iter().position(|l| *l == Some(lane)) {
            Some(i) => {
                let at = [Seg::from("tracks"), Seg::Idx(i)];
                if ms != 0.0 {
                    tx.put(Root::Room, &at, "trackDelay", Value::Num(ms))?;
                } else {
                    tx.del(Root::Room, &at, "trackDelay")?;
                    // An entry left with only its lane is no entry (setTrack stores none).
                    let only_lane = tx
                        .room()
                        .get("tracks")
                        .and_then(Value::as_arr)
                        .and_then(|a| a.get(i))
                        .and_then(Value::as_obj)
                        .is_some_and(|o| o.len() == 1);
                    if only_lane {
                        tx.arr_del(Root::Room, &tracks, i)?;
                    }
                }
            }
            None if ms != 0.0 => {
                // Where setTrack's sort by lane puts it.
                let at = lanes
                    .iter()
                    .position(|l| l.is_some_and(|l| l > lane))
                    .unwrap_or(lanes.len());
                tx.arr_ins(Root::Room, &tracks, at, entry(lane, ms))?;
            }
            None => {}
        },
    }
    tx.touch(now)?;
    Ok(Value::Num(ms))
}

fn entry(lane: f64, ms: f64) -> Value {
    let mut o = Obj::new();
    o.insert("lane", lane);
    o.insert("trackDelay", ms);
    Value::Obj(o)
}

#[cfg(test)]
mod tests {
    use crate::json::parse;
    use crate::Song;

    fn tracks(s: &Song) -> String {
        s.room().get("tracks").unwrap().to_json()
    }

    #[test]
    fn a_delay_is_set_changed_taken_off_and_undone() {
        let mut s = Song::new_song("Delay", 1_765_000_000_000.0, 1);
        let run = |s: &mut Song, c: &str| s.apply(&parse(c).unwrap()).unwrap();
        run(&mut s, r#"{"cmd":"setTrackDelay","lane":2,"ms":10}"#);
        assert_eq!(tracks(&s), r#"[{"lane":2,"trackDelay":10}]"#);
        run(&mut s, r#"{"cmd":"setTrackDelay","lane":0,"ms":-2000}"#);
        assert_eq!(
            tracks(&s),
            r#"[{"lane":0,"trackDelay":-1000},{"lane":2,"trackDelay":10}]"#
        );
        run(&mut s, r#"{"cmd":"setTrackDelay","lane":2,"ms":0}"#);
        assert_eq!(tracks(&s), r#"[{"lane":0,"trackDelay":-1000}]"#);
        assert_eq!(
            run(&mut s, r#"{"cmd":"setTrackDelay","lane":600,"ms":5}"#),
            crate::Value::Null
        );
        assert_eq!(s.undo().as_deref(), Some("Track Delay"));
        assert_eq!(
            tracks(&s),
            r#"[{"lane":0,"trackDelay":-1000},{"lane":2,"trackDelay":10}]"#
        );
        s.undo();
        s.undo();
        assert!(s.room().get("tracks").is_none(), "as the new song was");
    }
}
