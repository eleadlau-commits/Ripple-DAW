//! The track family (tracks.rs) and the lane rules (lite.rs Lanes): what each does to a song,
//! exact undo, and the routing fix. The differential tests against core/lite.js are in
//! core/tests/lanes.test.js.

use ripple_song::json::Value;
use ripple_song::lite::{Holder, Lanes, Route};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn cmd(s: &mut Song, text: &str) -> Value {
    s.apply_json(text).unwrap()
}
fn tracks(s: &Song) -> String {
    s.room()
        .get("tracks")
        .map(|t| t.to_json())
        .unwrap_or_default()
}

#[test]
fn set_track_writes_what_differs_from_a_new_track_in_order() {
    let mut s = Song::new_song("T", NOW, 1);
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":2,"changes":{"pan":0.5,"name":"Bass","gain":9}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":2,"name":"Bass","gain":4,"pan":0.5}]"#
    );
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":2,"tap":"pre"}}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":0,"input":{"from":2,"tap":"pre"}},{"lane":2,"name":"Bass","gain":4,"pan":0.5}]"#
    );
    // Back to a new track's: the entry goes.
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":null,"tap":"mixer"}}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":2,"name":"Bass","gain":4,"pan":0.5}]"#
    );
    // Not a mixer field: refused, nothing changed.
    assert!(s
        .apply_json(r#"{"cmd":"setTrack","lane":2,"changes":{"eq":{"on":true}}}"#)
        .is_err());
    s.undo();
    s.undo();
    assert_eq!(
        tracks(&s),
        r#"[{"lane":2,"name":"Bass","gain":4,"pan":0.5}]"#
    );
}

