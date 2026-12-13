//! Recording and capture (cmd/rec.rs, M30 songrec): each command one undo step, undone and
//! redone exactly, in a song with a tempo map, instrument tracks, MIDI clips and a session.
//! (Byte-for-byte agreement with the JavaScript they replaced: core/tests/song-rs-rec.test.js.)

use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn run(s: &mut Song, c: &str) -> Value {
    s.apply(&parse(c).unwrap()).unwrap()
}

fn song() -> Song {
    let mut s = Song::new_song("Rec", NOW, 3);
    run(
        &mut s,
        r#"{"cmd":"updateRoom","changes":{"tracks":[{"lane":1,"instrument":{}},{"lane":3,"instrument":{}},{"lane":4,"group":true}]}}"#,
    );
    run(
        &mut s,
        r#"{"cmd":"setTempo","changes":{"bpm":97.3,"points":[{"b":6,"bpm":141,"ramp":true}]}}"#,
    );
    run(
        &mut s,
        r#"{"cmd":"addMidiClip","lane":1,"at":2,"len":3,"notes":[{"p":60,"t":0.5,"d":1,"v":90}]}"#,
    );
    run(
        &mut s,
        r#"{"cmd":"addClip","lane":0,"at":1,"media":"m-a","seconds":4,"warp":{"on":true,"bpm":100}}"#,
    );
    s
}

#[test]
fn every_command_is_one_step_undone_and_redone_exactly() {
    let mut s = song();
    let start = s.snapshot();
    let clip = s.room().get("midi").unwrap().as_arr().unwrap()[0]
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let audio = s.items()[0]
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let cmds = [
        r#"{"cmd":"recordMidi","lanes":[1,3,0],"from":1.5,"to":4.25,"notes":[{"p":62,"t":1.7,"d":0.4,"v":100,"x":{"bend":[[0,0],[0.2,1.5]]}},{"p":64,"t":3.1,"d":2,"v":80}],"grid":0.25,"merge":true,"cc":{"cc1":[[0,10],[1,90]]}}"#.to_string(),
        r#"{"cmd":"recordMidi","lanes":[3],"from":8,"to":12,"notes":[{"p":50,"t":8.2,"d":0.4,"v":100}],"name":"Captured"}"#.to_string(),
        r#"{"cmd":"captureLoop","lanes":[1],"at":5.5,"bars":2,"notes":[{"p":60,"t":0,"d":1,"v":100}],"bpm":128}"#.to_string(),
        r#"{"cmd":"captureSlots","lanes":[1,3,0],"notes":[{"p":61,"t":7,"d":0.3,"v":70}],"at":6.5,"to":9,"grid":0.5,"from":1}"#.to_string(),
        r#"{"cmd":"recordSlot","lane":3,"scene":"scene-2","at":48000,"end":432000,"rate":48000,"notes":[{"p":60,"t":0.1,"d":0.5,"v":100},{"p":67,"t":2.5,"d":0.5,"v":100},{"p":64,"t":5,"d":2,"v":100}],"passes":[{"from":48000,"to":144000},{"from":144000,"to":240000},{"from":240000,"to":336000},{"from":336000,"to":432000}],"pass":96000,"take":2,"name":"Recording 1"}"#.to_string(),
        format!(r#"{{"cmd":"clipToSlot","id":"{clip}","lane":1,"scene":"scene-3"}}"#),
        format!(r#"{{"cmd":"clipToSlot","id":"{audio}","lane":0,"scene":"scene-3"}}"#),
        r#"{"cmd":"slotToArrangement","lane":0,"slot":{"kind":"audio","media":"m-l","seconds":2,"loop":4,"gain":0.5,"fadeIn":0.1,"warp":{"on":true,"bpm":120}},"at":10.3,"base":9,"end":19}"#.to_string(),
        r#"{"cmd":"slotToArrangement","lane":1,"slot":{"kind":"midi","notes":[{"p":60,"t":0,"d":5,"v":90},{"p":72,"t":3,"d":1,"v":90}],"loop":4,"envelopes":{"gain":[[0,1],[2,0.3]]}},"at":10.3,"base":9,"end":19}"#.to_string(),
        r#"{"cmd":"setSlotEnvelope","lane":1,"scene":"scene-3","key":"pan","points":[[0,-1],[2,1]]}"#.to_string(),
        r#"{"cmd":"compToArrangement","lane":3,"scene":"scene-2","at":20}"#.to_string(),
    ];
    let mut states = vec![start.clone()];
    for c in &cmds {
        let before = s.undo_labels().len();
        run(&mut s, c);
        assert_eq!(s.undo_labels().len(), before + 1, "one step: {c}");
        states.push(s.snapshot());
    }
    for k in (0..cmds.len()).rev() {
        s.undo();
        assert_eq!(s.snapshot(), states[k], "undone back to before {}", cmds[k]);
    }
    for (k, st) in states.iter().enumerate().skip(1) {
        s.redo();
        assert_eq!(&s.snapshot(), st, "redone {}", cmds[k - 1]);
    }
}

#[test]
fn a_take_over_a_clip_goes_into_it_with_overdub() {
    let mut s = song();
    let made = run(
        &mut s,
        r#"{"cmd":"recordMidi","lanes":[1],"from":1,"to":6,"notes":[{"p":72,"t":3,"d":0.5,"v":100}],"merge":true}"#,
    );
    let c = &made.as_arr().unwrap()[0];
    assert_eq!(
        s.room().get("midi").unwrap().as_arr().unwrap().len(),
        1,
        "no new clip"
    );
    assert_eq!(
        c.get("notes").unwrap().as_arr().unwrap().len(),
        2,
        "the old note and the new"
    );
    assert!(
        (c.get("at").unwrap().as_f64().unwrap() - 1.0).abs() < 1e-6,
        "grown to the take's start"
    );
    // Not an instrument track, or not merged: nothing, or a clip of its own.
    let made = run(
        &mut s,
        r#"{"cmd":"recordMidi","lanes":[0,1],"from":1,"to":6,"notes":[{"p":72,"t":3,"d":0.5,"v":100}]}"#,
    );
    assert_eq!(made.as_arr().unwrap()[0], Value::Null);
    assert_eq!(s.room().get("midi").unwrap().as_arr().unwrap().len(), 2);
}

#[test]
fn end_follow_is_one_step_back_to_where_following_began() {
    let mut s = song();
    let begun = s.snapshot();
    for bpm in [100.0, 104.5, 110.0] {
        s.apply_quiet(
            &parse(&format!(
                r#"{{"cmd":"setTempo","changes":{{"bpm":{bpm}}}}}"#
            ))
            .unwrap(),
        )
        .unwrap();
    }
    let undos = s.undo_labels().len();
    let now = s.snapshot();
    assert_ne!(now, begun);
    assert_eq!(
        run(&mut s, r#"{"cmd":"endFollow","bpm":97.3}"#),
        Value::Bool(true)
    );
    assert_eq!(s.snapshot(), now, "the song as it is");
    assert_eq!(s.undo_labels().len(), undos + 1);
    s.undo();
    let back = s.snapshot();
    assert!(
        back.contains(r#""bpm":97.3"#),
        "undone: the tempo following began at"
    );
    s.redo();
    assert_eq!(s.snapshot(), now);
    let mut plain = Song::new_song("Plain", NOW, 1);
    run(&mut plain, r#"{"cmd":"setTempo","changes":{"bpm":120}}"#);
    assert_eq!(
        run(&mut plain, r#"{"cmd":"endFollow","bpm":120}"#),
        Value::Null,
        "already there: no step"
    );
}
