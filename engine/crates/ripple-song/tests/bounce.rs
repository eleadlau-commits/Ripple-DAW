//! Bounce in Place's flatten (M30 integration: `flattenTrack {bypass}`, src/cmd/freeze.rs) with
//! the small registry: the track's audio effects kept, switched off, its instrument and MIDI
//! effects gone; undone exactly. core/tests/song-m30-steps.test.js holds it to lite.js and
//! bounce.js bypassedChain.

use std::rc::Rc;

use ripple_song::devices::{set_registry, simple::Simple};
use ripple_song::json::{parse, Value};
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn cmd(s: &mut Song, text: &str) -> Value {
    s.apply(&parse(text).unwrap()).unwrap()
}
fn devices(s: &Song, lane: f64) -> Vec<(String, bool)> {
    let t = s
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|t| {
            t.iter()
                .find(|t| t.get("lane") == Some(&Value::Num(lane)))
                .cloned()
        })
        .unwrap_or(Value::Null);
    t.get("devices")
        .and_then(Value::as_arr)
        .map(|d| {
            d.iter()
                .map(|d| {
                    (
                        d.get("kind").and_then(Value::as_str).unwrap_or("").into(),
                        d.get("on") == Some(&Value::Bool(true)),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn bounce_in_place_keeps_effects_off() {
    set_registry(Rc::new(Simple::default()));
    let mut s = Song::new_song("Bounce", NOW, 1);
    cmd(&mut s, r#"{"cmd":"insertTrack","lane":0,"midi":true}"#);
    cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":0,"kind":"midiArp"}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":0,"kind":"saturator"}"#,
    );
    cmd(
        &mut s,
        r#"{"cmd":"insertDevice","lane":1,"kind":"saturator"}"#,
    );
    let before = s.snapshot();
    for (lane, bypass) in [(0, true), (1, false)] {
        cmd(
            &mut s,
            &format!(
                r#"{{"cmd":"setFrozen","lane":{lane},"frozen":{{"media":"m-{lane}","at":0,"len":4}}}}"#
            ),
        );
        let clip = cmd(
            &mut s,
            &format!(r#"{{"cmd":"flattenTrack","lane":{lane},"bypass":{bypass}}}"#),
        );
        assert!(clip.get("id").is_some(), "the recording is its clip");
    }
    let kept = devices(&s, 0.0);
    assert!(kept.iter().any(|(k, _)| k == "saturator"), "{kept:?}");
    assert!(
        kept.iter()
            .all(|(k, on)| !on && k != "synth" && k != "midiArp"),
        "{kept:?}"
    );
    assert!(devices(&s, 1.0).is_empty(), "without bypass: none kept");
    for _ in 0..4 {
        s.undo().unwrap();
    }
    assert_eq!(s.snapshot(), before, "undone exactly");
}
