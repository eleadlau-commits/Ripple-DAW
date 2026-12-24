//! N7f, the rest of the N7e referee's browser, devices and mixer ranks (8 and 9), driven as a
//! person would through the AccessKit tree: the mixer's Device Slots (a click shows the device,
//! a drag moves it, a right-click browses for it, "No devices"), Configure Mixer's Device
//! Slots, Contextual Browsing from a track's header, a device's title and the chain's "+",
//! an empty Drum Rack's kits (the Ripple Kit and the Drum Synth Kit), a macro's curve and
//! shape, macros reordered by their grips, Swap to similar on a Sampler, renaming and deleting
//! a preset of your own; on the simulated audio interface, Cue Out on the master and the
//! meters' true RMS.

use egui::{Event, Key, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::devices::song_owners;
use ripple_song::Value;
use ripple_ui::app::cmd;
use ripple_ui::browser::content::Side;
use ripple_ui::devices::{model, presets};
use ripple_ui::mixer::model::Model;
use ripple_ui::{tokens, Workspace};
#[allow(unused_imports)]
use NodeT as _;

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 1400.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

fn press(h: &mut Harness<'static, Workspace>, p: Pos2, button: PointerButton, m: Modifiers) {
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event_modifiers(
            Event::PointerButton {
                pos: p,
                button,
                pressed,
                modifiers: m,
            },
            m,
        );
    }
    h.run_steps(3);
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
    h.run_steps(1);
    h.remove_cursor();
    h.run_steps(3);
}

fn at(h: &Harness<'static, Workspace>, label: &str) -> Pos2 {
    h.get_by_label(label).rect().center()
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = at(h, label);
    press(h, p, PointerButton::Primary, Modifiers::NONE);
}

fn last_label(ws: &Workspace) -> Option<String> {
    ws.song().undo_labels().last().cloned()
}

fn devices_of(ws: &Workspace, lane: usize) -> Vec<Value> {
    song_owners(ws.song()).unwrap().tracks[lane].devices.clone()
}

fn insert(ws: &mut Workspace, lane: usize, kind: &str) -> String {
    let before: Vec<String> = devices_of(ws, lane)
        .iter()
        .map(|d| model::id(d).to_string())
        .collect();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"insertDevice","lane":{lane},"kind":"{kind}"}}"#
    )))
    .unwrap();
    devices_of(ws, lane)
        .iter()
        .map(|d| model::id(d).to_string())
        .find(|i| !before.contains(i))
        .expect("added")
}

fn strip(ws: &mut Workspace, lane: usize) -> String {
    let name = ws.tracks()[lane].name.clone();
    format!("Mixer strip {} {name}", lane + 1)
}

/// A track with three audio effects after whatever it has, the mixer open.
fn mixer_with_chain() -> (Harness<'static, Workspace>, usize, Vec<String>) {
    let mut ws = Workspace::demo();
    let lane = 0;
    for k in ["eq", "comp", "echo"] {
        insert(&mut ws, lane, k);
    }
    let names: Vec<String> = Model::of(ws.song()).tracks[lane]
        .slots
        .iter()
        .map(|s| s.name.clone())
        .collect();
    let mut h = harness(ws);
    key(&mut h, Modifiers::NONE, Key::Q);
    assert!(h.state().mixer.open);
    (h, lane, names)
}

// ---- Device Slots ----

#[test]
fn device_slots_show_the_chain_and_a_click_shows_the_device() {
    let (mut h, lane, names) = mixer_with_chain();
    let s = strip(h.state_mut(), lane);
    for n in &names {
        assert!(
            h.get_by_label(&s).query_by_label(n).is_some(),
            "{n} has a slot on {s}"
        );
    }
    let last = names.last().unwrap().clone();
    let p = h.get_by_label(&s).get_by_label(&last).rect().center();
    press(&mut h, p, PointerButton::Primary, Modifiers::NONE);
    let ws = h.state();
    let slots = &Model::of(ws.song()).tracks[lane].slots;
    let id = slots.iter().find(|x| x.name == last).unwrap().id.clone();
    assert_eq!(ws.devices.picked, Some((lane, id)));
    assert_eq!(ws.view.selected, lane);
}

