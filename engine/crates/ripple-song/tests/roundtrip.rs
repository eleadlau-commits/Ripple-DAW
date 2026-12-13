//! Load and save keep everything: fields a newer Flowstate (or any app) might add, at every
//! level, survive opening, editing and saving; apps' own data lives in `apps.<app>`.

use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn demo() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/samples/demo.briktion"
    ))
    .expect("core/samples/demo.briktion")
}

fn cmd(s: &mut Song, text: &str) -> Value {
    s.apply(&parse(text).unwrap())
        .unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// A song as a newer Flowstate might write it: a field nobody knows yet at every level.
const FUTURE: &str = r##"{
  "format": "ripple/2", "saved": 1, "futureTop": {"a": [1, 2]},
  "room": {
    "id": "r1", "kind": "song", "title": "Future", "futureRoom": true,
    "ruler": {"x": 1, "y": 2, "angle": 0, "seconds": 60, "pps": 14, "futureRuler": "r"},
    "markers": [{"id": "k1", "t": 0, "name": "Intro", "futureMarker": 1}],
    "tags": [{"id": "g1", "name": "t", "color": "#fff", "futureTag": 1}],
    "layers": [{"id": "y1", "name": "Pass 1", "created": 1, "futureLayer": 1}],
    "finished": {"media": "m-f", "mime": "audio/wav", "seconds": 3, "futureFinished": 1},
    "apps": {"flowstate": {"mood": "dusk"}, "livestage": {"rig": 2}},
    "midi": [{"id": "x1", "lane": 0, "at": 0, "len": 2, "offset": 0, "name": "M",
      "notes": [{"p": 60, "t": 0, "d": 1, "v": 100, "futureNote": 1}],
      "scale": {"on": true, "root": 2, "mode": "minor", "futureScale": 1}, "futureClip": 1}],
    "tracks": [{"lane": 3, "name": "T", "futureTrack": 1}],
    "futureList": [{"deep": {"deeper": [null, true, 1.5e-7]}}]
  },
  "items": [
    {"id": "i1", "room": "r1", "kind": "memo", "x": 0, "y": 0, "angle": 0, "tags": [], "text": "rec",
     "takes": [{"id": "t1", "media": "m1", "mime": "audio/wav", "seconds": 2, "name": "Take 1", "futureTake": 1}],
     "active": "t1", "at": 1, "lane": 0, "warp": {"on": true, "bpm": 100, "futureWarp": 1}, "futureItem": 1},
    {"id": "i2", "room": "r1", "kind": "lyrics", "x": 0, "y": 0, "angle": 0, "tags": [],
     "versions": [{"id": "v1", "text": "la", "created": 1, "futureVersion": 1}], "active": "v1", "text": "la",
     "anchor": {"to": "i1", "t": 1, "dx": 0, "dy": -90, "level": true, "futureAnchor": 1}}
  ],
  "links": [{"id": "l1", "room": "r1", "from": "i1", "to": "i2", "kind": "grew", "futureLink": 1}],
  "comments": [{"id": "c1", "room": "r1", "target": "i1", "at": {"t": 1, "futureAt": 1}, "layer": "y1", "text": "hi", "by": "", "created": 1, "futureComment": 1}],
  "files": {"m1": {"mime": "audio/wav", "data": "AAAA", "futureFile": 1}}
}"##;

const MARKS: [&str; 22] = [
    "futureTop",
    "futureRoom",
    "futureRuler",
    "futureMarker",
    "futureTag",
    "futureLayer",
    "futureFinished",
    "\"apps\"",
    "futureNote",
    "futureScale",
    "futureClip",
    "futureTrack",
    "futureList",
    "futureTake",
    "futureWarp",
    "futureItem",
    "futureVersion",
    "\"level\"",
    "futureAnchor",
    "futureLink",
    "futureAt",
    "futureComment",
];

#[test]
fn unknown_fields_survive_open_and_save() {
    let s = Song::open(FUTURE, NOW, 1).unwrap();
    let out = s.save(NOW);
    for m in MARKS.iter().chain(["futureFile"].iter()) {
        assert!(out.contains(m), "{m} kept");
    }
    // Opening what was saved gives the same song again.
    let again = Song::open(&out, NOW, 1).unwrap();
    assert_eq!(again.save(NOW), out);
}

