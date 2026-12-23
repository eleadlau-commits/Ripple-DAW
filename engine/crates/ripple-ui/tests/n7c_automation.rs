//! N7c automation, driven as a person would through the AccessKit tree (egui_kittest): the
//! transport's Touch/Latch switch and Latch recording (a knob let go goes on writing its last
//! value until playback stops), plug-in parameters' automation (Show automation on a plug-in
//! knob, its moves written while recording, a plug-in window's gestures written or overriding
//! the envelope) and a MIDI clip's envelopes (Alt+E or the roll's Env: points added, dragged,
//! deleted, Unlinked with its own length, Clear, Esc). Each edit is one ripple-song command.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{EditGesture, PluginEdit, PluginParam, PluginStatus};
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::automation::env;
use ripple_ui::bridge::{NullBridge, SimPlugins};
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    harness_w(ws, 1920.0)
}

fn harness_w(ws: Workspace, w: f32) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(w, 990.0))
        .with_step_dt(1.0 / 30.0)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

/// Only track `lane`'s Plug-ins card (as tests/racks.rs draws it).
fn card_harness(ws: Workspace, lane: usize) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 600.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(move |ui, ws: &mut Workspace| ws.plugins_card(ui, lane), ws);
    h.run();
    h
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .unwrap()
}

fn press(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.hover_at(p);
    h.run_steps(1);
    h.event_modifiers(
        Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: m,
        },
        m,
    );
    h.run_steps(1);
}

fn release(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.event_modifiers(
        Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: m,
        },
        m,
    );
    h.run_steps(2);
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2) {
    press(h, p, Modifiers::NONE);
    release(h, p, Modifiers::NONE);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    click_at(h, p);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    press(h, a, Modifiers::NONE);
    for i in 1..=4 {
        h.event(Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    release(h, b, Modifiers::NONE);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

/// Track `lane`'s envelope `key` as the song has it.
fn envelope(ws: &Workspace, lane: usize, key: &str) -> Vec<env::Point> {
    let room = ws.song().room();
    let t = room.get("tracks").and_then(Value::as_arr).and_then(|l| {
        l.iter()
            .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
    });
    env::points_from(t.and_then(|t| t.get("automation")).and_then(|a| a.get(key)))
}

fn last_label(ws: &Workspace) -> Option<String> {
    ws.song().undo_labels().last().cloned()
}

// ---- Latch ----

#[test]
fn latch_keeps_writing_a_let_go_knob_s_value_until_playback_stops() {
    let mut h = harness(Workspace::demo());
    // The switch beside the Automation Arm: Touch, then Latch.
    let mode = h.get_by_label("Automation write mode");
    assert_eq!(mode.accesskit_node().value().as_deref(), Some("Touch"));
    click(&mut h, "Automation write mode");
    assert!(h.state().view.arrange.auto.latch);
    assert_eq!(
        h.get_by_label("Automation write mode")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("Latch")
    );
    assert!(h.state().status().starts_with("Latch"));
    // Arm, record (no track armed: Live's), turn Track 3's pan and let it go at 0.5 s.
    key(&mut h, Modifiers::ALT, Key::A);
    key(&mut h, Modifiers::NONE, Key::R);
    assert!(h.state().bridge().transport().recording);
    let knob = h
        .get_by_role_and_label(Role::ListItem, "Track 3")
        .get_by_label("Pan")
        .rect()
        .center();
    press(&mut h, knob, Modifiers::NONE);
    for i in 1..=6 {
        h.event(Event::PointerMoved(knob + egui::vec2(i as f32 * 8.0, 0.0)));
        h.run_steps(2);
    }
    null(&mut h).advance(0.5);
    release(&mut h, knob + egui::vec2(48.0, 0.0), Modifiers::NONE);
    // Let go: still writing (nothing written yet), heard at its value.
    assert!(h.state().view.arrange.auto.writing(2, "pan"));
    assert!(envelope(h.state(), 2, "pan").is_empty());
    let held = h.state().view.arrange.auto.written_value(2, "pan").unwrap();
    assert!(held > 0.3, "{held}");
    // The song plays on two seconds; then stops: the pass is written up to there.
    null(&mut h).advance(2.0);
    h.run_steps(3);
    assert!(h.state().view.arrange.auto.writing(2, "pan"));
    h.state_mut().run("play");
    h.run_steps(3);
    assert!(!h.state().view.arrange.auto.writing(2, "pan"));
    let e = envelope(h.state(), 2, "pan");
    let last = e.last().copied().expect("written");
    assert!(last[0] >= 2.4, "held to where the song got: {e:?}");
    assert!((last[1] - held).abs() < 1e-6, "its last value held: {e:?}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Record automation"));
    assert_eq!(
        h.state_mut().tracks()[2].pan,
        0.0,
        "the knob's own value stays"
    );
    // Back to Touch.
    click(&mut h, "Automation write mode");
    assert!(!h.state().view.arrange.auto.latch);
    assert!(h.state().status().starts_with("Touch"));
}

#[test]
fn a_narrow_bar_has_the_write_mode_in_its_more_menu() {
    let mut h = harness_w(Workspace::demo(), 1400.0);
    assert!(h.query_by_label("Automation write mode").is_none());
    click(&mut h, "More controls");
    click(&mut h, "Automation: Touch (click for Latch)");
    assert!(h.state().view.arrange.auto.latch);
    click(&mut h, "More controls");
    click(&mut h, "Automation: Latch (click for Touch)");
    assert!(!h.state().view.arrange.auto.latch);
}

// ---- Plug-in parameters ----

fn sim_bridge() -> NullBridge {
    let mut b = NullBridge::default();
    b.plugins = Some(SimPlugins {
        status: PluginStatus {
            editor: true,
            ..Default::default()
        },
        params: vec![PluginParam {
            id: 7,
            name: "Mix".into(),
            value: 0.5,
            default: 0.5,
            ..Default::default()
        }],
        ..Default::default()
    });
    b
}

/// The demo on the simulated plug-ins with Sim Verb in track 2's first slot, its parameters
/// shown on the card.
fn with_plugin() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(sim_bridge()));
    ws.apply(
        parse(r#"{"cmd":"setPlugin","lane":1,"slot":0,"plugin":{"path":"C:/VST3/Verb.vst3","cid":"AB","name":"Sim Verb"},"label":"Add plug-in"}"#)
            .unwrap(),
    )
    .unwrap();
    ws.devices.cards.open_params = Some((1, 0));
    ws
}

fn plugin(ws: &Workspace) -> Value {
    let room = ws.song().room();
    room.get("tracks")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(1.0))
        .unwrap()
        .get("plugins")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .clone()
}

