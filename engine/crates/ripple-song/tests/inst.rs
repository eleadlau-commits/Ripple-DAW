//! A track's own instrument as commands (src/devices/inst.rs, docs/song.md "Instruments (M30)")
//! with the small registry: what they make, what they refuse, and random sequences undone step
//! by step back to each earlier state exactly and redone. core/tests/song-inst.test.js holds
//! them to lite.js and presets.js byte for byte.

use std::rc::Rc;

use ripple_song::devices::{set_registry, simple::Simple};
use ripple_song::js::Rng;
use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn song() -> Song {
    set_registry(Rc::new(Simple::default()));
    Song::new_song("Instruments", NOW, 1)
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
fn kinds(t: &Value) -> Vec<String> {
    t.get("devices")
        .and_then(Value::as_arr)
        .map(|d| {
            d.iter()
                .filter_map(|d| d.get("kind").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn a_track_plays_what_it_is_given() {
    let mut s = song();
    assert_eq!(
        cmd(&mut s, r#"{"cmd":"setInstrument","lane":1,"kind":"synth"}"#).get("lane"),
        Some(&Value::Num(1.0))
    );
    let t = track(&s, 1.0);
    assert!(t.get("instrument").is_some(), "an instrument track");
    assert!(kinds(&t).contains(&"synth".to_string()));
    // An Instrument Rack: the synth becomes its first chain.
    cmd(
        &mut s,
        r#"{"cmd":"setInstrument","lane":1,"kind":"instrumentRack"}"#,
    );
    let t = track(&s, 1.0);
    assert!(kinds(&t).contains(&"instrumentRack".to_string()));
    assert!(!kinds(&t).contains(&"synth".to_string()));
    // Back to an audio track: the instrument field goes; undo brings the rack back exactly.
    let before = s.snapshot();
    cmd(&mut s, r#"{"cmd":"setInstrument","lane":1,"kind":null}"#);
    assert!(track(&s, 1.0).get("instrument").is_none());
    s.undo();
    assert_eq!(s.snapshot(), before);
    // Returns and the master play no instrument.
    assert!(cmd(
        &mut s,
        r#"{"cmd":"setInstrument","lane":4096,"kind":"synth"}"#
    )
    .is_null());
    assert!(cmd(
        &mut s,
        r#"{"cmd":"setInstrument","lane":65535,"kind":"synth"}"#
    )
    .is_null());
}

#[test]
fn pads_presets_and_midi_effects() {
    let mut s = song();
    cmd(&mut s, r#"{"cmd":"setInstrument","lane":0,"kind":"drums"}"#);
    cmd(
        &mut s,
        r#"{"cmd":"setPad","lane":0,"pad":2,"changes":{"media":"m-kick","name":"Kick"}}"#,
    );
    let t = track(&s, 0.0);
    let pads = t
        .get("drums")
        .and_then(|d| d.get("pads"))
        .and_then(Value::as_arr)
        .unwrap();
    assert_eq!(pads[2].get("media"), Some(&Value::from("m-kick")));
    // The Drum Rack holds the pad as a chain on its note.
    let rack = t
        .get("devices")
        .and_then(Value::as_arr)
        .and_then(|d| {
            d.iter()
                .find(|d| d.get("kind") == Some(&Value::from("drumRack")))
        })
        .cloned()
        .unwrap();
    let chains = rack.get("chains").and_then(Value::as_arr).unwrap();
    assert_eq!(chains.len(), 1);
    assert_eq!(chains[0].get("note"), Some(&Value::Num(38.0)));
    assert!(cmd(&mut s, r#"{"cmd":"setPad","lane":0,"pad":16,"changes":{}}"#).is_null());
    // A MIDI effect, only on an instrument track; a preset of the synth.
    assert!(!cmd(&mut s, r#"{"cmd":"addMidiFx","lane":0,"key":"midiArp"}"#).is_null());
    assert!(cmd(&mut s, r#"{"cmd":"addMidiFx","lane":3,"key":"midiArp"}"#).is_null());
    assert!(cmd(&mut s, r#"{"cmd":"addMidiFx","lane":0,"key":"eq"}"#).is_null());
    cmd(
        &mut s,
        r#"{"cmd":"applyPreset","lane":0,"preset":{"kind":"synth","settings":{"cutoff":900}}}"#,
    );
    let t = track(&s, 0.0);
    assert_eq!(
        t.get("instrument").and_then(|i| i.get("cutoff")),
        Some(&Value::Num(900.0))
    );
    assert_eq!(kinds(&t)[0], "midiArp", "its MIDI effects stay first");
    // A device preset goes at the end of the chain.
    cmd(
        &mut s,
        r#"{"cmd":"applyPreset","lane":3,"preset":{"kind":"reverb","settings":{"size":0.9}}}"#,
    );
    assert_eq!(
        kinds(&track(&s, 3.0)).last().map(String::as_str),
        Some("reverb")
    );
}

#[test]
fn insert_midi_track_is_one_step() {
    let mut s = song();
    let before = s.snapshot();
    let r = cmd(&mut s, r#"{"cmd":"insertTrack","lane":2,"midi":true}"#);
    assert_eq!(r.get("value"), Some(&Value::Num(2.0)));
    let t = track(&s, 2.0);
    assert_eq!(t.get("name"), Some(&Value::from("MIDI")));
    assert!(kinds(&t).contains(&"synth".to_string()));
    assert_eq!(s.undo_labels().len(), 1);
    s.undo();
    assert_eq!(s.snapshot(), before);
}

#[test]
fn modulator_maps() {
    let mut s = song();
    cmd(&mut s, r#"{"cmd":"insertDevice","lane":0,"kind":"eq"}"#);
    cmd(&mut s, r#"{"cmd":"insertDevice","lane":0,"kind":"lfo"}"#);
    let maps = |s: &Song| {
        track(s, 0.0)
            .get("devices")
            .and_then(Value::as_arr)
            .and_then(|d| {
                d.iter()
                    .find(|d| d.get("kind") == Some(&Value::from("lfo")))
            })
            .and_then(|d| d.get("maps"))
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default()
    };
    cmd(&mut s, r#"{"cmd":"addModMap","lane":0,"id":"lfo"}"#);
    cmd(&mut s, r#"{"cmd":"addModMap","lane":0,"id":"lfo"}"#);
    let m = maps(&s);
    assert_eq!(m.len(), 2, "the next parameter not yet moved");
    assert_eq!(m[0].get("field"), Some(&Value::from("low")));
    assert_eq!(m[1].get("field"), Some(&Value::from("mid")));
    assert_eq!(m[0].get("min"), Some(&Value::Num(-24.0)));
    cmd(
        &mut s,
        r#"{"cmd":"setModMap","lane":0,"id":"lfo","index":1,"device":"eq","field":"high"}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"setModMap","lane":0,"id":"lfo","index":1,"max":3}"#,
    );
    let m = maps(&s);
    assert_eq!(m[1].get("field"), Some(&Value::from("high")));
    assert_eq!(m[1].get("max"), Some(&Value::Num(3.0)));
    assert!(cmd(
        &mut s,
        r#"{"cmd":"setModMap","lane":0,"id":"lfo","index":0,"device":"eq","field":"nope"}"#
    )
    .is_null());
    assert!(
        cmd(&mut s, r#"{"cmd":"addModMap","lane":0,"id":"eq"}"#).is_null(),
        "not a modulator"
    );
    cmd(
        &mut s,
        r#"{"cmd":"removeModMap","lane":0,"id":"lfo","index":0}"#,
    );
    assert_eq!(maps(&s).len(), 1);
    let q = ripple_song::devices::query(
        &parse(&format!(
            r#"{{"what":"modTargets","id":"lfo","devices":{}}}"#,
            track(&s, 0.0).get("devices").unwrap().to_json()
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        q.as_arr().map(Vec::len),
        Some(8),
        "two EQs and a compressor: every parameter but its own"
    );
}

#[test]
fn random_sequences_undo_exactly() {
    const C: [&str; 14] = [
        r#"{"cmd":"setInstrument","lane":L,"kind":"synth"}"#,
        r#"{"cmd":"setInstrument","lane":L,"kind":"drums"}"#,
        r#"{"cmd":"setInstrument","lane":L,"kind":"instrumentRack"}"#,
        r#"{"cmd":"setInstrument","lane":L,"kind":"drumRack"}"#,
        r#"{"cmd":"setInstrument","lane":L,"kind":null}"#,
        r#"{"cmd":"setTrackInstrument","lane":L,"changes":{"instrument":{"cutoff":500}}}"#,
        r#"{"cmd":"setTrackInstrument","lane":L,"changes":{"instrumentKind":"drums","instrument":{}}}"#,
        r#"{"cmd":"setPad","lane":L,"pad":3,"changes":{"media":"m-1","name":"Hit"}}"#,
        r#"{"cmd":"setPad","lane":L,"pad":3,"changes":{"media":null}}"#,
        r#"{"cmd":"addMidiFx","lane":L,"key":"midiArp","index":0}"#,
        r#"{"cmd":"applyPreset","lane":L,"preset":{"kind":"synth","settings":{"gain":-6}}}"#,
        r#"{"cmd":"applyPreset","lane":L,"preset":{"kind":"drumRack","settings":{}}}"#,
        r#"{"cmd":"insertDevice","lane":L,"kind":"lfo"}"#,
        r#"{"cmd":"addModMap","lane":L,"id":"lfo"}"#,
    ];
    for seed in 1..6 {
        let mut s = song();
        let mut rng = Rng::new(seed);
        let mut states = vec![s.snapshot()];
        for _ in 0..80 {
            let c = C[(rng.next_f64() * C.len() as f64) as usize];
            let lane = (rng.next_f64() * 4.0) as usize;
            let before = s.undo_labels().len();
            s.apply(&parse(&c.replace(":L,", &format!(":{lane},"))).unwrap())
                .unwrap();
            if s.undo_labels().len() > before {
                states.push(s.snapshot());
            }
        }
        let end = s.snapshot();
        for st in states.iter().rev().skip(1) {
            assert!(s.undo().is_some());
            assert_eq!(&s.snapshot(), st, "seed {seed}: undone exactly");
        }
        while s.redo().is_some() {}
        assert_eq!(s.snapshot(), end, "seed {seed}: redone exactly");
    }
}
