//! N6 surfaces driven through the AccessKit tree (egui_kittest), an action a test: MIDI map mode
//! (on and off, picking controls by pointer and by screen reader, learning a CC and a note,
//! moving a control with its glide as one undo step, buttons, the mapping table's range,
//! takeover, encoder and ×, Delete), Ableton Link (the button and its peer count, the
//! session's tempo and transport followed, Follow Only holding Play, the Settings rows), MIDI
//! clock out, and the grid controller (a Launchpad found, programmer mode, Session pads and
//! lights, Note mode, Custom Layouts edited in the Control Surface panel). Controllers and
//! Link are the null engine's simulated ones (`link::SimSync`).

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::{ControlMsg, LinkEvent};
use ripple_song::json::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::link::SimSync;
use ripple_ui::{tokens, Workspace};

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1920.0, 1000.0))
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

/// The demo on the null engine with a desktop's sync side and these MIDI outputs.
fn desktop(outputs: &[&str]) -> Harness<'static, Workspace> {
    let mut bridge = NullBridge::default();
    bridge.sim = SimSync::desktop(outputs);
    harness_of(Workspace::demo_on(Box::new(bridge)))
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .expect("the null engine")
}

fn send(h: &mut Harness<'static, Workspace>, m: ControlMsg) {
    null(h).sim.press(m);
    h.run_steps(2);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

fn run(h: &mut Harness<'static, Workspace>, id: &str) {
    assert!(h.state_mut().run(id), "{id} runs");
    h.run_steps(3);
}

/// Track `lane`'s field `k` as the song saves it (setTrack's rules).
fn track(h: &Harness<'static, Workspace>, lane: usize, k: &str) -> Value {
    let room = h.state().song().room();
    let saved = room
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|l| {
            l.iter()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        })
        .cloned();
    ripple_song::tracks::track_field(saved.as_ref(), lane, k)
}

fn lane_of(target: &str) -> usize {
    target.split(':').nth(1).unwrap().parse().unwrap()
}

#[test]
fn map_mode_toggles_from_its_keys_its_button_and_escape() {
    let mut h = desktop(&[]);
    assert!(!h.state().midimap.on);
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::K);
    assert!(h.state().midimap.on, "Ctrl+Alt+K");
    h.get_by_label("MIDI Mappings");
    assert_eq!(
        h.get_by_label("MIDI map hint").value().as_deref(),
        Some("Click a control, then move a knob or press a key on your controller")
    );
    // Every mappable control is marked: heads, transport.
    let marks = h.state().midimap.marks.clone();
    assert!(marks.iter().any(|m| m.target == "transport:play"));
    assert!(marks.iter().any(|m| m.target == "transport:loop"));
    assert!(marks.iter().any(|m| m.target.ends_with(":mute")));
    assert!(marks.iter().any(|m| m.target.ends_with(":gain")));
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().midimap.on, "Esc leaves");
    h.get_by_label("MIDI map").click();
    h.run_steps(3);
    assert!(h.state().midimap.on, "the MIDI button");
    // In map mode a press on the button leaves (the overlay lets it through).
    h.get_by_label("MIDI map").click();
    h.run_steps(3);
    assert!(!h.state().midimap.on);
    // Done in the table.
    run(&mut h, "midi-map");
    h.get_by_label("Done").click();
    h.run_steps(3);
    assert!(!h.state().midimap.on);
    assert!(
        h.state().midimap.marks.is_empty(),
        "nothing marked out of map mode"
    );
}

