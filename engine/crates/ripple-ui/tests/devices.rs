//! The device panel driven as a person would, through the AccessKit tree (egui_kittest): the
//! selected track's chain as cards (MIDI effects, the instrument, audio effects), knobs turned
//! (heard while dragging, one undo step at the let-go; Shift finer; double-click resets; the
//! arrows once clicked), switches, menus, a card folded, removed, duplicated (its menu, Ctrl+D),
//! deleted with Delete, dragged along the chain, a device added from the "+" popover (typed,
//! Enter), a factory preset loaded, Show automation from a knob's right-click, the panel's
//! height dragged, reset and remembered, the panel hidden with Shift+Tab. Each edit is one
//! ripple-song command, undone with Ctrl+Z.

use egui::{Key, Modifiers, Pos2, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::{devices, tokens, Workspace};

/// The demo song with a chain on its first track: an Arpeggiator, Analog, Chorus, Delay.
fn workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    for c in [
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"chorus"}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"delay"}"#,
        r#"{"cmd":"insertDevice","lane":0,"kind":"midiArp"}"#,
    ] {
        ws.apply(parse(c).unwrap()).expect(c);
    }
    ws.view.selected = 0;
    ws
}

fn harness() -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(4200.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), workspace());
    // The clips' overviews, made on background threads, settled first (their late
    // repaints would land mid-`run` on a slow machine).
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    h
}

fn track0(h: &Harness<'static, Workspace>) -> Value {
    let room = h.state().song().room();
    room.get("tracks")
        .and_then(Value::as_arr)
        .and_then(|l| {
            l.iter()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(0.0))
        })
        .cloned()
        .expect("track 0")
}

/// The ids of track 0's devices, in order.
fn ids(h: &Harness<'static, Workspace>) -> Vec<String> {
    track0(h)
        .get("devices")
        .and_then(Value::as_arr)
        .map(|l| {
            l.iter()
                .filter_map(|d| d.get("id").and_then(Value::as_str).map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn device(h: &Harness<'static, Workspace>, id: &str) -> Option<Value> {
    track0(h)
        .get("devices")
        .and_then(Value::as_arr)
        .and_then(|l| {
            l.iter()
                .find(|d| d.get("id").and_then(Value::as_str) == Some(id))
                .cloned()
        })
}

fn field(h: &Harness<'static, Workspace>, id: &str, k: &str) -> Value {
    device(h, id)
        .and_then(|d| d.get(k).cloned())
        .unwrap_or(Value::Null)
}

fn num(h: &Harness<'static, Workspace>, id: &str, k: &str) -> f64 {
    field(h, id, k).as_f64().expect(k)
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

fn click_with(h: &mut Harness<'static, Workspace>, p: Pos2, b: egui::PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, b, true, Modifiers::NONE);
    h.run_steps(1);
    button(h, p, b, false, Modifiers::NONE);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_with(h, p, egui::PointerButton::Primary);
}

fn right_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = centre(h, label);
    click_with(h, p, egui::PointerButton::Secondary);
}

/// Presses at `a`, moves to `b` in steps, and (when `let_go`) lets go there.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2, m: Modifiers, let_go: bool) {
    h.hover_at(a);
    h.run_steps(1);
    h.event(egui::Event::ModifiersChanged(m));
    button(h, a, egui::PointerButton::Primary, true, m);
    h.run_steps(1);
    for i in 1..=4 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 4.0)));
        h.run_steps(1);
    }
    if let_go {
        button(h, b, egui::PointerButton::Primary, false, m);
        h.run_steps(1);
        h.event(egui::Event::ModifiersChanged(Modifiers::default()));
        h.run_steps(2);
    }
}

