//! Controllers through the desktop's own MIDI input (`NativeBridge::feed_midi`, what a port's
//! callback does) on the simulated audio interface: a mapped knob moves its fader, a Launchpad's
//! pad launches its Session slot, and neither is also played or written down as a note, while
//! a keyboard's note still is (the page's midi-input.js offering each message to `onMessage`).

use egui_kittest::Harness;
use ripple_bridge::NativeBridge;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::{tokens, Workspace};
use std::time::{Duration, Instant};

fn cmd(ws: &mut Workspace, json: &str) {
    ws.apply(parse(json).unwrap()).unwrap();
}

fn harness() -> Harness<'static, Workspace> {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    let mut ws = Workspace::demo_on(Box::new(NativeBridge::simulated(
        config,
        ripple_native::sim::Options::at(256),
    )));
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    let scene = ses
        .get("scenes")
        .and_then(Value::as_arr)
        .and_then(|s| s.first())
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    cmd(
        &mut ws,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    cmd(
        &mut ws,
        &format!(
            r#"{{"cmd":"setSlot","lane":0,"scene":"{scene}","slot":{{"kind":"midi","name":"Beat","loop":4,"notes":[{{"p":60,"t":0,"d":1,"v":100}}]}}}}"#
        ),
    );
    // CC 7 on the nanoKONTROL2 moves track 1's fader.
    cmd(
        &mut ws,
        r#"{"cmd":"addMapping","mapping":{"type":"cc","channel":0,"number":7,"target":"track:0:gain","device":"nanoKONTROL2"}}"#,
    );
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

fn gain(ws: &Workspace) -> f64 {
    let saved = ws
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|l| {
            l.iter()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(0.0))
        })
        .cloned();
    ripple_song::tracks::track_field(saved.as_ref(), 0, "gain")
        .as_f64()
        .unwrap_or(1.0)
}

fn played(ws: &Workspace, pitch: u8) -> bool {
    ws.record.history.iter().any(|p| p.e.p == pitch)
}

#[test]
fn a_mapped_knob_and_a_launchpad_work_through_the_desktops_midi_input() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    // A keyboard's note is offered to the controllers, taken by none, and written down.
    native(&mut h).feed_midi("Keystation 49", &[0x90, 64, 100]);
    native(&mut h).feed_midi("Keystation 49", &[0x80, 64, 0]);
    run_until(&mut h, 3.0, |ws| played(ws, 64));
    assert!(played(h.state(), 64), "the keyboard's note is played");

    // The knob all the way up: the fader's top (it glides there).
    let before = gain(h.state());
    native(&mut h).feed_midi("nanoKONTROL2", &[0xb0, 7, 127]);
    run_until(&mut h, 3.0, |ws| gain(ws) > 1.9);
    let up = gain(h.state());
    assert!(up > before && up > 1.9, "{before} → {up}");

    // A Launchpad's top-left pad: the controller is found, and the first track's first slot
    // launches on the engine.
    native(&mut h).feed_midi("Launchpad X LPX MIDI", &[0x90, 81, 100]);
    native(&mut h).feed_midi("Launchpad X LPX MIDI", &[0x80, 81, 0]);
    run_until(&mut h, 5.0, |ws| {
        ws.bridge()
            .slot_state(0)
            .is_some_and(|v| v.playing.is_some())
    });
    assert_eq!(
        h.state().surface.device.as_deref(),
        Some("Launchpad X LPX MIDI")
    );
    let v = h.state().bridge().slot_state(0).unwrap();
    assert!(v.active && v.playing.unwrap().scene == Some(0), "{v:?}");
    // The pad launched; it isn't a note on the armed tracks too.
    assert!(!played(h.state(), 81), "a pad isn't written down as a note");

    // A mapped note (Play on note 36) presses its button and isn't written down either.
    let ws = h.state_mut();
    cmd(
        ws,
        r#"{"cmd":"addMapping","mapping":{"type":"note","channel":0,"number":36,"target":"transport:stop"}}"#,
    );
    h.run_steps(2);
    native(&mut h).feed_midi("Keystation 49", &[0x90, 36, 100]);
    run_until(&mut h, 3.0, |ws| !ws.bridge().transport().playing);
    assert!(
        !h.state().bridge().transport().playing,
        "the key stopped it"
    );
    assert!(!played(h.state(), 36), "a mapped note isn't played");
    native(&mut h).stop_sim();
}