#[test]
fn unknown_fields_survive_the_edits_that_rebuild_what_they_touch() {
    let mut s = Song::open(FUTURE, NOW, 1).unwrap();
    cmd(
        &mut s,
        r#"{"cmd":"setWarp","id":"i1","changes":{"bpm":120,"mode":"beats"}}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"updateMidi","id":"x1","changes":{"notes":[{"p":61,"t":0,"d":1,"v":90,"futureNote":2}],"at":1}}"#,
    );
    cmd(&mut s, r#"{"cmd":"addMidiClip","lane":1,"at":4,"len":2}"#);
    cmd(
        &mut s,
        r#"{"cmd":"updateRoom","changes":{"ruler":{"angle":10}}}"#,
    );
    cmd(&mut s, r#"{"cmd":"moveClip","id":"i1","at":3,"lane":2}"#);
    cmd(
        &mut s,
        r#"{"cmd":"addTake","item":"i1","media":"m2","seconds":1}"#,
    );
    let out = s.save(NOW);
    for m in MARKS {
        assert!(out.contains(m), "{m} kept through the edits");
    }
    let room = s.room();
    assert_eq!(
        room.get("midi").unwrap().as_arr().unwrap()[0].get("futureClip"),
        Some(&Value::Num(1.0))
    );
    assert_eq!(
        room.get("ruler").unwrap().get("angle"),
        Some(&Value::Num(10.0))
    );
}

#[test]
fn apps_keep_their_own_data_apart() {
    let mut s = Song::open(FUTURE, NOW, 1).unwrap();
    cmd(
        &mut s,
        r#"{"cmd":"setApp","app":"workspace","key":"view","value":{"zoom":2}}"#,
    );
    cmd(
        &mut s,
        r##"{"cmd":"setApp","app":"workspace","target":{"item":"i1"},"key":"color","value":"#f00"}"##,
    );
    let room = s.room().clone();
    let apps = room.get("apps").unwrap();
    assert_eq!(
        apps.get("flowstate").unwrap().get("mood"),
        Some(&Value::from("dusk"))
    );
    assert_eq!(
        apps.get("workspace")
            .unwrap()
            .get("view")
            .unwrap()
            .get("zoom"),
        Some(&Value::Num(2.0))
    );
    assert!(s
        .apply(&parse(r#"{"cmd":"setApp","app":"nobody","key":"x","value":1}"#).unwrap())
        .is_err());
    s.undo();
    assert!(
        s.items()[0].get("apps").is_none(),
        "undo takes the namespace it made away again"
    );
    s.undo();
    assert_eq!(
        s.room(),
        &parse(&Song::open(FUTURE, NOW, 1).unwrap().snapshot())
            .unwrap()
            .get("room")
            .cloned()
            .unwrap()
    );
    cmd(
        &mut s,
        r#"{"cmd":"unsetApp","app":"livestage","key":"rig"}"#,
    );
    assert_eq!(
        s.room().get("apps").unwrap().get("livestage"),
        Some(&parse("{}").unwrap())
    );
}

#[test]
fn demo_opens_saves_and_opens_the_same() {
    let s = Song::open(&demo(), NOW, 1).unwrap();
    let out = s.save(NOW);
    let back = Song::open(&out, NOW, 1).unwrap();
    assert_eq!(back.snapshot(), s.snapshot());
    assert!(out.starts_with(r#"{"format":"ripple/2","saved":1765000000000,"room":{"id":"r-demo""#));
}

#[test]
fn refuses_what_is_not_a_song() {
    for t in [
        "",
        "nope",
        "{}",
        r#"{"format":"ripple/3","room":{"id":"r"}}"#,
        r#"{"format":"ripple/2","room":{}}"#,
        r#"{"format":"ripple/2","room":"r"}"#,
        "[]",
    ] {
        let e = Song::open(t, NOW, 1).unwrap_err();
        assert_eq!(e.to_string(), "This isn't a Ripple room file.");
    }
}

#[test]
fn first_version_files_are_brought_up_to_date() {
    let t = r#"{"format":"briktion/1","room":{"id":"r","title":"Old","sections":[{"id":"s1","name":"Verse"},{"id":"s2"}]},
      "items":[{"id":"a","room":"r","kind":"lyrics","text":"w","section":"s2","order":2},
               {"id":"b","room":"r","kind":"memo","media":"m","section":"s1","order":1}],"links":[],"files":{}}"#;
    let s = Song::open(t, NOW, 1).unwrap();
    let snap = s.snapshot();
    assert!(
        snap.contains(r#""markers":[{"id":"s1","t":0,"name":"Verse"},{"id":"s2","t":30}]"#),
        "{snap}"
    );
    assert!(
        snap.contains(r#""anchor":{"to":"ruler","t":30,"dx":60,"dy":-110}"#),
        "{snap}"
    );
    assert!(!snap.contains("\"section\""));
    assert_eq!(
        s.items()[1].get("takes").unwrap().as_arr().unwrap().len(),
        1
    );
}
