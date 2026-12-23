//! The device panel with racks and plug-ins (N2), driven through the AccessKit tree
//! (egui_kittest) on the whole Workspace: a rack's card shows its chains, each device inside a
//! chain the panel's own card, whose knob maps to a macro from its right-click; the Plug-ins
//! card sits in the chain; "+" adds into the chain picked (and a chain's own "+" too); a card
//! dragged into a chain and back out; a return's head clicked shows its chain. Each edit is one
//! ripple-song command, undone with Ctrl+Z.

use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::devices::song_owners;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::devices::model;
use ripple_ui::{tokens, Workspace};

/// The demo with track 1 (after its EQ and compressor) holding an Audio Effect Rack (an Auto Filter in its first chain) and
/// a Chorus after it, and an Echo on return A.
fn workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    for c in [
        r#"{"cmd":"insertDevice","lane":0,"kind":"rack"}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"autoFilter","into":{"rack":"rack","chain":0}}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"chorus"}"#,
        r#"{"cmd":"insertDevice","lane":4096,"kind":"echo"}"#,
    ] {
        ws.apply(parse(c).unwrap()).expect(c);
    }
    ws.view.selected = 0;
    // Tall enough to show a chain's devices without scrolling the rack.
    ws.devices.height = 560.0;
    ws
}

fn harness() -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(2400.0, 1100.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), workspace());
    h.run_steps(6);
    h
}

/// The owner on `lane`'s devices as ripple-song reads them.
fn devices(h: &Harness<'static, Workspace>, lane: usize) -> Vec<Value> {
    let o = song_owners(h.state().song()).unwrap();
    if lane >= 4096 {
        o.returns[lane - 4096].devices.clone()
    } else {
        o.tracks[lane].devices.clone()
    }
}

fn kinds(list: &[Value]) -> Vec<String> {
    list.iter().map(|d| model::kind(d).to_string()).collect()
}

/// The kinds in the rack's first chain.
fn chain0(h: &Harness<'static, Workspace>) -> Vec<String> {
    let d = devices(h, 0);
    let r = model::find(&d, "rack").expect("the rack");
    kinds(model::list(&model::list(r, "chains")[0], "devices"))
}

fn top(h: &Harness<'static, Workspace>) -> Vec<String> {
    kinds(&devices(h, 0))
}

fn maps(h: &Harness<'static, Workspace>, m: usize) -> usize {
    let d = devices(h, 0);
    let r = model::find(&d, "rack").unwrap();
    model::list(&model::list(r, "macros")[m], "maps").len()
}

fn centre(h: &Harness<'static, Workspace>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn button(h: &mut Harness<'static, Workspace>, p: Pos2, b: egui::PointerButton, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos: p,
        button: b,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2, b: egui::PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, b, true);
    h.run_steps(1);
    button(h, p, b, false);
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_at(h, p, egui::PointerButton::Primary);
}

fn right_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_at(h, p, egui::PointerButton::Secondary);
}

fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    button(h, a, egui::PointerButton::Primary, true);
    h.run_steps(1);
    for i in 1..=6 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
    button(h, b, egui::PointerButton::Primary, false);
    h.run_steps(3);
}

fn undo(h: &mut Harness<'static, Workspace>) {
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}

#[test]
fn a_rack_shows_its_chains_and_a_knob_inside_maps_to_a_macro() {
    let mut h = harness();
    // The rack's card: its macros and its chain, the Auto Filter inside as the panel's card.
    assert!(h.query_by_label("Macro 1").is_some(), "the macros");
    assert!(h.query_by_label("Pick Chain 1").is_some(), "the chain");
    assert!(h.query_by_label("Auto Filter device").is_some());
    assert!(h.query_by_label("Move Auto Filter").is_some(), "its head");
    // The Plug-ins card, before the audio effects.
    assert!(h.query_by_label("Add plug-in to slot 1").is_some());
    // Right-click a knob inside: Map to Macro N.
    right_click(&mut h, "Auto Filter: Cutoff");
    assert!(h.query_by_label("Map to Macro 1").is_some());
    assert!(
        h.query_by_label("Show automation").is_none(),
        "the rack's menu, not the panel's"
    );
    click(&mut h, "Map to Macro 1");
    assert_eq!(maps(&h, 0), 1);
    assert!(h.query_by_label("Map to Macro 1").is_none(), "closed");
    // A knob outside a rack keeps its own menu.
    right_click(&mut h, "Chorus: Rate");
    assert!(h.query_by_label("Show automation").is_some());
    h.key_press(Key::Escape);
    h.run_steps(2);
    undo(&mut h);
    assert_eq!(maps(&h, 0), 0);
}