#[test]
fn a_plug_in_knob_shows_its_automation_and_writes_it_while_recording() {
    let mut h = card_harness(with_plugin(), 1);
    // Right-click: its lane, in automation mode, the parameter named with the song.
    let p = h.get_by_label("Mix").rect().center();
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
    let ws = h.state();
    assert!(ws.view.arrange.auto.on, "automation mode");
    assert_eq!(ws.view.arrange.auto.key(1), "plug:0:7");
    assert_eq!(
        plugin(ws)
            .get("names")
            .and_then(|n| n.get("7"))
            .and_then(Value::as_str),
        Some("Mix")
    );
    assert_eq!(
        last_label(ws).as_deref(),
        Some("Automate plug-in parameter")
    );
    assert_eq!(ws.status(), "Automation: Sim Verb: Mix");
    // Recording with the Arm on: a turn is written as its envelope, one step.
    h.state_mut().view.arrange.auto.armed = true;
    {
        let b = null(&mut h);
        b.transport.playing = true;
        b.transport.recording = true;
    }
    let p = h.get_by_label("Mix").rect().center();
    press(&mut h, p, Modifiers::NONE);
    for i in 1..=4 {
        h.event(Event::PointerMoved(p + egui::vec2(0.0, -10.0 * i as f32)));
        h.run_steps(1);
        null(&mut h).advance(0.25);
    }
    release(&mut h, p + egui::vec2(0.0, -40.0), Modifiers::NONE);
    let e = envelope(h.state(), 1, "plug:0:7");
    assert!(e.len() >= 2, "written: {e:?}");
    assert!(e.last().unwrap()[1] > 0.6, "{e:?}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Record automation"));
    // The knob now shows it is automated; moved out of recording it overrides it.
    {
        let b = null(&mut h);
        b.transport.recording = false;
    }
    let p = h.get_by_label("Mix").rect().center();
    drag(&mut h, p, p + egui::vec2(0.0, 20.0));
    assert!(h.state().view.arrange.auto.overridden(1, "plug:0:7"));
    assert!(
        h.state().status().contains("overrides"),
        "{}",
        h.state().status()
    );
}