#[test]
fn a_slot_dragged_up_moves_its_device_in_one_step() {
    let (mut h, lane, names) = mixer_with_chain();
    let s = strip(h.state_mut(), lane);
    let order = |ws: &Workspace| -> Vec<String> {
        Model::of(ws.song()).tracks[lane]
            .slots
            .iter()
            .map(|x| x.name.clone())
            .collect()
    };
    let before = order(h.state());
    let n = before.len();
    let (a, b) = (&names[n - 1], &names[n - 3]);
    let from = h.get_by_label(&s).get_by_label(a).rect();
    let to = h.get_by_label(&s).get_by_label(b).rect();
    drag(&mut h, from.center(), to.center() - egui::vec2(0.0, 4.0));
    let after = order(h.state());
    assert_ne!(after, before, "moved");
    assert_eq!(after[n - 3], *a, "{after:?}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Move device"));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(order(h.state()), before);
}

#[test]
fn a_slot_right_clicked_browses_for_its_device_and_an_empty_strip_for_its_chain() {
    let (mut h, lane, names) = mixer_with_chain();
    let s = strip(h.state_mut(), lane);
    let last = names.last().unwrap().clone();
    let p = h.get_by_label(&s).get_by_label(&last).rect().center();
    press(&mut h, p, PointerButton::Secondary, Modifiers::NONE);
    let hot = h.state().browser.hot.clone().expect("browsing");
    assert_eq!(hot.lane, lane);
    assert!(hot.id.is_some());
    assert!(h.state().browser.open);
    assert!(
        h.state().status().contains("In place of"),
        "{}",
        h.state().status()
    );
    // A return without devices: "No devices" browses into its chain.
    let rets: Vec<(usize, bool)> = Model::of(h.state().song())
        .returns
        .iter()
        .map(|r| (r.lane, r.slots.is_empty()))
        .collect();
    if let Some((rl, _)) = rets.iter().find(|r| r.1) {
        let label = Model::of(h.state().song()).strip(*rl).unwrap().label();
        let p = h
            .get_by_label(&label)
            .get_by_label("No devices")
            .rect()
            .center();
        press(&mut h, p, PointerButton::Primary, Modifiers::NONE);
        let hot = h.state().browser.hot.clone().expect("browsing");
        assert_eq!(hot.lane, *rl);
        assert_eq!(hot.id, None);
        assert!(hot.audio_only);
    }
}

#[test]
fn configure_mixer_hides_and_shows_the_device_slots() {
    let (mut h, lane, names) = mixer_with_chain();
    let s = strip(h.state_mut(), lane);
    h.state_mut().mixer.view.set_section("slots", false);
    h.run_steps(3);
    assert!(h.get_by_label(&s).query_by_label(&names[0]).is_none());
    h.state_mut().mixer.view.set_section("slots", true);
    h.run_steps(3);
    assert!(h.get_by_label(&s).query_by_label(&names[0]).is_some());
    assert!(ripple_ui::mixer::view::SECTIONS.contains(&("slots", "Device Slots")));
}

// ---- Contextual Browsing ----

