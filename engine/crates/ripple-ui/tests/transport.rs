//! N7a, driven as a person would (egui_kittest): the transport bar's tempo field (typed, the
//! arrows, dragged), Tap tempo, the time signature, the bars.beats.sixteenths position, the
//! CPU meter and the view and file buttons; the tempo lane (Alt+T: a change added, dragged,
//! ramped, stepped with the arrows, deleted; a time signature typed on its row); MIDI clips and
//! tracks made by hand (Ctrl+Shift+M, a double-click on an instrument lane, Insert MIDI and
//! audio track, the instrument/audio toggle, Sampler, Drum Rack); what is remembered between
//! launches. Every edit is one ripple-song undo step.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::{tokens, Workspace};
#[allow(unused_imports)]
use NodeT as _;

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1920.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn harness() -> Harness<'static, Workspace> {
    harness_of(Workspace::demo_on(Box::new(NullBridge::default())))
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn button(h: &mut Harness<'static, Workspace>, p: Pos2, pressed: bool) {
    h.event(Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, true);
    h.run_steps(1);
    button(h, p, false);
    h.run_steps(2);
}

fn double_click(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        button(h, p, true);
        h.run_steps(1);
        button(h, p, false);
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    button(h, a, true);
    h.run_steps(1);
    for i in 1..=6 {
        h.event(Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
    button(h, b, false);
    h.run_steps(2);
    h.remove_cursor();
    h.run_steps(1);
}

/// Everything in the focused field replaced by `text`.
fn retype(h: &mut Harness<'static, Workspace>, role: Role, text: &str) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_role(role).type_text(text);
    h.run_steps(1);
}

fn tempo(h: &Harness<'static, Workspace>) -> Value {
    h.state()
        .song()
        .room()
        .get("tempo")
        .cloned()
        .unwrap_or(Value::Null)
}

fn bpm(h: &Harness<'static, Workspace>) -> f64 {
    h.state().mirror().bpm()
}

fn points(h: &Harness<'static, Workspace>) -> Vec<Value> {
    tempo(h)
        .get("points")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default()
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

#[test]
fn the_tempo_is_typed_stepped_with_the_arrows_and_undone() {
    let mut h = harness();
    assert_eq!(h.get_by_label("Tempo").value().as_deref(), Some("120.00"));
    h.get_by_label("Tempo").click();
    h.run_steps(2);
    assert!(h.state().transport.typing(), "a click opens the field");
    retype(&mut h, Role::TextInput, "128");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(bpm(&h), 128.0);
    assert_eq!(h.get_by_label("Tempo").value().as_deref(), Some("128.00"));
    // Typing waits while the field has the keyboard: Space didn't play.
    assert!(!h.state().bridge().transport().playing);
    undo(&mut h);
    assert_eq!(bpm(&h), 120.0);

    // The arrows step it while it is being typed into (each step heard at once).
    h.get_by_label("Tempo").click();
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(bpm(&h), 122.0);
    key(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(bpm(&h), 121.9);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().transport.typing());
    // Not a number: nothing changes, the status says why.
    h.get_by_label("Tempo").click();
    h.run_steps(2);
    retype(&mut h, Role::TextInput, "fast");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(bpm(&h), 121.9);
    assert!(h.state().status().contains("beats a minute"));
}

#[test]
fn the_tempo_drags_up_and_down_as_one_undo_step() {
    let mut h = harness();
    let r = h.get_by_label("Tempo").rect();
    drag(&mut h, r.center(), r.center() - egui::vec2(0.0, 20.0));
    assert_eq!(bpm(&h), 130.0);
    drag(&mut h, r.center(), r.center() + egui::vec2(0.0, 40.0));
    assert_eq!(bpm(&h), 110.0);
    undo(&mut h);
    assert_eq!(bpm(&h), 130.0);
    undo(&mut h);
    assert_eq!(bpm(&h), 120.0);
}

#[test]
fn tap_tempo_takes_the_taps_tempo() {
    let mut h = harness();
    assert!(h.query_by_label("Tap tempo").is_some());
    let ws = h.state_mut();
    ws.tap(100.0);
    assert_eq!(ws.mirror().bpm(), 120.0);
    ws.tap(100.4);
    ws.tap(100.8);
    ws.tap(101.2);
    assert_eq!(ws.mirror().bpm(), 150.0);
    // The button is a tap too.
    h.get_by_label("Tap tempo").click();
    h.run_steps(1);
    assert!(h.state().transport.tap.count() >= 1);
}

#[test]
fn the_time_signature_is_typed_and_the_position_reads_bars_beats_sixteenths() {
    let mut h = harness();
    assert_eq!(h.get_by_label("Position").value().as_deref(), Some("1.1.1"));
    assert_eq!(h.get_by_label("Time").value().as_deref(), Some("0:00.000"));
    assert_eq!(
        h.get_by_label("Time signature").value().as_deref(),
        Some("4/4")
    );
    h.get_by_label("Time signature").click();
    h.run_steps(2);
    retype(&mut h, Role::TextInput, "7/8");
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(tempo(&h).get("beats").and_then(Value::as_f64), Some(7.0));
    assert_eq!(tempo(&h).get("unit").and_then(Value::as_f64), Some(8.0));
    assert_eq!(
        h.get_by_label("Time signature").value().as_deref(),
        Some("7/8")
    );
    // At 120 bpm a 7/8 bar lasts 1.75 s: 2 s is bar 2, its second eighth.
    h.state_mut().bridge_mut().locate(96_000);
    h.run_steps(2);
    assert_eq!(h.get_by_label("Position").value().as_deref(), Some("2.2.1"));
    assert_eq!(h.get_by_label("Time").value().as_deref(), Some("0:02.000"));
    undo(&mut h);
    assert_eq!(tempo(&h).get("beats"), None);
}

#[test]
fn the_transport_has_the_pages_buttons() {
    let mut h = harness();
    for name in [
        "Ripple Workspace: Settings",
        "Show Browser",
        "Show Session",
        "Show Mixer",
        "Open a song",
        "Save the song",
        "Export audio",
        "Show Help",
        "CPU",
        "Metronome",
        "Tempo lane",
    ] {
        h.get_by_label(name);
    }
    assert_eq!(h.get_by_label("CPU").value().as_deref(), Some("0%"));
    h.get_by_label("Show Browser").click();
    h.run_steps(2);
    assert!(h.state().browser.open);
    h.get_by_label("Show Browser").click();
    h.run_steps(2);
    assert!(!h.state().browser.open);
    h.get_by_label("Show Session").click();
    h.run_steps(2);
    assert!(h.state().session.open);
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!h.state().session.open);
    h.get_by_label("Show Mixer").click();
    h.run_steps(2);
    assert!(h.state().mixer.open);
    h.get_by_label("Show Mixer").click();
    h.run_steps(2);
    assert!(!h.state().mixer.open);
    // Help opens the manual.
    h.get_by_label("Show Help").click();
    h.run_steps(2);
    assert!(h.state().shell.help.open);
}

#[test]
fn the_tempo_lane_adds_moves_ramps_steps_and_deletes_changes() {
    let mut h = harness();
    key(&mut h, Modifiers::ALT, Key::T);
    assert!(h.state().view.arrange.tempo.shown);
    let band = h.get_by_label("Tempo changes").rect();
    let x_of = |h: &Harness<'static, Workspace>, t: f64| {
        let a = &h.state().view.arrange;
        a.tempo.rect.min.x + a.time.x(t) as f32
    };
    // A double-click in the lane: a change there (on the grid), selected.
    let x = x_of(&h, 4.0);
    double_click(&mut h, egui::pos2(x, band.min.y + 14.0));
    let pts = points(&h);
    assert_eq!(pts.len(), 1, "{pts:?}");
    assert_eq!(pts[0].get("b").and_then(Value::as_f64), Some(8.0));
    let added = pts[0].get("bpm").and_then(Value::as_f64).unwrap();
    assert!(added > 120.0, "higher up is faster: {added}");
    assert_eq!(h.state().view.arrange.tempo.sel, Some(1));
    // The arrows step its tempo, then move it a beat; Alt+R ramps the song's tempo to it.
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(
        points(&h)[0].get("bpm").and_then(Value::as_f64),
        Some(added + 1.0)
    );
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(points(&h)[0].get("b").and_then(Value::as_f64), Some(9.0));
    // A drag of the change down (slower).
    h.run_steps(1);
    let p = h.state().view.arrange.tempo.drawn[1];
    drag(&mut h, p, egui::pos2(p.x, band.max.y - 20.0));
    let moved = points(&h)[0].get("bpm").and_then(Value::as_f64).unwrap();
    assert!(moved < added, "{moved} < {added}");
    // A double-click on the song's own tempo ramps it to the change.
    let p0 = h.state().view.arrange.tempo.drawn[0];
    double_click(&mut h, egui::pos2(p0.x.max(band.min.x + 1.0), p0.y));
    assert_eq!(tempo(&h).get("ramp"), Some(&Value::Bool(true)));
    // Delete takes the selected change out (not the song's own).
    h.state_mut().view.arrange.tempo.sel = Some(1);
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert!(points(&h).is_empty());
    // Each was one undo step.
    for _ in 0..5 {
        undo(&mut h);
    }
    assert_eq!(points(&h).len(), 1);
    // A time signature typed on the lane's foot row, from that bar.
    let x = x_of(&h, 4.5);
    double_click(&mut h, egui::pos2(x, band.max.y - 6.0));
    retype(&mut h, Role::TextInput, "3/4");
    key(&mut h, Modifiers::NONE, Key::Enter);
    let sigs = tempo(&h).get("sigs").cloned().unwrap_or(Value::Null);
    assert_eq!(
        sigs.as_arr()
            .and_then(|a| a.first())
            .and_then(|s| s.get("bar"))
            .and_then(Value::as_f64),
        Some(3.0),
        "{sigs:?}"
    );
    // Esc lets the selection go; Alt+T hides the lane.
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().view.arrange.tempo.sel, None);
    key(&mut h, Modifiers::ALT, Key::T);
    assert!(!h.state().view.arrange.tempo.shown);
    assert!(h.query_by_label("Tempo lane").is_some(), "its button stays");
}