#[test]
fn the_plus_adds_into_the_chain_picked() {
    let mut h = harness();
    // A chain clicked, then the panel's "+": the list says where it adds.
    click(&mut h, "Pick Chain 1");
    click(&mut h, "Add a device");
    assert!(h.query_by_label_contains("Adding to").is_some());
    assert!(h.query_by_label_contains("› Chain 1").is_some());
    h.event(egui::Event::Text("echo".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(chain0(&h), ["autoFilter", "echo"]);
    assert!(!top(&h).contains(&"echo".to_string()));
    undo(&mut h);
    assert_eq!(chain0(&h), ["autoFilter"]);
    // The chain's own "+".
    click(&mut h, "Add a device to this chain");
    assert!(h.query_by_label_contains("Adding to").is_some());
    h.event(egui::Event::Text("delay".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(chain0(&h), ["autoFilter", "delay"]);
    undo(&mut h);
    // A press on the panel's empty space lets the rack go: "+" adds to the track again.
    let panel = h.state().devices.rect;
    click_at(
        &mut h,
        egui::pos2(panel.max.x - 20.0, panel.max.y - 20.0),
        egui::PointerButton::Primary,
    );
    assert!(h.state().devices.picked.is_none());
    click(&mut h, "Add a device");
    assert!(h.query_by_label_contains("Adding to").is_none());
    h.key_press(Key::Escape);
    h.run_steps(2);
}

#[test]
fn a_card_is_dragged_into_a_chain_and_back_out() {
    let mut h = harness();
    let before = top(&h);
    assert_eq!(before.last().map(String::as_str), Some("chorus"));
    let without: Vec<String> = before[..before.len() - 1].to_vec();
    // The Chorus onto the rack's chain (beside the Auto Filter).
    let from = centre(&h, "Move Chorus");
    let to = h.get_by_label("Auto Filter device").rect().right_center() + egui::vec2(20.0, 0.0);
    drag(&mut h, from, to);
    assert_eq!(chain0(&h), ["autoFilter", "chorus"], "{:?}", top(&h));
    assert_eq!(top(&h), without);
    assert_eq!(last_label(&h).as_deref(), Some("Move device into chain"));
    // And the Auto Filter out, after the rack.
    let from = centre(&h, "Move Auto Filter");
    let rack = h
        .get_all_by_role(egui::accesskit::Role::Group)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with("Rack device"))
        })
        .expect("the rack's card")
        .rect();
    drag(
        &mut h,
        from,
        rack.right_center() + egui::vec2(3.0, -rack.height() * 0.45),
    );
    assert_eq!(chain0(&h), ["chorus"], "{:?}", top(&h));
    let mut out = without.clone();
    out.push("autoFilter".into());
    assert_eq!(top(&h), out);
    assert_eq!(last_label(&h).as_deref(), Some("Move device out of chain"));
    undo(&mut h);
    undo(&mut h);
    assert_eq!(chain0(&h), ["autoFilter"]);
    assert_eq!(top(&h), before);
}

#[test]
fn a_returns_head_shows_its_chain() {
    let mut h = harness();
    assert!(h.query_by_label("Chorus device").is_some());
    assert!(h.query_by_label("Echo device").is_none());
    let row = h.get_by_label_contains("Return A").rect();
    // On its name (the value boxes take the rest of the row).
    click_at(
        &mut h,
        row.left_center() + egui::vec2(24.0, 0.0),
        egui::PointerButton::Primary,
    );
    assert!(
        h.query_by_label("Echo device").is_some(),
        "the return's chain"
    );
    assert!(h.query_by_label("Chorus device").is_none());
    // Its knobs set the return's device.
    assert!(h.query_all_by_label_contains("Echo: ").next().is_some());
    // A track clicked: its chain again.
    let lanes = h.state().view.arrange.lanes;
    click_at(
        &mut h,
        lanes.min + egui::vec2(200.0, 20.0),
        egui::PointerButton::Primary,
    );
    assert!(h.query_by_label("Chorus device").is_some());
    assert!(h.query_by_label("Echo device").is_none());
    // The master's: no Plug-ins card.
    let row = h.get_by_label("Master").rect();
    click_at(
        &mut h,
        row.left_center() + egui::vec2(60.0, 0.0),
        egui::PointerButton::Primary,
    );
    assert!(h.query_by_label("Add plug-in to slot 1").is_none());
    assert!(h.query_by_label("Add a device").is_some());
}
