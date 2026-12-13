//! The last of the song logic (cmd/mapping.rs, cmd/room.rs, M31 songlast): MIDI mappings, static
//! values, the fixed devices' fields, Custom Layouts, the draft and Restore version, each one
//! undo step undone and redone exactly; a live gesture is one step, and a refused edit inside
//! it is rolled back without closing it. (Byte-for-byte agreement with the JavaScript they
//! replaced: core/tests/song-last.test.js.)

use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn run(s: &mut Song, c: &str) -> Value {
    s.apply(&parse(c).unwrap()).unwrap()
}

fn song() -> Song {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut s = Song::new_song("Last", NOW, 3);
    run(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"sends":[0.2,0.3]}}"#,
    );
    run(&mut s, r#"{"cmd":"addReturn","kind":"delay"}"#);
    run(&mut s, r#"{"cmd":"insertDevice","lane":1,"kind":"eq"}"#);
    run(&mut s, r#"{"cmd":"insertDevice","lane":1,"kind":"comp"}"#);
    s
}

#[test]
fn every_command_is_one_step_undone_and_redone_exactly() {
    let mut s = song();
    let start = s.snapshot();
    let cmds = [
        r#"{"cmd":"addMapping","mapping":{"type":"cc","channel":0,"number":7,"target":"track:0:gain","later":1}}"#,
        r#"{"cmd":"addMapping","mapping":{"type":"note","channel":2,"number":60,"target":"transport:play"}}"#,
        r#"{"cmd":"updateMapping","index":0,"changes":{"min":0.2,"max":0.8}}"#,
        r#"{"cmd":"unmapTarget","target":"transport:play"}"#,
        r#"{"cmd":"setStaticValue","lane":0,"key":"gain","value":0.4}"#,
        r#"{"cmd":"setStaticValue","lane":0,"key":"pan","value":-0.5}"#,
        r#"{"cmd":"setStaticValue","lane":0,"key":"sendB","value":0.7}"#,
        r#"{"cmd":"setStaticValue","lane":1,"key":"eqLow","value":6}"#,
        r#"{"cmd":"setTrackPart","lane":1,"changes":{"comp":{"on":true,"threshold":-20}}}"#,
        r#"{"cmd":"addSurfaceLayout","name":"Pads","pads":[{"note":36,"x":1}]}"#,
        r#"{"cmd":"setDraft","media":"m-d","mime":"audio/wav","seconds":12,"name":"Draft"}"#,
        r#"{"cmd":"setRenderMatrix","matrix":{"on":false}}"#,
        r#"{"cmd":"setAraArchives","list":[{"id":"a","data":"x"}]}"#,
        r#"{"cmd":"updateRoom","changes":{"title":"Renamed"}}"#,
    ];
    let mut states = vec![start];
    for c in &cmds {
        let before = s.undo_labels().len();
        run(&mut s, c);
        let now = s.snapshot();
        if now == *states.last().unwrap() {
            assert_eq!(s.undo_labels().len(), before, "no change, no step: {c}");
            continue;
        }
        assert_eq!(s.undo_labels().len(), before + 1, "one step: {c}");
        states.push(now);
    }
    assert!(states.len() > 10, "most of them change the song");
    let n = states.len() - 1;
    for k in (0..n).rev() {
        s.undo();
        assert_eq!(s.snapshot(), states[k], "undone step {k}");
    }
    for st in states.iter().skip(1) {
        s.redo();
        assert_eq!(&s.snapshot(), st);
    }
}

#[test]
fn a_layout_keeps_what_it_does_not_know_and_goes() {
    let mut s = song();
    // A layout saved by a later app, with a field this one does not know.
    run(
        &mut s,
        r#"{"cmd":"updateRoom","changes":{"surfaceLayouts":[{"id":"sl-1","name":"Mine","future":[1,2]}]}}"#,
    );
    let id = "sl-1";
    run(
        &mut s,
        &format!(
            r#"{{"cmd":"updateSurfaceLayout","id":"{id}","changes":{{"name":"Ours","pad":3,"note":40}}}}"#
        ),
    );
    assert!(s.snapshot().contains("Ours"));
    assert!(s.snapshot().contains(r#""future":[1,2]"#));
    run(
        &mut s,
        &format!(r#"{{"cmd":"removeSurfaceLayout","id":"{id}"}}"#),
    );
    assert!(!s.snapshot().contains("Ours"));
}

#[test]
fn restore_version_puts_the_room_back_in_one_step() {
    let mut s = song();
    let room = s.room().clone();
    let before = s.snapshot();
    run(
        &mut s,
        r#"{"cmd":"updateRoom","changes":{"title":"Later"}}"#,
    );
    run(
        &mut s,
        r#"{"cmd":"setStaticValue","lane":0,"key":"gain","value":0.1}"#,
    );
    let later = s.snapshot();
    let steps = s.undo_labels().len();
    let c = Value::Obj(ripple_song::obj![
        ("cmd", "restoreVersion"),
        ("room", room.clone())
    ]);
    assert_ne!(s.apply(&c).unwrap(), Value::Null);
    assert_eq!(s.snapshot(), before, "the room as it was");
    assert_eq!(s.undo_labels().len(), steps + 1);
    s.undo();
    assert_eq!(s.snapshot(), later);
    let mut other = room;
    if let Value::Obj(o) = &mut other {
        o.insert("id", "someone-else");
    }
    let c = Value::Obj(ripple_song::obj![
        ("cmd", "restoreVersion"),
        ("room", other)
    ]);
    assert_eq!(s.apply(&c).unwrap(), Value::Null, "another room: nothing");
}

#[test]
fn a_live_gesture_is_one_step_and_a_refused_edit_is_rolled_back() {
    let mut s = song();
    let start = s.snapshot();
    let steps = s.undo_labels().len();
    s.begin_step("MIDI");
    for v in [0.1, 0.2, 0.3] {
        run(
            &mut s,
            &format!(r#"{{"cmd":"setMaster","changes":{{"crossfader":{v}}}}}"#),
        );
    }
    let kept = s.snapshot();
    let mark = s.step_mark();
    run(
        &mut s,
        r#"{"cmd":"setStaticValue","lane":0,"key":"gain","value":0.9}"#,
    );
    assert_ne!(s.snapshot(), kept);
    assert!(s.rollback_step(mark));
    assert_eq!(s.snapshot(), kept, "the refused edit is gone");
    assert!(!s.rollback_step(mark), "nothing more to roll back");
    assert!(s.end_step());
    assert_eq!(s.undo_labels().len(), steps + 1, "one step");
    s.undo();
    assert_eq!(s.snapshot(), start);
    s.redo();
    assert_eq!(s.snapshot(), kept);
}