#[test]
fn the_tempo_commands_work_from_the_palette() {
    let mut h = harness();
    h.state_mut().bridge_mut().locate(96_000 * 2);
    h.run_steps(1);
    assert!(h.state_mut().run("tempo-change"));
    h.run_steps(1);
    assert!(h.state().view.arrange.tempo.shown);
    assert_eq!(points(&h)[0].get("b").and_then(Value::as_f64), Some(8.0));
    assert_eq!(h.state().view.arrange.tempo.sel, Some(1));
    // The last change has nothing to ramp to; the song's own tempo ramps to it.
    assert!(h.state_mut().run("tempo-ramp"));
    assert!(h.state().status().contains("last tempo stays"));
    h.state_mut().view.arrange.tempo.sel = Some(0);
    assert!(h.state_mut().run("tempo-ramp"));
    assert_eq!(tempo(&h).get("ramp"), Some(&Value::Bool(true)));
}

#[test]
fn midi_tracks_and_clips_are_made_by_hand() {
    let mut h = harness();
    let n = h.state_mut().tracks().len();
    // Insert MIDI track (Ctrl+Shift+T): after the selected track, with the synth, selected.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::T);
    assert_eq!(h.state_mut().tracks().len(), n + 1);
    let lane = h.state().view.selected;
    assert_eq!(lane, 1);
    assert!(h.state_mut().tracks()[lane].instrument);
    // A new MIDI clip at the playhead (Ctrl+Shift+M): one bar, opened in the piano roll.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::M);
    let midi = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let clip = midi
        .iter()
        .find(|c| c.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        .expect("a clip on the new track");
    assert_eq!(clip.get("len").and_then(Value::as_f64), Some(2.0));
    assert!(h.state().roll.is_open());
    key(&mut h, Modifiers::NONE, Key::Escape);
    // A double-click on an empty spot of the instrument lane: another one there.
    let lanes = h.get_by_label("Arrangement").rect();
    let (top, bottom) = {
        let a = &h.state().view.arrange;
        let r = a.rows().row(lane).unwrap();
        a.rows().span(r)
    };
    let x = lanes.min.x + h.state().view.arrange.time.x(8.2) as f32;
    let y = lanes.min.y + (top + bottom) / 2.0 - h.state().view.scroll_y;
    double_click(&mut h, egui::pos2(x, y));
    let count = |h: &Harness<'static, Workspace>| {
        h.state()
            .song()
            .room()
            .get("midi")
            .and_then(Value::as_arr)
            .map_or(0, |a| {
                a.iter()
                    .filter(|c| c.get("lane").and_then(Value::as_f64) == Some(lane as f64))
                    .count()
            })
    };
    assert_eq!(count(&h), 2);
    // An audio track's empty lane makes none.
    key(&mut h, Modifiers::NONE, Key::Escape);
    key(&mut h, Modifiers::COMMAND, Key::T);
    assert_eq!(h.state_mut().tracks().len(), n + 2);
    let audio = h.state().view.selected;
    assert!(!h.state_mut().tracks()[audio].instrument);
    // The instrument/audio toggle (Ctrl+Alt+I), Sampler and Drum Rack.
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::I);
    assert!(h.state_mut().tracks()[audio].instrument);
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::I);
    assert!(!h.state_mut().tracks()[audio].instrument);
    for (id, kind) in [("sampler", "sampler"), ("drum-rack", "drumRack")] {
        assert!(h.state_mut().run(id));
        h.run_steps(1);
        let t = h.state().song().room().get("tracks").cloned();
        let s = t.map(|t| t.to_json()).unwrap_or_default();
        assert!(s.contains(kind), "{id}: {kind} in {s}");
    }
    // Every one was one undo step.
    for _ in 0..8 {
        undo(&mut h);
    }
    assert_eq!(h.state_mut().tracks().len(), n);
}