#[test]
fn insert_move_group_delete_renumber_and_undo_exactly() {
    let mut s = Song::new_song("T", NOW, 1);
    for l in 0..10 {
        cmd(
            &mut s,
            &format!(r#"{{"cmd":"setTrack","lane":{l},"changes":{{"name":"T{l}"}}}}"#),
        );
    }
    cmd(
        &mut s,
        r#"{"cmd":"addClip","lane":5,"at":1,"media":"m","seconds":2}"#,
    );
    let start = s.snapshot();
    let before = s.undo_labels().len();
    let ins = cmd(&mut s, r#"{"cmd":"insertTrack","lane":3}"#);
    assert_eq!(ins.get("value"), Some(&Value::Num(3.0)));
    assert_eq!(
        s.items()[0].get("lane"),
        Some(&Value::Num(6.0)),
        "the clip moved with its track"
    );
    let g = cmd(&mut s, r#"{"cmd":"groupTracks","lanes":[0,1]}"#);
    assert_eq!(g.get("value"), Some(&Value::Num(0.0)));
    let lanes = Lanes::of_song(&s);
    assert_eq!(lanes.group_members(0), vec![1, 2]);
    assert_eq!(
        lanes.clip_lane(0.0),
        Some(1.0),
        "a clip aimed at the group lands on its first track"
    );
    cmd(&mut s, r#"{"cmd":"moveTracks","lanes":[0],"to":8}"#);
    cmd(&mut s, r#"{"cmd":"deleteTracks","lanes":[2]}"#);
    cmd(&mut s, r#"{"cmd":"ungroup","lane":5}"#);
    let end = s.snapshot();
    let n = s.undo_labels().len() - before;
    assert!(n >= 4);
    for _ in 0..n {
        s.undo();
    }
    assert_eq!(s.snapshot(), start);
    for _ in 0..n {
        s.redo();
    }
    assert_eq!(s.snapshot(), end);
}

fn route(output: Option<usize>, group: bool, keys: &[usize]) -> Route {
    Route {
        group,
        output,
        input: -1,
        holders: vec![Holder {
            listens: true,
            from: keys.to_vec(),
        }],
        ..Default::default()
    }
}

#[test]
fn the_routing_fix_lets_go_of_what_cannot_be() {
    // 0 into 1 (not a group: let go); 2 into 3 (a group); 3's compressor hears 2 (2 plays into
    // 3 already: fine), 2's hears 3 (a loop: let go).
    let mut l = Lanes {
        t: vec![
            route(Some(1), false, &[]),
            route(None, false, &[1]),
            route(Some(3), false, &[3]),
            route(None, true, &[2]),
        ],
    };
    assert!(l.loops());
    l.fix();
    assert!(!l.loops());
    assert_eq!(l.t[0].output, None);
    assert_eq!(
        l.t[1].holders[0].from,
        Vec::<usize>::new(),
        "itself: let go"
    );
    assert_eq!(
        l.t[2].holders[0].from,
        Vec::<usize>::new(),
        "the loop: let go"
    );
    assert_eq!(l.t[3].holders[0].from, vec![2]);
    assert!(
        !l.fits(2, false, Some(3), None),
        "2 can't hear 3: 3 hears 2"
    );
    assert!(!l.fits(3, true, Some(2), None), "3 can't send into 2");
    assert_eq!(Lanes::decode(&l.encode()), Some(l));
}

/// A song of `n` tracks as check-lite's big set has them: named, every other one with an
/// instrument's settings and a MIDI clip.
fn big_set(n: usize) -> Song {
    let mut s = Song::new_song("Big", NOW, 1);
    let synth = r#"{"osc":"saw","cutoff":0.7,"res":0.2,"env":{"a":0.01,"d":0.3,"s":0.6,"r":0.4},"lfo":{"rate":2,"depth":0}}"#;
    let list: Vec<String> = (0..n)
        .map(|l| {
            if l % 2 == 1 {
                format!(r#"{{"lane":{l},"name":"T{l}","instrument":"synth","synth":{synth}}}"#)
            } else {
                format!(r#"{{"lane":{l},"name":"T{l}"}}"#)
            }
        })
        .collect();
    cmd(
        &mut s,
        &format!(
            r#"{{"cmd":"updateRoom","changes":{{"tracks":[{}]}}}}"#,
            list.join(",")
        ),
    );
    for l in (1..n).step_by(2) {
        cmd(
            &mut s,
            &format!(
                r#"{{"cmd":"addMidiClip","lane":{l},"at":{},"len":2}}"#,
                l % 8
            ),
        );
    }
    s
}

#[test]
fn a_renumbering_logs_the_fields_that_change_not_the_tracks() {
    // What the page's copy replays after Insert or Group in a 200-track song: each track's new
    // lane (and the colour or name keepLooks writes down), each MIDI clip's lane; never a whole
    // track or clip again (M29 referee: 1,245 ops of whole tracks, 10 ms to read on the page).
    for (c, n) in [
        (r#"{"cmd":"insertTrack","lane":3}"#, 1),
        (r#"{"cmd":"groupTracks","lanes":[10,11,12]}"#, 4),
    ] {
        let mut s = big_set(200);
        let before = s.room().to_json();
        s.set_logging(true);
        cmd(&mut s, c);
        let log = s.take_log();
        let whole = log
            .iter()
            .map(|o| o.to_value())
            .filter(|o| {
                o.get("path").and_then(|p| p.as_arr()).is_some_and(|p| {
                    p.first() == Some(&Value::from("tracks"))
                        || p.first() == Some(&Value::from("midi"))
                }) && matches!(o.get("value"), Some(Value::Obj(_)) | Some(Value::Arr(_)))
            })
            .count();
        // Only the tracks the command itself sets write an object (the new track, its members'
        // Audio To): none for the renumbering.
        assert!(whole <= n, "{c}: {whole} ops write a whole value");
        // A number or a short string each, but for those few.
        let text = ripple_song::song::ops_json(&log);
        assert!(
            text.len() < log.len() * 80 + n * 400,
            "{c}: {} bytes for {} ops",
            text.len(),
            log.len()
        );
        // Undone exactly, by as small ops.
        s.undo();
        assert_eq!(s.room().to_json(), before, "{c}: undone");
        let back = s.take_log();
        assert!(ripple_song::song::ops_json(&back).len() < back.len() * 80 + n * 400);
    }
}

/// gaps-found 7: an audio track records input 1 mono unless it names another input or a pair;
/// that is saved only then, and goes when the track takes Audio From another track.
#[test]
fn a_track_names_the_interface_input_it_records() {
    let mut s = Song::new_song("T", NOW, 1);
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":null,"channel":1}}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":0,"input":{"from":null,"tap":"mixer","channel":1}}]"#
    );
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"channel":0,"stereo":true}}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":0,"input":{"from":null,"tap":"mixer","channel":0,"stereo":true}}]"#
    );
    // Another track's sound: the interface's input isn't kept.
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":2,"out":null}}}"#,
    );
    assert_eq!(
        tracks(&s),
        r#"[{"lane":0,"input":{"from":2,"tap":"mixer"}}]"#
    );
    // Input 1 mono again: nothing saved. Nonsense is input 1.
    cmd(
        &mut s,
        r#"{"cmd":"setTrack","lane":0,"changes":{"input":{"from":null,"channel":-3,"stereo":false}}}"#,
    );
    assert_eq!(tracks(&s), "[]");
    s.undo();
    assert_eq!(
        tracks(&s),
        r#"[{"lane":0,"input":{"from":2,"tap":"mixer"}}]"#
    );
    // What a native UI arms the track with.
    use ripple_song::json::parse;
    use ripple_song::tracks::interface_input;
    let i = |t: &str| interface_input(Some(&parse(t).unwrap()));
    assert_eq!(interface_input(None), Some((0, false)));
    assert_eq!(
        i(r#"{"from":null,"channel":2,"stereo":true}"#),
        Some((2, true))
    );
    assert_eq!(i(r#"{"from":3}"#), None);
    assert_eq!(i(r#"{"from":"link"}"#), None);
}
