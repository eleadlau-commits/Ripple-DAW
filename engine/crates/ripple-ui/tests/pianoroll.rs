//! The piano roll (N3), driven as a person would (egui_kittest): a double-click on a MIDI clip
//! opens it in place of the device panel (Shift+Tab back and forth, Escape closes); notes are
//! drawn, selected (click, Shift, Ctrl, a box), moved, resized, given velocity, duplicated,
//! deleted, transposed, quantised, made legato; the controller lane, fold and scale, a Drum
//! Rack's pads by name, the clip's markers, audition through the engine, zoom, and Follow.
//! Every edit is one ripple-song undo step.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
        .with_step_dt(1.0 / 30.0)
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

/// The demo and a MIDI clip on track 4 (0-2 s: four beats at 120) with three notes.
fn demo_ws() -> Workspace {
    let mut ws = Workspace::demo();
    ws.apply(
        parse(
            r#"{"cmd":"addMidiClip","lane":3,"at":0,"len":2,"name":"Riff","notes":[
                {"p":60,"t":0,"d":1,"v":100},{"p":64,"t":1,"d":1,"v":90},{"p":67,"t":2.1,"d":0.5,"v":80}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    ws.view.arrange.time.pps = 60.0;
    ws
}

fn clip_id(ws: &Workspace) -> String {
    ws.song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .get("id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string()
}

/// The demo with the clip open in the roll.
fn open() -> Harness<'static, Workspace> {
    let mut ws = demo_ws();
    let id = clip_id(&ws);
    ws.open_clip(&id);
    let mut h = harness(ws);
    h.run_steps(2);
    h
}

fn clip(h: &Harness<'static, Workspace>) -> Value {
    h.state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[0]
        .clone()
}

/// The clip's notes as (p, t, d, v).
fn notes(h: &Harness<'static, Workspace>) -> Vec<(i64, f64, f64, i64)> {
    clip(h)
        .get("notes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|n| {
            let f = |k: &str| n.get(k).and_then(Value::as_f64).unwrap();
            (f("p") as i64, f("t"), f("d"), f("v") as i64)
        })
        .collect()
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}
fn steps(h: &Harness<'static, Workspace>) -> usize {
    h.state().song().undo_labels().len()
}

fn note_at(h: &Harness<'static, Workspace>, i: usize) -> Pos2 {
    h.state().roll.note_pos(i).expect("the note is in view")
}

/// Where clip beat `t` and pitch `p` are in the roll.
fn at(h: &Harness<'static, Workspace>, t: f64, p: i32) -> Pos2 {
    let g = &h.state().roll.geo;
    egui::pos2(g.x(t), g.y(p).expect("the row is shown") + g.row_h / 2.0)
}

fn drag_m(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: a,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: m,
    });
    h.run_steps(1);
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: b,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: m,
    });
    h.run_steps(1);
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    drag_m(h, a, b, Modifiers::NONE);
}

fn click(h: &mut Harness<'static, Workspace>, p: Pos2, m: Modifiers) {
    h.event(Event::ModifiersChanged(m));
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: m,
        });
        h.run_steps(1);
    }
    h.event(Event::ModifiersChanged(Modifiers::NONE));
    h.run_steps(2);
}

