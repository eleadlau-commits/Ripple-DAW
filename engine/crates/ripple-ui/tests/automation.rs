//! Automation and the track heads' controls driven as a person would, through the AccessKit
//! tree (egui_kittest): automation mode (Shift+A), points added, dragged (on the grid; Alt
//! free; Shift only the value), lines dragged and bent (Alt), points deleted, the lane's
//! parameter picked, the knobs (turned, following their envelope as the song plays, overriding
//! it, re-enabled, written while recording with the Automation Arm on), the monitor switch,
//! the record input, the return tracks hidden and shown and their lanes. Each edit is one
//! ripple-song command, undone with Ctrl+Z.

use egui::{Key, Modifiers, Pos2, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::Value;
use ripple_ui::automation::{env, RETURN_LANE};
use ripple_ui::bridge::NullBridge;
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1920.0, 900.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    // The first frame asks for the clips' overviews; they're made on background threads,
    // whose repaints would land mid-`run` on a slow machine: wait for them first.
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

fn demo() -> Harness<'static, Workspace> {
    harness(Workspace::demo())
}

/// Automation mode on (Shift+A).
fn auto_mode(h: &mut Harness<'static, Workspace>) {
    h.key_press_modifiers(Modifiers::SHIFT, Key::A);
    h.run_steps(2);
    assert!(h.state().view.arrange.auto.on);
}

/// Where time `t` is on row `row`'s lane, `dy` below its top.
fn at(h: &Harness<'static, Workspace>, t: f64, row: usize, dy: f32) -> Pos2 {
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let a = &ws.view.arrange;
    let (top, _) = a.rows().span(row);
    egui::pos2(
        lanes.min.x + a.time.x(t) as f32,
        lanes.min.y + top - ws.view.scroll_y + dy,
    )
}

fn press(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.hover_at(p);
    h.run_steps(1);
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: m,
        },
        m,
    );
    h.run_steps(1);
}

fn release(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.event_modifiers(
        egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: m,
        },
        m,
    );
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    press(h, p, m);
    release(h, p, m);
}

/// A drag from `a` to `b` with modifiers held throughout.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(m));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: m,
    };
    h.event(button(a, true));
    h.run_steps(1);
    for i in 1..=4 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    h.event(button(b, false));
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(Modifiers::default()));
    h.run_steps(2);
}

/// Track `lane`'s envelope `key` as the song has it.
fn envelope(h: &Harness<'static, Workspace>, lane: usize, key: &str) -> Vec<env::Point> {
    let room = h.state().song().room();
    let t = room.get("tracks").and_then(Value::as_arr).and_then(|l| {
        l.iter()
            .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
    });
    env::points_from(t.and_then(|t| t.get("automation")).and_then(|a| a.get(key)))
}

fn undo(h: &mut Harness<'static, Workspace>) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
}

fn apply(h: &mut Harness<'static, Workspace>, cmd: &str) {
    h.state_mut()
        .apply(ripple_ui::app::cmd(cmd))
        .expect("applies");
    h.run_steps(2);
}

#[test]
fn shift_a_shows_each_lane_s_envelope_and_its_parameter() {
    let mut h = demo();
    assert!(h.query_by_label("Automation parameter").is_none());
    auto_mode(&mut h);
    // Each track's head names its lane's parameter (Volume to start).
    let p = h.get_all_by_label("Automation parameter").next().unwrap();
    assert!(p.value().is_some_and(|v| v.starts_with("Volume")));
    h.key_press_modifiers(Modifiers::SHIFT, Key::A);
    h.run_steps(2);
    assert!(!h.state().view.arrange.auto.on);
    assert!(h.query_by_label("Automation parameter").is_none());
}