#[test]
fn a_header_right_clicked_browses_for_its_instrument_or_its_chain_end() {
    let mut ws = Workspace::demo();
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    let (inst, audio) = {
        let rows = ws.tracks();
        (
            rows.iter().position(|r| r.instrument && !r.group),
            rows.iter().position(|r| !r.instrument && !r.group),
        )
    };
    let mut h = harness(ws);
    assert!(inst.is_some() && audio.is_some());
    if let Some(l) = audio {
        let name = h.state_mut().tracks()[l].name.clone();
        let p = h
            .get_all_by_label_contains(&name)
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
            .unwrap()
            .rect()
            .left_top()
            + egui::vec2(40.0, 12.0);
        press(&mut h, p, PointerButton::Secondary, Modifiers::NONE);
        let hot = h
            .state()
            .browser
            .hot
            .clone()
            .unwrap_or_else(|| panic!("browsing {l} {name} {p:?}: {}", h.state().status()));
        assert_eq!(hot.lane, l);
        assert_eq!(hot.side, Side::Audio);
        assert_eq!(hot.id, None, "the chain's end");
    }
    h.state_mut().browser.hot_swap(None);
    h.state_mut().browser.set_open(false);
    h.run_steps(3);
    if let Some(l) = inst {
        let name = h.state_mut().tracks()[l].name.clone();
        let p = h
            .get_all_by_label_contains(&name)
            .find(|n| n.accesskit_node().role() == egui::accesskit::Role::ListItem)
            .unwrap()
            .rect()
            .left_top()
            + egui::vec2(40.0, 12.0);
        press(&mut h, p, PointerButton::Secondary, Modifiers::NONE);
        let hot = h.state().browser.hot.clone().expect("browsing");
        assert_eq!(hot.lane, l);
        assert_eq!(hot.side, Side::Instrument);
        assert_eq!(hot.id, None);
        assert!(hot.kind.is_some(), "its instrument's kind");
    }
}

#[test]
fn a_devices_title_clicked_and_the_plus_right_clicked_browse_there() {
    let mut ws = Workspace::demo();
    let lane = 1;
    let id = insert(&mut ws, lane, "echo");
    ws.view.selected = lane;
    let mut h = harness(ws);
    let title = ripple_ui::devices::spec::kind_name("echo");
    click(&mut h, &format!("Move {title}"));
    let hot = h.state().browser.hot.clone().expect("browsing");
    assert_eq!((hot.lane, hot.id.as_deref()), (lane, Some(id.as_str())));
    assert_eq!(hot.side, Side::Audio);
    // Hidden again (the panel has its room back), the "+" right-clicked browses into the
    // chain's end.
    h.state_mut().browser.hot_swap(None);
    h.state_mut().browser.set_open(false);
    h.run_steps(3);
    let p = at(&h, "Add a device");
    press(&mut h, p, PointerButton::Secondary, Modifiers::NONE);
    let hot = h.state().browser.hot.clone().expect("browsing the end");
    assert_eq!((hot.lane, hot.id.clone()), (lane, None));
    assert!(h.state().devices.add.is_none(), "the list didn't open");
}

// ---- Drum Rack kits ----

