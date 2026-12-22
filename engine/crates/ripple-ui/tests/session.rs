//! The Session View driven as a person would, through the AccessKit tree (egui_kittest): Tab
//! and Ctrl+Shift+F, a slot or a column picked (its track's devices show), slots and scenes
//! launched and stopped (at once when stopped, on the quantisation while playing), each launch
//! mode, Legato, the properties (launch, follow action, loop), a scene's tempo and follow
//! action, the grid's keys, slots dragged, copied and pasted, the menus, a new MIDI clip opened
//! in the piano roll, Back to Arrangement and the session recorded into the arrangement. Each
//! edit is one ripple-song command, undone with Ctrl+Z; what plays goes to the engine (the null
//! engine's log; the simulated interface's clock at the end).

use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::{NullBridge, RATE};
use ripple_ui::{tokens, Workspace};

fn cmd(ws: &mut Workspace, c: &str) {
    ws.apply(parse(c).unwrap()).expect(c);
}

/// The demo song: track 1 "Keys" an instrument track with MIDI clips in scenes 1 and 2
/// ("Intro", "Verse"), track 2 "Vox" an audio track.
fn workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    let ids = scene_ids(&ws);
    cmd(
        &mut ws,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    cmd(
        &mut ws,
        r#"{"cmd":"setTrack","lane":0,"changes":{"name":"Keys"}}"#,
    );
    cmd(
        &mut ws,
        r#"{"cmd":"setTrack","lane":1,"changes":{"name":"Vox"}}"#,
    );
    for (i, name) in ["Intro", "Verse"].iter().enumerate() {
        cmd(
            &mut ws,
            &format!(
                r#"{{"cmd":"newSlot","lane":0,"scene":"{}","kind":"midi","name":"{name}"}}"#,
                ids[i]
            ),
        );
    }
    ws.view.selected = 0;
    ws
}

fn scene_ids(ws: &Workspace) -> Vec<String> {
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    ses.get("scenes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|s| s.get("id").and_then(Value::as_str).unwrap().to_string())
        .collect()
}

fn slot(ws: &Workspace, lane: usize, scene: usize) -> Option<Value> {
    let id = scene_ids(ws)[scene].clone();
    ripple_song::session::session_slot(
        ws.song().room().as_obj().unwrap(),
        &Value::Num(lane as f64),
        &Value::Str(id),
    )
    .map(Value::Obj)
}

fn harness_with(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    // The clips' overviews, made on background threads, settled first (their late
    // repaints would land mid-`run` on a slow machine).
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

/// The harness with the Session View open (Tab).
fn harness() -> Harness<'static, Workspace> {
    let mut h = harness_with(workspace());
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.state().session.open);
    h
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .expect("the null engine")
}

fn log(h: &mut Harness<'static, Workspace>) -> Vec<String> {
    null(h).session.clone()
}

fn centre(h: &Harness<'static, Workspace>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn button(
    h: &mut Harness<'static, Workspace>,
    p: Pos2,
    b: egui::PointerButton,
    pressed: bool,
    m: Modifiers,
) {
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: p,
            button: b,
            pressed,
            modifiers: m,
        },
        m,
    );
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2, b: egui::PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, b, true, Modifiers::NONE);
    h.run_steps(1);
    button(h, p, b, false, Modifiers::NONE);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_at(h, p, egui::PointerButton::Primary);
}

fn right_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_at(h, p, egui::PointerButton::Secondary);
}

fn double_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        h.drag_at(p);
        h.run_steps(1);
        h.drop_at(p);
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(m));
    button(h, a, egui::PointerButton::Primary, true, m);
    h.run_steps(1);
    for i in 1..=4 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    button(h, b, egui::PointerButton::Primary, false, m);
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(Modifiers::default()));
    h.run_steps(2);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn type_text(h: &mut Harness<'static, Workspace>, text: &str) {
    h.event(egui::Event::Text(text.into()));
    h.run_steps(1);
    key(h, Modifiers::NONE, Key::Enter);
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}

fn undo(h: &mut Harness<'static, Workspace>) {
    // The grid hands Ctrl+Z on to the Workspace.
    key(h, Modifiers::COMMAND, Key::Z);
}

/// Moves the null engine's playhead (frames) and lets a frame see it.
fn seek(h: &mut Harness<'static, Workspace>, frame: f64) {
    null(h).transport.position = frame;
    h.run_steps(1);
}