fn double_click(h: &mut Harness<'static, Workspace>, p: Pos2) {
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

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

fn last_label(h: &Harness<'static, Workspace>) -> Option<String> {
    h.state().song().undo_labels().last().cloned()
}

#[test]
fn the_chain_shows_midi_effects_the_instrument_and_audio_effects_in_order() {
    let h = harness();
    let cards: Vec<(String, f32)> = h
        .get_all_by_role(Role::Group)
        .filter_map(|n| {
            let l = n.accesskit_node().label()?;
            l.ends_with(" device").then(|| (l, n.rect().min.x))
        })
        .collect();
    let at = |name: &str| {
        cards
            .iter()
            .find(|c| c.0 == format!("{name} device"))
            .unwrap_or_else(|| panic!("{name}: {cards:?}"))
            .1
    };
    assert!(at("Arpeggiator") < at("Analog"));
    assert!(at("Analog") < at("Chorus"));
    assert!(at("Chorus") < at("Delay"));
    // Knobs with units, switches and menus from the manifests.
    let rate = h.get_by_label("Chorus: Rate");
    assert_eq!(rate.accesskit_node().role(), Role::Slider);
    assert_eq!(rate.accesskit_node().value().as_deref(), Some("0.80 Hz"));
    assert!(h.query_by_label("Chorus: Ensemble").is_some());
    assert_eq!(
        h.get_by_label("Arpeggiator: Style").accesskit_node().role(),
        Role::ComboBox
    );
    assert!(h.query_by_label("Add a device").is_some());
    assert!(h.query_by_label("Panel height").is_some());
    // The instrument can't be removed from here; the effects can.
    assert!(h.query_by_label("Remove Analog").is_none());
    assert!(h.query_by_label("Remove Chorus").is_some());
}

#[test]
fn a_knob_is_heard_while_turning_and_is_one_step_when_let_go() {
    let mut h = harness();
    let before = num(&h, "chorus", "depth");
    let p = centre(&h, "Chorus: Depth");
    drag(
        &mut h,
        p,
        p + egui::vec2(0.0, -40.0),
        Modifiers::NONE,
        false,
    );
    // Held: the knob shows the new value, the song doesn't have it yet.
    assert_eq!(num(&h, "chorus", "depth"), before);
    assert_ne!(
        h.get_by_label("Chorus: Depth")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("50%")
    );
    button(
        &mut h,
        p + egui::vec2(0.0, -40.0),
        egui::PointerButton::Primary,
        false,
        Modifiers::NONE,
    );
    h.run_steps(2);
    let after = num(&h, "chorus", "depth");
    assert!((after - (before + 0.2)).abs() < 0.02, "{before} -> {after}");
    assert_eq!(last_label(&h).as_deref(), Some("Chorus Depth"));
    undo(&mut h);
    assert_eq!(num(&h, "chorus", "depth"), before);
    // Shift: a tenth as far.
    drag(
        &mut h,
        p,
        p + egui::vec2(0.0, -40.0),
        Modifiers::SHIFT,
        true,
    );
    let fine = num(&h, "chorus", "depth");
    assert!((fine - (before + 0.02)).abs() < 0.005, "{fine}");
    // A double-click: back to its default.
    double_click(&mut h, p);
    assert_eq!(num(&h, "chorus", "depth"), 0.5);
}

#[test]
fn a_log_knob_turns_in_ratio_and_the_arrows_move_a_clicked_knob() {
    let mut h = harness();
    click(&mut h, "Delay: Time");
    let t0 = num(&h, "delay", "time");
    let sel = h.state().view.selected;
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    let t1 = num(&h, "delay", "time");
    assert!(t1 > t0, "{t0} -> {t1}");
    // A log knob: a hundredth of the travel is a ratio, not a step of milliseconds.
    let ratio = (4000.0f64 / 1.0).powf(0.01);
    assert!((t1 / t0 - ratio).abs() < 1e-3, "{}", t1 / t0);
    // The arrows were the knob's: the selection stayed.
    assert_eq!(h.state().view.selected, sel);
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!((num(&h, "delay", "time") - t0).abs() < 1e-3);
}

#[test]
fn switches_and_menus_set_the_device() {
    let mut h = harness();
    // The device's own switch.
    click(&mut h, "Chorus on");
    assert_eq!(field(&h, "chorus", "on"), Value::Bool(false));
    assert_eq!(last_label(&h).as_deref(), Some("Chorus on/off"));
    undo(&mut h);
    assert_eq!(field(&h, "chorus", "on"), Value::Bool(true));
    // A switch among the controls.
    click(&mut h, "Chorus: Ensemble");
    assert_eq!(field(&h, "chorus", "ensemble"), Value::Bool(true));
    // A menu: Ripple's own, its entries checked.
    let style = field(&h, "midiArp", "style");
    click(&mut h, "Arpeggiator: Style");
    assert!(h.query_by_label("Choice menu").is_some());
    let items: Vec<String> = h
        .get_all_by_role(Role::MenuItemCheckBox)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert!(items.len() > 2, "{items:?}");
    let other = items
        .iter()
        .find(|n| Value::Str((*n).clone()) != style)
        .expect("another style")
        .clone();
    click(&mut h, &other);
    assert_eq!(field(&h, "midiArp", "style"), Value::Str(other));
    assert!(h.query_by_label("Choice menu").is_none());
}

#[test]
fn fold_remove_duplicate_and_delete() {
    let mut h = harness();
    let w = h.get_by_label("Chorus device").rect().width();
    click(&mut h, "Fold Chorus");
    assert!(h.get_by_label("Chorus device").rect().width() < w / 2.0);
    click(&mut h, "Unfold Chorus");
    assert!((h.get_by_label("Chorus device").rect().width() - w).abs() < 1.0);
    // ×: removed, one step.
    click(&mut h, "Remove Chorus");
    assert!(!ids(&h).contains(&"chorus".to_string()));
    undo(&mut h);
    assert!(ids(&h).contains(&"chorus".to_string()));
    // The title's menu: Duplicate.
    right_click(&mut h, "Move Chorus");
    click(&mut h, "Duplicate");
    assert!(ids(&h).contains(&"chorus-2".to_string()), "{:?}", ids(&h));
    assert_eq!(last_label(&h).as_deref(), Some("Duplicate device"));
    // Picked (clicked), Ctrl+D duplicates it and Delete removes it.
    click(&mut h, "Move Delay");
    assert!(h.state().devices.picked.is_some());
    key(&mut h, Modifiers::COMMAND, Key::D);
    assert!(ids(&h).contains(&"delay-2".to_string()), "{:?}", ids(&h));
    let n = ids(&h).len();
    click(&mut h, "Move Delay");
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert_eq!(ids(&h).len(), n - 1);
    assert!(!ids(&h).contains(&"delay".to_string()));
    // A press elsewhere lets the picked device go: Delete is the arrangement's again.
    click(&mut h, "Move Chorus");
    let p = h.get_by_label("Arrangement").rect().center();
    click_with(&mut h, p, egui::PointerButton::Primary);
    assert!(h.state().devices.picked.is_none());
}

#[test]
fn a_card_dragged_by_its_title_moves_along_the_chain() {
    let mut h = harness();
    let before = ids(&h);
    let c = before.iter().position(|i| i == "chorus").unwrap();
    let d = before.iter().position(|i| i == "delay").unwrap();
    assert!(c < d);
    let from = centre(&h, "Move Chorus");
    let to = h.get_by_label("Delay device").rect().right_center() + egui::vec2(2.0, 0.0);
    drag(&mut h, from, to, Modifiers::NONE, true);
    let after = ids(&h);
    let c2 = after.iter().position(|i| i == "chorus").unwrap();
    let d2 = after.iter().position(|i| i == "delay").unwrap();
    assert!(c2 > d2, "{after:?}");
    assert_eq!(last_label(&h).as_deref(), Some("Move device"));
    undo(&mut h);
    assert_eq!(ids(&h), before);
}

#[test]
fn the_plus_adds_a_device_found_by_typing() {
    let mut h = harness();
    click(&mut h, "Add a device");
    assert!(h.query_by_label("Find a device").is_some());
    h.event(egui::Event::Text("echo".into()));
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(h.query_by_label("Find a device").is_none());
    assert!(
        ids(&h).iter().any(|i| i.starts_with("echo")),
        "{:?}",
        ids(&h)
    );
    assert_eq!(last_label(&h).as_deref(), Some("Add Echo"));
    assert_eq!(h.state().devices.recents, ["echo"]);
    // Again: the recent ones first; a click on an entry adds it; Escape closes.
    click(&mut h, "Add a device");
    let list: Vec<String> = h
        .get_all_by_role(Role::Button)
        .filter_map(|n| n.accesskit_node().label())
        .filter(|l| l == "Echo")
        .collect();
    assert!(!list.is_empty());
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.query_by_label("Find a device").is_none());
    click(&mut h, "Add a device");
    let n = ids(&h).len();
    h.event(egui::Event::Text("reverb".into()));
    h.run_steps(2);
    // The popover's own "Reverb" (a return track has that name too).
    // The list settles its size a frame after the typing (where the popover sits follows it).
    h.run_steps(1);
    let field = h.get_by_label("Find a device").rect();
    let entry = h
        .get_all_by_role(Role::Button)
        .filter(|n| n.accesskit_node().label().as_deref() == Some("Reverb"))
        .map(|n| n.rect().center())
        .find(|c| c.x >= field.min.x && c.x <= field.max.x + 300.0 && c.y > field.max.y)
        .expect("Reverb listed");
    click_with(&mut h, entry, egui::PointerButton::Primary);
    assert_eq!(ids(&h).len(), n + 1);
    // MIDI effects are offered on an instrument track.
    click(&mut h, "Add a device");
    h.event(egui::Event::Text("arpeggiator".into()));
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(
        ids(&h).iter().any(|i| i.starts_with("midiArp-")),
        "{:?}",
        ids(&h)
    );
}