#[test]
fn an_empty_drum_racks_kits_load_in_one_step() {
    let mut ws = Workspace::demo();
    let lane = 8;
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    ws.apply(cmd(r#"{"cmd":"insertDevice","lane":8,"kind":"drumRack"}"#))
        .unwrap();
    ws.view.selected = lane;
    let rack = |ws: &Workspace| -> Value {
        devices_of(ws, lane)
            .into_iter()
            .find(|d| model::kind(d) == "drumRack")
            .expect("a Drum Rack")
    };
    assert!(model::list(&rack(&ws), "chains").is_empty());
    let mut h = harness(ws);
    assert!(h.query_by_label("Load Ripple Kit").is_some());
    let n = h.state().song().undo_labels().len();
    click(&mut h, "Load Ripple Kit");
    let chains = model::list(&rack(h.state()), "chains").to_vec();
    assert!(chains.len() >= 10, "a sound on each pad: {}", chains.len());
    assert_eq!(h.state().song().undo_labels().len(), n + 1, "one step");
    assert_eq!(last_label(h.state()).as_deref(), Some("Load Ripple Kit"));
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert!(model::list(&rack(h.state()), "chains").is_empty());
    click(&mut h, "Load Drum Synth Kit");
    let chains = model::list(&rack(h.state()), "chains").to_vec();
    assert_eq!(chains.len(), 11);
    assert!(chains.iter().all(|c| model::list(c, "devices")
        .iter()
        .any(|d| model::kind(d) == "drumSynth")));
    assert_eq!(model::text(&chains[0], "name"), "808 Kick");
}

// ---- Macros ----

/// Track 2 with an Audio Effect Rack holding an echo, macro 1 mapped to its feedback, Map on.
fn rack_mapped() -> (Harness<'static, Workspace>, usize, String, String) {
    let mut ws = Workspace::demo();
    let lane = 1;
    let rack = insert(&mut ws, lane, "rack");
    ws.apply(cmd(&format!(
        r#"{{"cmd":"insertDevice","lane":{lane},"kind":"echo","into":{{"rack":"{rack}","chain":0}}}}"#
    )))
    .unwrap();
    let echo = {
        let devs = devices_of(&ws, lane);
        let r = model::find(&devs, &rack).unwrap().clone();
        let c = model::sub_chains(&r)[0].clone();
        model::id(&model::list(&c, "devices")[0]).to_string()
    };
    ws.apply(cmd(&format!(
        r#"{{"cmd":"mapMacro","lane":{lane},"rack":"{rack}","macro":0,"device":"{echo}","field":"feedback"}}"#
    )))
    .unwrap();
    ws.view.selected = lane;
    // Room for the mappings listed under the macros.
    ws.devices.height = 520.0;
    let mut h = harness(ws);
    click(&mut h, "Map Macro 1");
    (h, lane, rack, echo)
}

fn map_of(ws: &Workspace, lane: usize, rack: &str, mi: usize) -> Value {
    let devs = devices_of(ws, lane);
    let r = model::find(&devs, rack).unwrap().clone();
    model::list(&model::list(&r, "macros")[mi], "maps")[0].clone()
}

#[test]
fn a_mappings_curve_and_shape_are_set_in_one_step_each() {
    let (mut h, lane, rack, _) = rack_mapped();
    let curve = h
        .get_all_by_label_contains("Curve")
        .find(|n| n.accesskit_node().role() == egui::accesskit::Role::Slider)
        .expect("the curve knob")
        .rect()
        .center();
    drag(&mut h, curve, curve - egui::vec2(0.0, 40.0));
    let c = model::num(&map_of(h.state(), lane, &rack, 0), "curve", 0.0);
    assert!(c > 0.0, "bent: {c}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Map curve"));
    assert!(h.get_all_by_label_contains(" curve").count() >= 1, "drawn");
    let shape = h
        .get_all_by_label_contains(" shape")
        .next()
        .expect("the shape")
        .rect()
        .center();
    press(&mut h, shape, PointerButton::Primary, Modifiers::NONE);
    assert_eq!(
        model::text(&map_of(h.state(), lane, &rack, 0), "shape"),
        "s"
    );
    assert_eq!(last_label(h.state()).as_deref(), Some("Map shape"));
    let shape = h
        .get_all_by_label_contains(" shape")
        .next()
        .unwrap()
        .rect()
        .center();
    press(&mut h, shape, PointerButton::Primary, Modifiers::NONE);
    assert_ne!(
        model::text(&map_of(h.state(), lane, &rack, 0), "shape"),
        "s"
    );
}

#[test]
fn a_macro_dragged_by_its_grip_moves_and_its_map_follows() {
    let (mut h, lane, rack, _) = rack_mapped();
    let from = at(&h, "Move Macro 1");
    let to = at(&h, "Macro 3");
    drag(&mut h, from, to);
    assert_eq!(last_label(h.state()).as_deref(), Some("Move macro"));
    let devs = devices_of(h.state(), lane);
    let r = model::find(&devs, &rack).unwrap().clone();
    let macros = model::list(&r, "macros");
    assert!(model::list(&macros[0], "maps").is_empty());
    assert_eq!(
        model::list(&macros[2], "maps").len(),
        1,
        "its mapping moved"
    );
    let m = h
        .state()
        .devices
        .cards
        .mapping
        .clone()
        .expect("still mapping");
    assert_eq!(m.macro_, 2, "Map follows the macro");
}

// ---- Swap to similar ----

#[test]
fn swap_to_similar_walks_the_sounds_most_like_the_sample() {
    let mut ws = Workspace::demo();
    let lane = 8;
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    ws.apply(cmd(r#"{"cmd":"setInstrument","lane":8,"kind":"sampler"}"#))
        .unwrap();
    let id = devices_of(&ws, lane)
        .iter()
        .find(|d| model::kind(d) == "sampler")
        .map(|d| model::id(d).to_string())
        .expect("a Sampler");
    // A factory kick in it (the song keeps its file).
    let media = ripple_ui::browser::kit::media_id("kick");
    let wav = ripple_ui::browser::kit::wav("kick").unwrap();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"batch","label":"Load","cmds":[{{"cmd":"setFile","media":"{media}","file":{{"mime":"audio/wav","data":"{}"}}}},{{"cmd":"setDevice","lane":{lane},"id":"{id}","changes":{{"media":"{media}","name":"Kick","start":0,"end":1}}}}]}}"#,
        ripple_ui::devices::plugin::base64(&wav)
    )))
    .unwrap();
    ws.view.selected = lane;
    ws.browser.set_open(true);
    let mut h = harness(ws);
    let media_now = |ws: &Workspace| {
        let devs = devices_of(ws, lane);
        model::text(model::find(&devs, &id).unwrap(), "media").to_string()
    };
    click(&mut h, "Swap to the next similar sample");
    let first = media_now(h.state());
    assert_ne!(first, media, "swapped: {}", h.state().status());
    assert!(
        h.state().status().starts_with("Swapped to"),
        "{}",
        h.state().status()
    );
    assert_eq!(last_label(h.state()).as_deref(), Some("Load sample"));
    click(&mut h, "Swap to the next similar sample");
    let second = media_now(h.state());
    assert_ne!(second, first);
    // ‹ back to the first, then to the sound it began from; ‹ again goes nowhere.
    click(&mut h, "Swap to the previous similar sample");
    assert_eq!(media_now(h.state()), first);
    click(&mut h, "Swap to the previous similar sample");
    assert_eq!(media_now(h.state()), media);
    click(&mut h, "Swap to the previous similar sample");
    assert_eq!(media_now(h.state()), media);
    assert!(h.state().status().contains("began from"));
    // After an undo, › goes on from the sample loaded.
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(media_now(h.state()), first);
    click(&mut h, "Swap to the next similar sample");
    assert_eq!(media_now(h.state()), second);
}