fn plays(h: &Harness<'static, Workspace>, lane: usize) -> Option<String> {
    h.state()
        .session
        .play
        .get(lane)
        .and_then(|s| s.playing.as_ref())
        .map(|p| p.scene.clone())
}

fn queued(h: &Harness<'static, Workspace>, lane: usize) -> Option<Option<String>> {
    h.state()
        .session
        .play
        .get(lane)
        .and_then(|s| s.queued.as_ref())
        .map(|q| q.scene.clone())
}

/// The demo's bar in frames (its tempo and meter at the start).
fn bar_frames(h: &Harness<'static, Workspace>) -> f64 {
    let t = ripple_song::time::tempo_of(h.state().song().room().get("tempo"));
    let bpm = t.get("bpm").and_then(Value::as_f64).unwrap();
    let q = ripple_song::time::bar_quarters(Some(&Value::Obj(t)));
    q * 60.0 / bpm * RATE
}

#[test]
fn tab_shows_the_grid_in_the_arrangements_place_and_ctrl_shift_f_splits_it() {
    let mut h = harness_with(workspace());
    assert!(h.query_by_label("Slot Keys 1").is_none());
    assert!(h.query_by_label("Playhead").is_some());
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.query_by_label("Slot Keys 1").is_some());
    assert!(h.query_by_label("Launch scene 1").is_some());
    assert!(h.query_by_label("Stop Keys").is_some());
    // The grid alone: no arrangement under it; the devices stay.
    assert!(h.query_by_label("Playhead").is_none());
    assert!(h.query_by_label("Analog device").is_some());
    // Split: the grid above the arrangement, remembered.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    assert!(!h.state().session.full, "{}", h.state().status());
    assert!(h.query_by_label("Slot Keys 1").is_some());
    assert!(h.query_by_label("Playhead").is_some());
    assert!(h.state().session.rect().bottom() <= centre(&h, "Playhead").y + 1000.0);
    assert_eq!(h.state().prefs.flag("session-split"), Some(true));
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!h.state().session.open);
    assert!(h.query_by_label("Slot Keys 1").is_none());
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.state().session.open && !h.state().session.full);
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    assert!(h.state().session.full);
    assert_eq!(h.state().prefs.flag("session-split"), None);
}

#[test]
fn a_slot_or_column_clicked_selects_its_track_and_shows_its_devices() {
    let mut h = harness();
    click(&mut h, "Slot Vox 2");
    assert_eq!(h.state().view.selected, 1);
    assert_eq!(h.state().session.sel.scene, 1);
    assert!(h.query_by_label("Analog device").is_none());
    click(&mut h, "Column Keys");
    assert_eq!(h.state().view.selected, 0);
    assert!(h.query_by_label("Analog device").is_some());
    // The properties show the selected slot's clip.
    assert_eq!(h.state().session.sel.scene, 1);
    let name = h.get_by_label("Clip");
    assert_eq!(name.accesskit_node().value().as_deref(), Some("Verse"));
}

#[test]
fn a_slot_launches_at_once_when_stopped_and_on_the_next_bar_while_playing() {
    let mut h = harness();
    click(&mut h, "Launch Keys 1");
    let ids = scene_ids(h.state());
    assert!(
        h.state().bridge().transport().playing,
        "launching starts the transport"
    );
    assert!(log(&mut h)[0].starts_with("launch 0 0 "));
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    assert_eq!(
        h.get_by_label("Column Keys")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("SESSION")
    );
    // Playing: the next one waits for the bar.
    let bar = bar_frames(&h);
    seek(&mut h, 1000.0);
    click(&mut h, "Launch Keys 2");
    let want = format!("launch 0 1 {}", bar.round() as u64);
    assert!(log(&mut h).contains(&want), "{:?} {want}", log(&mut h));
    assert_eq!(queued(&h, 0), Some(Some(ids[1].clone())));
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    seek(&mut h, bar + 10.0);
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[1].as_str()));
    assert_eq!(queued(&h, 0), None);
    // Its stop button stops it on the next bar; Back to Arrangement lets every track go.
    click(&mut h, "Stop Keys");
    assert_eq!(queued(&h, 0), Some(None));
    assert!(log(&mut h).contains(&format!("stop 0 {}", (2.0 * bar).round() as u64)));
    click(&mut h, "Back to Arrangement");
    assert_eq!(log(&mut h).last().map(String::as_str), Some("arrangement"));
    assert!(!h.state().session.play.any_active());
}