fn double_click(h: &mut Harness<'static, Workspace>, p: Pos2) {
    // Long enough after any click before that this isn't a triple click.
    h.run_steps(12);
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        for pressed in [true, false] {
            h.event(Event::PointerButton {
                pos: p,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn mirrored(h: &Harness<'static, Workspace>) {
    let ws = h.state();
    assert_eq!(ws.mirror().song().snapshot(), ws.song().snapshot());
}

fn heard(h: &mut Harness<'static, Workspace>) -> Vec<(usize, u8, f32)> {
    let ws = h.state_mut();
    let b = ws
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .unwrap();
    std::mem::take(&mut b.notes)
}

#[test]
fn a_double_click_on_a_midi_clip_opens_it_in_place_of_the_devices() {
    let mut h = harness(demo_ws());
    assert!(!h.state().roll.is_open());
    // The clip on track 4, at 1 s.
    let lanes = h.get_by_label("Arrangement").rect();
    let p = {
        let ws = h.state();
        let a = &ws.view.arrange;
        let (top, bottom) = a.rows().span(3);
        egui::pos2(
            lanes.min.x + a.time.x(1.0) as f32,
            lanes.min.y + (top + bottom) / 2.0 - ws.view.scroll_y,
        )
    };
    double_click(&mut h, p);
    assert!(h.state().roll.showing());
    assert_eq!(h.state().roll.notes.len(), 3);
    assert!(h.query_by_label("Piano roll").is_some());
    assert!(h.query_by_label("Draw mode").is_some());
    // Shift+Tab: the devices, then the roll again.
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(!h.state().roll.showing() && h.state().roll.is_open());
    assert!(h.query_by_label("Piano roll").is_none());
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(h.state().roll.showing());
    // Escape closes it; the devices come back.
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().roll.is_open());
    assert!(h.query_by_label("Piano roll").is_none());
    // Ctrl+Shift+E opens the selected MIDI clip.
    let id = clip_id(h.state());
    h.state_mut().view.arrange.sel.clips = [id].into();
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::E);
    assert!(h.state().roll.showing());
}

#[test]
fn the_keys_are_named_with_60_as_c3_and_heard_when_pressed() {
    let mut h = open();
    let rows = h.state().roll.rows_shown();
    let c3 = rows.iter().find(|r| r.0 == 60).expect("C3 in view");
    assert_eq!(c3.1, "C3");
    let x = h.state().roll.geo.canvas.min.x + 10.0;
    heard(&mut h);
    // A key pressed is heard (and its notes selected); let go, it stops.
    click(&mut h, egui::pos2(x, c3.2), Modifiers::NONE);
    let n = heard(&mut h);
    assert_eq!(n.first().map(|x| (x.0, x.1)), Some((3, 60)));
    assert!(n.first().unwrap().2 > 0.0);
    assert_eq!(n.last().map(|x| (x.1, x.2)), Some((60, 0.0)));
    assert_eq!(
        h.state().roll.sel.iter().copied().collect::<Vec<_>>(),
        vec![0]
    );
}

#[test]
fn double_click_adds_and_deletes_notes_and_draw_mode_draws() {
    let mut h = open();
    let n0 = steps(&h);
    // A double-click on empty space adds a note on the grid.
    let p = at(&h, 3.0, 62);
    double_click(&mut h, p);
    let ns = notes(&h);
    assert_eq!(ns.len(), 4);
    assert!(ns.iter().any(|n| n.0 == 62 && (n.1 - 3.0).abs() < 1e-6));
    assert_eq!(last_label(&h).as_deref(), Some("Add note"));
    assert_eq!(steps(&h), n0 + 1);
    // A double-click on a note deletes it.
    let i = h.state().roll.notes.iter().position(|n| n.p == 62).unwrap();
    let p = note_at(&h, i);
    double_click(&mut h, p);
    assert_eq!(notes(&h).len(), 3);
    assert_eq!(last_label(&h).as_deref(), Some("Delete note"));
    // Draw mode (B): a drag draws a note and sets its length.
    key(&mut h, Modifiers::NONE, Key::B);
    assert!(h.state().roll.draw);
    let (a, b) = (at(&h, 1.0, 55), at(&h, 3.0, 55));
    drag(&mut h, a, b);
    let ns = notes(&h);
    let drawn = ns.iter().find(|n| n.0 == 55).expect("drawn");
    assert!(
        (drawn.1 - 1.0).abs() < 1e-6 && (drawn.2 - 2.0).abs() < 1e-6,
        "{drawn:?}"
    );
    // In Draw mode a click on a note takes it away.
    let i = h.state().roll.notes.iter().position(|n| n.p == 55).unwrap();
    let p = note_at(&h, i);
    click(&mut h, p, Modifiers::NONE);
    assert!(notes(&h).iter().all(|n| n.0 != 55));
    mirrored(&h);
}

#[test]
fn click_shift_ctrl_and_a_box_select_and_empty_space_lets_go() {
    let mut h = open();
    let sel =
        |h: &Harness<'static, Workspace>| h.state().roll.sel.iter().copied().collect::<Vec<_>>();
    let p0 = note_at(&h, 0);
    click(&mut h, p0, Modifiers::NONE);
    assert_eq!(sel(&h), vec![0]);
    let p1 = note_at(&h, 1);
    click(&mut h, p1, Modifiers::SHIFT);
    assert_eq!(sel(&h), vec![0, 1]);
    click(&mut h, p0, Modifiers::COMMAND);
    assert_eq!(sel(&h), vec![1]);
    // A click on empty space lets go.
    let e = at(&h, 3.5, 69);
    click(&mut h, e, Modifiers::NONE);
    assert!(sel(&h).is_empty());
    // A box over the first two.
    let (a, b) = (at(&h, 0.2, 66), at(&h, 1.5, 59));
    drag(&mut h, a, b);
    assert_eq!(sel(&h), vec![0, 1]);
    // Ctrl+A, then Escape-free: the selection stays without an edit.
    key(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(sel(&h), vec![0, 1, 2]);
}

#[test]
fn drags_move_resize_and_set_velocity_each_one_step() {
    let mut h = open();
    let n0 = steps(&h);
    heard(&mut h);
    // Move the first note a beat later and two semitones up.
    let a = note_at(&h, 0);
    let g = h.state().roll.geo.clone();
    let b = a + egui::vec2(g.ppb as f32, -2.0 * g.row_h);
    drag(&mut h, a, b);
    let ns = notes(&h);
    assert!(
        ns.iter().any(|n| n.0 == 62 && (n.1 - 1.0).abs() < 1e-6),
        "{ns:?}"
    );
    assert_eq!(last_label(&h).as_deref(), Some("Move notes"));
    assert_eq!(steps(&h), n0 + 1);
    // Heard as it went, and let go at the end.
    let heard_notes = heard(&mut h);
    assert!(heard_notes.iter().any(|x| x.1 == 62 && x.2 > 0.0));
    assert_eq!(heard_notes.last().map(|x| x.2), Some(0.0));
    // The right edge resizes.
    let i = h.state().roll.notes.iter().position(|n| n.p == 67).unwrap();
    let r = {
        let g = &h.state().roll.geo;
        let n = &h.state().roll.notes[i];
        egui::pos2(g.x(n.end()) - 2.0, g.y(n.p).unwrap() + g.row_h / 2.0)
    };
    drag(&mut h, r, r + egui::vec2(g.ppb as f32, 0.0));
    let n = notes(&h).into_iter().find(|n| n.0 == 67).unwrap();
    assert!((n.2 - 1.5).abs() < 0.13, "{n:?}");
    assert_eq!(last_label(&h).as_deref(), Some("Note length"));
    // Alt+drag up: velocity.
    let i = h.state().roll.notes.iter().position(|n| n.p == 64).unwrap();
    let p = note_at(&h, i);
    drag_m(&mut h, p, p - egui::vec2(0.0, 40.0), Modifiers::ALT);
    let n = notes(&h).into_iter().find(|n| n.0 == 64).unwrap();
    assert!(n.3 > 90, "{n:?}");
    assert_eq!(last_label(&h).as_deref(), Some("Velocity"));
    // The velocity lane: drag a bar down.
    let i = h.state().roll.notes.iter().position(|n| n.p == 64).unwrap();
    let (x, y) = {
        let g = &h.state().roll.geo;
        let n = &h.state().roll.notes[i];
        (g.x(n.t) + 1.0, g.vel_bottom - 20.0)
    };
    click(&mut h, egui::pos2(x, y), Modifiers::NONE);
    let low = h.state().roll.geo.vel_bottom - 8.0;
    drag(&mut h, egui::pos2(x, y), egui::pos2(x, low));
    let n = notes(&h).into_iter().find(|n| n.0 == 64).unwrap();
    assert!(n.3 < 20, "{n:?}");
    mirrored(&h);
    // Undo takes one step back at a time.
    key(&mut h, Modifiers::COMMAND, Key::Z);
    let n = notes(&h).into_iter().find(|n| n.0 == 64).unwrap();
    assert!(n.3 > 90);
}

#[test]
fn the_keys_edit_the_selection() {
    let mut h = open();
    let p0 = note_at(&h, 0);
    click(&mut h, p0, Modifiers::NONE);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(notes(&h)[0].0, 61);
    assert_eq!(last_label(&h).as_deref(), Some("Transpose"));
    key(&mut h, Modifiers::SHIFT, Key::ArrowUp);
    assert_eq!(notes(&h)[0].0, 73);
    key(&mut h, Modifiers::SHIFT, Key::ArrowDown);
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(notes(&h)[0].0, 60);
    let grid = h.state().roll.geo.grid;
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!((notes(&h)[0].1 - grid).abs() < 1e-6);
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    key(&mut h, Modifiers::ALT, Key::ArrowUp);
    assert_eq!(notes(&h)[0].3, 108);
    // Duplicate (Ctrl+D), then Delete takes the copy.
    key(&mut h, Modifiers::COMMAND, Key::D);
    assert_eq!(notes(&h).len(), 4);
    assert_eq!(last_label(&h).as_deref(), Some("Duplicate notes"));
    assert_eq!(h.state().roll.sel.len(), 1);
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(notes(&h).len(), 3);
    assert!(h.state().roll.sel.is_empty());
    // Quantise (Ctrl+U) the whole clip: 2.1 to the grid.
    key(&mut h, Modifiers::COMMAND, Key::U);
    let n = notes(&h).into_iter().find(|n| n.0 == 67).unwrap();
    assert!((n.1 - (2.1 / grid).round() * grid).abs() < 1e-6, "{n:?}");
    assert_eq!(last_label(&h).as_deref(), Some("Quantise"));
    // Legato (Ctrl+L): each note to the next one's start.
    key(&mut h, Modifiers::COMMAND, Key::L);
    let ns = notes(&h);
    assert!(
        (ns[0].2 - 1.0).abs() < 1e-6 && (ns[1].2 - (ns[2].1 - 1.0)).abs() < 1e-6,
        "{ns:?}"
    );
    assert_eq!(last_label(&h).as_deref(), Some("Legato"));
    // The quantise settings (Ctrl+Shift+U): 50%, then Quantise.
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::U);
    assert!(h.state().roll.q_pop);
    h.get_by_label("Amount 50%").click();
    h.run_steps(2);
    assert_eq!(h.state().roll.q.amount, 0.5);
    h.get_by_label("Quantise now").click();
    h.run_steps(2);
    assert!(!h.state().roll.q_pop);
    mirrored(&h);
}

#[test]
fn fold_scale_and_the_controller_lane() {
    let mut h = open();
    // Fold: only the rows with notes.
    key(&mut h, Modifiers::ALT, Key::F);
    let rows: Vec<i32> = h.state().roll.rows_shown().iter().map(|r| r.0).collect();
    assert_eq!(rows, vec![67, 64, 60]);
    assert!(h
        .state()
        .roll
        .rows_shown()
        .iter()
        .all(|r| r.1.starts_with(['G', 'E', 'C'])));
    key(&mut h, Modifiers::ALT, Key::F);
    assert!(h.state().roll.rows_shown().len() > 3);
    // Scale mode (Alt+K) is the clip's, saved.
    key(&mut h, Modifiers::ALT, Key::K);
    assert_eq!(
        clip(&h).get("scale").and_then(|s| s.get("on")),
        Some(&Value::Bool(true))
    );
    assert_eq!(last_label(&h).as_deref(), Some("Scale on"));
    // Its root from Ripple's menu.
    h.get_by_label("Scale root").click();
    h.run_steps(2);
    h.get_by_label("D").click();
    h.run_steps(2);
    assert_eq!(
        clip(&h)
            .get("scale")
            .and_then(|s| s.get("root"))
            .and_then(Value::as_f64),
        Some(2.0)
    );
    // Fold to scale: D major's rows.
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::F);
    assert!(h
        .state()
        .roll
        .rows_shown()
        .iter()
        .all(|r| ![0, 3, 5, 8, 10].contains(&(r.0 % 12))));
    key(&mut h, Modifiers::ALT | Modifiers::SHIFT, Key::F);
    // The controller lane: pick the mod wheel, click to add a point.
    h.get_by_label("Controller lane").click();
    h.run_steps(2);
    h.get_by_label("Mod Wheel (CC 1)").click();
    h.run_steps(2);
    assert_eq!(h.state().roll.lane.as_deref(), Some("cc1"));
    let (x, y) = {
        let g = &h.state().roll.geo;
        (g.x(1.0), g.canvas.max.y - 30.0)
    };
    click(&mut h, egui::pos2(x, y), Modifiers::NONE);
    let pts = clip(&h)
        .get("cc")
        .and_then(|c| c.get("cc1"))
        .and_then(Value::as_arr)
        .cloned()
        .unwrap();
    assert_eq!(pts.len(), 1);
    assert_eq!(pts[0].as_arr().unwrap()[0].as_f64(), Some(1.0));
    assert_eq!(last_label(&h).as_deref(), Some("Add controller point"));
    // Drag it up.
    drag(&mut h, egui::pos2(x, y), egui::pos2(x, y - 20.0));
    let v = clip(&h)
        .get("cc")
        .and_then(|c| c.get("cc1"))
        .and_then(Value::as_arr)
        .unwrap()[0]
        .as_arr()
        .unwrap()[1]
        .as_f64()
        .unwrap();
    assert!(v > 30.0, "{v}");
    // Double-click deletes it.
    let y2 = {
        let g = &h.state().roll.geo;
        g.canvas.max.y - 6.0 - ((v / 127.0) as f32) * (g.canvas.max.y - 6.0 - (g.vel_bottom + 16.0))
    };
    double_click(&mut h, egui::pos2(x, y2));
    assert!(clip(&h).get("cc").and_then(|c| c.get("cc1")).is_none());
    mirrored(&h);
}

#[test]
fn a_drum_racks_clip_opens_folded_to_its_named_pads() {
    let mut ws = Workspace::demo();
    let cmd = |s: &str| parse(s).unwrap();
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    ws.apply(cmd(
        r#"{"cmd":"insertDevice","lane":8,"kind":"drumRack","label":"Rack"}"#,
    ))
    .unwrap();
    let rack = ws
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(8.0))
        .and_then(|t| t.get("devices"))
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|d| d.get("kind").and_then(Value::as_str) == Some("drumRack"))
        .and_then(|d| d.get("id"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    for (note, name) in [(36, "Kick"), (38, "Snare")] {
        ws.apply(cmd(&format!(
            r#"{{"cmd":"setDrumPad","lane":8,"rack":"{rack}","note":{note},"changes":{{"name":"{name}"}}}}"#
        )))
        .unwrap();
    }
    ws.apply(cmd(r#"{"cmd":"addMidiClip","lane":8,"at":0,"len":2,"name":"Beat","notes":[{"p":36,"t":0,"d":0.25,"v":100}]}"#)).unwrap();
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
    ws.open_clip(&id);
    let mut h = harness(ws);
    h.run_steps(2);
    let rows = h.state().roll.rows_shown();
    let names: Vec<&str> = rows.iter().map(|r| r.1.as_str()).collect();
    assert!(
        names.contains(&"Kick") && names.contains(&"Snare"),
        "{names:?}"
    );
    // The lowest at the bottom.
    assert_eq!(rows.last().map(|r| r.0), Some(36));
}

#[test]
fn the_markers_set_where_the_clip_starts_and_ends() {
    let mut h = open();
    let len0 = clip(&h).get("len").and_then(Value::as_f64).unwrap();
    let (g, end) = {
        let r = &h.state().roll;
        (r.geo.clone(), r.clip.as_ref().unwrap().span.end())
    };
    // The end marker a beat in (from beat 4 to 3).
    let a = egui::pos2(g.x(end) - 1.0, g.canvas.min.y + 6.0);
    drag(&mut h, a, a - egui::vec2(g.ppb as f32, 0.0));
    let len = clip(&h).get("len").and_then(Value::as_f64).unwrap();
    assert!((len - (len0 - 0.5)).abs() < 1e-6, "{len0} -> {len}");
    assert_eq!(last_label(&h).as_deref(), Some("Clip end"));
    // The start marker a beat in: the clip plays from beat 1, its end kept.
    let g = h.state().roll.geo.clone();
    let a = egui::pos2(g.x(0.0) + 1.0, g.canvas.min.y + 6.0);
    drag(&mut h, a, a + egui::vec2(g.ppb as f32, 0.0));
    let c = clip(&h);
    assert_eq!(c.get("offset").and_then(Value::as_f64), Some(1.0));
    assert!((c.get("len").and_then(Value::as_f64).unwrap() - 1.0).abs() < 1e-6);
    assert_eq!(last_label(&h).as_deref(), Some("Clip start"));
    mirrored(&h);
}

#[test]
fn ctrl_wheel_zooms_and_follow_pages_the_view() {
    let mut h = open();
    let ppb0 = h.state().roll.geo.ppb;
    let p = at(&h, 1.0, 60);
    h.hover_at(p);
    h.run_steps(1);
    h.event(Event::Zoom(2.0));
    h.run_steps(2);
    let ppb = h.state().roll.geo.ppb;
    assert!((ppb / ppb0 - 2.0).abs() < 0.01, "{ppb0} -> {ppb}");
    // The beat under the pointer stays there.
    assert!((h.state().roll.geo.t(p.x) - 1.0).abs() < 0.01);
    // Playing past the view's end pages it.
    let width = {
        let g = &h.state().roll.geo;
        (g.canvas.width() - g.keys_w - 8.0) as f64 / g.ppb
    };
    let from = h.state().roll.geo.from;
    {
        let ws = h.state_mut();
        ws.run("play");
        let b = ws
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<NullBridge>()
            .unwrap();
        // At 120 bpm: a beat is half a second.
        b.advance((from + width + 0.5) * 0.5);
    }
    h.run_steps(2);
    assert!(h.state().roll.geo.from > from + width - 0.01);
    // A double-click on the ruler fits the clip again.
    let r = {
        let g = &h.state().roll.geo;
        egui::pos2(g.canvas.center().x, g.canvas.min.y + 9.0)
    };
    h.state_mut().run("play");
    double_click(&mut h, r);
    assert!(h.state().roll.ppb.is_none());
}
