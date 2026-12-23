//! Automation round 2 (N7b), driven as a person would (egui_kittest): Insert Shape over the
//! time selection (all seven), Draw Mode (B), Lock Envelopes (off: the automation goes with a
//! moved clip), Simplify, Clear All, and a lane's breakpoints edited from the keyboard (Live
//! 12.2's: the insert marker, Enter, Tab, the arrows, a typed value, Delete, Escape, Alt+Up/Down
//! through the parameters, Up/Down through the lanes, Ctrl+Z). Each edit is one undo step.

use egui::{Event, Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::Value;
use ripple_ui::arrange::select::TimeSel;
use ripple_ui::automation::{env, shapes};
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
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

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn auto_mode(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::SHIFT, Key::A);
    assert!(h.state().view.arrange.auto.on);
}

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

fn click(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event_modifiers(
            Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: m,
            },
            m,
        );
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.event(button(a, true));
    h.run_steps(1);
    for i in 1..=8 {
        h.event(Event::PointerMoved(a + (b - a) * (i as f32 / 8.0)));
        h.run_steps(1);
    }
    h.event(button(b, false));
    h.run_steps(3);
}

fn envelope(h: &Harness<'static, Workspace>, lane: usize, k: &str) -> Vec<env::Point> {
    let room = h.state().song().room();
    let t = room.get("tracks").and_then(Value::as_arr).and_then(|l| {
        l.iter()
            .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
    });
    env::points_from(t.and_then(|t| t.get("automation")).and_then(|a| a.get(k)))
}

fn apply(h: &mut Harness<'static, Workspace>, cmd: &str) {
    h.state_mut()
        .apply(ripple_ui::app::cmd(cmd))
        .expect("applies");
    h.run_steps(2);
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}
fn steps(h: &Harness<'static, Workspace>) -> usize {
    h.state().song().undo_labels().len()
}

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

fn mirrored(h: &Harness<'static, Workspace>) {
    let ws = h.state();
    assert_eq!(ws.mirror().song().snapshot(), ws.song().snapshot());
}

#[test]
fn every_shape_goes_over_the_time_selection_as_one_step() {
    let mut h = demo();
    // Without a time selection, nothing (and says so).
    assert!(h.state_mut().run("shape-sine"));
    assert!(envelope(&h, 0, "gain").is_empty());
    {
        let a = &mut h.state_mut().view.arrange;
        a.sel.time = Some(TimeSel {
            start: 2.0,
            end: 6.0,
            first: 0,
            last: 1,
        });
        a.sel.lanes = [0, 1].into();
    }
    for (id, name) in shapes::SHAPES {
        let n0 = steps(&h);
        assert!(h.state_mut().run(&format!("shape-{id}")));
        h.run_steps(2);
        assert_eq!(steps(&h), n0 + 1, "{id}: one step");
        assert_eq!(
            last_label(&h),
            Some(format!("Insert {}", name.to_lowercase()))
        );
        // Both selected tracks, inside the range.
        for lane in [0, 1] {
            let e = envelope(&h, lane, "gain");
            assert!(e.len() >= 2, "{id} on {lane}");
            assert!(e.iter().all(|p| p[0] >= 2.0 - 1e-9 && p[0] <= 6.0 + 1e-9));
        }
        assert!(h.state().view.arrange.auto.on, "automation mode comes on");
        key(&mut h, Modifiers::COMMAND, Key::Z);
        assert!(envelope(&h, 0, "gain").is_empty(), "{id} undone");
    }
    mirrored(&h);
}

#[test]
fn draw_mode_paints_steps_on_the_grid() {
    let mut h = demo();
    auto_mode(&mut h);
    key(&mut h, Modifiers::NONE, Key::B);
    assert!(h.state().view.arrange.auto.draw_mode);
    let n0 = steps(&h);
    let (a, b) = (at(&h, 1.1, 0, 30.0), at(&h, 4.9, 0, 30.0));
    drag(&mut h, a, b);
    assert_eq!(steps(&h), n0 + 1);
    assert_eq!(last_label(&h).as_deref(), Some("Draw automation"));
    let e = envelope(&h, 0, "gain");
    // Steps: pairs of points at one value, a cell apart.
    assert!(e.len() >= 6, "{e:?}");
    let v = e[0][1];
    assert!(e.iter().all(|p| (p[1] - v).abs() < 1e-6));
    // A click paints one step.
    let p = at(&h, 8.2, 0, 60.0);
    click(&mut h, p, Modifiers::NONE);
    assert_eq!(steps(&h), n0 + 2);
    assert!(envelope(&h, 0, "gain").len() > e.len());
    key(&mut h, Modifiers::NONE, Key::B);
    assert!(!h.state().view.arrange.auto.draw_mode);
}