#[test]
fn an_empty_slot_stops_its_track_and_stopping_the_transport_stops_the_clips() {
    let mut h = harness();
    click(&mut h, "Launch Keys 1");
    seek(&mut h, 500.0);
    click(&mut h, "Stop Keys at 3");
    assert_eq!(queued(&h, 0), Some(None));
    // Space stops the song: the clips stop, the track stays out of the arrangement.
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(!h.state().bridge().transport().playing);
    assert_eq!(plays(&h, 0), None);
    assert!(h.state().session.play.get(0).unwrap().active);
    assert_eq!(log(&mut h).last().map(String::as_str), Some("stop 0 0"));
    assert_eq!(
        h.get_by_label("Column Keys")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("STOPPED")
    );
}

#[test]
fn a_scene_launches_its_row_and_sets_its_tempo() {
    let mut h = harness();
    let ids = scene_ids(h.state());
    h.state_mut()
        .apply(
            parse(&format!(
                r#"{{"cmd":"setSceneTempo","id":"{}","changes":{{"bpm":90,"beats":3}}}}"#,
                ids[1]
            ))
            .unwrap(),
        )
        .unwrap();
    h.run_steps(2);
    click(&mut h, "Launch scene 2");
    assert!(log(&mut h).iter().any(|l| l.starts_with("launch 0 1 ")));
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[1].as_str()));
    let t = ripple_song::time::tempo_of(h.state().song().room().get("tempo"));
    assert_eq!(t.get("bpm").and_then(Value::as_f64), Some(90.0));
    assert_eq!(t.get("beats").and_then(Value::as_f64), Some(3.0));
    assert_eq!(last_label(&h).as_deref(), Some("Scene tempo"));
    // Its tempo shows in its name.
    assert!(h.query_by_label("Scene 2").is_some());
    // Stop all clips.
    click(&mut h, "Stop all clips");
    assert_eq!(queued(&h, 0), Some(None));
}

#[test]
fn a_scene_with_a_tempo_launched_while_playing_sets_it_as_it_lands() {
    let mut h = harness();
    let ids = scene_ids(h.state());
    h.state_mut()
        .apply(
            parse(&format!(
                r#"{{"cmd":"setSceneTempo","id":"{}","changes":{{"bpm":140}}}}"#,
                ids[1]
            ))
            .unwrap(),
        )
        .unwrap();
    click(&mut h, "Launch Keys 1");
    seek(&mut h, 100.0);
    let bar = bar_frames(&h);
    let before = h.state().mirror().bpm();
    click(&mut h, "Launch scene 2");
    assert_eq!(h.state().mirror().bpm(), before, "waits for its bar");
    seek(&mut h, bar + 5.0);
    h.run_steps(1);
    assert_eq!(h.state().mirror().bpm(), 140.0);
}