#[test]
fn a_new_track_goes_after_a_groups_tracks() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(ripple_song::json::parse(r#"{"cmd":"groupTracks","lanes":[1,2]}"#).unwrap())
        .unwrap();
    let mut h = harness_of(ws);
    // Lane 1 is the group, 2 and 3 its tracks.
    h.state_mut().view.selected = 1;
    h.run_steps(1);
    key(&mut h, Modifiers::COMMAND, Key::T);
    assert_eq!(h.state().view.selected, 4);
}

#[test]
fn projects_folder_is_remembered() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    let dir = std::env::temp_dir().join(format!("ripple-n7a-{}", std::process::id()));
    let song = dir.join("My song");
    std::fs::create_dir_all(&song).unwrap();
    assert_eq!(ws.projects_at(), None);
    ws.keep_projects_at(&song);
    assert_eq!(ws.projects_at(), Some(dir.clone()));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn drum_pads_fit_the_panel_and_keep_their_names() {
    // Tall enough for four rows of 46 points; a short panel makes them shorter, never clipped.
    assert_eq!(ripple_ui::devices::drum::pad_size(280.0), (58.0, 46.0));
    // Short pads are wider: a name on one line ("Hat Closed").
    assert_eq!(ripple_ui::devices::drum::pad_size(150.0).0, 66.0);
    let (_, h) = ripple_ui::devices::drum::pad_size(150.0);
    assert!(4.0 * (h + 2.0) + 6.0 + 30.0 + 16.0 <= 150.0 + 1.0, "{h}");
}

#[test]
fn a_narrow_window_keeps_the_title_views_and_files_and_folds_the_rest_into_a_menu() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 1000.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(
            |ui, ws: &mut Workspace| ws.ui(ui),
            Workspace::demo_on(Box::new(NullBridge::default())),
        );
    h.run_steps(4);
    assert!(h.state().transport.fold.menu());
    assert!(h.query_by_label("Demo song").is_some());
    for name in [
        "Show Browser",
        "Show Session",
        "Show Mixer",
        "Open a song",
        "Show Help",
    ] {
        h.get_by_label(name);
    }
    // Count-in gave way: it is in the ⋯ menu.
    assert!(!h.state().transport.fold.shows("countin"));
    h.get_by_label("More controls").click();
    h.run_steps(2);
    h.get_by_label("Count-in: off").click();
    h.run_steps(2);
    assert!(h.state().record.count_in > 0);
}