#[test]
fn a_click_picks_a_control_without_pressing_it_and_a_cc_maps_it() {
    let mut h = desktop(&[]);
    run(&mut h, "midi-map");
    let mute = h.get_all_by_label("Mute").next().unwrap();
    mute.click();
    h.run_steps(3);
    let sel = h.state().midimap.sel.clone().expect("picked");
    assert!(sel.starts_with("track:") && sel.ends_with(":mute"), "{sel}");
    let lane = lane_of(&sel);
    assert_ne!(track(&h, lane, "mute"), Value::Bool(true), "not pressed");
    assert!(h
        .get_by_label("MIDI map hint")
        .value()
        .unwrap()
        .contains(": Mute"));
    // A CC learnt (a knob sends many: one mapping).
    send(&mut h, ControlMsg::cc(0, 20, 10).from("nanoKONTROL2"));
    send(&mut h, ControlMsg::cc(0, 20, 12).from("nanoKONTROL2"));
    let maps = h.state().mappings();
    assert_eq!(maps.len(), 1);
    assert_eq!(maps[0].target, sel);
    assert_eq!(maps[0].number, 20);
    assert_eq!(maps[0].device.as_deref(), Some("nanoKONTROL2"));
    assert!(h
        .state()
        .status()
        .starts_with("CC 20 · Ch 1 (nanoKONTROL2) mapped to"));
    h.get_by_label("Mapping 1");
    // The mapped messages are told to the engine side (they aren't played).
    assert_eq!(null(&mut h).sim.mapped.len(), 1);
    // Out of map mode the CC presses the button past half way, once.
    key(&mut h, Modifiers::NONE, Key::Escape);
    send(&mut h, ControlMsg::cc(0, 20, 127).from("nanoKONTROL2"));
    assert_eq!(track(&h, lane, "mute"), Value::Bool(true));
    send(&mut h, ControlMsg::cc(0, 20, 120).from("nanoKONTROL2"));
    assert_eq!(track(&h, lane, "mute"), Value::Bool(true), "held: once");
    send(&mut h, ControlMsg::cc(0, 20, 0).from("nanoKONTROL2"));
    send(&mut h, ControlMsg::cc(0, 20, 127).from("nanoKONTROL2"));
    assert_eq!(track(&h, lane, "mute"), Value::Bool(false));
    // Another device's CC 20 isn't this mapping's.
    send(&mut h, ControlMsg::cc(0, 20, 0).from("Other"));
    send(&mut h, ControlMsg::cc(0, 20, 127).from("Other"));
    assert_eq!(track(&h, lane, "mute"), Value::Bool(false));
}

#[test]
fn a_screen_reader_click_picks_too_and_a_note_maps_a_transport_button() {
    let mut h = desktop(&[]);
    run(&mut h, "midi-map");
    h.get_by_label("Play").click_accesskit();
    h.run_steps(3);
    assert_eq!(h.state().midimap.sel.as_deref(), Some("transport:play"));
    assert!(!h.state().bridge().transport().playing, "not pressed");
    // A note's release isn't learnt; its press is.
    send(&mut h, ControlMsg::note(0, 36, 0));
    assert!(h.state().mappings().is_empty());
    send(&mut h, ControlMsg::note(0, 36, 100));
    assert_eq!(h.state().mappings()[0].target, "transport:play");
    key(&mut h, Modifiers::NONE, Key::Escape);
    send(&mut h, ControlMsg::note(0, 36, 100));
    assert!(h.state().bridge().transport().playing, "the key plays");
    // Delete in map mode takes the picked control's mappings away.
    run(&mut h, "midi-map");
    h.get_by_label("Play").click_accesskit();
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert!(h.state().mappings().is_empty());
    assert!(h.state().midimap.on, "still mapping");
}

#[test]
fn a_mapped_knob_glides_and_its_moves_are_one_undo_step() {
    let mut h = desktop(&[]);
    run(&mut h, "midi-map");
    let vol = h
        .get_all_by_label("Volume")
        .next()
        .expect("a head's volume");
    vol.click_accesskit();
    h.run_steps(3);
    let sel = h.state().midimap.sel.clone().unwrap();
    assert!(sel.ends_with(":gain"), "{sel}");
    let lane = lane_of(&sel);
    send(&mut h, ControlMsg::cc(0, 7, 0));
    key(&mut h, Modifiers::NONE, Key::Escape);
    let before = track(&h, lane, "gain").as_f64().unwrap_or(1.0);
    // All the way up: the fader's top.
    send(&mut h, ControlMsg::cc(0, 7, 127));
    // (The harness's frames are long: fewer than the half second that ends a gesture.)
    let up = track(&h, lane, "gain").as_f64().unwrap();
    assert!(up > before && up > 1.9, "{before} → {up}");
    // Down a bit, then the controller rests: one step for the whole gesture.
    send(&mut h, ControlMsg::cc(0, 7, 100));
    let down = track(&h, lane, "gain").as_f64().unwrap();
    assert!(down < up, "{up} then {down}");
    h.state_mut().map_settle();
    h.run_steps(2);
    assert!(h.state().song().can_undo());
    run(&mut h, "undo");
    let back = track(&h, lane, "gain").as_f64().unwrap_or(1.0);
    assert!(
        (back - before).abs() < 1e-9,
        "one undo step: {back} vs {before}"
    );
}