#[test]
fn lock_envelopes_keeps_automation_where_it_is_off_it_moves_with_the_clip() {
    // The demo: Kick 0-4 s on track 1.
    let mut h = demo();
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"pan","points":[[0,0],[1,1],[3,-1],[8,0]]}"#,
    );
    auto_mode(&mut h);
    let at0 = item(&h, "i-m-kick", "at");
    // Off (as Live starts): the clip's stretch of the envelope goes with it, in one step.
    let n0 = steps(&h);
    let (from, to) = (at(&h, 1.0, 0, 6.0), at(&h, 2.0, 0, 6.0));
    drag(&mut h, from, to);
    let moved = item(&h, "i-m-kick", "at") - at0;
    assert!((moved - 1.0).abs() < 0.05, "{moved}");
    assert_eq!(steps(&h), n0 + 1);
    let e = envelope(&h, 0, "pan");
    assert!(
        e.iter()
            .any(|p| (p[0] - (1.0 + moved)).abs() < 1e-3 && p[1] == 1.0),
        "the point at 1 s moved: {e:?}"
    );
    key(&mut h, Modifiers::COMMAND, Key::Z);
    // On: it stays.
    assert!(h.state_mut().run("lock-envelopes"));
    assert!(h.state().view.arrange.auto.lock);
    let before = envelope(&h, 0, "pan");
    let (from, to) = (at(&h, 1.0, 0, 6.0), at(&h, 2.0, 0, 6.0));
    drag(&mut h, from, to);
    assert!((item(&h, "i-m-kick", "at") - at0 - 1.0).abs() < 0.05);
    assert_eq!(envelope(&h, 0, "pan"), before);
    mirrored(&h);
}

#[test]
fn simplify_thins_and_clear_all_clears_every_envelope() {
    let mut h = demo();
    // A straight pan line drawn with many points (the lane shows pan), and a volume envelope.
    let pts: Vec<String> = (0..=10)
        .map(|i| format!("[{i},{}]", i as f64 * 0.1))
        .collect();
    apply(
        &mut h,
        &format!(
            r#"{{"cmd":"setAutomation","lane":0,"key":"pan","points":[{}]}}"#,
            pts.join(",")
        ),
    );
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"gain","points":[[0,1],[2,0.5]]}"#,
    );
    h.state_mut().view.selected = 0;
    h.state_mut().view.arrange.auto.set_key(0, "pan");
    assert!(h.state_mut().run("simplify-automation"));
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Simplify envelope"));
    assert_eq!(envelope(&h, 0, "pan").len(), 2);
    let n0 = steps(&h);
    assert!(h.state_mut().run("clear-all-automation"));
    h.run_steps(2);
    assert_eq!(steps(&h), n0 + 1);
    assert_eq!(last_label(&h).as_deref(), Some("Clear all automation"));
    assert!(envelope(&h, 0, "gain").is_empty() && envelope(&h, 0, "pan").is_empty());
    mirrored(&h);
}

