//! The arrangement driven as a person would: zoom and scroll (keys, wheel, pinch), the time
//! and track selection, the loop brace and the sections edited through ripple-song and undone,
//! the heads' buttons, the ruler, following the playhead, and 500 tracks drawn a screenful at a
//! time. Through the AccessKit tree (egui_kittest), as tests/ui.rs.

use egui::{Event, Key, Modifiers, MouseWheelUnit, Pos2, Role, TouchPhase};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::Value;
use ripple_ui::arrange::layout::DEFAULT_PPS;
use ripple_ui::{bench, tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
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

fn demo() -> Harness<'static, Workspace> {
    harness(Workspace::demo())
}

/// Where time `t` (s) is on the screen, at a row's middle (`row` from 0).
fn at(h: &Harness<'static, Workspace>, t: f64, row: usize) -> Pos2 {
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let a = &ws.view.arrange;
    let (top, bottom) = a.rows().span(row);
    egui::pos2(
        lanes.min.x + a.time.x(t) as f32,
        lanes.min.y + (top + bottom) / 2.0 - ws.view.scroll_y,
    )
}

/// A drag from `a` to `b`, in a few moves, then let go.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    h.drag_at(a);
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.drop_at(b);
    h.run_steps(2);
}

fn wheel(h: &mut Harness<'static, Workspace>, at: Pos2, delta: egui::Vec2, modifiers: Modifiers) {
    h.hover_at(at);
    h.run_steps(1);
    h.event(Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta,
        phase: TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers,
    });
    // Smooth scrolling spreads it over a few frames.
    h.run_steps(30);
}

/// A click at `p`.
fn tap(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(2);
}

/// A head's name, in its first row (its knobs, monitor and input are under it).
fn name_spot(r: egui::Rect) -> Pos2 {
    egui::pos2(r.left() + 60.0, r.top() + 12.0)
}

fn room(h: &Harness<'static, Workspace>, key: &str) -> Value {
    h.state()
        .song()
        .room()
        .get(key)
        .cloned()
        .unwrap_or(Value::Null)
}

fn num(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN)
}

#[test]
fn zooms_with_the_keys_the_wheel_and_a_pinch() {
    let mut h = demo();
    let pps = |h: &Harness<'static, Workspace>| h.state().view.arrange.time.pps;
    assert_eq!(pps(&h), DEFAULT_PPS);
    h.key_press(Key::Equals);
    h.run_steps(2);
    assert_eq!(pps(&h), DEFAULT_PPS * 1.5);
    h.key_press(Key::Minus);
    h.run_steps(2);
    assert!((pps(&h) - DEFAULT_PPS).abs() < 1e-9);
    // Ctrl+wheel zooms round the pointer: the time under it stays.
    let p = at(&h, 6.0, 1);
    wheel(&mut h, p, egui::vec2(0.0, 120.0), Modifiers::COMMAND);
    assert!(pps(&h) > DEFAULT_PPS * 1.2, "zoomed in: {}", pps(&h));
    let x = at(&h, 6.0, 1).x;
    assert!((x - p.x).abs() < 2.0, "6 s stayed under the pointer");
    // A pinch zooms out.
    let before = pps(&h);
    h.event(Event::Zoom(0.5));
    h.run_steps(2);
    assert!((pps(&h) - before * 0.5).abs() < 1e-6);
    // 0 fits the song (its last section at 60 s) into the width.
    h.key_press(Key::Num0);
    h.run_steps(2);
    let w = h.state().view.arrange.width as f64;
    assert!((pps(&h) - w / 66.0).abs() < 1e-6);
    assert_eq!(h.state().view.arrange.time.scroll_x, 0.0);
}

#[test]
fn scrolls_with_the_wheel_sideways_and_down() {
    let mut ws = Workspace::demo();
    ws.view.track_h = 160.0; // taller than the window, so it scrolls down
    let mut h = harness(ws);
    let p = at(&h, 2.0, 0);
    wheel(&mut h, p, egui::vec2(0.0, -200.0), Modifiers::NONE);
    assert!(
        h.state().view.scroll_y > 100.0,
        "{}",
        h.state().view.scroll_y
    );
    wheel(&mut h, p, egui::vec2(0.0, -200.0), Modifiers::SHIFT);
    assert!(
        h.state().view.arrange.time.scroll_x > 1.0,
        "Shift+wheel: sideways"
    );
    let x0 = h.state().view.arrange.time.scroll_x;
    wheel(&mut h, p, egui::vec2(120.0, 0.0), Modifiers::NONE);
    assert!(
        h.state().view.arrange.time.scroll_x < x0,
        "a trackpad's sideways scroll"
    );
    // Never before the start, never past the last track.
    wheel(&mut h, p, egui::vec2(5000.0, 5000.0), Modifiers::NONE);
    assert_eq!(h.state().view.arrange.time.scroll_x, 0.0);
    assert_eq!(h.state().view.scroll_y, 0.0);
}

