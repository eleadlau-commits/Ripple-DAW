//! A slot's takes and its comp (N7f: the native Session View comps a slot's loop recording as
//! the page's slottakes-ui.js does): lite.js slotTakeLength, compSpans, compTakeOf and
//! compNotesIn.

use ripple_song::json::{parse, Obj, Value};
use ripple_song::session::{comp_notes_in, comp_spans, comp_take_of, slot_take_length};

fn slot(s: &str) -> Obj {
    parse(s).unwrap().as_obj().unwrap().clone()
}

fn audio() -> Obj {
    slot(
        r#"{"kind":"audio","loop":4,"takes":[{"id":"t1","seconds":2},{"id":"t2","seconds":1.9}],"comp":[{"from":0,"to":1.9,"take":"t2"}]}"#,
    )
}

fn spans(v: &[Value]) -> Vec<(f64, f64, String)> {
    v.iter()
        .map(|c| {
            (
                c.get("from").and_then(Value::as_f64).unwrap(),
                c.get("to").and_then(Value::as_f64).unwrap(),
                c.get("take").and_then(Value::as_str).unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn an_audio_slots_takes_are_as_long_as_its_shortest() {
    assert_eq!(slot_take_length(&audio()), 1.9);
    let m = slot(r#"{"kind":"midi","loop":8,"takes":[{"id":"t1","notes":[]}]}"#);
    assert_eq!(slot_take_length(&m), 8.0);
    assert_eq!(slot_take_length(&slot(r#"{"kind":"audio"}"#)), 0.0);
}

#[test]
fn a_range_comped_from_a_take_splits_the_span_under_it() {
    let s = audio();
    let c = comp_spans(&s, "t1", 0.5, 1.0).unwrap();
    assert_eq!(
        spans(&c),
        vec![
            (0.0, 0.5, "t2".into()),
            (0.5, 1.0, "t1".into()),
            (1.0, 1.9, "t2".into())
        ]
    );
    // Backwards and past the end are the same range, kept inside the takes.
    let c = comp_spans(&s, "t1", 3.0, 1.0).unwrap();
    assert_eq!(
        spans(&c),
        vec![(0.0, 1.0, "t2".into()), (1.0, 1.9, "t1".into())]
    );
    // The take already playing there changes nothing; nor does an unknown take or a sliver.
    assert!(comp_spans(&s, "t2", 0.2, 0.8).is_none());
    assert!(comp_spans(&s, "t9", 0.2, 0.8).is_none());
    assert!(comp_spans(&s, "t1", 0.2, 0.201).is_none());
}

#[test]
fn the_take_under_a_point_and_a_midi_comps_notes() {
    let mut s = audio();
    s.insert(
        "comp",
        parse(r#"[{"from":0,"to":1,"take":"t1"},{"from":1,"to":1.9,"take":"t2"}]"#).unwrap(),
    );
    assert_eq!(comp_take_of(&s, 0.5).as_deref(), Some("t1"));
    assert_eq!(comp_take_of(&s, 1.0).as_deref(), Some("t2"));
    assert_eq!(comp_take_of(&s, 5.0), None);
    let m = slot(
        r#"{"kind":"midi","loop":4,"notes":[{"t":0,"d":1,"p":60,"v":100},{"t":2,"d":1,"p":62,"v":100}],
            "takes":[{"id":"t1","notes":[{"t":0.5,"d":1,"p":48,"v":90},{"t":2.5,"d":1,"p":50,"v":90}]}]}"#,
    );
    let n = comp_notes_in(&m, "t1", 2.0, 4.0);
    let pitches: Vec<f64> = n
        .iter()
        .map(|x| x.get("p").and_then(Value::as_f64).unwrap())
        .collect();
    // The note at 2 is replaced by the take's at 2.5; the one at 0 stays.
    assert_eq!(pitches, vec![60.0, 50.0]);
}