// ---- Your own presets ----

#[test]
fn a_preset_of_your_own_is_renamed_and_deleted_from_the_browser() {
    let dir = std::env::temp_dir().join(format!("ripple-n7f-presets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ws = Workspace::demo();
    let lane = 1;
    insert(&mut ws, lane, "echo");
    ws.devices.presets_dir = Some(dir.clone());
    ws.view.selected = lane;
    let mut h = harness(ws);
    let title = ripple_ui::devices::spec::kind_name("echo");
    click(&mut h, &format!("Save {title} as a preset"));
    h.run_steps(3);
    let p = presets::list(Some(&dir))[0].clone();
    // Shown in the browser, picked: F2, a name, Enter.
    h.state_mut().browser.set_open(true);
    h.run_steps(2);
    h.state_mut()
        .browser
        .show(&ripple_ui::browser::content::user_preset_id(&p.path));
    h.run_steps(2);
    assert_eq!(
        h.state().browser.selected().map(|n| n.name.clone()),
        Some(p.name.clone())
    );
    h.state_mut().browser.has_keys = true;
    key(&mut h, Modifiers::NONE, Key::F2);
    assert!(h.state().browser.renaming.is_some());
    h.event(Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    h.event(Event::Text("Big Echo".into()));
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let list = presets::list(Some(&dir));
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Big Echo");
    assert_eq!(
        h.state()
            .browser
            .selected()
            .map(|n| n.name.clone())
            .as_deref(),
        Some("Big Echo")
    );
    // Delete asks first: Esc keeps it, Delete then Enter deletes it.
    h.state_mut().browser.has_keys = true;
    key(&mut h, Modifiers::NONE, Key::Delete);
    assert!(h.state().browser.deleting.is_some());
    assert!(h.query_by_label("Delete it").is_some());
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().browser.deleting.is_none());
    assert_eq!(presets::list(Some(&dir)).len(), 1);
    key(&mut h, Modifiers::NONE, Key::Delete);
    key(&mut h, Modifiers::NONE, Key::Enter);
    assert!(presets::list(Some(&dir)).is_empty());
    assert!(
        h.state().status().contains("Deleted"),
        "{}",
        h.state().status()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- True RMS and Cue Out ----

/// A NullBridge whose meters say track 1 peaks at 0 dB with a mean square of 0.01 (-20 dB).
#[test]
fn the_meters_body_shows_the_true_rms_the_engine_measures() {
    let mut b = ripple_ui::bridge::NullBridge::default();
    b.levels.tracks = vec![1.0; 8];
    b.levels.power = Some(ripple_bridge::Powers {
        tracks: vec![0.01; 8],
        returns: Vec::new(),
        master: [0.01, 0.01],
    });
    let mut h = harness(Workspace::demo_on(Box::new(b)));
    key(&mut h, Modifiers::NONE, Key::Q);
    h.run_steps(60);
    let avg = h.state().mixer.bank.of(0)[0].average();
    assert!(
        (avg + 20.0).abs() < 1.0,
        "true RMS, not the peaks: {avg} dB"
    );
    let master = h.state().mixer.bank.of(ripple_ui::automation::MASTER_LANE)[0].average();
    assert!((master + 20.0).abs() < 1.0, "{master} dB");
}

fn four_outputs() -> ripple_bridge::NativeBridge {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    let options = ripple_native::sim::Options {
        out_channels: 4,
        ..ripple_native::sim::Options::at(256)
    };
    ripple_bridge::NativeBridge::simulated(config, options)
}

#[test]
fn cue_out_on_the_master_goes_to_the_engine_and_is_kept() {
    let mut h = harness(Workspace::demo_on(Box::new(four_outputs())));
    key(&mut h, Modifiers::NONE, Key::Q);
    let master = Model::of(h.state().song()).master.unwrap().label();
    let chip = h
        .get_by_label(&master)
        .get_by_label("Cue Out")
        .rect()
        .center();
    press(&mut h, chip, PointerButton::Primary, Modifiers::NONE);
    assert!(
        h.query_by_label("3/4").is_some(),
        "the interface's other pair"
    );
    click(&mut h, "3/4");
    let ws = h.state();
    assert_eq!(ws.mixer.view.cue, 1);
    assert_eq!(ws.mixer.cue_sent, Some(1), "sent to the engine");
    assert_eq!(ws.prefs.num("mixer.cueOut"), Some(1.0));
    assert!(
        ws.song()
            .undo_labels()
            .last()
            .is_none_or(|l| l != "Cue Out"),
        "not a song edit"
    );
    // Back to 1/2.
    let chip = h
        .get_by_label(&master)
        .get_by_label("Cue Out")
        .rect()
        .center();
    press(&mut h, chip, PointerButton::Primary, Modifiers::NONE);
    click(&mut h, "1/2");
    assert_eq!(h.state().mixer.cue_sent, Some(0));
}

#[test]
fn the_native_engine_measures_the_true_power() {
    use ripple_bridge::EngineBridge;
    let mut h = harness(Workspace::demo_on(Box::new(four_outputs())));
    key(&mut h, Modifiers::NONE, Key::Space);
    let start = std::time::Instant::now();
    let mut seen = None;
    while start.elapsed().as_secs_f64() < 10.0 {
        h.step();
        std::thread::sleep(std::time::Duration::from_millis(10));
        let b = h
            .state_mut()
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<ripple_bridge::NativeBridge>()
            .unwrap();
        if let Some(p) = b.meters().power {
            if p.master[0] > 0.0 {
                seen = Some(p);
                break;
            }
        }
    }
    let p = seen.expect("the engine measured the master's power while the demo played");
    assert!(p.master[0] < 4.0 && p.tracks.len() >= 8, "{p:?}");
}
