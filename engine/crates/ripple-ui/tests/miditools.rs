//! The piano roll's MIDI tools (N7b), driven as a person would (egui_kittest): Generate… and
//! Transform… (every one a command and one undo step), the selection's Vel (Alt+V), Chance
//! (Alt+C) and Vel ± fields, drawing a note's bend (Alt+X), every CC in the lane menu, the grid
//! menu with triplets, several clips at once, the groove (picked, its pool, Commit), the step
//! sequencer view (Alt+S) and the roll's height remembered.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::editors::midi::tools;
use ripple_ui::{tokens, Workspace};

/// Wide enough for the whole bar (narrower, groups give way into "...").
fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    harness_w(ws, 2400.0)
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

/// The demo and a MIDI clip on track 4 (0-2 s: four beats at 120): two notes and a chord.
fn demo_ws() -> Workspace {
    let mut ws = Workspace::demo();
    ws.apply(
        parse(
            r#"{"cmd":"addMidiClip","lane":3,"at":0,"len":2,"name":"Riff","notes":[
                {"p":60,"t":0,"d":0.5,"v":100},{"p":64,"t":1,"d":1,"v":90},
                {"p":60,"t":2,"d":1,"v":80},{"p":64,"t":2,"d":1,"v":80},{"p":67,"t":2,"d":1,"v":80}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    ws.view.arrange.time.pps = 60.0;
    ws
}

fn clip_ids(ws: &Workspace) -> Vec<String> {
    ws.song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|c| c.get("id").and_then(Value::as_str).unwrap().to_string())
        .collect()
}

fn open_ws(ws: Workspace) -> Harness<'static, Workspace> {
    let mut ws = ws;
    let id = clip_ids(&ws)[0].clone();
    ws.open_clip(&id);
    let mut h = harness(ws);
    h.run_steps(2);
    h
}
fn open() -> Harness<'static, Workspace> {
    open_ws(demo_ws())
}

fn clip_n(h: &Harness<'static, Workspace>, i: usize) -> Value {
    h.state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .unwrap()[i]
        .clone()
}
fn clip(h: &Harness<'static, Workspace>) -> Value {
    clip_n(h, 0)
}

