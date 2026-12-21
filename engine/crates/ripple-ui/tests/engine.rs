//! The Workspace on a real engine: ripple-bridge's NativeBridge on the simulated audio
//! interface (ripple-native `sim`, paced in real time), driven through the AccessKit tree as
//! tests/ui.rs drives it. The demo plays (Space): the master meter shows sound and the playhead
//! moves; edits and their undo keep the engine in step with the song (what the bridge's sync
//! remembers sending equals a fresh open's).

use egui::accesskit::Toggled;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{EngineBridge, NativeBridge, SongSync};
use ripple_ui::{tokens, Workspace};
use std::time::{Duration, Instant};

fn engine() -> NativeBridge {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    NativeBridge::simulated(config, ripple_native::sim::Options::at(256))
}

fn harness() -> Harness<'static, Workspace> {
    let ws = Workspace::demo_on(Box::new(engine()));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 800.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(2);
    h
}

/// Frames until `done` holds (the engine plays in real time beside the UI), at most `secs`.
fn run_until(h: &mut Harness<'static, Workspace>, secs: f64, done: impl Fn(&Workspace) -> bool) {
    let start = Instant::now();
    while !done(h.state()) && start.elapsed().as_secs_f64() < secs {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn sync_of(ws: &Workspace) -> &SongSync {
    ws.bridge()
        .as_any()
        .downcast_ref::<NativeBridge>()
        .expect("a native bridge")
        .sync_state()
}

/// The sync's memory after the Workspace's edits, and a fresh open's of the same song.
fn memories(ws: &Workspace) -> (String, String) {
    let mut fresh = ripple_bridge::NativeBridge::manual_with(ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    });
    fresh.open_song(ws.song());
    (sync_of(ws).memory(), fresh.sync_state().memory())
}

#[test]
fn space_plays_the_demo_the_master_meter_moves_and_so_does_the_playhead() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    assert!(
        h.state().bridge().skipped().is_empty(),
        "the demo plays whole"
    );
    assert!(h.state().status().is_empty(), "{}", h.state().status());
    let setup = h
        .state()
        .bridge()
        .audio_setup()
        .expect("the interface runs");
    assert_eq!(setup.device, "Simulated interface");
    assert_eq!(
        h.get_by_label("Master level").value().as_deref(),
        Some("silent")
    );
    h.key_press(Key::Space);
    h.run_steps(2);
    run_until(&mut h, 10.0, |ws| {
        ws.master_meter().heard > 0.01 && ws.playhead() > 1.0
    });
    let ws = h.state();
    assert!(ws.bridge().transport().playing, "it plays");
    assert!(
        ws.master_meter().heard > 0.01,
        "the master meter reads sound: {:?}",
        ws.master_meter()
    );
    assert!(ws.playhead() > 1.0, "the playhead moves: {}", ws.playhead());
    // Read through AccessKit too: the meter in dB, the playhead in seconds.
    let level = h.get_by_label("Master level").value().unwrap_or_default();
    assert!(level.ends_with(" dB"), "{level}");
    let at = h
        .get_by_label("Playhead")
        .accesskit_node()
        .numeric_value()
        .unwrap_or(0.0);
    assert!(at > 0.5, "the playhead's node: {at}");
    assert_eq!(
        h.get_by_label("Play").accesskit_node().toggled(),
        Some(Toggled::True)
    );
    // Space again stops it; Back to the start puts the playhead at 0.
    h.key_press(Key::Space);
    h.run_steps(2);
    run_until(&mut h, 2.0, |ws| !ws.bridge().transport().playing);
    assert!(!h.state().bridge().transport().playing);
    h.get_by_label("Back to the start").click();
    h.run_steps(2);
    run_until(&mut h, 2.0, |ws| ws.playhead() == 0.0);
    assert_eq!(h.state().playhead(), 0.0);
}

#[test]
fn ctrl_t_and_undo_keep_the_engine_in_step_with_the_song() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    let (a, b) = memories(h.state());
    assert_eq!(a, b, "opened");
    // Insert a track after the first (every track after it renumbered), mute it, group it.
    let n = h.state_mut().tracks().len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n + 1);
    let (a, b) = memories(h.state());
    assert_eq!(a, b, "after Ctrl+T");
    h.key_press(Key::M);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(2);
    let (a, b) = memories(h.state());
    assert_eq!(a, b, "after a mute and a group");
    // Undo all three: the engine is back where it opened.
    for _ in 0..3 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        h.run_steps(1);
    }
    h.run_steps(1);
    assert!(!h.state().song().can_undo());
    assert_eq!(h.state_mut().tracks().len(), n);
    let (a, b) = memories(h.state());
    assert_eq!(a, b, "after undoing them");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    let (a, b) = memories(h.state());
    assert_eq!(a, b, "after redo");
}

#[test]
fn the_metronome_and_the_audio_setup() {
    let _one = ripple_native::sim::exclusive();
    let mut h = harness();
    h.key_press(Key::C);
    h.run_steps(2);
    assert!(h.state().metronome());
    assert_eq!(
        h.get_by_label("Metronome").accesskit_node().toggled(),
        Some(Toggled::True)
    );
    h.get_by_label("Metronome").click();
    h.run_steps(2);
    assert!(!h.state().metronome());
    // The engine's name in the status line opens the audio setup: what is in use.
    h.get_by_label("Audio setup").click();
    h.run_steps(2);
    assert!(h.state().audio_setup_open());
    let line = h.get_by_label("In use").value().unwrap_or_default();
    assert_eq!(
        line,
        "In use: Simulated interface, 256 frames (5.3 ms) at 48 kHz, 6.6 ms out."
    );
    assert!(h.query_by_label("Driver").is_some());
    assert!(h.query_by_label("Buffer size").is_some());
    // Keys don't run commands under it; Escape closes it.
    h.key_press(Key::Space);
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing);
    h.get_by_label("Close").click();
    h.run_steps(2);
    assert!(!h.state().audio_setup_open());
}