#[test]
fn the_table_changes_range_takeover_encoder_and_removes() {
    let mut h = desktop(&[]);
    run(&mut h, "midi-map");
    h.get_all_by_label("Volume")
        .next()
        .unwrap()
        .click_accesskit();
    h.run_steps(3);
    send(&mut h, ControlMsg::cc(0, 7, 0));
    h.get_by_label("Mapping 1 takeover").click();
    h.run_steps(3);
    assert_eq!(h.state().mappings()[0].takeover, "pickup");
    h.get_by_label("Mapping 1 takeover").click();
    h.run_steps(3);
    assert_eq!(h.state().mappings()[0].takeover, "scale");
    h.get_by_label("Mapping 1 encoder").click();
    h.run_steps(3);
    assert_eq!(h.state().mappings()[0].encoder, "twos");
    assert!(
        h.query_by_label("Mapping 1 takeover").is_none(),
        "a relative encoder has no takeover"
    );
    // Max typed: 80 %.
    let max = h.get_by_label("Mapping 1 Max");
    max.click();
    h.run_steps(2);
    let max = h.get_by_label("Mapping 1 Max");
    max.type_text("80");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(
        (h.state().mappings()[0].max - 0.8).abs() < 1e-9,
        "{:?}",
        h.state().mappings()[0]
    );
    // ×.
    h.get_by_label("Remove mapping 1").click();
    h.run_steps(3);
    assert!(h.state().mappings().is_empty());
    h.get_by_label("No mappings yet.");
    // Each edit was one undo step.
    run(&mut h, "undo");
    assert_eq!(h.state().mappings().len(), 1);
}

#[test]
fn link_on_shows_its_peers_and_follows_the_session() {
    let mut h = desktop(&[]);
    h.get_by_label("Ableton Link").click();
    h.run_steps(3);
    assert!(h.state().link.on());
    let sent = null(&mut h).sim.settings.clone().unwrap();
    assert!(sent.link && sent.start_stop && sent.quantum == 4.0);
    let bpm = h.state().mirror().bpm();
    assert_eq!(
        null(&mut h).sim.tempos.last().copied(),
        Some(bpm),
        "the song's tempo goes out"
    );
    assert!(h
        .state()
        .status()
        .starts_with("Link on: tempo, start/stop and the beat (a quantum of 4)"));
    // Two others join.
    null(&mut h).sim.peers = 2;
    h.run_steps(2);
    assert_eq!(h.state().link.state.as_ref().unwrap().peers, 2);
    // The session's tempo: followed quietly (no undo step).
    let could_undo = h.state().song().can_undo();
    null(&mut h).sim.events.push(LinkEvent::Tempo(133.5));
    h.run_steps(3);
    assert_eq!(h.state().mirror().bpm(), 133.5);
    assert_eq!(
        h.state().song().can_undo(),
        could_undo,
        "no step while following"
    );
    // Its start and stop.
    null(&mut h).sim.events.push(LinkEvent::Playing(true));
    h.run_steps(2);
    assert!(h.state().bridge().transport().playing);
    null(&mut h).sim.events.push(LinkEvent::Playing(false));
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing);
    // Off: one step back to the tempo the song had.
    run(&mut h, "link");
    assert!(!h.state().link.on());
    assert!(h.state().song().can_undo());
    run(&mut h, "undo");
    assert_eq!(h.state().mirror().bpm(), bpm);
}