#[test]
fn midi_inputs_switched_off_are_remembered() {
    let mut bridge = NullBridge::default();
    bridge.midi_inputs = vec!["Keystation 49".into(), "Launchpad X".into()];
    let mut h = harness_of(Workspace::demo_on(Box::new(bridge)));
    assert!(h.state_mut().run("audio-setup"));
    // The dialog settles where it is centred first.
    h.run_steps(4);
    let p = h.get_by_label("MIDI input Launchpad X").rect().center();
    click_at(&mut h, p);
    let off = |h: &mut Harness<'static, Workspace>| {
        h.state_mut()
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<NullBridge>()
            .unwrap()
            .midi_off
            .clone()
    };
    assert_eq!(off(&mut h), ["Launchpad X"]);
    assert_eq!(
        h.state().prefs.strings(ripple_ui::audio_prefs::MIDI_OFF),
        ["Launchpad X"]
    );
    assert_eq!(
        h.get_by_label("MIDI inputs").value().as_deref(),
        Some("Keystation 49, Launchpad X (off)")
    );
    let p = h.get_by_label("MIDI input Launchpad X").rect().center();
    click_at(&mut h, p);
    assert!(off(&mut h).is_empty());
    assert!(h
        .state()
        .prefs
        .strings(ripple_ui::audio_prefs::MIDI_OFF)
        .is_empty());
}