fn edit(h: &mut Harness<'static, Workspace>, gesture: EditGesture, value: Option<f64>) {
    null(h).plugins.as_mut().unwrap().edits.push(PluginEdit {
        lane: 1,
        slot: 0,
        id: 7,
        value,
        gesture,
    });
    h.run_steps(2);
}

#[test]
fn a_plug_in_window_s_gestures_are_written_while_recording_and_override_otherwise() {
    let mut h = harness(with_plugin());
    h.state_mut().view.arrange.auto.armed = true;
    {
        let b = null(&mut h);
        b.transport.playing = true;
        b.transport.recording = true;
    }
    // beginEdit, two moves a second apart, endEdit: one pass.
    edit(&mut h, EditGesture::Begin, None);
    edit(&mut h, EditGesture::Move, Some(0.2));
    assert!(h.state().view.arrange.auto.writing(1, "plug:0:7"));
    null(&mut h).advance(1.0);
    edit(&mut h, EditGesture::Move, Some(0.8));
    edit(&mut h, EditGesture::End, None);
    assert!(!h.state().view.arrange.auto.writing(1, "plug:0:7"));
    let e = envelope(h.state(), 1, "plug:0:7");
    assert!(e.iter().any(|p| (p[1] - 0.2).abs() < 1e-9), "{e:?}");
    assert!((e.last().unwrap()[1] - 0.8).abs() < 1e-9, "{e:?}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Record automation"));
    // A move with no gesture (its audio half): let go after a pause.
    null(&mut h).advance(1.0);
    edit(&mut h, EditGesture::Move, Some(0.4));
    assert!(h.state().view.arrange.auto.writing(1, "plug:0:7"));
    h.run_steps(20);
    assert!(!h.state().view.arrange.auto.writing(1, "plug:0:7"));
    // Not recording: the window's move overrides the envelope.
    null(&mut h).transport.recording = false;
    edit(&mut h, EditGesture::Move, Some(0.3));
    assert!(h.state().view.arrange.auto.overridden(1, "plug:0:7"));
    assert!(
        h.state().status().contains("Sim Verb: Mix is automated"),
        "{}",
        h.state().status()
    );
    // Latch: a window let go goes on writing until recording stops.
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::A);
    h.state_mut().set_latch(true);
    null(&mut h).transport.recording = true;
    edit(&mut h, EditGesture::Begin, None);
    edit(&mut h, EditGesture::Move, Some(0.9));
    edit(&mut h, EditGesture::End, None);
    assert!(h.state().view.arrange.auto.writing(1, "plug:0:7"));
    null(&mut h).advance(1.5);
    h.run_steps(2);
    null(&mut h).transport.recording = false;
    h.run_steps(2);
    assert!(!h.state().view.arrange.auto.writing(1, "plug:0:7"));
    // Held at 0.9 for the second and a half it ran on, then the line it had.
    let e = envelope(h.state(), 1, "plug:0:7");
    let t0 = e.iter().find(|p| (p[1] - 0.9).abs() < 1e-9).unwrap()[0];
    let v = env::value_at(&e, t0 + 1.4).unwrap();
    assert!((v - 0.9).abs() < 1e-9, "{e:?}");
}

// ---- A MIDI clip's envelopes ----