#[test]
fn a_drag_over_the_lanes_selects_time_and_z_zooms_to_it() {
    let mut h = demo();
    let (a, b) = (at(&h, 1.0, 1), at(&h, 3.0, 3));
    drag(&mut h, a, b);
    let ws = h.state();
    let s = ws.view.arrange.sel.time.expect("a time selection");
    assert!(
        (s.start - 1.0).abs() < 1e-9 && (s.end - 3.0).abs() < 1e-9,
        "{s:?}"
    );
    assert_eq!((s.first, s.last), (1, 3));
    assert_eq!(ws.view.arrange.sel.lanes_or(0), vec![1, 2, 3]);
    assert_eq!(ws.view.selected, 1);
    assert_eq!(
        h.get_by_label("Arrangement").value().as_deref(),
        Some("time 1.3.1 to 2.3.1, tracks 2 to 4")
    );
    // Z: the selection fills the width; X: back.
    h.key_press(Key::Z);
    h.run_steps(2);
    let w = h.state().view.arrange.width as f64;
    assert!((h.state().view.arrange.time.pps - w * 0.9 / 2.0).abs() < 1e-6);
    h.key_press(Key::X);
    h.run_steps(2);
    assert_eq!(h.state().view.arrange.time.pps, DEFAULT_PPS);
    // Escape lets it go; a click moves the playhead and picks the track.
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(h.state().view.arrange.sel.time.is_none());
    let p = at(&h, 4.0, 5);
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(2);
    assert_eq!(h.state().view.selected, 5);
    assert!((h.state().playhead() - 4.0).abs() < 1e-9);
}

#[test]
fn heads_pick_tracks_with_shift_and_ctrl_and_commands_take_them_all() {
    let mut h = demo();
    let row = |h: &Harness<'static, Workspace>, name: &str| {
        name_spot(h.get_by_role_and_label(Role::ListItem, name).rect())
    };
    let click = |h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers| {
        h.hover_at(p);
        h.run_steps(1);
        h.event_modifiers(
            Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: m,
            },
            m,
        );
        h.event_modifiers(
            Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: m,
            },
            m,
        );
        h.run_steps(2);
    };
    let p3 = row(&h, "Track 3");
    click(&mut h, p3, Modifiers::NONE);
    let p5 = row(&h, "Track 5");
    click(&mut h, p5, Modifiers::SHIFT);
    assert_eq!(h.state().view.arrange.sel.lanes_or(0), vec![2, 3, 4]);
    let p4 = row(&h, "Track 4");
    click(&mut h, p4, Modifiers::COMMAND);
    assert_eq!(h.state().view.arrange.sel.lanes_or(0), vec![2, 4]);
    for name in ["Track 3", "Track 5"] {
        assert_eq!(
            h.get_by_role_and_label(Role::ListItem, name)
                .accesskit_node()
                .is_selected(),
            Some(true)
        );
    }
    // Shift+Down from the focused track extends the run.
    let p1 = row(&h, "Track 1");
    click(&mut h, p1, Modifiers::NONE);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().view.arrange.sel.lanes_or(0), vec![0, 1, 2]);
    // Ctrl+G groups all three: one group holding them, one undo step.
    let n = h.state_mut().tracks().len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(2);
    let rows = h.state_mut().tracks().to_vec();
    assert_eq!(rows.len(), n + 1);
    assert!(rows[0].group);
    assert_eq!(rows.iter().filter(|r| r.depth == 1).count(), 3);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n);
}