#[test]
fn a_lanes_breakpoints_edit_from_the_keyboard() {
    let mut h = demo();
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"pan","points":[[1,0],[3,0.5]]}"#,
    );
    auto_mode(&mut h);
    // The lane shows pan; a click on its first point gives it the keys there.
    h.state_mut().view.arrange.auto.set_key(0, "pan");
    h.run_steps(1);
    let p = {
        let ws = h.state();
        let a = &ws.view.arrange;
        let (top, bottom) = a.rows().span(0);
        let band = env::Band::of_row(top, bottom);
        let lanes = h.get_by_label("Arrangement").rect();
        egui::pos2(
            lanes.min.x + a.time.x(1.0) as f32,
            lanes.min.y + band.y("pan", 0.0) - ws.view.scroll_y,
        )
    };
    let n0 = steps(&h);
    click(&mut h, p, Modifiers::ALT);
    assert_eq!(steps(&h), n0, "Alt+click on a point selects it");
    let f = h
        .state()
        .view
        .arrange
        .auto
        .focus
        .clone()
        .expect("the lane has the keys");
    assert_eq!((f.lane, f.key.as_str(), f.sel), (0, "pan", Some(0)));
    // Up: its value, pending (drawn, not written); Enter writes it as one step.
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(steps(&h), n0);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(steps(&h), n0 + 1);
    assert_eq!(last_label(&h).as_deref(), Some("Edit automation point"));
    assert!((envelope(&h, 0, "pan")[0][1] - 0.02).abs() < 1e-6);
    // Ctrl+Z right after: undone, and the breakpoint selected again.
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(envelope(&h, 0, "pan")[0][1], 0.0);
    assert_eq!(
        h.state().view.arrange.auto.focus.as_ref().unwrap().sel,
        Some(0)
    );
    // Tab: the next one; typing a value and Enter sets it (pan as 25L).
    key(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(
        h.state().view.arrange.auto.focus.as_ref().unwrap().sel,
        Some(1)
    );
    for k in [Key::Num2, Key::Num5, Key::Num9] {
        key(&mut h, Modifiers::NONE, k);
    }
    key(&mut h, Modifiers::NONE, Key::Backspace);
    key(&mut h, Modifiers::NONE, Key::L);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(envelope(&h, 0, "pan")[1][1], -0.5);
    // Right: the selected breakpoint later by the grid; Escape cancels it.
    key(&mut h, Modifiers::NONE, Key::Tab);
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(
        h.state().view.arrange.auto.focus.as_ref().unwrap().sel,
        Some(0)
    );
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    let pending = h.state().view.arrange.auto.focus.as_ref().unwrap().at;
    assert!(pending > 1.0);
    let n1 = steps(&h);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(steps(&h), n1);
    assert_eq!(envelope(&h, 0, "pan")[0][0], 1.0);
    let f = h.state().view.arrange.auto.focus.clone().unwrap();
    assert_eq!(f.sel, None);
    // No selection: Right moves the insert marker, Alt+Right jumps to the next breakpoint.
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    key(&mut h, Modifiers::ALT, Key::ArrowRight);
    assert!((h.state().view.arrange.auto.focus.as_ref().unwrap().at - 3.0).abs() < 1e-9);
    key(&mut h, Modifiers::ALT, Key::ArrowLeft);
    assert!((h.state().view.arrange.auto.focus.as_ref().unwrap().at - 1.0).abs() < 1e-9);
    // Enter on empty time makes a breakpoint on the line; Delete takes it away again.
    key(&mut h, Modifiers::SHIFT, Key::ArrowRight);
    let t = h.state().view.arrange.auto.focus.as_ref().unwrap().at;
    assert!(t > 1.0 && t < 3.0, "{t}");
    key(&mut h, Modifiers::NONE, Key::Enter);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(envelope(&h, 0, "pan").len(), 3);
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(last_label(&h).as_deref(), Some("Delete automation point"));
    assert_eq!(envelope(&h, 0, "pan").len(), 2);
    // Alt+Down: the track's next automated parameter (gain gets an envelope first), Shift+Alt
    // any parameter.
    apply(
        &mut h,
        r#"{"cmd":"setAutomation","lane":0,"key":"gain","points":[[0,1]]}"#,
    );
    key(&mut h, Modifiers::ALT, Key::ArrowDown);
    assert_eq!(h.state().view.arrange.auto.key(0), "gain");
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::ArrowDown);
    assert_eq!(h.state().view.arrange.auto.key(0), "pan");
    // Down: the lane below has the keys; Escape leaves.
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().view.arrange.auto.focus.as_ref().unwrap().lane, 1);
    assert_eq!(h.state().view.selected, 1);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().view.arrange.auto.focus.as_ref().unwrap().lane, 0);
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().view.arrange.auto.focus.is_none());
    // Without the focus the arrows are the arrangement's again.
    let sel = h.state().view.selected;
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().view.selected, sel + 1);
    mirrored(&h);
}