#[test]
fn a_click_adds_a_point_on_the_grid_and_alt_off_it() {
    let mut h = demo();
    auto_mode(&mut h);
    let p = at(&h, 2.02, 0, 50.0);
    click(&mut h, p, Modifiers::NONE);
    let e = envelope(&h, 0, "gain");
    assert_eq!(e.len(), 1, "one point");
    assert!((e[0][0] - 2.0).abs() < 0.03, "snapped near 2 s: {:?}", e[0]);
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Add automation point")
    );
    // Alt: where it was clicked.
    let p = at(&h, 5.137, 0, 40.0);
    click(&mut h, p, Modifiers::ALT);
    let e = envelope(&h, 0, "gain");
    assert_eq!(e.len(), 2);
    assert!((e[1][0] - 5.137).abs() < 0.02, "{:?}", e[1]);
    undo(&mut h);
    undo(&mut h);
    assert!(envelope(&h, 0, "gain").is_empty());
}

#[test]
fn points_and_lines_are_dragged_bent_and_deleted() {
    let mut h = demo();
    auto_mode(&mut h);
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"pan","points":[[1,-1],[3,1]],"label":"Automation"}"#,
    );
    h.state_mut().view.arrange.auto.set_key(0, "pan");
    h.run_steps(2);
    let band = |h: &Harness<'static, Workspace>| {
        let lanes = h.get_by_label("Arrangement").rect();
        let ws = h.state();
        let (top, bottom) = ws.view.arrange.rows().span(0);
        env::Band::of_row(
            lanes.min.y + top - ws.view.scroll_y,
            lanes.min.y + bottom - ws.view.scroll_y,
        )
    };
    // The first point dragged up to the middle (pan 0), Shift: its time kept.
    let b = band(&h);
    let x1 = at(&h, 1.0, 0, 0.0).x;
    let from = egui::pos2(x1, b.y("pan", -1.0));
    let to = egui::pos2(x1 + 40.0, b.y("pan", 0.0));
    drag(&mut h, from, to, Modifiers::SHIFT);
    let e = envelope(&h, 0, "pan");
    assert_eq!(e[0][0], 1.0, "Shift keeps its time");
    assert!(e[0][1].abs() < 0.05, "{:?}", e[0]);
    // Without Shift it moves in time too, on the grid.
    let from = egui::pos2(x1, b.y("pan", e[0][1]));
    let to = egui::pos2(at(&h, 1.5, 0, 0.0).x, b.y("pan", 0.0));
    drag(&mut h, from, to, Modifiers::NONE);
    let e = envelope(&h, 0, "pan");
    assert!((e[0][0] - 1.5).abs() < 0.05, "{:?}", e[0]);
    // Alt-drag on the line between them bends it.
    let xm = at(&h, 2.25, 0, 0.0).x;
    let ym = b.y("pan", env::value_at(&e, 2.25).unwrap());
    drag(
        &mut h,
        egui::pos2(xm, ym),
        egui::pos2(xm, ym - 20.0),
        Modifiers::ALT,
    );
    let e = envelope(&h, 0, "pan");
    assert!(e[0][2] != 0.0, "curved: {:?}", e);
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Curve automation")
    );
    // A plain drag on the line moves both ends.
    let ym = b.y("pan", env::value_at(&e, 2.25).unwrap());
    let before = e.clone();
    drag(
        &mut h,
        egui::pos2(xm, ym),
        egui::pos2(xm, ym + 10.0),
        Modifiers::NONE,
    );
    let e = envelope(&h, 0, "pan");
    assert!(e[0][1] < before[0][1] && e[1][1] < before[1][1], "{e:?}");
    // A double-click on a point deletes it.
    let p = egui::pos2(at(&h, e[1][0], 0, 0.0).x, b.y("pan", e[1][1]));
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        h.drag_at(p);
        h.run_steps(1);
        h.drop_at(p);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(envelope(&h, 0, "pan").len(), 1);
    undo(&mut h);
    assert_eq!(envelope(&h, 0, "pan").len(), 2);
}

#[test]
fn the_picker_chooses_the_lane_s_parameter() {
    let mut h = demo();
    auto_mode(&mut h);
    let head = h.get_by_role_and_label(Role::ListItem, "Track 2");
    head.get_by_label("Automation parameter").click();
    h.run_steps(2);
    h.get_by_role_and_label(Role::Button, "Pan").click();
    h.run_steps(2);
    assert_eq!(h.state().view.arrange.auto.key(1), "pan");
    let p = at(&h, 4.0, 1, 50.0);
    click(&mut h, p, Modifiers::NONE);
    assert_eq!(envelope(&h, 1, "pan").len(), 1);
    assert!(envelope(&h, 1, "gain").is_empty());
}

