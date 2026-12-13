//! The groove pool's commands (cmd/groove.rs): grooves added, extracted from MIDI and audio
//! clips, read and written as files, set on clips, committed and removed; every one one undo
//! step, undone and redone exactly; a command that fails changes nothing.

use ripple_song::cmd::groove::query;
use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn run(s: &mut Song, c: &str) -> Value {
    s.apply(&parse(c).unwrap()).unwrap()
}

fn midi(s: &Song, id: &str) -> Value {
    s.room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|c| c.get("id").and_then(Value::as_str) == Some(id))
        .unwrap()
        .clone()
}

fn times(c: &Value) -> Vec<f64> {
    c.get("notes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|n| (n.get("t").and_then(Value::as_f64).unwrap() * 1000.0).round() / 1000.0)
        .collect()
}

fn song_with_clip() -> (Song, String) {
    let mut s = Song::new_song("Grooves", NOW, 7);
    // 120 bpm: a beat is half a second. A late-off-beat pattern: 8ths, the off-beats at 0.6.
    let c = run(
        &mut s,
        r#"{"cmd":"addMidiClip","lane":0,"at":0,"len":2,"name":"Feel","notes":[
            {"p":36,"t":0,"d":0.25,"v":120},{"p":42,"t":0.6,"d":0.25,"v":70},
            {"p":36,"t":1,"d":0.25,"v":110},{"p":42,"t":1.6,"d":0.25,"v":60},
            {"p":38,"t":2,"d":0.25,"v":110},{"p":42,"t":2.6,"d":0.25,"v":64},
            {"p":36,"t":3,"d":0.25,"v":100},{"p":42,"t":3.6,"d":0.25,"v":66}]}"#,
    );
    (s, c.get("id").and_then(Value::as_str).unwrap().to_string())
}