/// The demo and a MIDI clip on track 4 (0-2 s: four beats at 120).
fn midi_demo() -> (Workspace, String) {
    let mut ws = Workspace::demo();
    ws.apply(
        parse(r#"{"cmd":"addMidiClip","lane":3,"at":0,"len":2,"name":"Riff","notes":[{"p":60,"t":0,"d":1,"v":100}]}"#)
            .unwrap(),
    )
    .unwrap();
    let id = ws
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .get("id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    (ws, id)
}

fn midi_clip(ws: &Workspace) -> Value {
    ws.song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .clone()
}

fn clip_env(ws: &Workspace, key: &str) -> Vec<env::Point> {
    env::points_from(midi_clip(ws).get("envelopes").and_then(|e| e.get(key)))
}

/// Where fraction `fx` of the clip and `fy` of the value range are on the canvas.
fn at(h: &Harness<'static, Workspace>, fx: f32, fy: f32) -> Pos2 {
    let r = h.state().clip_env.canvas;
    egui::pos2(
        r.min.x + 10.0 + fx * (r.width() - 20.0),
        r.min.y + 10.0 + (1.0 - fy) * (r.height() - 20.0),
    )
}

#[test]
fn alt_e_edits_a_midi_clip_s_envelopes_linked_or_unlinked() {
    let (ws, id) = midi_demo();
    let mut h = harness(ws);
    h.state_mut().view.arrange.sel.clips = [id.clone()].into();
    key(&mut h, Modifiers::ALT, Key::E);
    assert!(h.state().clip_env.showing());
    assert!(h.query_by_label("Clip envelope").is_some());
    // The envelopes offered: the menu lists the track's volume and pan.
    click(&mut h, "Envelope");
    assert!(h.query_by_label("Track volume").is_some());
    click(&mut h, "Track pan");
    assert_eq!(h.state().clip_env.key, "pan");
    // A click adds a point (beat 2 of 4, pan halfway right), one step.
    let p = at(&h, 0.5, 0.75);
    click_at(&mut h, p);
    let e = clip_env(h.state(), "pan");
    assert_eq!(e.len(), 1);
    assert!(
        (e[0][0] - 2.0).abs() < 0.05 && (e[0][1] - 0.5).abs() < 0.02,
        "{e:?}"
    );
    assert_eq!(last_label(h.state()).as_deref(), Some("Clip envelope"));
    // Dragged to beat 1, at the bottom.
    let q = at(&h, 0.25, 0.0);
    drag(&mut h, p, q);
    let e = clip_env(h.state(), "pan");
    assert!((e[0][0] - 1.0).abs() < 0.05 && e[0][1] <= -0.99, "{e:?}");
    // Another point, then a double-click deletes the first.
    let p2 = at(&h, 0.75, 0.5);
    click_at(&mut h, p2);
    assert_eq!(clip_env(h.state(), "pan").len(), 2);
    h.run_steps(20);
    let q = at(&h, 0.25, 0.0);
    h.hover_at(q);
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: q,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(clip_env(h.state(), "pan").len(), 1);
    assert_eq!(
        last_label(h.state()).as_deref(),
        Some("Delete envelope point")
    );
    // Unlinked: its own length (the clip's four beats), then two typed.
    click(&mut h, "Unlinked envelopes");
    assert_eq!(
        midi_clip(h.state()).get("envLoop").and_then(Value::as_f64),
        Some(4.0)
    );
    let f = h.get_by_label("Envelope loop length").rect().center();
    click_at(&mut h, f);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.event(Event::Text("2".into()));
    h.run_steps(1);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(
        midi_clip(h.state()).get("envLoop").and_then(Value::as_f64),
        Some(2.0)
    );
    // A point clicked past the loop goes into it (beat 3 → 1).
    let p3 = at(&h, 0.75, 0.25);
    click_at(&mut h, p3);
    let e = clip_env(h.state(), "pan");
    assert!(e.iter().any(|p| (p[0] - 1.0).abs() < 0.05), "{e:?}");
    click(&mut h, "Unlinked envelopes");
    assert_eq!(
        midi_clip(h.state())
            .get("envLoop")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        0.0
    );
    // Delete clears it (one step, undone); Esc closes.
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert!(clip_env(h.state(), "pan").is_empty());
    assert_eq!(
        last_label(h.state()).as_deref(),
        Some("Clear clip envelope")
    );
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(clip_env(h.state(), "pan").len(), 2);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().clip_env.showing());
    assert!(h.query_by_label("Clip envelope").is_none());
}

#[test]
fn the_piano_roll_s_env_button_opens_its_clip_s_envelopes() {
    let (mut ws, id) = midi_demo();
    ws.open_clip(&id);
    let mut h = harness(ws);
    h.run_steps(2);
    assert!(h.state().roll.showing());
    click(&mut h, "Clip envelopes");
    assert!(h.state().clip_env.showing());
    assert!(!h.state().roll.is_open(), "one editor at a time");
    assert_eq!(h.state().clip_env.open.as_deref(), Some(id.as_str()));
    // Unlinked needs an envelope first.
    click(&mut h, "Unlinked envelopes");
    assert_eq!(midi_clip(h.state()).get("envLoop"), None);
    assert_eq!(
        h.state().clip_env.hint,
        Some("Draw an envelope first, then unlink it")
    );
}
