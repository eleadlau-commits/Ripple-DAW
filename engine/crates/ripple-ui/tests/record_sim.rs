//! Recording on the simulated audio interface (ripple-native `sim`, paced in real time), as
//! #178 tested the desktop page: two takes in a row (each whole, each its own recording), the
//! playhead after a seek following recording, a MIDI take from a keyboard played through the
//! desktop's own MIDI input path (`NativeBridge::feed_midi`, what a port's callback does), and
//! recording into a Session slot.

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use ripple_bridge::NativeBridge;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::{tokens, Workspace};
use std::time::{Duration, Instant};

fn engine() -> NativeBridge {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    // A 440 Hz tone on input 1.
    let tone: Vec<f32> = (0..48_000 * 60)
        .map(|i| 0.25 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
        .collect();
    let options = ripple_native::sim::Options {
        in_channels: 2,
        ..ripple_native::sim::Options::at(256)
    };
    NativeBridge::simulated_with_inputs(config, options, vec![tone])
}

fn harness() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo_on(Box::new(engine()));
    ws.apply(parse(r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#).unwrap())
        .unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1500.0, 860.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(2);
    h
}

fn native<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NativeBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NativeBridge>()
        .expect("a native bridge")
}

/// Frames until `done` holds (the engine plays in real time beside the UI), at most `secs`.
fn run_until(h: &mut Harness<'static, Workspace>, secs: f64, done: impl Fn(&Workspace) -> bool) {
    let start = Instant::now();
    while !done(h.state()) && start.elapsed().as_secs_f64() < secs {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn key(h: &mut Harness<'static, Workspace>, k: Key) {
    h.key_press_modifiers(Modifiers::NONE, k);
    h.run_steps(2);
}

fn recordings(ws: &Workspace, lane: usize) -> Vec<Value> {
    ws.song()
        .items()
        .iter()
        .filter(|i| {
            i.get("lane").and_then(Value::as_f64) == Some(lane as f64)
                && i.get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.starts_with("Recording"))
        })
        .cloned()
        .collect()
}

/// The recording's sound (rms) as kept with the song.
fn rms_of(ws: &Workspace, media: &str) -> f32 {
    let f = ws.song().files().get(media).expect("kept");
    let data = f.get("data").and_then(Value::as_str).unwrap();
    let bytes = ripple_bridge::media::base64(data).unwrap();
    let a = ripple_bridge::media::decode(&bytes, "audio/wav").unwrap();
    (a.left.iter().map(|v| v * v).sum::<f32>() / a.left.len().max(1) as f32).sqrt()
}

#[test]
fn two_takes_in_a_row_then_a_seek_then_midi() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    h.state_mut().view.selected = 1;
    // Take 1: about a second.
    key(&mut h, Key::R);
    run_until(&mut h, 5.0, |ws| ws.playhead() > 1.0);
    assert!(h.state().bridge().transport().recording);
    key(&mut h, Key::R);
    run_until(&mut h, 3.0, |ws| recordings(ws, 1).len() == 1);
    assert_eq!(recordings(h.state(), 1).len(), 1, "{}", h.state().status());
    assert!(
        h.state().bridge().transport().playing,
        "punched out, it plays on"
    );
    // Take 2 straight after, while it plays.
    key(&mut h, Key::R);
    let from = h.state().playhead();
    run_until(&mut h, 5.0, |ws| ws.playhead() > from + 1.0);
    key(&mut h, Key::R);
    run_until(&mut h, 3.0, |ws| recordings(ws, 1).len() == 2);
    let recs = recordings(h.state(), 1);
    assert_eq!(recs.len(), 2, "{}", h.state().status());
    let media: Vec<String> = recs
        .iter()
        .map(|r| r.get("media").and_then(Value::as_str).unwrap().to_string())
        .collect();
    assert_ne!(media[0], media[1], "each its own recording");
    for (r, m) in recs.iter().zip(&media) {
        let secs = r.get("seconds").and_then(Value::as_f64).unwrap();
        assert!(secs > 0.8, "the whole take: {secs} s");
        assert!(rms_of(h.state(), m) > 0.05, "with the input's sound");
    }
    // Stopped, then a seek: the playhead is where it was sent (gaps-found 6).
    key(&mut h, Key::Space);
    run_until(&mut h, 2.0, |ws| !ws.bridge().transport().playing);
    h.state_mut().run("home");
    run_until(&mut h, 2.0, |ws| ws.playhead() == 0.0);
    assert_eq!(h.state().playhead(), 0.0);
    // MIDI: an armed instrument track records a keyboard played through the app's own input.
    // Track 2 armed by the first R: disarmed; track 1 armed.
    assert!(h.state().view.arrange.armed.contains(&1));
    key(&mut h, Key::A);
    assert!(!h.state().view.arrange.armed.contains(&1));
    h.state_mut().view.selected = 0;
    h.run_steps(2);
    key(&mut h, Key::A);
    assert!(h.state().view.arrange.armed.contains(&0));
    h.run_steps(2);
    key(&mut h, Key::R);
    run_until(&mut h, 5.0, |ws| ws.playhead() > 0.5);
    native(&mut h).feed_midi("Keystation 49", &[0x90, 60, 100]);
    run_until(&mut h, 3.0, |ws| ws.playhead() > 1.0);
    native(&mut h).feed_midi("Keystation 49", &[0x80, 60, 0]);
    h.run_steps(2);
    key(&mut h, Key::R);
    let ws = h.state();
    let clip = ws
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .and_then(|a| {
            a.iter()
                .find(|c| c.get("name").and_then(Value::as_str) == Some("Recorded"))
                .cloned()
        })
        .unwrap_or_else(|| panic!("a recorded MIDI clip: {}", ws.status()));
    let notes = clip.get("notes").and_then(Value::as_arr).unwrap();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].get("p").and_then(Value::as_f64), Some(60.0));
    native(&mut h).stop_sim();
}

#[test]
fn an_audio_slot_records_on_the_simulated_interface() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    h.state_mut().view.selected = 1;
    key(&mut h, Key::A);
    key(&mut h, Key::Tab);
    assert!(h.state_mut().run("session-record"));
    h.run_steps(2);
    assert_eq!(h.state().record.slots.len(), 1, "{}", h.state().status());
    let at = h.state().record.slots[0].at as f64;
    run_until(&mut h, 6.0, |ws| {
        ws.bridge().transport().position > at + 48_000.0
    });
    assert!(h.state_mut().run("session-record"));
    run_until(&mut h, 8.0, |ws| ws.record.slots.is_empty());
    let ws = h.state();
    assert!(ws.record.slots.is_empty(), "landed: {}", ws.status());
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    let slots = ses
        .get("slots")
        .and_then(|s| s.get("1"))
        .expect("track 2's slots");
    let s = slots
        .as_obj()
        .and_then(|o| o.iter().next().map(|(_, v)| v.clone()))
        .expect("a slot");
    assert_eq!(s.get("kind").and_then(Value::as_str), Some("audio"));
    let media = s.get("media").and_then(Value::as_str).unwrap().to_string();
    assert!(rms_of(ws, &media) > 0.05, "with the input's sound");
    native(&mut h).stop_sim();
}
