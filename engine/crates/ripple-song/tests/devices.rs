//! The device commands (src/devices, docs/song.md "Devices") with a small registry: what they
//! make, what they refuse, and random sequences undone step by step back to each earlier state
//! exactly and redone. core/tests/song-devices.test.js holds them to lite.js byte for byte.

use std::rc::Rc;

use ripple_song::devices::{set_registry, simple::Simple};
use ripple_song::js::Rng;
use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn song() -> Song {
    set_registry(Rc::new(Simple::default()));
    Song::new_song("Devices", NOW, 1)
}
fn cmd(s: &mut Song, text: &str) -> Value {
    s.apply(&parse(text).unwrap()).unwrap()
}
fn track(s: &Song, lane: f64) -> Value {
    s.room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|t| {
            t.iter()
                .find(|t| t.get("lane") == Some(&Value::Num(lane)))
                .cloned()
        })
        .unwrap_or(Value::Null)
}
fn ids(t: &Value) -> Vec<String> {
    t.get("devices")
        .and_then(Value::as_arr)
        .map(|d| {
            d.iter()
                .filter_map(|d| d.get("id").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn insert_set_move_delete() {
    let mut s = song();
    let a = cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":0,"kind":"saturator"}"#,
    );
    assert_eq!(a.get("id"), Some(&Value::from("saturator")));
    let b = cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":0,"kind":"saturator","index":0}"#,
    );
    assert_eq!(
        b.get("id"),
        Some(&Value::from("saturator-2")),
        "a new id for a second of a kind"
    );
    assert_eq!(
        ids(&track(&s, 0.0)),
        ["saturator-2", "eq", "comp", "saturator"]
    );
    // The old per-kind field follows the first saturator; settings are made valid.
    cmd(
        &mut s,
        r#"{"cmd":"setDevice","lane":0,"id":"saturator-2","changes":{"drive":20,"bogus":1}}"#,
    );
    let t = track(&s, 0.0);
    assert_eq!(
        t.get("saturator").and_then(|x| x.get("drive")),
        Some(&Value::Num(20.0))
    );
    let d = &t.get("devices").unwrap().as_arr().unwrap()[0];
    assert!(d.get("bogus").is_none());
    cmd(
        &mut s,
        r#"{"cmd":"moveDevice","lane":0,"id":"saturator-2","index":3}"#,
    );
    assert_eq!(
        ids(&track(&s, 0.0)),
        ["eq", "comp", "saturator", "saturator-2"]
    );
    cmd(
        &mut s,
        r#"{"cmd":"deleteDevice","lane":0,"id":"saturator"}"#,
    );
    assert_eq!(ids(&track(&s, 0.0)), ["eq", "comp", "saturator-2"]);
    assert_eq!(s.undo_labels().len(), 5);
}

#[test]
fn refused() {
    let mut s = song();
    let before = s.snapshot();
    for c in [
        r#"{"cmd":"insertDevice","lane":0,"kind":"midiArp"}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"nope"}"#,
        r#"{"cmd":"setDevice","lane":999,"id":"eq","changes":{}}"#,
        r#"{"cmd":"mapMacro","lane":0,"rack":"eq","macro":0,"device":"eq","field":"mid"}"#,
    ] {
        assert_eq!(cmd(&mut s, c), Value::Null, "{c}");
    }
    assert_eq!(s.snapshot(), before);
    assert!(!s.can_undo());
}

#[test]
fn racks_and_macros() {
    let mut s = song();
    cmd(&mut s, r#"{"cmd":"insertDevice","lane":1,"kind":"rack"}"#);
    cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":1,"kind":"reverb","into":{"rack":"rack","chain":0}}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"mapMacro","lane":1,"rack":"rack","macro":0,"device":"reverb","field":"size"}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"setMacro","lane":1,"rack":"rack","macro":0,"changes":{"value":0.5}}"#,
    );
    let t = track(&s, 1.0);
    let rack = t
        .get("devices")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .find(|d| d.get("id") == Some(&Value::from("rack")))
        .unwrap()
        .clone();
    let m0 = &rack.get("macros").unwrap().as_arr().unwrap()[0];
    assert_eq!(m0.get("value"), Some(&Value::Num(0.5)));
    assert_eq!(
        m0.get("maps").unwrap().as_arr().unwrap()[0].get("device"),
        Some(&Value::from("reverb"))
    );
    // An Audio Effect Rack keeps no variations (lite.js rackOf: only the chain racks do).
    assert!(rack.get("variations").is_none());
    // Taking the mapped device out takes its mapping with it.
    cmd(&mut s, r#"{"cmd":"deleteDevice","lane":1,"id":"reverb"}"#);
    let t = track(&s, 1.0);
    let rack = &t
        .get("devices")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .find(|d| d.get("id") == Some(&Value::from("rack")))
        .unwrap()
        .clone();
    assert!(rack.get("macros").unwrap().as_arr().unwrap()[0]
        .get("maps")
        .unwrap()
        .as_arr()
        .unwrap()
        .is_empty());
}

#[test]
fn random_sequences_undo_exactly() {
    let kinds = ["eq", "comp", "saturator", "reverb", "rack"];
    for seed in 1..6u32 {
        let mut s = song();
        let mut rng = Rng::new(seed);
        let mut states = vec![s.snapshot()];
        for _ in 0..120 {
            let lane = (rng.next_f64() * 4.0) as usize;
            let t = track(&s, lane as f64);
            let have = ids(&t);
            let id = if have.is_empty() {
                "eq".to_string()
            } else {
                have[(rng.next_f64() * have.len() as f64) as usize].clone()
            };
            let kind = kinds[(rng.next_f64() * kinds.len() as f64) as usize];
            let n = (rng.next_f64() * 6.0) as usize;
            let c = match (rng.next_f64() * 6.0) as usize {
                0 => {
                    format!(r#"{{"cmd":"insertDevice","lane":{lane},"kind":"{kind}","index":{n}}}"#)
                }
                1 => format!(r#"{{"cmd":"deleteDevice","lane":{lane},"id":"{id}"}}"#),
                2 => format!(
                    r#"{{"cmd":"setDevice","lane":{lane},"id":"{id}","changes":{{"on":{},"mid":{n},"drive":{n}}}}}"#,
                    n.is_multiple_of(2)
                ),
                3 => format!(r#"{{"cmd":"duplicateDevice","lane":{lane},"id":"{id}"}}"#),
                4 => format!(r#"{{"cmd":"placeDevice","lane":{lane},"id":"{id}","index":{n}}}"#),
                _ => format!(r#"{{"cmd":"groupDevices","lane":{lane},"ids":["{id}"]}}"#),
            };
            let had = s.undo_labels().len();
            cmd(&mut s, &c);
            if s.undo_labels().len() > had {
                states.push(s.snapshot());
            } else {
                assert_eq!(
                    &s.snapshot(),
                    states.last().unwrap(),
                    "no step, no change: {c}"
                );
            }
        }
        let last = states.last().unwrap().clone();
        for want in states.iter().rev().skip(1) {
            s.undo().unwrap();
            assert_eq!(&s.snapshot(), want, "seed {seed}: undo");
        }
        while s.redo().is_some() {}
        assert_eq!(s.snapshot(), last, "seed {seed}: redo");
    }
}
