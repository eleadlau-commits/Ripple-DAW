//! What the page needs of the song (docs/song.md phase 2; app/web/lite/songstore.js): the ops
//! applied, logged for its copy; a step taken back whole (a refused change); a change made
//! without a step; a history that no longer applies dropped rather than misapplied; the files
//! kept by the page and written back on save; positional edits of the lists.

use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn demo() -> Song {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/samples/demo.briktion"
    ))
    .unwrap();
    Song::open(&text, NOW, 7).unwrap()
}

fn cmd(s: &mut Song, text: &str) -> Value {
    s.apply(&parse(text).unwrap()).unwrap()
}

fn first_clip(s: &Song) -> String {
    s.items()
        .iter()
        .find(|i| i.get("at").is_some_and(|a| !a.is_null()))
        .and_then(|i| i.get("id"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string()
}

#[test]
fn the_log_holds_every_op_applied_in_order() {
    let mut s = demo();
    let id = first_clip(&s);
    s.set_logging(true);
    cmd(
        &mut s,
        &format!(r#"{{"cmd":"moveClip","id":"{id}","at":6}}"#),
    );
    let ops: Vec<Value> = s.take_log().iter().map(|o| o.to_value()).collect();
    assert!(!ops.is_empty());
    assert!(ops.iter().any(|o| o.get("r") == Some(&Value::from("items"))
        && o.get("key") == Some(&Value::from("at"))
        && o.get("value") == Some(&Value::Num(6.0))));
    assert!(s.take_log().is_empty(), "taken");
    // Undo logs the ops that take it back.
    s.undo();
    let back: Vec<Value> = s.take_log().iter().map(|o| o.to_value()).collect();
    assert_eq!(back.len(), ops.len());
    // Off: nothing is kept.
    s.set_logging(false);
    s.redo();
    assert!(s.take_log().is_empty());
    // A new item is logged with its value.
    s.set_logging(true);
    cmd(
        &mut s,
        r#"{"cmd":"addClip","lane":0,"at":9,"media":"m-x","seconds":1}"#,
    );
    let ops: Vec<Value> = s.take_log().iter().map(|o| o.to_value()).collect();
    let ins = ops
        .iter()
        .find(|o| o.get("op") == Some(&Value::from("listIns")))
        .unwrap();
    assert_eq!(ins.get("list"), Some(&Value::from("items")));
    assert_eq!(
        ins.get("value").and_then(|v| v.get("media")),
        Some(&Value::from("m-x"))
    );
}

#[test]
fn a_step_taken_back_whole_keeps_what_could_be_redone() {
    let mut s = demo();
    let id = first_clip(&s);
    cmd(&mut s, r#"{"cmd":"updateRoom","changes":{"title":"A"}}"#);
    s.undo();
    let before = s.snapshot();
    s.begin_step("Move");
    cmd(
        &mut s,
        &format!(r#"{{"cmd":"moveClip","id":"{id}","at":6}}"#),
    );
    cmd(&mut s, r#"{"cmd":"updateRoom","changes":{"title":"B"}}"#);
    assert!(s.abort_step());
    assert_eq!(s.snapshot(), before);
    assert!(s.can_redo(), "the redo stays");
    assert!(!s.abort_step(), "none open");
    // end_step says whether a step was made.
    s.begin_step("Nothing");
    assert!(!s.end_step());
    s.begin_step("Title");
    cmd(&mut s, r#"{"cmd":"updateRoom","changes":{"title":"C"}}"#);
    assert!(s.end_step());
    assert!(!s.can_redo());
}

#[test]
fn a_quiet_change_makes_no_step() {
    let mut s = demo();
    cmd(&mut s, r#"{"cmd":"updateRoom","changes":{"title":"A"}}"#);
    s.apply_quiet(
        &parse(r#"{"cmd":"set","target":"room","path":["bpmFollowed"],"value":97}"#).unwrap(),
    )
    .unwrap();
    assert_eq!(s.undo_labels().len(), 1);
    s.undo();
    assert_eq!(
        s.room().get("bpmFollowed"),
        Some(&Value::Num(97.0)),
        "kept through undo"
    );
    // Inside an open step it stays out of it.
    s.begin_step("Live");
    cmd(&mut s, r#"{"cmd":"updateRoom","changes":{"title":"B"}}"#);
    s.apply_quiet(&parse(r#"{"cmd":"set","target":"room","path":["q"],"value":1}"#).unwrap())
        .unwrap();
    s.end_step();
    s.undo();
    assert_eq!(s.room().get("q"), Some(&Value::Num(1.0)));
}

#[test]
fn a_history_that_no_longer_applies_is_dropped_not_misapplied() {
    let mut s = demo();
    let n = s.items().len();
    cmd(
        &mut s,
        r#"{"cmd":"set","target":{"list":"items","index":1},"path":["text"],"value":"x"}"#,
    );
    // Without a step, the lists change under it: the step's item is now past the end.
    s.apply_quiet(&parse(r#"{"cmd":"splice","list":"items","index":0,"remove":3}"#).unwrap())
        .unwrap();
    assert_eq!(s.items().len(), n - 3);
    assert!(n - 3 <= 1);
    let now = s.snapshot();
    assert_eq!(s.undo(), None);
    assert_eq!(s.snapshot(), now, "the song as it was");
    assert!(!s.can_undo() && !s.can_redo(), "the history dropped");
}

#[test]
fn files_kept_outside_are_written_back_on_save() {
    let mut s = demo();
    let whole = s.save(1.0);
    let files = s.take_files();
    assert_eq!(s.files().to_json(), "{}");
    assert_eq!(s.save_with_files(1.0, &files.to_json()), whole);
    // A file's head fields (a newer app's) come after the files, as they do in save.
    let text = whole.replacen('{', r#"{"future":{"a":[1,2]},"#, 1);
    let mut f = Song::open(&text, NOW, 7).unwrap();
    let saved = f.save(2.0);
    let files = f.take_files();
    assert_eq!(f.save_with_files(2.0, &files.to_json()), saved);
    assert!(saved.ends_with(r#""future":{"a":[1,2]}}"#));
}

#[test]
fn lists_are_edited_by_position() {
    let mut s = demo();
    let n = s.items().len();
    let first = s.items()[0].clone();
    cmd(
        &mut s,
        r#"{"cmd":"splice","list":"items","index":1,"remove":1,"insert":[{"id":"i-a","room":"r","kind":"words"},{"id":"i-b","room":"r","kind":"words"}]}"#,
    );
    assert_eq!(s.items().len(), n + 1);
    assert_eq!(s.items()[1].get("id"), Some(&Value::from("i-a")));
    assert_eq!(s.items()[0], first);
    assert_eq!(
        s.item(&Value::from("i-b")).and_then(|i| i.get("kind")),
        Some(&Value::from("words"))
    );
    cmd(
        &mut s,
        r#"{"cmd":"set","target":{"list":"items","index":2},"path":[],"value":{"id":"i-b","room":"r","kind":"memo"}}"#,
    );
    assert_eq!(
        s.item(&Value::from("i-b")).and_then(|i| i.get("kind")),
        Some(&Value::from("memo"))
    );
    assert!(s
        .apply(
            &parse(r#"{"cmd":"set","target":{"list":"items","index":999},"path":["x"],"value":1}"#)
                .unwrap()
        )
        .is_err());
    assert!(s
        .apply(&parse(r#"{"cmd":"splice","list":"items","index":0,"insert":[3]}"#).unwrap())
        .is_err());
    s.undo();
    s.undo();
    assert_eq!(s.items().len(), n);
}