#[test]
fn knobs_turn_follow_override_and_are_re_enabled() {
    let mut h = demo();
    // Turned by hand: one setTrack, undone.
    let knob = h
        .get_by_role_and_label(Role::ListItem, "Track 1")
        .get_by_label("Volume")
        .rect()
        .center();
    drag(&mut h, knob, knob + egui::vec2(0.0, 24.0), Modifiers::NONE);
    let g = h.state_mut().tracks()[0].gain;
    assert!(g < 0.6, "turned down to about -6 dB: {g}");
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Volume")
    );
    undo(&mut h);
    assert_eq!(h.state_mut().tracks()[0].gain, 1.0);
    // Double-click: back to 0 dB (it is already).
    // Automated: the knob follows the envelope as the song plays.
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"pan","points":[[0,-1],[10,1]],"label":"Automation"}"#,
    );
    h.state_mut().run("play");
    let pan = |h: &Harness<'static, Workspace>| {
        h.get_by_role_and_label(Role::ListItem, "Track 1")
            .get_by_label("Pan")
            .accesskit_node()
            .numeric_value()
            .unwrap()
    };
    let p0 = pan(&h);
    if let Some(b) = h
        .state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
    {
        b.advance(2.0);
    }
    h.run_steps(2);
    let p1 = pan(&h);
    assert!(
        p1 > p0 + 15.0,
        "the knob follows the envelope: {p0} then {p1}"
    );
    // Moved by hand: overridden (greyed), until Re-enable Automation.
    let knob = h
        .get_by_role_and_label(Role::ListItem, "Track 1")
        .get_by_label("Pan")
        .rect()
        .center();
    drag(&mut h, knob, knob + egui::vec2(-30.0, 0.0), Modifiers::NONE);
    assert!(h.state().view.arrange.auto.overridden(0, "pan"));
    assert!(h.state().status().contains("overrides"));
    h.key_press_modifiers(Modifiers::ALT | Modifiers::SHIFT, Key::A);
    h.run_steps(2);
    assert!(!h.state().view.arrange.auto.overridden(0, "pan"));
    assert_eq!(h.state().status(), "Automation plays again");
    h.state_mut().run("play");
}

#[test]
fn the_automation_arm_writes_a_knob_s_moves_while_recording() {
    let mut h = demo();
    h.key_press_modifiers(Modifiers::ALT, Key::A);
    h.run_steps(2);
    assert!(h.state().view.arrange.auto.armed);
    // R records (N6): with the Automation Arm on, with no track armed (Live's).
    h.key_press(Key::R);
    h.run_steps(2);
    assert!(h.state().bridge().transport().recording);
    assert!(h.state().view.arrange.armed.is_empty());
    let knob = h
        .get_by_role_and_label(Role::ListItem, "Track 3")
        .get_by_label("Pan")
        .rect()
        .center();
    press(&mut h, knob, Modifiers::NONE);
    for i in 1..=6 {
        h.event_modifiers(
            egui::Event::PointerMoved(knob + egui::vec2(i as f32 * 8.0, 0.0)),
            Modifiers::NONE,
        );
        h.run_steps(3);
    }
    release(&mut h, knob + egui::vec2(48.0, 0.0), Modifiers::NONE);
    h.state_mut().run("play");
    let e = envelope(&h, 2, "pan");
    assert!(e.len() >= 2, "written: {e:?}");
    assert!(e.last().unwrap()[1] > 0.3);
    assert_eq!(
        h.state_mut().tracks()[2].pan,
        0.0,
        "the knob's own value stays"
    );
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Record automation")
    );
}