#[test]
fn follow_only_holds_play_and_the_songs_tempo() {
    let mut h = desktop(&[]);
    run(&mut h, "link");
    run(&mut h, "link-follow-only");
    assert!(h.state().link.following());
    assert!(null(&mut h).sim.settings.as_ref().unwrap().follow_only);
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(!h.state().bridge().transport().playing, "Play waits");
    assert!(h.state().status().starts_with("Link Follow Only is on"));
    null(&mut h).sim.events.push(LinkEvent::Tempo(90.0));
    h.run_steps(3);
    assert_eq!(h.state().mirror().bpm(), 90.0);
    // An edit of the tempo goes back to the session's.
    h.state_mut()
        .apply(ripple_ui::app::cmd(
            r#"{"cmd":"setTempo","changes":{"bpm":120}}"#,
        ))
        .unwrap();
    h.run_steps(3);
    assert_eq!(h.state().mirror().bpm(), 90.0);
    // Settings' rows: kept on this computer.
    run(&mut h, "link-follow-only");
    assert!(!h.state().link.following());
    run(&mut h, "settings");
    let _ = h.try_run();
    h.get_by_label("Link quantum 8 beats").click();
    h.run_steps(3);
    assert_eq!(null(&mut h).sim.settings.as_ref().unwrap().quantum, 8.0);
    h.get_by_label("Link Arrangement Sync").click();
    h.run_steps(3);
    let s = null(&mut h).sim.settings.clone().unwrap();
    assert!(s.arrange);
    let kept = h.state().prefs.value("sync").cloned().unwrap();
    assert_eq!(kept.get("quantum").and_then(Value::as_f64), Some(8.0));
    assert_eq!(kept.get("arrange"), Some(&Value::Bool(true)));
    // With Arrangement Sync the session's bar is where the song plays from.
    null(&mut h).sim.events.push(LinkEvent::Locate(8.0));
    h.run_steps(2);
    let at = h.state().bridge().transport().position / 48_000.0;
    assert!((at - 8.0 * 60.0 / 90.0).abs() < 1e-3, "{at}");
}

#[test]
fn midi_clock_out_and_the_browser_without_a_sync_side() {
    let mut h = desktop(&["Synth"]);
    run(&mut h, "midi-clock-out");
    assert!(null(&mut h).sim.settings.as_ref().unwrap().clock_out);
    assert_eq!(
        h.state().status(),
        "Sending MIDI clock, with song position, to every MIDI output"
    );
    assert!(h.state().link.state.as_ref().unwrap().clock);
    run(&mut h, "midi-clock-out");
    assert_eq!(h.state().status(), "MIDI clock off");
    // No sync side (the browser): no Link button, and the commands say why.
    let mut h = harness_of(Workspace::demo());
    assert!(h.query_by_label("Ableton Link").is_none());
    run(&mut h, "link");
    assert_eq!(h.state().status(), "Link needs the desktop app");
}

#[test]
fn a_launchpad_is_found_and_plays_the_session_box() {
    let mut h = desktop(&["LPX MIDI"]);
    assert_eq!(h.state().surface.device.as_deref(), Some("LPX MIDI"));
    let sent = null(&mut h).sim.sent.clone();
    assert_eq!(
        sent[0],
        (
            "LPX MIDI".to_string(),
            vec![0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 1, 0xf7]
        ),
        "programmer mode first"
    );
    // Then every pad's light, once.
    assert!(sent.len() > 64);
    let n = sent.len();
    h.run_steps(3);
    assert_eq!(null(&mut h).sim.sent.len(), n, "only changes are sent");
    // A Session pad launches its slot: the top-left is the first track's first scene.
    send(&mut h, ControlMsg::note(0, 81, 100).from("LPX MIDI"));
    let calls = null(&mut h).session.clone();
    assert!(!calls.is_empty(), "the pad reached the Session View");
    // The box moves (the arrows, and the commands).
    send(&mut h, ControlMsg::cc(0, 92, 127).from("LPX MIDI"));
    assert_eq!(h.state().surface.boxed.1, 1);
    run(&mut h, "boxup");
    assert_eq!(h.state().surface.boxed.1, 0);
    // A scene button launches the box's scene.
    let before = null(&mut h).session.len();
    send(&mut h, ControlMsg::cc(0, 89, 127).from("LPX MIDI"));
    assert!(null(&mut h).session.len() > before);
    // Off: back to Live mode.
    run(&mut h, "grid-controller");
    assert!(h.state().surface.device.is_none());
    let last = null(&mut h).sim.sent.last().cloned().unwrap();
    assert_eq!(
        last.1,
        vec![0xf0, 0x00, 0x20, 0x29, 0x02, 0x0c, 0x0e, 0, 0xf7]
    );
}