#[test]
fn a_factory_preset_loads_as_one_step() {
    let mut h = harness();
    // Add a device that has presets (the Echo's manifest lists some).
    let kind = ["echo", "autoPan", "busComp", "bass"]
        .iter()
        .chain(ripple_ui::bench::CHAIN.iter())
        .find(|k| !devices::spec::spec(k).presets.is_empty())
        .copied()
        .expect("a kind with presets");
    h.state_mut()
        .apply(
            parse(&format!(
                r#"{{"cmd":"insertDevice","lane":0,"kind":"{kind}"}}"#
            ))
            .unwrap(),
        )
        .unwrap();
    h.run_steps(2);
    let sp = devices::spec::spec(kind);
    let id = ids(&h).last().cloned().unwrap();
    let title = h
        .get_all_by_role(Role::Group)
        .filter_map(|n| n.accesskit_node().label())
        .find(|l| l.starts_with(&sp.name) && l.ends_with(" device"))
        .unwrap()
        .trim_end_matches(" device")
        .to_string();
    click(&mut h, &format!("Presets of {title}"));
    let first = sp.presets[0].0.clone();
    }
    click(&mut h, &first);
    assert_eq!(last_label(&h), Some(format!("Load preset {first}")));
    let (k, v) = &sp.presets[0].1[0];
    let d = device(&h, &id).unwrap();
    assert_eq!(devices::spec::get_path(&d, k), Some(v));
}