fn note_list(c: &Value) -> Vec<Value> {
    c.get("notes")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default()
}
fn num(n: &Value, k: &str) -> Option<f64> {
    n.get(k).and_then(Value::as_f64)
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}
fn steps(h: &Harness<'static, Workspace>) -> usize {
    h.state().song().undo_labels().len()
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn run(h: &mut Harness<'static, Workspace>, id: &str) -> bool {
    let ran = h.state_mut().run(id);
    h.run_steps(2);
    ran
}

fn pick(h: &mut Harness<'static, Workspace>, chip: &str, item: &str) {
    h.get_by_label(chip).click();
    h.run_steps(2);
    h.get_by_label(item).click();
    h.run_steps(2);
}

fn type_text(h: &mut Harness<'static, Workspace>, s: &str) {
    h.event(Event::Text(s.into()));
    h.run_steps(1);
    key(h, Modifiers::NONE, Key::Enter);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(Event::PointerButton {
        pos: a,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(1);
    for i in 1..=6 {
        h.hover_at(a + (b - a) * (i as f32 / 6.0));
        h.run_steps(1);
    }
    h.event(Event::PointerButton {
        pos: b,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn mirrored(h: &Harness<'static, Workspace>) {
    let ws = h.state();
    assert_eq!(ws.mirror().song().snapshot(), ws.song().snapshot());
}

#[test]
fn every_generator_and_transform_is_one_undo_step_that_undoes() {
    let mut h = open();
    let before = note_list(&clip(&h));
    // Generators replace the clip's notes (or add, for Stacks); transforms work on the selection.
    for (id, _) in tools::GENERATE.iter().chain(tools::TRANSFORM.iter()) {
        key(&mut h, Modifiers::COMMAND, Key::A);
        let n0 = steps(&h);
        assert!(run(&mut h, id), "{id} ran");
        assert_eq!(steps(&h), n0 + 1, "{id} is one undo step");
        assert_ne!(note_list(&clip(&h)), before, "{id} changed the notes");
        key(&mut h, Modifiers::COMMAND, Key::Z);
        assert_eq!(note_list(&clip(&h)), before, "{id} undone");
    }
    mirrored(&h);
}

#[test]
fn generate_and_transform_from_their_menus() {
    let mut h = open();
    // Euclidean rhythm, from Generate…: 16 steps, 5 pulses over the clip's four beats.
    pick(&mut h, "Generate notes", "Euclidean rhythm");
    // Added to the clip's five, on the lowest pitch.
    let ns = note_list(&clip(&h));
    assert_eq!(ns.len(), 10);
    assert_eq!(last_label(&h).as_deref(), Some("Euclidean rhythm"));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    // Strum up, from Transform…: the chord's notes start one after another, lowest first.
    key(&mut h, Modifiers::COMMAND, Key::A);
    pick(&mut h, "Transform notes", "Strum up");
    let mut chord: Vec<(i64, f64)> = note_list(&clip(&h))
        .iter()
        .filter(|n| num(n, "t").unwrap() >= 2.0)
        .map(|n| (num(n, "p").unwrap() as i64, num(n, "t").unwrap()))
        .collect();
    chord.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        chord[0].1 < chord[1].1 && chord[1].1 < chord[2].1,
        "{chord:?}"
    );
    assert_eq!(last_label(&h).as_deref(), Some("Strum"));
}

#[test]
fn the_selections_velocity_chance_and_range_are_typed() {
    let mut h = open();
    key(&mut h, Modifiers::COMMAND, Key::A);
    // Alt+V: the velocity field takes the keyboard; Enter sets it on the selection.
    key(&mut h, Modifiers::ALT, Key::V);
    type_text(&mut h, "64");
    assert!(note_list(&clip(&h))
        .iter()
        .all(|n| num(n, "v") == Some(64.0)));
    assert_eq!(last_label(&h).as_deref(), Some("Velocity"));
    // The roll has the keys again: Ctrl+A selects the notes, not the field's text.
    key(&mut h, Modifiers::COMMAND, Key::A);
    assert_eq!(h.state().roll.sel.len(), 5);
    // Alt+C: chance, in per cent.
    key(&mut h, Modifiers::ALT, Key::C);
    type_text(&mut h, "50");
    assert!(note_list(&clip(&h))
        .iter()
        .all(|n| num(n, "chance") == Some(0.5)));
    assert_eq!(last_label(&h).as_deref(), Some("Chance"));
    // Vel ±: the velocity range, clicked into.
    h.get_by_label("Velocity range of the selection").click();
    h.run_steps(2);
    key(&mut h, Modifiers::COMMAND, Key::A);
    type_text(&mut h, "-20");
    assert!(note_list(&clip(&h))
        .iter()
        .all(|n| num(n, "velRange") == Some(-20.0)));
    assert_eq!(last_label(&h).as_deref(), Some("Velocity range"));
    // 100 % takes chance off again.
    key(&mut h, Modifiers::ALT, Key::C);
    type_text(&mut h, "100");
    assert!(note_list(&clip(&h))
        .iter()
        .all(|n| n.get("chance").is_none()));
    mirrored(&h);
}

#[test]
fn alt_x_draws_a_notes_bend() {
    let mut h = open();
    // Notes, then bend, slide, pressure, then notes again.
    key(&mut h, Modifiers::ALT, Key::X);
    assert_eq!(h.state().roll.expr, Some("bend"));
    // Drag over the first note (C3, 0-1): up two rows, two semitones of bend.
    let (a, row) = {
        let r = &h.state().roll;
        let p = r.note_pos(0).unwrap();
        (p, r.geo.row_h)
    };
    let n0 = steps(&h);
    drag(&mut h, a, a + egui::vec2(20.0, -2.0 * row));
    assert_eq!(steps(&h), n0 + 1);
    assert_eq!(last_label(&h).as_deref(), Some("Note bend"));
    let bend = note_list(&clip(&h))[0]
        .get("bend")
        .and_then(Value::as_arr)
        .cloned()
        .expect("the note has a bend");
    let last = bend.last().unwrap().as_arr().unwrap()[1].as_f64().unwrap();
    assert!((last - 2.0).abs() < 0.05, "{last}");
    for want in [Some("slide"), Some("pressure"), None] {
        key(&mut h, Modifiers::ALT, Key::X);
        assert_eq!(h.state().roll.expr, want);
    }
    // From the menu too.
    pick(&mut h, "Expression", "Draw pressure");
    assert_eq!(h.state().roll.expr, Some("pressure"));
    mirrored(&h);
}

#[test]
fn the_lane_menu_has_all_128_ccs_and_scrolls() {
    let mut h = open();
    h.get_by_label("Controller lane").click();
    h.run_steps(2);
    // Far down the list, past the window's height: scroll to it and pick it.
    let item = h.get_by_label("CC 100");
    item.scroll_to_me();
    h.run_steps(3);
    h.get_by_label("CC 100").click();
    h.run_steps(2);
    assert_eq!(h.state().roll.lane.as_deref(), Some("cc100"));
}

#[test]
fn the_grid_menu_has_triplets_and_ctrl_1_2_step_it() {
    let mut h = open();
    pick(&mut h, "Grid", "1/16T");
    assert!((h.state().roll.grid - 1.0 / 6.0).abs() < 1e-9);
    // Ctrl+2 wider, Ctrl+1 narrower, along the straight grids.
    key(&mut h, Modifiers::COMMAND, Key::Num2);
    let wide = h.state().roll.grid;
    assert!(wide > 1.0 / 6.0, "{wide}");
    key(&mut h, Modifiers::COMMAND, Key::Num1);
    key(&mut h, Modifiers::COMMAND, Key::Num1);
    assert!(h.state().roll.grid < wide);
    // A double-click in empty space adds a note on the triplet grid.
    pick(&mut h, "Grid", "1/8T");
    let p = {
        let g = &h.state().roll.geo;
        egui::pos2(g.x(3.4), g.y(62).unwrap() + g.row_h / 2.0)
    };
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
    let added = note_list(&clip(&h))
        .into_iter()
        .find(|n| num(n, "p") == Some(62.0))
        .expect("a note added");
    let t = num(&added, "t").unwrap();
    assert!((t * 3.0 - (t * 3.0).round()).abs() < 1e-3, "{t} on 1/8T");
}

#[test]
fn several_clips_open_together_and_edit_as_one_step() {
    let mut ws = demo_ws();
    ws.apply(
        parse(
            r#"{"cmd":"addMidiClip","lane":3,"at":2,"len":2,"name":"Two","notes":[
                {"p":72,"t":0,"d":1,"v":100}]}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let ids = clip_ids(&ws);
    ws.view.arrange.sel.clips = ids.iter().cloned().collect();
    ws.open_clip(&ids[0]);
    let mut h = harness(ws);
    h.run_steps(2);
    assert_eq!(h.state().roll.multi.as_ref().map(Vec::len), Some(2));
    assert_eq!(h.state().roll.notes.len(), 6);
    // Every note up a semitone: both clips, one undo step.
    key(&mut h, Modifiers::COMMAND, Key::A);
    let n0 = steps(&h);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(steps(&h), n0 + 1);
    assert_eq!(num(&note_list(&clip_n(&h, 0))[0], "p"), Some(61.0));
    assert_eq!(num(&note_list(&clip_n(&h, 1))[0], "p"), Some(73.0));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(num(&note_list(&clip_n(&h, 1))[0], "p"), Some(72.0));
    mirrored(&h);
}

#[test]
fn a_groove_extracted_goes_on_the_clip_and_commits() {
    let mut h = open();
    assert_eq!(h.state().roll.clip_groove(), None);
    // The pool: Extract makes a groove of this clip and puts it on it.
    h.get_by_label("The groove pool").click();
    h.run_steps(2);
    h.get_by_label("Extract groove").click();
    h.run_steps(6);
    let g = h
        .state()
        .roll
        .clip_groove()
        .expect("the groove is on the clip");
    assert!(h.state().roll.groove_list().iter().any(|x| x.0 == g));
    // No groove, then it again from the Groove menu.
    pick(&mut h, "Groove", "No groove");
    assert_eq!(h.state().roll.clip_groove(), None);
    let name = h
        .state()
        .roll
        .groove_list()
        .into_iter()
        .find(|x| x.0 == g)
        .unwrap()
        .1;
    pick(&mut h, "Groove", &name);
    assert_eq!(h.state().roll.clip_groove().as_deref(), Some(g.as_str()));
    // Commit: written into the notes, the clip's groove taken off.
    h.get_by_label("Commit groove").click();
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Commit groove"));
    assert_eq!(h.state().roll.clip_groove(), None);
    mirrored(&h);
}

#[test]
fn alt_s_shows_the_step_sequencer_converts_and_paints() {
    let mut h = open();
    key(&mut h, Modifiers::ALT, Key::S);
    assert!(h.state().roll.steps_on);
    // A clip of notes: convert it, as drum lanes (a lane per pitch).
    h.get_by_label("Convert as drum lanes").click();
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Notes to steps"));
    let seq = clip(&h).get("seq").cloned().expect("the clip has steps");
    let lanes = seq.get("lanes").and_then(Value::as_arr).unwrap().len();
    assert_eq!(lanes, 3);
    let notes0 = note_list(&clip(&h)).len();
    // Click an empty step of the first lane drawn (the highest pitch, G3): it plays.
    let li = h.state().roll.steps.order[0];
    let p = h.state().roll.step_pos(li, 1).unwrap();
    click(&mut h, p);
    assert_eq!(last_label(&h).as_deref(), Some("Steps"));
    assert_eq!(note_list(&clip(&h)).len(), notes0 + 1);
    // Drag across: paints steps 4-7 on.
    let a = h.state().roll.step_pos(li, 4).unwrap();
    let b = h.state().roll.step_pos(li, 7).unwrap();
    drag(&mut h, a, b);
    assert_eq!(note_list(&clip(&h)).len(), notes0 + 5);
    // The lane's length from its menu.
    pick(&mut h, "G3: length", "8 steps");
    assert_eq!(last_label(&h).as_deref(), Some("Lane length"));
    // The lane's note from its menu.
    h.get_by_label("G3: note").click();
    h.run_steps(2);
    h.get_by_label("A3").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("A3").click();
    h.run_steps(2);
    assert_eq!(last_label(&h).as_deref(), Some("Step lane note"));
    // To notes: the pattern goes, its notes stay.
    let n = note_list(&clip(&h)).len();
    h.get_by_label("Steps to notes").click();
    h.run_steps(2);
    assert!(clip(&h).get("seq").is_none());
    assert_eq!(note_list(&clip(&h)).len(), n);
    key(&mut h, Modifiers::ALT, Key::S);
    assert!(!h.state().roll.steps_on);
    mirrored(&h);
}

#[test]
fn the_rolls_height_is_remembered() {
    let mut h = open();
    let p = h.get_by_label("Piano roll height").rect().center();
    let h0 = h.state().roll.height;
    drag(&mut h, p, p + egui::vec2(0.0, -60.0));
    let grown = h.state().roll.height;
    assert!((grown - h0 - 60.0).abs() <= 2.0, "{h0} -> {grown}");
    assert_eq!(h.state().prefs.num("roll.height"), Some(grown as f64));
    // A new window opens the roll at that height.
    let prefs = h.state().prefs.clone();
    let mut ws = demo_ws();
    ws.roll.use_prefs(&prefs);
    let h2 = open_ws(ws);
    assert_eq!(h2.state().roll.height, grown);
}

#[test]
fn a_narrow_bar_gives_way_into_more_and_alt_c_still_finds_chance() {
    let mut ws = demo_ws();
    let id = clip_ids(&ws)[0].clone();
    ws.open_clip(&id);
    let mut h = harness_w(ws, 1100.0);
    h.run_steps(3);
    assert!(h.query_by_label("Chance of the selection").is_none());
    assert!(h.query_by_label("More of the bar").is_some());
    key(&mut h, Modifiers::COMMAND, Key::A);
    key(&mut h, Modifiers::ALT, Key::C);
    h.run_steps(2);
    assert!(h.query_by_label("Chance of the selection").is_some());
    type_text(&mut h, "25");
    assert!(note_list(&clip(&h))
        .iter()
        .all(|n| num(n, "chance") == Some(0.25)));
}
