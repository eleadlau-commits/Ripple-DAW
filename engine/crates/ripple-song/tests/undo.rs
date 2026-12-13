//! Every edit is a command with exact undo: random commands (every kind, generic ones too),
//! then everything undone step by step back to each earlier state exactly, and redone forward
//! again; a command that fails changes nothing; live steps join into one.

use ripple_song::js::Rng;
use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn demo() -> String {
    std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../core/samples/demo.briktion"
    ))
    .unwrap()
}

struct R(Rng);
impl R {
    fn f(&mut self) -> f64 {
        self.0.next_f64()
    }
    fn int(&mut self, n: usize) -> usize {
        (self.f() * n as f64) as usize
    }
    fn pick(&mut self, v: &[String]) -> String {
        if v.is_empty() {
            "none".into()
        } else {
            v[self.int(v.len())].clone()
        }
    }
}

fn ids(list: &[Value], kind: Option<&str>) -> Vec<String> {
    list.iter()
        .filter(|i| kind.is_none_or(|k| i.get("kind") == Some(&Value::from(k))))
        .filter_map(|i| i.get("id").and_then(Value::as_str).map(String::from))
        .collect()
}

fn random_command(r: &mut R, s: &Song) -> String {
    let items = s.items();
    let all = ids(items, None);
    let memo = ids(items, Some("memo"));
    let words: Vec<String> = ids(items, Some("lyrics"))
        .into_iter()
        .chain(ids(items, Some("words")))
        .collect();
    let midi = s
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map(|a| ids(a, None))
        .unwrap_or_default();
    let markers = s
        .room()
        .get("markers")
        .and_then(Value::as_arr)
        .map(|a| ids(a, None))
        .unwrap_or_default();
    let layers = s
        .room()
        .get("layers")
        .and_then(Value::as_arr)
        .map(|a| ids(a, None))
        .unwrap_or_default();
    let comments = ids(s.comments(), None);
    let n = r.int(1000);
    let (a, b, c) = (r.pick(&all), r.pick(&memo), r.pick(&words));
    let (m, k, l, cm) = (
        r.pick(&midi),
        r.pick(&markers),
        r.pick(&layers),
        r.pick(&comments),
    );
    let x = r.f() * 40.0;
    match r.int(30) {
        0 => format!(
            r#"{{"cmd":"addClip","lane":{},"at":{x},"media":"m-{n}","seconds":2}}"#,
            n % 12
        ),
        1 => format!(
            r#"{{"cmd":"moveClip","id":"{b}","at":{x},"lane":{}}}"#,
            n % 9
        ),
        2 => format!(
            r#"{{"cmd":"setWarp","id":"{b}","changes":{{"on":true,"bpm":{},"markers":[{{"s":0,"b":0}},{{"s":1,"b":{x}}}]}}}}"#,
            60 + n % 100
        ),
        3 => format!(
            r#"{{"cmd":"removeClip","id":"{}"}}"#,
            if n.is_multiple_of(2) { &b } else { &m }
        ),
        4 => format!(
            r#"{{"cmd":"addMidiClip","lane":{},"at":{x},"len":4,"notes":[{{"p":{},"t":1,"d":0.5,"v":90}},{{"p":60,"t":0}}]}}"#,
            n % 8,
            30 + n % 60
        ),
        5 => format!(
            r#"{{"cmd":"updateMidi","id":"{m}","changes":{{"notes":[{{"p":{},"t":{x},"d":1}}],"groove":"swing16-62","scale":{{"on":true}}}}}}"#,
            n % 128
        ),
        6 => format!(
            r#"{{"cmd":"makeItem","fields":{{"kind":"lyrics","text":"w{n}","anchor":{{"to":"ruler","t":{x}}}}}}}"#
        ),
        7 => format!(
            r#"{{"cmd":"updateItem","id":"{a}","changes":{{"x":{n},"text":"t{n}"}},"unset":["color"]}}"#
        ),
        8 => format!(r#"{{"cmd":"removeItem","id":"{a}","places":{{"{c}":{{"x":1,"y":2}}}}}}"#),
        9 => format!(r#"{{"cmd":"addTake","item":"{b}","media":"m-t{n}","seconds":3}}"#),
        10 => format!(r#"{{"cmd":"addVersion","item":"{c}","text":"v{n}"}}"#),
        11 => format!(
            r#"{{"cmd":"setAnchor","item":"{c}","anchor":{{"to":"{}","t":{x},"level":true}}}}"#,
            if n.is_multiple_of(2) { "ruler" } else { &b }
        ),
        12 => format!(
            r#"{{"cmd":"shiftAfter","from":{},"by":{}}}"#,
            n % 30,
            (n % 7) as f64 - 3.5
        ),
        13 => format!(r#"{{"cmd":"link","from":"{a}","to":"{}"}}"#, r.pick(&all)),
        14 => format!(r#"{{"cmd":"grow","from":"{a}","fields":{{"kind":"words","text":"g"}}}}"#),
        15 => format!(r#"{{"cmd":"addMarker","t":{x},"name":"S{n}"}}"#),
        16 => format!(r#"{{"cmd":"removeMarker","id":"{k}"}}"#),
        17 => format!(r#"{{"cmd":"addComment","target":"{a}","text":"c{n}","x":{x},"y":3}}"#),
        18 => format!(r#"{{"cmd":"removeLayer","layer":"{l}"}}"#),
        19 => format!(
            r#"{{"cmd":"updateComment","id":"{cm}","changes":{{"text":"e{n}","target":"room"}}}}"#
        ),
        20 => format!(r#"{{"cmd":"addTag","name":"tag{}"}}"#, n % 4),
        21 => format!(
            r#"{{"cmd":"set","target":"room","path":["tracks"],"value":[{{"lane":{},"gain":0.5,"group":true}}]}}"#,
            n % 4
        ),
        22 => format!(
            r#"{{"cmd":"set","target":{{"item":"{a}"}},"path":["deep"],"value":{{"x":[1,{{"y":{n}}}]}}}}"#
        ),
        23 => format!(r#"{{"cmd":"unset","target":{{"item":"{a}"}},"path":["x"]}}"#),
        24 => format!(
            r#"{{"cmd":"insert","target":"room","path":["markers"],"index":0,"value":{{"id":"k-{n}","t":0,"name":"Ins"}}}}"#
        ),
        25 => format!(
            r#"{{"cmd":"setApp","app":"workspace","key":"k{}","value":{n}}}"#,
            n % 3
        ),
        26 => format!(
            r#"{{"cmd":"batch","cmds":[{{"cmd":"addMarker","t":1}},{{"cmd":"addClip","lane":1,"at":{x},"media":"m","seconds":1}}]}}"#
        ),
        27 => {
            format!(r#"{{"cmd":"set","target":"room","path":["markers",0,"name"],"value":"N{n}"}}"#)
        }
        28 => format!(
            r#"{{"cmd":"updateRoom","changes":{{"title":"T{n}","ruler":{{"angle":{n}}}}},"unset":["color"]}}"#
        ),
        _ => format!(r#"{{"cmd":"trimClip","id":"{b}","start":0.1,"end":{x}}}"#),
    }
}

fn exercise(text: &str, seed: u32, steps: usize) {
    let mut s = Song::open(text, NOW, seed).unwrap();
    s.undo_limit = 10_000;
    let mut r = R(Rng::new(seed));
    let mut states = vec![s.snapshot()];
    let mut made = 0;
    for i in 0..steps {
        let c = random_command(&mut r, &s);
        let before = s.snapshot();
        let had = s.undo_labels().len();
        let mut v = parse(&c).unwrap();
        v.as_obj_mut().unwrap().insert("now", NOW + i as f64);
        match s.apply(&v) {
            Ok(_) => {}
            Err(_) => assert_eq!(
                s.snapshot(),
                before,
                "a failed command changes nothing: {c}"
            ),
        }
        if s.undo_labels().len() > had {
            states.push(s.snapshot());
            made += 1;
        } else {
            assert_eq!(
                s.snapshot(),
                before,
                "a command that made no step changed nothing: {c}"
            );
        }
    }
    assert!(
        made > steps / 2,
        "{made} of {steps} commands changed the song"
    );
    // Back, a step at a time, through every state it was in.
    for want in states.iter().rev().skip(1) {
        assert!(s.undo().is_some());
        assert_eq!(&s.snapshot(), want);
    }
    assert!(s.undo().is_none());
    for want in states.iter().skip(1) {
        assert!(s.redo().is_some());
        assert_eq!(&s.snapshot(), want);
    }
    assert!(s.redo().is_none());
}

#[test]
fn random_commands_undo_and_redo_exactly() {
    let demo = demo();
    for seed in 1..=6 {
        exercise(&demo, seed, 400);
    }
    exercise(&Song::new_song("New", NOW, 3).save(NOW), 9, 400);
}

#[test]
fn a_failed_command_changes_nothing() {
    let mut s = Song::open(&demo(), NOW, 1).unwrap();
    let before = s.snapshot();
    // The first part works, the second fails: the batch is taken back whole.
    let bad = r#"{"cmd":"batch","cmds":[{"cmd":"addMarker","t":5},{"cmd":"set","target":"room","path":["nothing","here"],"value":1}]}"#;
    assert!(s.apply(&parse(bad).unwrap()).is_err());
    assert_eq!(s.snapshot(), before);
    assert!(!s.can_undo());
    assert!(s.apply(&parse(r#"{"cmd":"nope"}"#).unwrap()).is_err());
    assert!(
        s.apply(&parse(r#"{"cmd":"set","target":"room","path":[],"value":5}"#).unwrap())
            .is_err(),
        "the room stays an object"
    );
    assert_eq!(s.snapshot(), before);
    assert!(
        s.apply(&parse(r#"{"cmd":"addMidiClip","lane":0,"at":"x"}"#).unwrap())
            .is_err(),
        "len is needed when at isn't a number"
    );
    assert_eq!(s.snapshot(), before);
    // With no len, a bar of the tempo map (lite.js barLength).
    let c = s
        .apply(&parse(r#"{"cmd":"addMidiClip","lane":0,"at":0}"#).unwrap())
        .unwrap();
    assert!(c
        .get("len")
        .and_then(Value::as_f64)
        .is_some_and(|l| l > 0.05));
}

#[test]
fn live_steps_join_into_one() {
    let mut s = Song::open(&demo(), NOW, 1).unwrap();
    let before = s.snapshot();
    s.begin_step("Gain");
    for i in 0..50 {
        s.apply(
            &parse(&format!(
                r#"{{"cmd":"set","target":"room","path":["master"],"value":{{"gain":{}}}}}"#,
                i as f64 / 50.0
            ))
            .unwrap(),
        )
        .unwrap();
    }
    s.end_step();
    assert_eq!(s.undo_labels(), vec!["Gain".to_string()]);
    s.undo();
    assert_eq!(s.snapshot(), before);
}

#[test]
fn replace_hands_over_an_edit_made_elsewhere() {
    let mut s = Song::open(&demo(), NOW, 1).unwrap();
    let before = s.snapshot();
    let mut snap = parse(&before).unwrap();
    // As the page would after an edit not yet ported: an item changed, one gone, one added.
    let items = snap
        .as_obj_mut()
        .unwrap()
        .get_mut("items")
        .unwrap()
        .as_arr_mut()
        .unwrap();
    items[0].as_obj_mut().unwrap().insert("x", 999.0);
    items.remove(1);
    items.push(parse(r#"{"id":"i-new","room":"r-demo","kind":"words","text":"n"}"#).unwrap());
    snap.as_obj_mut()
        .unwrap()
        .get_mut("room")
        .unwrap()
        .as_obj_mut()
        .unwrap()
        .insert("tempo", parse(r#"{"bpm":99}"#).unwrap());
    let mut c = snap.as_obj().unwrap().clone();
    c.insert("cmd", "replace");
    s.apply(&Value::Obj(c)).unwrap();
    let after = s.snapshot();
    assert_eq!(after, snap.to_json());
    s.undo();
    assert_eq!(s.snapshot(), before);
    s.redo();
    assert_eq!(s.snapshot(), after);
}

#[test]
fn undo_keeps_at_most_its_limit() {
    let mut s = Song::new_song("x", NOW, 1);
    for i in 0..250 {
        s.apply(&parse(&format!(r#"{{"cmd":"addMarker","t":{i}}}"#)).unwrap())
            .unwrap();
    }
    assert_eq!(s.undo_labels().len(), ripple_song::UNDO_LIMIT);
}