#[test]
fn right_click_shows_a_knobs_automation() {
    let mut h = harness();
    right_click(&mut h, "Chorus: Rate");
    click(&mut h, "Show automation");
    let ws = h.state();
    assert!(ws.view.arrange.auto.on);
    assert_eq!(ws.view.arrange.auto.key(0), "dev:chorus:rate");
    // An instrument's knob too (one on its first page).
    let first = devices::spec::spec("analog")
        .controls
        .iter()
        .find(|c| c.automatable)
        .cloned()
        .expect("an automatable Analog control");
    right_click(&mut h, &format!("Analog: {}", first.name));
    click(&mut h, "Show automation");
    assert_eq!(
        h.state().view.arrange.auto.key(0),
        format!("dev:analog:{}", first.key)
    );
    // Automated, the knob is turned by hand: its envelope is overridden.
    h.state_mut()
        .apply(
            parse(r#"{"cmd":"setAutomation","lane":0,"key":"dev:chorus:rate","points":[[0,1],[10,5]]}"#)
                .unwrap(),
        )
        .unwrap();
    h.run_steps(2);
    let p = centre(&h, "Chorus: Rate");
    drag(&mut h, p, p + egui::vec2(0.0, -20.0), Modifiers::NONE, true);
    assert!(h.state().view.arrange.auto.overridden(0, "dev:chorus:rate"));
}

#[test]
fn the_panels_height_drags_resets_and_is_remembered() {
    let mut h = harness();
    let p = centre(&h, "Panel height");
    drag(&mut h, p, p + egui::vec2(0.0, -60.0), Modifiers::NONE, true);
    let grown = h.state().devices.height;
    assert!(
        (grown - (devices::DEFAULT_H + 60.0)).abs() <= 2.0,
        "{grown}"
    );
    assert_eq!(h.state().prefs.num("devices.height"), Some(grown as f64));
    // Clicked, the arrows move it.
    let p = centre(&h, "Panel height");
    click_with(&mut h, p, egui::PointerButton::Primary);
    key(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().devices.height, grown + devices::STEP_H);
    // A double-click: back to the default (forgotten).
    let p = centre(&h, "Panel height");
    double_click(&mut h, p);
    assert_eq!(h.state().devices.height, devices::DEFAULT_H);
    assert_eq!(h.state().prefs.num("devices.height"), None);
    // Shift+Tab hides the panel (remembered too) and shows it again.
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(h.query_by_label("Panel height").is_none());
    assert_eq!(h.state().prefs.flag("devices.shown"), Some(false));
    key(&mut h, Modifiers::SHIFT, Key::Tab);
    assert!(h.query_by_label("Panel height").is_some());
}

#[test]
fn another_track_shows_its_own_chain() {
    let mut h = harness();
    h.state_mut().view.selected = 1;
    h.run_steps(2);
    assert!(h.query_by_label("Chorus device").is_none());
    h.state_mut().view.selected = 0;
    h.run_steps(2);
    assert!(h.query_by_label("Chorus device").is_some());
}
