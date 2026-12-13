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