#[test]
fn extract_from_midi_apply_and_commit() {
    let (mut s, feel) = song_with_clip();
    let start = s.snapshot();
    let g = run(
        &mut s,
        &format!(r#"{{"cmd":"extractGroove","id":"{feel}"}}"#),
    );
    let gid = g.get("id").and_then(Value::as_str).unwrap().to_string();
    assert!(gid.starts_with("groove-"));
    assert_eq!(g.get("name").and_then(Value::as_str), Some("Feel"));
    assert_eq!(g.get("len").and_then(Value::as_f64), Some(4.0));
    assert_eq!(g.get("hits").and_then(Value::as_arr).unwrap().len(), 8);
    // Base 1/8 measures the off-beats as 0.1 late.
    run(
        &mut s,
        &format!(r#"{{"cmd":"setGroovePool","groove":"{gid}","changes":{{"base":0.5}}}}"#),
    );
    // A straight clip takes it.
    let straight = run(
        &mut s,
        r#"{"cmd":"addMidiClip","lane":1,"at":0,"len":2,"notes":[{"p":60,"t":0,"d":0.2},{"p":60,"t":0.5,"d":0.2},{"p":60,"t":1,"d":0.2},{"p":60,"t":1.5,"d":0.2}]}"#,
    );
    let sid = straight
        .get("id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    run(
        &mut s,
        &format!(r#"{{"cmd":"setClipGroove","id":"{sid}","groove":"{gid}"}}"#),
    );
    assert_eq!(
        midi(&s, &sid).get("groove").and_then(Value::as_str),
        Some(gid.as_str())
    );
    // As it plays (the page's question): the off-beats late, the notes saved where they were.
    let pool = s.room().get("groove").cloned().unwrap();
    let q = Value::Obj(ripple_song::obj![
        ("q", "notes"),
        ("notes", midi(&s, &sid).get("notes").cloned().unwrap()),
        ("groove", gid.as_str()),
        ("pool", pool),
        ("b0", 0.0)
    ]);
    let played = query(&q).unwrap();
    let t: Vec<f64> = played
        .as_arr()
        .unwrap()
        .iter()
        .map(|n| (n.get("t").and_then(Value::as_f64).unwrap() * 1000.0).round() / 1000.0)
        .collect();
    assert_eq!(t, vec![0.0, 0.6, 1.0, 1.6]);
    assert_eq!(times(&midi(&s, &sid)), vec![0.0, 0.5, 1.0, 1.5]);
    // Global Amount at half: half way.
    run(&mut s, r#"{"cmd":"setGroovePool","amount":0.5}"#);
    // Commit writes it into the notes and takes it off.
    run(&mut s, &format!(r#"{{"cmd":"commitGroove","id":"{sid}"}}"#));
    let c = midi(&s, &sid);
    assert!(c.get("groove").is_none());
    assert_eq!(times(&c), vec![0.0, 0.55, 1.0, 1.55]);
    // Every step undoes and redoes exactly.
    let end = s.snapshot();
    while s.can_undo() {
        s.undo();
    }
    assert_eq!(s.snapshot(), Song::new_song("Grooves", NOW, 7).snapshot());
    while s.can_redo() {
        s.redo();
    }
    assert_eq!(s.snapshot(), end);
    let _ = start;
}

#[test]
fn files_import_and_export() {
    let (mut s, feel) = song_with_clip();
    let g = run(
        &mut s,
        &format!(r#"{{"cmd":"extractGroove","id":"{feel}"}}"#),
    );
    let gid = g.get("id").and_then(Value::as_str).unwrap();
    let pool = s.room().get("groove").cloned().unwrap();
    let text = query(&Value::Obj(ripple_song::obj![
        ("q", "file"),
        ("groove", gid),
        ("pool", pool)
    ]))
    .unwrap();
    let text = text.as_str().unwrap().to_string();
    assert!(text.contains("ripple-groove/1"));
    let mut cmd = ripple_song::obj![("cmd", "importGroove"), ("text", text.as_str())];
    cmd.insert("name", "Imported");
    let b = s.apply(&Value::Obj(cmd)).unwrap();
    assert_eq!(b.get("name").and_then(Value::as_str), Some("Imported"));
    assert_eq!(b.get("hits"), g.get("hits"));
    // Something else is refused, and changes nothing.
    let before = s.snapshot();
    let n = s.undo_labels().len();
    assert!(s
        .apply(&parse(r#"{"cmd":"importGroove","text":"<Ableton/>"}"#).unwrap())
        .is_err());
    assert_eq!(s.snapshot(), before);
    assert_eq!(s.undo_labels().len(), n);
}

#[test]
fn removing_a_groove_frees_its_clips() {
    let (mut s, feel) = song_with_clip();
    let g = run(
        &mut s,
        &format!(r#"{{"cmd":"extractGroove","id":"{feel}"}}"#),
    );
    let gid = g.get("id").and_then(Value::as_str).unwrap().to_string();
    run(
        &mut s,
        &format!(r#"{{"cmd":"setClipGroove","id":"{feel}","groove":"{gid}"}}"#),
    );
    let a = run(
        &mut s,
        r#"{"cmd":"addClip","lane":2,"at":0,"media":"m-1","seconds":4}"#,
    );
    let aid = a.get("id").and_then(Value::as_str).unwrap().to_string();
    run(
        &mut s,
        &format!(r#"{{"cmd":"setClipGroove","id":"{aid}","groove":"{gid}"}}"#),
    );
    assert_eq!(
        s.items()[0].get("groove").and_then(Value::as_str),
        Some(gid.as_str())
    );
    run(
        &mut s,
        &format!(r#"{{"cmd":"renameGroove","groove":"{gid}","name":"Pocket"}}"#),
    );
    let before = s.snapshot();
    run(
        &mut s,
        &format!(r#"{{"cmd":"removeGroove","groove":"{gid}"}}"#),
    );
    assert!(midi(&s, &feel).get("groove").is_none());
    assert!(s.items()[0].get("groove").is_none());
    let pool = s.room().get("groove").unwrap();
    assert_eq!(pool.get("custom").and_then(Value::as_arr).unwrap().len(), 0);
    s.undo();
    assert_eq!(s.snapshot(), before);
    // A groove that isn't in the pool can't be set; built-in ones can't be removed.
    assert!(s
        .apply(
            &parse(&format!(
                r#"{{"cmd":"setClipGroove","id":"{feel}","groove":"groove-zz"}}"#
            ))
            .unwrap()
        )
        .is_err());
    assert!(s
        .apply(&parse(r#"{"cmd":"removeGroove","groove":"swing8-54"}"#).unwrap())
        .is_err());
}

#[test]
fn audio_clips_extract_and_commit_to_warp_markers() {
    let mut s = Song::new_song("Audio", NOW, 3);
    let a = run(
        &mut s,
        r#"{"cmd":"addClip","lane":0,"at":0,"media":"m-1","seconds":2,"warp":{"on":true,"bpm":120}}"#,
    );
    let id = a.get("id").and_then(Value::as_str).unwrap().to_string();
    // Transients on 8ths, the off-beats a little late (seconds: 0.25 a beat-half at 120).
    let g = run(
        &mut s,
        &format!(
            r#"{{"cmd":"extractGroove","id":"{id}","hits":[0,0.3,0.5,0.8,1,1.3,1.5,1.8],"levels":[1,0.5,1,0.5,1,0.5,1,0.5]}}"#
        ),
    );
    let gid = g.get("id").and_then(Value::as_str).unwrap().to_string();
    let hits = g.get("hits").and_then(Value::as_arr).unwrap();
    assert_eq!(hits.len(), 8);
    assert_eq!(hits[1].as_arr().unwrap()[0].as_f64(), Some(0.6));
    assert_eq!(hits[1].as_arr().unwrap()[1].as_f64(), Some(64.0));
    run(
        &mut s,
        &format!(r#"{{"cmd":"setGroovePool","groove":"{gid}","changes":{{"base":0.5}}}}"#),
    );
    // A second, straight recording takes the groove and commits it as warp markers.
    let b = run(
        &mut s,
        r#"{"cmd":"addClip","lane":1,"at":0,"media":"m-2","seconds":2,"warp":{"on":true,"bpm":120}}"#,
    );
    let bid = b.get("id").and_then(Value::as_str).unwrap().to_string();
    run(
        &mut s,
        &format!(r#"{{"cmd":"setClipGroove","id":"{bid}","groove":"{gid}"}}"#),
    );
    run(
        &mut s,
        &format!(
            r#"{{"cmd":"commitGroove","id":"{bid}","hits":[0,0.25,0.5,0.75,1,1.25,1.5,1.75]}}"#
        ),
    );
    let item = s
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some(&bid))
        .unwrap();
    assert!(item.get("groove").is_none());
    let m = item
        .get("warp")
        .and_then(|w| w.get("markers"))
        .and_then(Value::as_arr)
        .unwrap();
    let at = |sec: f64| {
        m.iter()
            .find(|x| x.get("s").and_then(Value::as_f64) == Some(sec))
            .and_then(|x| x.get("b"))
            .and_then(Value::as_f64)
            .unwrap()
    };
    assert_eq!(at(0.0), 0.0);
    assert!((at(0.25) - 0.6).abs() < 1e-4, "{}", at(0.25));
    assert!((at(0.5) - 1.0).abs() < 1e-4);
    assert_eq!(at(2.0), 4.0);
    // As it plays before Commit (the page's question): the same places.
    let pts = query(&parse(&format!(
        r#"{{"q":"points","points":[[0,0],[4,96000]],"hits":[12000,24000,36000],"beat0":0,"groove":"{gid}","pool":{}}}"#,
        s.room().get("groove").unwrap().to_json()
    )).unwrap()).unwrap();
    let p1 = pts.as_arr().unwrap()[1].as_arr().unwrap();
    assert!((p1[0].as_f64().unwrap() - 0.6).abs() < 1e-9);
}

#[test]
fn set_groove_pool_writes_as_lite_js_did() {
    let mut s = Song::new_song("Pool", NOW, 1);
    run(
        &mut s,
        r#"{"cmd":"setGroovePool","amount":0.8,"groove":"swing16-62","changes":{"timing":0.5,"velocity":0.25}}"#,
    );
    assert_eq!(
        s.room().get("groove").unwrap().to_json(),
        r#"{"amount":0.8,"grooves":{"swing16-62":{"timing":0.5,"random":0,"velocity":0.25}}}"#
    );
    run(
        &mut s,
        r#"{"cmd":"setGroovePool","groove":"swing16-62","changes":{"quantize":0.5,"velocity":-2}}"#,
    );
    assert_eq!(
        s.room().get("groove").unwrap().to_json(),
        r#"{"amount":0.8,"grooves":{"swing16-62":{"timing":0.5,"random":0,"velocity":-1,"quantize":0.5}}}"#
    );
    let l = query(
        &parse(&format!(
            r#"{{"q":"list","pool":{}}}"#,
            s.room().get("groove").unwrap().to_json()
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(l.get("grooves").and_then(Value::as_arr).unwrap().len(), 10);
}