#[test]
fn note_mode_plays_the_selected_instrument_and_lights_the_scale() {
    let mut h = desktop(&[]);
    // A grid-like device found by its first message.
    send(
        &mut h,
        ControlMsg::cc(0, 96, 127).from("Launchpad Mini MK3 LPMiniMK3 MIDI"),
    );
    assert_eq!(h.state().surface.mode, ripple_ui::surfaces::Mode::Note);
    // The demo's instrument track selected.
    let lane = {
        let ws = h.state_mut();
        let i = ws.tracks().iter().position(|r| r.instrument);
        i
    };
    let Some(i) = lane else {
        return; // a demo without an instrument track plays nothing here
    };
    h.state_mut().view.selected = i;
    let lane = h.state_mut().tracks()[i].lane;
    send(
        &mut h,
        ControlMsg::note(0, 11, 100).from("Launchpad Mini MK3 LPMiniMK3 MIDI"),
    );
    let notes = null(&mut h).notes.clone();
    assert_eq!(
        notes.last().map(|n| (n.0, n.1)),
        Some((lane, 48)),
        "the root, C2"
    );
    send(
        &mut h,
        ControlMsg::note(0, 11, 0).from("Launchpad Mini MK3 LPMiniMK3 MIDI"),
    );
    assert_eq!(null(&mut h).notes.last().map(|n| n.2), Some(0.0), "let go");
    // The root lit in the scale's colour.
    let lights = h.state_mut().surface_lights();
    assert!(lights.contains(&[0x90, 11, 45]));
    // Note again: chromatic.
    send(
        &mut h,
        ControlMsg::cc(0, 96, 127).from("Launchpad Mini MK3 LPMiniMK3 MIDI"),
    );
    assert!(!h.state().surface.in_key);
}

#[test]
fn custom_layouts_are_edited_in_the_control_surface_panel() {
    let mut h = desktop(&[]);
    run(&mut h, "control-surface");
    h.get_by_label("Control Surface");
    h.get_by_label("Controller");
    h.get_by_label("New layout").click();
    h.run_steps(3);
    let layouts = h.state().surface_layouts();
    assert_eq!(layouts.len(), 1);
    assert_eq!(layouts[0].name, "Custom 1");
    assert!(layouts[0].pads.iter().all(Option::is_none));
    // A pad picked and a note typed.
    h.get_by_label("Pad 2").click();
    h.run_steps(2);
    h.get_by_label("Pad note").click();
    h.run_steps(2);
    h.get_by_label("Pad note").type_text("F#2");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().surface_layouts()[0].pads[1], Some(54));
    // ↑ (Shift: an octave), Delete.
    h.get_by_label("Pad 2").click();
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().surface_layouts()[0].pads[1], Some(55));
    key(&mut h, Modifiers::SHIFT, Key::ArrowUp);
    assert_eq!(h.state().surface_layouts()[0].pads[1], Some(67));
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(h.state().surface_layouts()[0].pads[1], None);
    assert!(!h.state().bridge().transport().playing);
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(
        !h.state().bridge().transport().playing,
        "keys stay in the panel"
    );
    // New from pads: the Note mode's notes.
    h.get_by_label("New from pads").click();
    h.run_steps(3);
    let l = h.state().surface_layouts();
    assert_eq!(l.len(), 2);
    assert_eq!(l[1].pads[56], Some(48), "bottom left: the root");
    // Renamed.
    h.get_by_label("Layout name").click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.get_by_label("Layout name").type_text("Fingers");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().surface_layouts()[1].name, "Fingers");
    // Custom mode plays it; the mode buttons.
    h.get_by_label("Surface mode Custom").click();
    h.run_steps(3);
    assert_eq!(h.state().surface.mode, ripple_ui::surfaces::Mode::Custom);
    // Deleted; every edit one undo step.
    h.get_by_label("Delete layout").click();
    h.run_steps(3);
    assert_eq!(h.state().surface_layouts().len(), 1);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().surface.panel.open);
    run(&mut h, "undo");
    assert_eq!(h.state().surface_layouts().len(), 2);
}