#[test]
fn a_heads_buttons_mute_solo_arm_and_fold() {
    let mut h = demo();
    let head = h.get_by_role_and_label(Role::ListItem, "Track 2");
    head.get_by_label("Mute").click();
    h.run_steps(2);
    assert!(h.state_mut().tracks()[1].mute);
    let head = h.get_by_label_contains("Track 2, muted");
    head.get_by_label("Solo").click();
    h.run_steps(2);
    assert!(h.state_mut().tracks()[1].solo);
    let head = h.get_by_label_contains("Track 2, muted, soloed");
    head.get_by_label("Arm").click();
    h.run_steps(2);
    assert!(h.state().view.arrange.armed.contains(&1));
    assert!(h.query_by_label_contains("soloed, armed").is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert!(!h.state_mut().tracks()[1].mute && !h.state_mut().tracks()[1].solo);
    // A group's arrow folds it.
    let p = name_spot(h.get_by_role_and_label(Role::ListItem, "Track 4").rect());
    tap(&mut h, p);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(2);
    let g = h.get_by_label_contains(", group");
    g.get_by_label("Fold").click();
    h.run_steps(2);
    assert!(h.query_by_label_contains("group, folded").is_some());
    assert!(h
        .query_by_role_and_label(Role::ListItem, "Track 4")
        .is_none());
}

#[test]
fn the_loop_brace_is_dragged_toggled_and_undone() {
    let mut h = demo();
    let strip = h.get_by_label("Loop brace").rect();
    let y = strip.center().y;
    let (a, b) = (at(&h, 2.0, 0), at(&h, 4.0, 0));
    drag(&mut h, egui::pos2(a.x, y), egui::pos2(b.x, y));
    let lp = room(&h, "loop");
    assert_eq!((num(&lp, "start"), num(&lp, "end")), (2.0, 4.0));
    assert_eq!(lp.get("on"), Some(&Value::Bool(true)));
    assert_eq!(h.state().status(), "");
    // Its end dragged later.
    let e = at(&h, 4.0, 0);
    let f = at(&h, 6.0, 0);
    drag(&mut h, egui::pos2(e.x, y), egui::pos2(f.x, y));
    assert_eq!(num(&room(&h, "loop"), "end"), 6.0);
    // A click inside switches it off; Ctrl+L on again.
    let m = at(&h, 3.0, 0);
    h.get_by_label("Loop brace").hover();
    h.hover_at(egui::pos2(m.x, y));
    h.run_steps(1);
    h.drag_at(egui::pos2(m.x, y));
    h.run_steps(1);
    h.drop_at(egui::pos2(m.x, y));
    h.run_steps(2);
    assert_eq!(room(&h, "loop").get("on"), Some(&Value::Bool(false)));
    h.key_press_modifiers(Modifiers::COMMAND, Key::L);
    h.run_steps(2);
    assert_eq!(room(&h, "loop").get("on"), Some(&Value::Bool(true)));
    // Undo walks back each edit: on, off, the end, the new brace.
    for _ in 0..3 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    }
    h.run_steps(2);
    let lp = room(&h, "loop");
    assert_eq!((num(&lp, "start"), num(&lp, "end")), (2.0, 4.0));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert!(num(&room(&h, "loop"), "end").is_nan() || num(&room(&h, "loop"), "end") == 0.0);
    // Ctrl+Shift+L loops the time selection.
    let (a, b) = (at(&h, 8.0, 0), at(&h, 10.0, 2));
    drag(&mut h, a, b);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::L);
    h.run_steps(2);
    let lp = room(&h, "loop");
    assert_eq!((num(&lp, "start"), num(&lp, "end")), (8.0, 10.0));
    let ws = h.state();
    assert_eq!(ws.mirror().song().room(), ws.song().room());
}

#[test]
fn sections_are_added_named_moved_and_undone() {
    let mut h = demo();
    h.get_by_label("Section Intro");
    // Add section at the playhead (10 s, from the ruler), its name typed straight away.
    let ruler = h.get_by_label("Ruler").rect();
    let p = at(&h, 10.0, 0);
    h.hover_at(egui::pos2(p.x, ruler.center().y));
    h.run_steps(1);
    h.drag_at(egui::pos2(p.x, ruler.center().y));
    h.run_steps(1);
    h.drop_at(egui::pos2(p.x, ruler.center().y));
    h.run_steps(2);
    assert!((h.state().playhead() - 10.0).abs() < 1e-9);
    assert!(h.state_mut().run("add-section"));
    h.run_steps(3);
    let field = h.get_by_role(Role::TextInput);
    assert!(field.is_focused());
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    let field = h.get_by_role(Role::TextInput);
    field.type_text("Bridge");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    let marks = room(&h, "markers");
    let names: Vec<&str> = marks
        .as_arr()
        .unwrap()
        .iter()
        .filter_map(|m| m.get("name").and_then(Value::as_str))
        .collect();
    assert!(names.contains(&"Bridge"), "{names:?}");
    h.get_by_label("Section Bridge");
    // Drag Verse (30 s) two seconds later. Zoomed out first so 30 s is on screen.
    h.key_press(Key::Num0);
    h.run_steps(2);
    let band = h.get_by_label("Section Verse").rect();
    let pps = h.state().view.arrange.time.pps as f32;
    let a = egui::pos2(band.min.x + 20.0, band.center().y);
    drag(&mut h, a, a + egui::vec2(2.0 * pps, 0.0));
    let verse = room(&h, "markers")
        .as_arr()
        .unwrap()
        .iter()
        .find(|m| m.get("name").and_then(Value::as_str) == Some("Verse"))
        .map(|m| num(m, "t"))
        .unwrap();
    assert!((verse - 32.0).abs() < 1.01, "moved to {verse}");
    // Undo: the move, the name, the section.
    for _ in 0..3 {
        h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    }
    h.run_steps(2);
    assert_eq!(room(&h, "markers").as_arr().unwrap().len(), 3);
    assert!(h.query_by_label("Section Bridge").is_none());
}

