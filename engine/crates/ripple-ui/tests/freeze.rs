//! Freeze, flatten, the bounce family, Deactivate and comping on the take lanes (N7b), driven
//! as a person would (egui_kittest) on the desktop's offline engine (`NativeBridge`): each edit
//! one undo step, a frozen track's clips refused, its ❄ tag unfreezing it; take lanes drawn under
//! the track, a take picked by its head, Enter and the arrows comping, Paste Bounced Audio
//! landing as a new take.

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::NativeBridge;
use ripple_song::json::parse;
use ripple_song::takes::take_groups_of;
use ripple_song::Value;
use ripple_ui::{tokens, Workspace};

fn engine() -> NativeBridge {
    NativeBridge::manual_with(ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    })
}

fn harness() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo_on(Box::new(engine()));
    ws.view.arrange.time.pps = 60.0;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 990.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn track(h: &Harness<'static, Workspace>, lane: usize) -> Value {
    h.state()
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|ts| {
            ts.iter()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
                .cloned()
        })
        .unwrap_or(Value::Null)
}

fn frozen(h: &Harness<'static, Workspace>, lane: usize) -> bool {
    track(h, lane)
        .get("frozen")
        .is_some_and(|f| f.get("media").is_some())
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

fn ctrl_alt_shift() -> Modifiers {
    Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT
}

#[test]
fn a_track_freezes_refuses_edits_and_unfreezes_from_its_tag() {
    let mut h = harness();
    h.state_mut().view.selected = 0;
    key(&mut h, ctrl_alt_shift(), Key::F);
    assert!(frozen(&h, 0), "frozen: {}", h.state().status());
    let f = track(&h, 0).get("frozen").cloned().unwrap();
    let media = f.get("media").and_then(Value::as_str).unwrap().to_string();
    assert!(
        h.state().song().files().get(&media).is_some(),
        "the recording is kept"
    );
    assert!(h.state_mut().tracks()[0].frozen);
    // Its clips can't be edited: the edit is taken back and the status says why.
    let before = h.state().song().items().len();
    let r = h
        .state_mut()
        .apply(parse(r#"{"cmd":"removeItem","id":"i-m-kick"}"#).unwrap());
    assert!(r.is_err());
    assert_eq!(h.state().song().items().len(), before);
    assert!(
        h.state().status().contains("is frozen"),
        "{}",
        h.state().status()
    );
    // Another track's edits go on.
    h.state_mut()
        .apply(parse(r#"{"cmd":"setTrack","lane":1,"changes":{"gain":0.5}}"#).unwrap())
        .unwrap();
    // The ❄ tag on its head unfreezes it.
    h.run_steps(2);
    h.get_by_label_contains("Unfreeze").click();
    h.run_steps(3);
    assert!(!frozen(&h, 0));
    // Undo freezes it again; Undo again takes the freeze back (the gain change in between).
    undo(&mut h);
    assert!(frozen(&h, 0));
    undo(&mut h);
    undo(&mut h);
    assert!(!frozen(&h, 0));
}

#[test]
fn deactivate_switches_a_track_off_and_its_tag_on() {
    let mut h = harness();
    h.state_mut().view.selected = 1;
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::Num0);
    assert_eq!(track(&h, 1).get("active"), Some(&Value::Bool(false)));
    assert!(h.state_mut().tracks()[1].inactive);
    h.get_by_label_contains("Switch on").click();
    h.run_steps(3);
    assert_ne!(track(&h, 1).get("active"), Some(&Value::Bool(false)));
    undo(&mut h);
    assert_eq!(track(&h, 1).get("active"), Some(&Value::Bool(false)));
}

#[test]
fn flatten_and_bounce_in_place_make_the_track_its_recording() {
    let mut h = harness();
    h.state_mut().view.selected = 1;
    assert!(h.state_mut().run("bounce-in-place"));
    h.run_steps(2);
    let clips: Vec<Value> = h
        .state()
        .song()
        .items()
        .iter()
        .filter(|i| {
            i.get("lane").and_then(Value::as_f64) == Some(1.0)
                && i.get("at").is_some_and(|a| !a.is_null())
        })
        .cloned()
        .collect();
    assert!(!clips.is_empty(), "{}", h.state().status());
    assert!(clips
        .iter()
        .all(|c| c.get("id").and_then(Value::as_str) != Some("i-m-bass")));
    assert!(!frozen(&h, 1));
    undo(&mut h);
    assert!(h
        .state()
        .song()
        .items()
        .iter()
        .any(|i| i.get("id").and_then(Value::as_str) == Some("i-m-bass")
            && i.get("at").is_some_and(|a| !a.is_null())));
    // Flatten: frozen, then the recording is its clip.
    h.state_mut().view.selected = 2;
    assert!(h.state_mut().run("flatten"));
    h.run_steps(2);
    assert!(
        !frozen(&h, 2),
        "{} {}",
        h.state().status(),
        track(&h, 2).to_json()
    );
    assert!(h.state().song().items().iter().any(|i| {
        i.get("lane").and_then(Value::as_f64) == Some(2.0)
            && i.get("id").and_then(Value::as_str) != Some("i-m-pad")
            && i.get("at").is_some_and(|a| !a.is_null())
    }));
    // As the page's: frozen, then flattened (two steps).
    undo(&mut h);
    assert!(frozen(&h, 2));
    undo(&mut h);
    assert!(!frozen(&h, 2));
}

#[test]
fn bounce_to_new_track_puts_a_track_below_and_switches_the_source_off() {
    let mut h = harness();
    let n = h.state_mut().tracks().len();
    h.state_mut().view.selected = 1;
    h.state_mut().view.arrange.sel.only("i-m-bass");
    key(&mut h, Modifiers::COMMAND, Key::B);
    // The new track below its source (the tracks under it move down a lane).
    let names: Vec<String> = h
        .state_mut()
        .tracks()
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert_eq!(
        names[2],
        "Track 2 (Bounce)",
        "{} {names:?}",
        h.state().status()
    );
    assert!(h.state().song().items().iter().any(|i| {
        i.get("id").and_then(Value::as_str) == Some("i-m-pad")
            && i.get("lane").and_then(Value::as_f64) == Some(3.0)
    }));
    assert!(h.state().song().items().iter().any(|i| {
        i.get("lane").and_then(Value::as_f64) == Some(2.0)
            && i.get("at").is_some_and(|a| !a.is_null())
    }));
    assert_eq!(track(&h, 1).get("active"), Some(&Value::Bool(false)));
    undo(&mut h);
    assert_eq!(h.state_mut().tracks().len(), n);
    assert_eq!(h.state_mut().tracks()[2].name, "Track 3");
}

/// The demo with a loop recording of three takes on lane 0, its take lanes shown.
fn with_takes(h: &mut Harness<'static, Workspace>) -> String {
    let ws = h.state_mut();
    ws.apply(parse(r#"{"cmd":"addTakeGroup","lane":0,"at":8,"takes":[{"media":"m-kick","seconds":2,"name":"Take 1"},{"media":"m-bass","seconds":2,"name":"Take 2"},{"media":"m-pad","seconds":2,"name":"Take 3"}]}"#).unwrap())
        .unwrap();
    ws.view.selected = 0;
    h.run_steps(2);
    key(h, Modifiers::COMMAND | Modifiers::ALT, Key::U);
    take_groups_of(h.state().song(), Some(0))[0].id.clone()
}

#[test]
fn take_lanes_show_under_the_track_and_comp_with_the_keys() {
    let mut h = harness();
    let g = with_takes(&mut h);
    let names = &take_groups_of(h.state().song(), Some(0))[0].takes;
    // A head for each take lane.
    for t in names {
        h.get_by_label(&format!("{}, take lane", t.name));
    }
    let rows = h.state().view.arrange.rows().clone();
    let r = rows.row(0).unwrap();
    assert_eq!(rows.takes_h(r), 3.0 * tokens::TAKE_H);
    // The first take's head selects it whole; Enter puts it in the comp.
    h.get_by_label(&format!("{}, take lane", names[0].name))
        .click();
    h.run_steps(2);
    let sel = h
        .state()
        .view
        .arrange
        .takes
        .sel
        .clone()
        .expect("a take selected");
    assert_eq!((sel.take, sel.from, sel.to), (0, 8.0, 10.0));
    key(&mut h, Modifiers::NONE, Key::Enter);
    let grp = take_groups_of(h.state().song(), Some(0))
        .into_iter()
        .find(|x| x.id == g)
        .unwrap();
    assert_eq!(
        grp.take_at(9.0),
        Some(names[0].id.as_str()),
        "{}",
        h.state().status()
    );
    // ↓: the take below plays it.
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    let grp = &take_groups_of(h.state().song(), Some(0))[0];
    assert_eq!(grp.take_at(9.0), Some(names[1].id.as_str()));
    assert!(h.state().status().contains("plays the whole loop"));
    undo(&mut h);
    let grp = &take_groups_of(h.state().song(), Some(0))[0];
    assert_eq!(grp.take_at(9.0), Some(names[0].id.as_str()));
    // A drag across the third take lane selects a range of it.
    let lanes = h.state().view.arrange.lanes;
    let rows = h.state().view.arrange.rows().clone();
    let scroll = h.state().view.scroll_y;
    let y = lanes.min.y + rows.span(r).1 - scroll + 2.5 * tokens::TAKE_H;
    let x = |t: f64| h.state().view.arrange.screen_x(t);
    let (a, b) = (egui::pos2(x(8.5), y), egui::pos2(x(9.5), y));
    h.hover_at(a);
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::ALT,
    });
    h.run_steps(1);
    for k in 1..=4 {
        h.hover_at(a + (b - a) * (k as f32 / 4.0));
        h.run_steps(1);
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::ALT,
    });
    h.run_steps(2);
    let sel = h.state().view.arrange.takes.sel.clone().expect("a range");
    assert_eq!(sel.take, 2);
    assert!(
        (sel.from - 8.5).abs() < 0.05 && (sel.to - 9.5).abs() < 0.05,
        "{sel:?}"
    );
    key(&mut h, Modifiers::NONE, Key::Enter);
    let grp = &take_groups_of(h.state().song(), Some(0))[0];
    assert_eq!(grp.take_at(9.0), Some(names[2].id.as_str()));
    assert_eq!(grp.take_at(8.2), Some(names[0].id.as_str()));
    // Ctrl+Alt+U hides them; the selection goes with them.
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::U);
    let rows = h.state().view.arrange.rows().clone();
    assert_eq!(rows.takes_h(rows.row(0).unwrap()), 0.0);
    assert!(h.state().view.arrange.takes.sel.is_none());
}

#[test]
fn paste_bounced_audio_lands_as_a_new_take() {
    let mut h = harness();
    with_takes(&mut h);
    let n = take_groups_of(h.state().song(), Some(0))[0].takes.len();
    // Copy the bass clip, pick a take, paste bounced.
    h.state_mut().view.arrange.sel.only("i-m-bass");
    key(&mut h, Modifiers::COMMAND, Key::C);
    let first = take_groups_of(h.state().song(), Some(0))[0].takes[0]
        .name
        .clone();
    h.get_by_label(&format!("{first}, take lane")).click();
    h.run_steps(2);
    key(&mut h, ctrl_alt_shift(), Key::V);
    let g = &take_groups_of(h.state().song(), Some(0))[0];
    assert_eq!(g.takes.len(), n + 1, "{}", h.state().status());
    undo(&mut h);
    assert_eq!(take_groups_of(h.state().song(), Some(0))[0].takes.len(), n);
}