#[test]
fn monitor_and_record_input_are_set_on_the_head() {
    let mut h = demo();
    let head = h.get_by_role_and_label(Role::ListItem, "Track 1");
    head.get_by_label("Monitor In").click();
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks()[0].monitor, "in");
    let head = h.get_by_role_and_label(Role::ListItem, "Track 1");
    assert_eq!(
        head.get_by_label("Monitor In")
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    head.get_by_label("Record input").click();
    h.run_steps(2);
    h.get_by_label("In 1+2").click();
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks()[0].input, Some((0, true)));
    let head = h.get_by_role_and_label(Role::ListItem, "Track 1");
    assert_eq!(
        head.get_by_label("Record input").value().as_deref(),
        Some("In 1+2")
    );
    undo(&mut h);
    assert_eq!(h.state_mut().tracks()[0].input, Some((0, false)));
}

#[test]
fn return_tracks_hide_show_and_have_lanes() {
    let mut h = demo();
    assert!(h.query_by_label_contains("Return A").is_some());
    h.key_press_modifiers(
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::H,
    );
    h.run_steps(2);
    assert!(ripple_song::cmd::view::returns_hidden(
        h.state().song().room()
    ));
    assert!(h.query_by_label_contains("Return A").is_none());
    h.get_by_label("Show return tracks").click();
    h.run_steps(2);
    assert!(!ripple_song::cmd::view::returns_hidden(
        h.state().song().room()
    ));
    // A return's mute.
    let row = h.get_by_label_contains("Return A");
    let mute = h
        .get_all_by_label("Mute")
        .find(|m| row.rect().contains(m.rect().center()))
        .unwrap();
    mute.click();
    h.run_steps(2);
    let ret = |h: &Harness<'static, Workspace>| {
        h.state()
            .song()
            .room()
            .get("returns")
            .and_then(Value::as_arr)
            .and_then(|r| r.first())
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(ret(&h).get("mute"), Some(&Value::Bool(true)));
    // In automation mode its lane takes points as a track's does.
    auto_mode(&mut h);
    let lane = h.get_all_by_label("Automation lane").next().unwrap().rect();
    let lanes = h.get_by_label("Arrangement").rect();
    let a = &h.state().view.arrange;
    let p = egui::pos2(lanes.min.x + a.time.x(3.0) as f32, lane.center().y);
    click(&mut h, p, Modifiers::NONE);
    let pts = env::points_from(ret(&h).get("automation").and_then(|a| a.get("gain")));
    assert_eq!(pts.len(), 1, "{:?}", ret(&h));
    assert_eq!(h.state().view.arrange.auto.key(RETURN_LANE), "gain");
}

#[test]
fn a_head_s_foot_drags_its_height_and_a_double_click_resets_it() {
    let mut h = demo();
    let foot = h
        .get_by_role_and_label(Role::ListItem, "Track 2")
        .get_by_label("Height")
        .rect()
        .center();
    drag(&mut h, foot, foot + egui::vec2(0.0, 40.0), Modifiers::NONE);
    let got = h.state().view.arrange.heights.get(&1).copied();
    assert_eq!(got, Some(tokens::TRACK_H + 40.0));
    let foot = h
        .get_by_role_and_label(Role::ListItem, "Track 2")
        .get_by_label("Height")
        .rect()
        .center();
    h.hover_at(foot);
    h.run_steps(1);
    for _ in 0..2 {
        h.drag_at(foot);
        h.run_steps(1);
        h.drop_at(foot);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert!(!h.state().view.arrange.heights.contains_key(&1));
}

#[test]
fn a_knob_s_double_click_resets_it_and_returns_have_their_own() {
    let mut h = demo();
    apply(
        &mut h,
        r#"{"cmd":"setTrack","lane":3,"changes":{"pan":0.5},"label":"Pan"}"#,
    );
    let knob = h
        .get_by_role_and_label(Role::ListItem, "Track 4")
        .get_by_label("Pan")
        .rect()
        .center();
    h.hover_at(knob);
    h.run_steps(1);
    for _ in 0..2 {
        h.drag_at(knob);
        h.run_steps(1);
        h.drop_at(knob);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks()[3].pan, 0.0, "centred");
    // A return's volume: setReturn.
    let row = h.get_by_label_contains("Return B").rect();
    let vol = h
        .get_all_by_label("Volume")
        .find(|k| row.contains(k.rect().center()))
        .unwrap()
        .rect()
        .center();
    drag(&mut h, vol, vol + egui::vec2(0.0, 40.0), Modifiers::NONE);
    let g = h
        .state()
        .song()
        .room()
        .get("returns")
        .and_then(Value::as_arr)
        .and_then(|r| r.get(1))
        .and_then(|r| r.get("gain"))
        .and_then(Value::as_f64)
        .unwrap();
    assert!(g < 0.5, "turned down: {g}");
    assert_eq!(
        h.state().song().undo_labels().last().map(String::as_str),
        Some("Return volume")
    );
}

/// An item's (`i-m-kick`...) field as the song has it.
fn item(h: &Harness<'static, Workspace>, id: &str, k: &str) -> f64 {
    h.state()
        .song()
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some(id))
        .and_then(|i| i.get(k))
        .and_then(Value::as_f64)
        .unwrap_or(f64::NAN)
}