#[test]
fn the_ruler_and_the_arrows_move_the_playhead_and_follow_pages_along() {
    let mut h = demo();
    let ruler = h.get_by_label("Ruler").rect();
    let secs = |h: &Harness<'static, Workspace>| h.state().playhead();
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(secs(&h), 0.5, "a beat at 120 bpm");
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(secs(&h), 2.0, "to the next bar");
    h.key_press(Key::ArrowLeft);
    h.run_steps(2);
    assert_eq!(secs(&h), 1.5);
    // Near the right edge, then play: the view pages along.
    let w = h.state().view.arrange.width;
    let x = ruler.min.x + w * 0.95;
    h.hover_at(egui::pos2(x, ruler.center().y));
    h.run_steps(1);
    h.drag_at(egui::pos2(x, ruler.center().y));
    h.run_steps(1);
    h.drop_at(egui::pos2(x, ruler.center().y));
    h.run_steps(2);
    assert_eq!(h.state().view.arrange.time.scroll_x, 0.0);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(h.state().view.arrange.time.scroll_x > 10.0, "followed");
    // Stopped, Follow off, the playhead near the right edge again: playing leaves the view.
    h.key_press(Key::Space);
    h.run_steps(2);
    h.get_by_label("Follow").click();
    h.run_steps(2);
    assert!(!h.state().view.arrange.follow);
    let x0 = h.state().view.arrange.time.scroll_x;
    h.hover_at(egui::pos2(x, ruler.center().y));
    h.run_steps(1);
    h.drag_at(egui::pos2(x, ruler.center().y));
    h.run_steps(1);
    h.drop_at(egui::pos2(x, ruler.center().y));
    h.run_steps(2);
    h.key_press(Key::Space);
    h.run_steps(3);
    assert!(h.state().bridge().transport().playing);
    assert_eq!(h.state().view.arrange.time.scroll_x, x0);
}

#[test]
fn five_hundred_tracks_draw_a_screenful() {
    let mut h = harness(bench::workspace());
    let shown = h.get_all_by_role(Role::ListItem).count();
    assert!((5..=20).contains(&shown), "{shown} heads drawn");
    h.state_mut().view.scroll_to = Some(1e9);
    h.run_steps(2);
    assert!(h
        .query_by_role_and_label(Role::ListItem, "Track 500")
        .is_some());
    assert!(h
        .query_by_role_and_label(Role::ListItem, "Track 2")
        .is_none());
    assert!(h.get_all_by_role(Role::ListItem).count() <= 20);
}

#[test]
fn a_track_is_renamed_and_recoloured_from_its_head() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), Workspace::demo());
    // The clips' overviews, made on background threads, settled first (their late
    // repaints would land mid-`run` on a slow machine).
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    let head = name_spot(h.get_by_role_and_label(Role::ListItem, "Track 3").rect());
    h.hover_at(head);
    h.run_steps(1);
    // Two clicks in quick succession (frames a twentieth of a second apart).
    for _ in 0..2 {
        h.drag_at(head);
        h.run_steps(1);
        h.drop_at(head);
        h.run_steps(1);
    }
    h.run_steps(2);
    let field = h.get_by_role(Role::TextInput);
    assert!(field.is_focused(), "a double-click names the track");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_role(Role::TextInput).type_text("Drums");
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state_mut().tracks()[2].name, "Drums");
    // The colour strip's menu.
    let head = h.get_by_role_and_label(Role::ListItem, "Drums");
    head.get_by_label("Colour").click();
    h.run_steps(2);
    h.get_by_label("Colour #ff6b6b").click();
    h.run_steps(2);
    assert_eq!(
        h.state_mut().tracks()[2].color,
        egui::Color32::from_rgb(0xff, 0x6b, 0x6b)
    );
    assert!(
        h.query_by_label("Colour #ff6b6b").is_none(),
        "the menu closed"
    );
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks()[2].name, "Track 3");
}