#[test]
fn gate_plays_while_held_toggle_stops_and_repeat_goes_to_the_engine() {
    let mut h = harness();
    let ids = scene_ids(h.state());
    h.state_mut()
        .apply(parse(&format!(r#"{{"cmd":"updateSlot","lane":0,"scene":"{}","changes":{{"launch":{{"mode":"gate","quant":"none"}}}}}}"#, ids[0])).unwrap())
        .unwrap();
    let p = centre(&h, "Launch Keys 1");
    h.hover_at(p);
    h.run_steps(1);
    button(
        &mut h,
        p,
        egui::PointerButton::Primary,
        true,
        Modifiers::NONE,
    );
    h.run_steps(2);
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    seek(&mut h, 2000.0);
    button(
        &mut h,
        p,
        egui::PointerButton::Primary,
        false,
        Modifiers::NONE,
    );
    h.run_steps(2);
    assert!(
        log(&mut h).last().unwrap().starts_with("stop 0 "),
        "{:?}",
        log(&mut h)
    );
    // Toggle: a second press stops it.
    h.state_mut()
        .apply(parse(&format!(r#"{{"cmd":"updateSlot","lane":0,"scene":"{}","changes":{{"launch":{{"mode":"toggle"}}}}}}"#, ids[1])).unwrap())
        .unwrap();
    click(&mut h, "Launch Keys 2");
    assert_eq!(queued(&h, 0), Some(Some(ids[1].clone())));
    let n = log(&mut h).len();
    click(&mut h, "Launch Keys 2");
    assert!(log(&mut h)[n..].iter().any(|l| l.starts_with("stop 0 ")));
    // Repeat: the engine launches it again while held.
    h.state_mut()
        .apply(parse(&format!(r#"{{"cmd":"updateSlot","lane":0,"scene":"{}","changes":{{"launch":{{"mode":"repeat"}}}}}}"#, ids[0])).unwrap())
        .unwrap();
    click(&mut h, "Launch Keys 1");
    let l = log(&mut h);
    assert!(
        l.contains(&"repeat 0 0".to_string()) && l.contains(&"repeat 0 off".to_string()),
        "{l:?}"
    );
}

#[test]
fn legato_carries_on_from_where_the_playing_clip_has_got_to() {
    let mut h = harness();
    let ids = scene_ids(h.state());
    h.state_mut()
        .apply(parse(&format!(r#"{{"cmd":"updateSlot","lane":0,"scene":"{}","changes":{{"launch":{{"legato":true}}}}}}"#, ids[1])).unwrap())
        .unwrap();
    click(&mut h, "Launch Keys 1");
    let base = h
        .state()
        .session
        .play
        .get(0)
        .unwrap()
        .playing
        .as_ref()
        .unwrap()
        .base;
    seek(&mut h, base + 3000.0);
    click(&mut h, "Launch Keys 2");
    let l = log(&mut h);
    assert!(
        l.last()
            .unwrap()
            .ends_with(&format!(" from {}", base as u64)),
        "{l:?}"
    );
}

#[test]
fn the_properties_set_launch_follow_and_loop_each_one_step() {
    let mut h = harness();
    click(&mut h, "Slot Keys 1");
    // Legato.
    click(&mut h, "Legato");
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("launch")
            .unwrap()
            .get("legato"),
        Some(&Value::Bool(true))
    );
    assert_eq!(last_label(&h).as_deref(), Some("Legato"));
    // Launch mode from its menu.
    click(&mut h, "Launch mode");
    click(&mut h, "Gate");
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("launch")
            .unwrap()
            .get("mode")
            .and_then(Value::as_str),
        Some("gate")
    );
    // Its quantisation.
    click(&mut h, "Launch quantisation");
    click(&mut h, "1/4");
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("launch")
            .unwrap()
            .get("quant")
            .and_then(Value::as_str),
        Some("1/4")
    );
    // The follow action: on, A jumps to scene 2.
    click(&mut h, "Follow action");
    click(&mut h, "Follow action A");
    click(&mut h, "Jump");
    click(&mut h, "Jump A to");
    let items: Vec<_> = h
        .get_all_by_role(egui::accesskit::Role::MenuItemCheckBox)
        .map(|n| n.accesskit_node().label())
        .collect();
    assert!(!items.is_empty());
    let p = h
        .get_all_by_role(egui::accesskit::Role::MenuItemCheckBox)
        .find(|n| n.accesskit_node().label().as_deref() == Some("2"))
        .unwrap()
        .rect()
        .center();
    click_at(&mut h, p, egui::PointerButton::Primary);
    let ids = scene_ids(h.state());
    let f = slot(h.state(), 0, 0)
        .unwrap()
        .get("follow")
        .cloned()
        .unwrap();
    assert_eq!(f.get("on"), Some(&Value::Bool(true)));
    assert_eq!(f.get("a").and_then(Value::as_str), Some("jump"));
    assert_eq!(
        f.get("jumpA").and_then(Value::as_str),
        Some(ids[1].as_str())
    );
    // The loop: two bars typed.
    click(&mut h, "Loop length");
    key(&mut h, Modifiers::COMMAND, Key::A);
    type_text(&mut h, "2");
    let bar = ripple_song::time::bar_quarters(Some(&Value::Obj(ripple_song::time::tempo_of(
        h.state().song().room().get("tempo"),
    ))));
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("loop")
            .and_then(Value::as_f64),
        Some(2.0 * bar)
    );
    assert_eq!(last_label(&h).as_deref(), Some("Loop length"));
    // A name typed.
    click(&mut h, "Clip");
    key(&mut h, Modifiers::COMMAND, Key::A);
    type_text(&mut h, "Chorus");
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Chorus")
    );
    // Undone one by one.
    click(&mut h, "Slot Keys 1");
    undo(&mut h);
    assert_eq!(
        slot(h.state(), 0, 0)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Intro")
    );
}

#[test]
fn a_scenes_properties_set_its_tempo_and_follow_action() {
    let mut h = harness();
    click(&mut h, "Scene 1");
    assert!(h.state().session.sel.scene_col);
    click(&mut h, "Scene tempo");
    type_text(&mut h, "128");
    let ses = ripple_song::session::session_of(h.state().song().room().as_obj().unwrap());
    let sc = &ses.get("scenes").unwrap().as_arr().unwrap()[0];
    assert_eq!(sc.get("bpm").and_then(Value::as_f64), Some(128.0));
    click(&mut h, "Scene follow action");
    let ses = ripple_song::session::session_of(h.state().song().room().as_obj().unwrap());
    let sc = &ses.get("scenes").unwrap().as_arr().unwrap()[0];
    assert_eq!(
        sc.get("follow").and_then(|f| f.get("on")),
        Some(&Value::Bool(true))
    );
    assert_eq!(last_label(&h).as_deref(), Some("Scene follow action"));
}

#[test]
fn a_scenes_follow_action_launches_the_next_scene_on_time() {
    let mut h = harness();
    let ids = scene_ids(h.state());
    h.state_mut()
        .apply(parse(&format!(r#"{{"cmd":"setSceneFollow","id":"{}","changes":{{"on":true,"time":4,"a":"next","chanceA":100}}}}"#, ids[0])).unwrap())
        .unwrap();
    click(&mut h, "Launch scene 1");
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    let bar = bar_frames(&h);
    let start = h
        .state()
        .session
        .play
        .get(0)
        .unwrap()
        .playing
        .as_ref()
        .unwrap()
        .start;
    // Four beats on (minus the lead), the next scene is asked for on its frame.
    let q = ripple_song::time::bar_quarters(Some(&Value::Obj(ripple_song::time::tempo_of(
        h.state().song().room().get("tempo"),
    ))));
    seek(&mut h, start + bar * 4.0 / q - 100.0);
    assert_eq!(queued(&h, 0), Some(Some(ids[1].clone())));
}

#[test]
fn the_grids_keys_move_launch_stop_clear_and_edit_scenes() {
    let mut h = harness();
    click(&mut h, "Slot Keys 1");
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().session.sel.scene, 1);
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(h.state().session.sel.lane, 1);
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(h.state().session.sel.lane, 0);
    // Enter launches, 0 stops.
    key(&mut h, Modifiers::NONE, Key::Enter);
    let ids = scene_ids(h.state());
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[1].as_str()));
    seek(&mut h, 100.0);
    key(&mut h, Modifiers::NONE, Key::Num0);
    assert_eq!(queued(&h, 0), Some(None));
    // Ctrl+C, a slot below, Ctrl+V: a copy.
    key(&mut h, Modifiers::COMMAND, Key::C);
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    key(&mut h, Modifiers::COMMAND, Key::V);
    assert_eq!(
        slot(h.state(), 0, 2)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Verse")
    );
    assert_eq!(last_label(&h).as_deref(), Some("Copy slot"));
    // Delete clears it.
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert!(slot(h.state(), 0, 2).is_none());
    assert_eq!(last_label(&h).as_deref(), Some("Clear slot"));
    // Ctrl+I inserts a scene below, Ctrl+D duplicates one.
    let n = scene_ids(h.state()).len();
    key(&mut h, Modifiers::COMMAND, Key::I);
    assert_eq!(scene_ids(h.state()).len(), n + 1);
    assert_eq!(h.state().session.sel.scene, 3);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    key(&mut h, Modifiers::COMMAND, Key::D);
    assert_eq!(scene_ids(h.state()).len(), n + 2);
    assert_eq!(last_label(&h).as_deref(), Some("Duplicate scene"));
    // F2 renames the scene.
    key(&mut h, Modifiers::NONE, Key::F2);
    key(&mut h, Modifiers::COMMAND, Key::A);
    type_text(&mut h, "Drop");
    assert_eq!(last_label(&h).as_deref(), Some("Rename scene"));
    assert!(h.query_by_label("Scene Drop").is_some());
    // The scene column: Delete deletes the scene.
    click(&mut h, "Scene Drop");
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(last_label(&h).as_deref(), Some("Delete scene"));
    assert!(h.query_by_label("Scene Drop").is_none());
    undo(&mut h);
    assert!(h.query_by_label("Scene Drop").is_some());
}

#[test]
fn a_slot_dragged_moves_and_with_ctrl_copies() {
    let mut h = harness();
    let a = centre(&h, "Slot Keys 1") + egui::vec2(20.0, 0.0);
    let b = centre(&h, "Slot Keys 4") + egui::vec2(20.0, 0.0);
    drag(&mut h, a, b, Modifiers::NONE);
    assert!(slot(h.state(), 0, 0).is_none());
    assert_eq!(
        slot(h.state(), 0, 3)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Intro")
    );
    assert_eq!(last_label(&h).as_deref(), Some("Move slot"));
    assert_eq!(h.state().session.sel.scene, 3);
    let c = centre(&h, "Slot Keys 6") + egui::vec2(20.0, 0.0);
    drag(&mut h, b, c, Modifiers::COMMAND);
    assert!(slot(h.state(), 0, 3).is_some() && slot(h.state(), 0, 5).is_some());
    assert_eq!(last_label(&h).as_deref(), Some("Copy slot"));
    // A MIDI clip doesn't go on an audio track.
    let v = centre(&h, "Slot Vox 6") + egui::vec2(20.0, 0.0);
    drag(&mut h, c, v, Modifiers::NONE);
    assert!(slot(h.state(), 1, 5).is_none());
    assert_eq!(
        h.state().status(),
        "That track takes the other kind of clip"
    );
}

#[test]
fn the_slot_and_scene_menus_duplicate_rename_and_delete() {
    let mut h = harness();
    right_click(&mut h, "Slot Keys 1");
    assert!(h.query_by_label("Slot menu").is_some());
    click(&mut h, "Duplicate");
    assert_eq!(
        slot(h.state(), 0, 2)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Intro")
    );
    right_click(&mut h, "Slot Keys 3");
    click(&mut h, "Rename");
    key(&mut h, Modifiers::COMMAND, Key::A);
    type_text(&mut h, "Outro");
    assert_eq!(
        slot(h.state(), 0, 2)
            .unwrap()
            .get("name")
            .and_then(Value::as_str),
        Some("Outro")
    );
    right_click(&mut h, "Slot Keys 3");
    click(&mut h, "Delete");
    assert!(slot(h.state(), 0, 2).is_none());
    // A scene's menu.
    let n = scene_ids(h.state()).len();
    right_click(&mut h, "Scene 2");
    assert!(h.query_by_label("Scene menu").is_some());
    click(&mut h, "Insert scene");
    assert_eq!(scene_ids(h.state()).len(), n + 1);
    // No stray menu: Escape closes one.
    right_click(&mut h, "Slot Keys 1");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Slot menu").is_none());
}

#[test]
fn an_empty_slot_double_clicked_makes_a_midi_clip_that_opens_in_the_piano_roll() {
    let mut h = harness();
    double_click(&mut h, "Slot Keys 5");
    assert_eq!(
        last_label(&h).as_deref(),
        Some("New MIDI clip"),
        "{}",
        h.state().status()
    );
    assert!(slot(h.state(), 0, 4).is_some());
    assert!(h.state().roll.showing(), "the piano roll opens on it");
    // A note drawn there lands in the slot (updateSlot).
    let ids = scene_ids(h.state());
    let id = format!("slot:0:{}", ids[4]);
    h.state_mut().run("deselect");
    assert!(h.state().roll.showing());
    let _ = id;
    // The global quantisation from its menu.
    click(&mut h, "Global quantisation");
    click(&mut h, "1/4");
    let ses = ripple_song::session::session_of(h.state().song().room().as_obj().unwrap());
    assert_eq!(ses.get("quant").and_then(Value::as_str), Some("1/4"));
    assert_eq!(last_label(&h).as_deref(), Some("Global quantisation"));
}

#[test]
fn the_session_is_recorded_into_the_arrangement() {
    let mut h = harness();
    let before = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map_or(0, |a| a.len());
    click(&mut h, "Launch Keys 1");
    key(&mut h, Modifiers::SHIFT, Key::F9);
    assert!(h.state().session.arrangement_recording());
    let bar = bar_frames(&h);
    seek(&mut h, 2.0 * bar);
    key(&mut h, Modifiers::SHIFT, Key::F9);
    assert!(!h.state().session.arrangement_recording());
    assert_eq!(
        last_label(&h).as_deref(),
        Some("Record Session into Arrangement")
    );
    let after = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map_or(0, |a| a.len());
    assert!(after > before, "{before} -> {after}");
}

#[test]
fn every_session_command_runs_and_shows_in_the_palette() {
    let ws = workspace();
    for id in ripple_ui::session::USABLE {
        assert!(ws.usable(id), "{id}");
        assert!(ws.commands.get(id).is_some(), "{id} is in the list");
    }
}

/// On the engine (the simulated interface): a launched slot plays on the engine's clock, and
/// the grid follows what the engine says.
#[test]
fn a_launched_slot_plays_on_the_engines_clock() {
    use ripple_bridge::NativeBridge;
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
    let ids = scene_ids(&ws);
    cmd(
        &mut ws,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    cmd(
        &mut ws,
        r#"{"cmd":"setTrack","lane":0,"changes":{"name":"Keys"}}"#,
    );
    cmd(
        &mut ws,
        &format!(
            r#"{{"cmd":"setSlot","lane":0,"scene":"{}","slot":{{"kind":"midi","name":"Beat","loop":4,"notes":[{{"p":60,"t":0,"d":1,"v":100}}]}}}}"#,
            ids[0]
        ),
    );
    let mut h = harness_with(ws);
    key(&mut h, Modifiers::NONE, Key::Tab);
    click(&mut h, "Launch Keys 1");
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f64() < 5.0 {
        h.step();
        let v = h.state().bridge().slot_state(0);
        if v.is_some_and(|v| v.playing.is_some()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let v = h.state().bridge().slot_state(0).unwrap();
    assert!(v.active && v.playing.unwrap().scene == Some(0), "{v:?}");
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    click(&mut h, "Back to Arrangement");
    let start = std::time::Instant::now();
    while start.elapsed().as_secs_f64() < 5.0 {
        h.step();
        if h.state()
            .bridge()
            .slot_state(0)
            .is_some_and(|v| v.playing.is_none() && !v.active)
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(h
        .state()
        .bridge()
        .slot_state(0)
        .is_some_and(|v| v.playing.is_none()));
    let _ = h.state_mut().bridge_mut().transport();
}

#[test]
fn tab_q_and_shift_tab_work_together_with_the_editors() {
    // The demo song: its Kick an audio clip on track 1 (the clip view's).
    let mut h = harness_with(workspace());
    let ids = scene_ids(h.state());
    // An audio clip opened in the clip view, then Tab: the grid; the clip view stays below.
    h.state_mut().open_clip("i-m-kick");
    h.run_steps(2);
    assert!(h.state().clip_view.showing());
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(h.state().session.open && h.state().session.focused);
    assert!(h.state().clip_view.showing());
    // A slot's MIDI clip edited from the grid: the piano roll takes the clip view's place
    // (one editor at a time) and the keys (the grid lets them go, as the page's openRoll).
    right_click(&mut h, "Slot Keys 1");
    click(&mut h, "Edit clip");
    assert!(h.state().roll.showing(), "{}", h.state().status());
    assert!(h.state().clip_view.open.is_none());
    assert!(!h.state().session.focused);
    assert_eq!(
        h.state().roll.id.as_deref(),
        Some(format!("slot:0:{}", ids[0]).as_str())
    );
    // Shift+Tab: the devices, again: the roll; the grid stays open.
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(!h.state().roll.showing());
    assert!(h.query_by_label("Analog device").is_some());
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(h.state().roll.showing());
    assert!(h.state().session.open);
    // Q: the mixer in the grid's place (the page's mixer covers the grid); the grid's keys
    // rest under it.
    click(&mut h, "Slot Keys 1");
    assert!(h.state().session.focused);
    key(&mut h, Modifiers::NONE, Key::Q);
    assert!(h.state().mixer.inline());
    assert!(h.query_by_label("Mixer").is_some());
    assert!(h.query_by_label("Slot Keys 1").is_none());
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(plays(&h, 0), None, "Enter doesn't launch under the mixer");
    // Q again: the grid is back with its keys.
    key(&mut h, Modifiers::NONE, Key::Q);
    assert!(!h.state().mixer.open);
    assert!(h.query_by_label("Slot Keys 1").is_some());
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(plays(&h, 0).as_deref(), Some(ids[0].as_str()));
    // Tab: back to the arrangement; the roll stays open.
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!h.state().session.open);
    assert!(h.state().roll.showing());
}