#[test]
fn in_automation_mode_the_envelope_has_the_lane_and_a_clip_moves_by_its_header() {
    // The demo: Kick 0-4 s on track 1.
    let mut h = demo();
    let at0 = item(&h, "i-m-kick", "at");
    auto_mode(&mut h);
    // Lock Envelopes on, so the envelope stays put when the clip moves (off, it goes with the
    // clip: automation2.rs).
    assert!(h.state_mut().run("lock-envelopes"));
    // A drag on the clip's body, below its header band, is the envelope's: a point added and
    // dragged; the clip stays where it is and isn't selected.
    let from = at(&h, 1.0, 0, 50.0);
    drag(&mut h, from, from + egui::vec2(0.0, -10.0), Modifiers::NONE);
    assert_eq!(envelope(&h, 0, "gain").len(), 1, "a point added");
    assert_eq!(item(&h, "i-m-kick", "at"), at0, "the clip stays");
    assert!(h.state().view.arrange.sel.clips.is_empty());
    // A drag on its header band moves it.
    let (from, to) = (at(&h, 1.0, 0, 6.0), at(&h, 2.0, 0, 6.0));
    drag(&mut h, from, to, Modifiers::NONE);
    assert!(
        (item(&h, "i-m-kick", "at") - (at0 + 1.0)).abs() < 0.05,
        "moved by its header: {}",
        item(&h, "i-m-kick", "at")
    );
    assert_eq!(envelope(&h, 0, "gain").len(), 1, "the envelope untouched");
    // Out of automation mode the body moves the clip again.
    h.key_press_modifiers(Modifiers::SHIFT, Key::A);
    h.run_steps(2);
    let now = item(&h, "i-m-kick", "at");
    let (from, to) = (at(&h, now + 1.0, 0, 50.0), at(&h, now + 2.0, 0, 50.0));
    drag(&mut h, from, to, Modifiers::NONE);
    assert!((item(&h, "i-m-kick", "at") - (now + 1.0)).abs() < 0.05);
    assert_eq!(envelope(&h, 0, "gain").len(), 1);
}

#[test]
fn a_return_s_head_click_lets_the_clips_go_and_the_transport_has_the_arm() {
    let mut h = demo();
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    assert!(!h.state().view.arrange.sel.clips.is_empty(), "Select all");
    let r = h.get_by_label_contains("Return A").rect();
    h.hover_at(r.left_top() + egui::vec2(40.0, 6.0));
    click(
        &mut h,
        r.left_top() + egui::vec2(40.0, 6.0),
        Modifiers::NONE,
    );
    assert!(
        h.state().view.arrange.sel.clips.is_empty(),
        "a return's head click lets go"
    );
    // The Automation Arm and Re-enable Automation (only with something overridden).
    assert!(h
        .get_by_label("Re-enable Automation")
        .accesskit_node()
        .is_disabled());
    h.get_by_label("Automation Arm").click();
    h.run_steps(2);
    assert!(h.state().view.arrange.auto.armed);
    h.get_by_label("Automation Arm").click();
    h.run_steps(2);
    assert!(!h.state().view.arrange.auto.armed);
}
