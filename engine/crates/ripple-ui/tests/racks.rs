//! Racks and plug-ins driven as a person would, through the AccessKit tree (egui_kittest), on
//! the cards the device panel draws (`Workspace::device_card`, `plugins_card`): an Audio
//! Effect Rack's chains, macros and mapping (right-click "Map to Macro N", and Map then a
//! click), an Instrument Rack's zones and chains, a Drum Rack's pads (heard, given a sampler,
//! a choke group, a sample loaded), and VST3 plug-ins on the null engine's simulated ones (the
//! list, picking one, its status and latency, Edit opening its window, its parameters heard
//! live, in the app or sandboxed, removed). Each edit is one ripple-song command, undone.

use egui::{Event, Modifiers, PointerButton, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{LiveTarget, PluginClass, PluginParam, PluginStatus};
use ripple_song::devices::song_owners;
use ripple_song::Value;
use ripple_ui::app::cmd;
use ripple_ui::bridge::{NullBridge, SimPlugins};
use ripple_ui::devices::{drum, model};
use ripple_ui::{tokens, Workspace};

/// A harness drawing device `id` of `lane`'s card (and, with `plugins`, the Plug-ins card).
fn harness(
    ws: Workspace,
    lane: usize,
    id: &'static str,
    plugins: bool,
) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(
            move |ui, ws: &mut Workspace| {
                if plugins {
                    ws.plugins_card(ui, lane);
                }
                if !id.is_empty() {
                    assert!(ws.device_card(ui, lane, id), "{id} is drawn");
                }
            },
            ws,
        );
    h.run();
    h
}

fn device(ws: &Workspace, lane: usize, id: &str) -> Value {
    let o = song_owners(ws.song()).unwrap();
    model::find(&o.tracks[lane].devices, id)
        .cloned()
        .expect("the device")
}

fn null(ws: &Workspace) -> &NullBridge {
    ws.bridge().as_any().downcast_ref::<NullBridge>().unwrap()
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
    for i in 1..=4 {
        h.hover_at(a + (b - a) * (i as f32 / 4.0));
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
    h.run_steps(2);
}

fn press(h: &mut Harness<'static, Workspace>, p: Pos2, button: PointerButton) {
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    press(h, p, PointerButton::Primary);
}

fn right_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    press(h, p, PointerButton::Secondary);
}

/// A knob dragged up by `dy` points.
fn turn(h: &mut Harness<'static, Workspace>, label: &str, dy: f32) {
    let p = h.get_by_label(label).rect().center();
    drag(h, p, p + egui::vec2(0.0, -dy));
}

/// The demo with an Audio Effect Rack on track 2 holding an Auto Filter.
fn effect_rack() -> Workspace {
    let mut ws = Workspace::demo();
    ws.apply(cmd(
        r#"{"cmd":"insertDevice","lane":1,"kind":"rack","label":"Rack"}"#,
    ))
    .unwrap();
    ws.apply(cmd(
        r#"{"cmd":"insertDevice","lane":1,"kind":"autoFilter","into":{"rack":"rack","chain":0},"label":"Auto Filter"}"#,
    ))
    .unwrap();
    ws
}

fn maps(ws: &Workspace, macro_: usize) -> Vec<(String, String)> {
    let r = device(ws, 1, "rack");
    model::list(&model::list(&r, "macros")[macro_], "maps")
        .iter()
        .map(|p| {
            (
                model::text(p, "device").to_string(),
                model::text(p, "field").to_string(),
            )
        })
        .collect()
}

#[test]
fn an_effect_racks_chains_are_added_muted_and_turned() {
    let mut h = harness(effect_rack(), 1, "rack", false);
    click(&mut h, "Add chain");
    assert_eq!(
        model::list(&device(h.state(), 1, "rack"), "chains").len(),
        2
    );
    // M is lit while the chain is heard: a click mutes it.
    click(&mut h, "Chain 1 on");
    assert!(model::flag(
        &model::list(&device(h.state(), 1, "rack"), "chains")[0],
        "mute"
    ));
    click(&mut h, "Chain 2 solo");
    assert!(model::flag(
        &model::list(&device(h.state(), 1, "rack"), "chains")[1],
        "solo"
    ));
    // A chain's volume is heard as it turns, committed when let go.
    turn(&mut h, "Chain 1 volume", -40.0);
    let lives = &null(h.state()).lives;
    assert!(lives.iter().any(|(t, _)| matches!(t, LiveTarget::Device { device, field, .. } if device == "rack" && field == "chains.0.volume")));
    let v = model::num(
        &model::list(&device(h.state(), 1, "rack"), "chains")[0],
        "volume",
        1.0,
    );
    assert!(v < 1.0, "turned down: {v}");
    // Each was one step.
    for _ in 0..4 {
        h.state_mut().run("undo");
    }
    h.run();
    let r = device(h.state(), 1, "rack");
    assert_eq!(model::list(&r, "chains").len(), 1);
    assert!(!model::flag(&model::list(&r, "chains")[0], "mute"));
}

#[test]
fn a_macro_turns_live_and_maps_by_right_click_or_map_mode() {
    let mut h = harness(effect_rack(), 1, "rack", false);
    turn(&mut h, "Macro 1", 60.0);
    assert!(null(h.state()).lives.iter().any(|(t, v)| *v > 0.0
        && matches!(t, LiveTarget::Device { device, field, .. } if device == "rack" && field == "macros.0.value")));
    let m = model::num(
        &model::list(&device(h.state(), 1, "rack"), "macros")[0],
        "value",
        0.0,
    );
    assert!(m > 0.0, "the macro moved: {m}");
    // Right-click a knob inside the rack: Map to Macro 1.
    right_click(&mut h, "Auto Filter: Cutoff");
    assert!(
        h.query_by_label("Map to Macro 1").is_some(),
        "the menu offers the macros"
    );
    assert!(h.query_by_label("Map to Macro 8").is_some());
    assert!(
        h.query_by_label("Map to Macro 9").is_none(),
        "only the macros shown"
    );
    click(&mut h, "Map to Macro 1");
    assert_eq!(
        maps(h.state(), 0),
        [("autoFilter".to_string(), "cutoff".to_string())]
    );
    assert!(
        h.query_by_label("Map to Macro 1").is_none(),
        "the menu closed"
    );
    // Picking another moves the mapping there (one step).
    right_click(&mut h, "Auto Filter: Cutoff");
    click(&mut h, "Map to Macro 3");
    assert!(maps(h.state(), 0).is_empty());
    assert_eq!(maps(h.state(), 2).len(), 1);
    // Map mode: Map on Macro 2, then a click on a knob maps it; again unmaps it.
    click(&mut h, "Map Macro 2");
    click(&mut h, "Auto Filter: Resonance");
    assert_eq!(
        maps(h.state(), 1),
        [("autoFilter".to_string(), "resonance".to_string())]
    );
    assert!(
        h.query_by_label("Unmap Auto Filter resonance").is_some(),
        "listed while mapping"
    );
    click(&mut h, "Auto Filter: Resonance");
    assert!(maps(h.state(), 1).is_empty());
    click(&mut h, "Map Macro 2");
    // More macros: up to 32.
    click(&mut h, "More macros");
    assert_eq!(model::macro_count(&device(h.state(), 1, "rack")), 9);
    assert!(h.query_by_label("Macro 9").is_some());
    h.state_mut().run("undo");
    h.run();
    assert_eq!(model::macro_count(&device(h.state(), 1, "rack")), 8);
}

/// The demo with a MIDI track (lane 8) playing `kind` in place of the synth.
fn midi_with(kind: &str) -> Workspace {
    let mut ws = Workspace::demo();
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"insertDevice","lane":8,"kind":"{kind}","label":"Rack"}}"#
    )))
    .unwrap();
    ws
}

fn rack_id(ws: &Workspace, kind: &str) -> String {
    let o = song_owners(ws.song()).unwrap();
    o.tracks[8]
        .devices
        .iter()
        .find(|d| model::kind(d) == kind)
        .map(|d| model::id(d).to_string())
        .expect("the rack")
}

#[test]
fn an_instrument_racks_chains_have_zones_and_a_selector() {
    let ws = midi_with("instrumentRack");
    let id: &'static str = Box::leak(rack_id(&ws, "instrumentRack").into_boxed_str());
    let mut h = harness(ws, 8, id, false);
    let chains =
        |h: &Harness<'static, Workspace>| model::list(&device(h.state(), 8, id), "chains").to_vec();
    let n0 = chains(&h).len();
    click(&mut h, "Add chain");
    let c = chains(&h);
    assert_eq!(c.len(), n0 + 1);
    // "+ Chain" gives the new chain a Synth, and shows it.
    assert_eq!(model::kind(&model::list(&c[n0], "devices")[0]), "synth");
    assert!(h
        .get_by_label(&format!("Show Chain {}", n0 + 1))
        .accesskit_node()
        .is_selected()
        .unwrap_or(false));
    // A key zone dragged by its low end.
    let bar = h.get_by_label("Chain 1 key zone").rect();
    let x = |n: f32| bar.min.x + (n + 0.5) / 128.0 * bar.width();
    drag(
        &mut h,
        egui::pos2(x(1.0), bar.center().y),
        egui::pos2(x(48.0), bar.center().y),
    );
    let z = chains(&h)[0].get("key").cloned().unwrap();
    assert_eq!(z.get("lo").and_then(Value::as_f64), Some(48.0));
    // The velocity tab shows velocity zones.
    click(&mut h, "Vel zones");
    assert!(h.query_by_label("Chain 1 vel zone").is_some());
    click(&mut h, "Round Robin");
    assert!(model::flag(&device(h.state(), 8, id), "roundRobin"));
    turn(&mut h, "Chain Select", 30.0);
    assert!(model::num(&device(h.state(), 8, id), "selector", 0.0) > 0.0);
}

#[test]
fn a_drum_racks_pads_are_heard_given_sounds_and_choked() {
    let ws = midi_with("drumRack");
    let id: &'static str = Box::leak(rack_id(&ws, "drumRack").into_boxed_str());
    let mut h = harness(ws, 8, id, false);
    for n in ["Pad C1", "Pad D#2", "Pads above", "Pads below"] {
        assert!(h.query_by_label(n).is_some(), "{n}");
    }
    // A pad pressed is heard (and let go of) and shows its chain.
    click(&mut h, "Pad D1");
    let notes = &null(h.state()).notes;
    assert!(
        notes.contains(&(8, 38, 0.8)) && notes.contains(&(8, 38, 0.0)),
        "{notes:?}"
    );
    assert!(h
        .get_by_label("Pad D1")
        .accesskit_node()
        .is_selected()
        .unwrap_or(false));
    // An empty pad: "+ Pad chain" gives it a Drum Sampler.
    click(&mut h, "Add pad chain");
    let pads =
        |h: &Harness<'static, Workspace>| model::list(&device(h.state(), 8, id), "chains").to_vec();
    let p = pads(&h);
    let ci = p
        .iter()
        .position(|c| model::num(c, "note", 0.0) == 38.0)
        .expect("a pad on D1");
    assert_eq!(
        model::kind(&model::list(&p[ci], "devices")[0]),
        "drumSampler"
    );
    // Its right-click menu makes it a Drum Synth.
    right_click(&mut h, "Pad D1");
    click(&mut h, "Drum Synth");
    let p = pads(&h);
    let c = p
        .iter()
        .find(|c| model::num(c, "note", 0.0) == 38.0)
        .unwrap();
    assert_eq!(
        model::kind(&model::list(c, "devices")[0]),
        "drumSynth",
        "{}",
        Value::Arr(p.clone()).to_json()
    );
    // A choke group.
    turn(&mut h, "Choke group", 30.0);
    let p = pads(&h);
    let c = p
        .iter()
        .find(|c| model::num(c, "note", 0.0) == 38.0)
        .unwrap();
    assert!(model::num(c, "choke", 0.0) >= 1.0);
    // Banks up and down the notes.
    click(&mut h, "Pads above");
    assert!(h.query_by_label("Pad E2").is_some());
    assert!(h.query_by_label("Pad C1").is_none());
    // A WAV loaded on a pad (what a drop does): the song keeps the file, the pad plays it.
    let wav = ripple_bridge::Rendered {
        audio: ripple_bridge::Audio {
            left: vec![0.5; 480],
            right: vec![0.5; 480],
        },
    }
    .wav();
    assert!(drum::is_wav(&wav));
    let lane = 8;
    h.state_mut()
        .apply(drum::load_sample(lane, id, 40, "mkick", "Kick", &wav))
        .unwrap();
    h.run();
    assert!(h.state().song().files().get("mkick").is_some());
    let p = pads(&h);
    let c = p
        .iter()
        .find(|c| model::num(c, "note", 0.0) == 40.0)
        .expect("a pad on E1");
    assert_eq!(model::text(&model::list(c, "devices")[0], "media"), "mkick");
    // One step: undone, the file and the pad go.
    h.state_mut().run("undo");
    h.run();
    assert!(h.state().song().files().get("mkick").is_none());
}

fn sim_bridge() -> NullBridge {
    let mut b = NullBridge::default();
    b.plugins = Some(SimPlugins {
        installed: vec![
            PluginClass {
                path: "C:/VST3/Verb.vst3".into(),
                cid: "AB".into(),
                name: "Sim Verb".into(),
                vendor: "Sim".into(),
                categories: "Fx|Reverb".into(),
                instrument: false,
                error: None,
            },
            PluginClass {
                path: "C:/VST3/Keys.vst3".into(),
                cid: "CD".into(),
                name: "Sim Keys".into(),
                vendor: "Sim".into(),
                categories: "Instrument".into(),
                instrument: true,
                error: None,
            },
            PluginClass {
                path: "C:/VST3/Broken.vst3".into(),
                error: Some("not a plug-in".into()),
                ..Default::default()
            },
        ],
        status: PluginStatus {
            sandboxed: true,
            latency: 96,
            editor: true,
            ..Default::default()
        },
        params: vec![PluginParam {
            id: 7,
            name: "Mix".into(),
            value: 0.5,
            default: 0.5,
            ..Default::default()
        }],
        ..Default::default()
    });
    b
}

fn plugins(ws: &Workspace, lane: usize) -> Vec<Value> {
    song_owners(ws.song()).unwrap().tracks[lane].plugins.clone()
}

#[test]
fn a_plug_in_is_picked_shown_edited_turned_and_removed() {
    let ws = Workspace::demo_on(Box::new(sim_bridge()));
    let mut h = harness(ws, 1, "", true);
    click(&mut h, "Add plug-in to slot 1");
    assert_eq!(
        null(h.state()).plugins.as_ref().unwrap().scans,
        1,
        "the list is read once opened"
    );
    // Only effects for an effect slot, and none that couldn't be read.
    assert!(h.query_by_label("Choose Sim Verb").is_some());
    assert!(h.query_by_label("Choose Sim Keys").is_none());
    click(&mut h, "Choose Sim Verb");
    let p = plugins(h.state(), 1);
    assert_eq!(p.len(), 1);
    assert_eq!(model::text(&p[0], "name"), "Sim Verb");
    assert_eq!(model::num(&p[0], "slot", -9.0), 0.0);
    // How it runs: sandboxed, its latency.
    assert!(h
        .query_by_label_contains("Sandboxed · 2.0 ms latency")
        .is_some());
    // Edit opens its window (in the app's: none in the tests).
    click(&mut h, "Edit Sim Verb");
    assert_eq!(
        null(h.state()).plugins.as_ref().unwrap().windows,
        [(1, 0, 0)]
    );
    assert!(
        h.state().status().contains("Opened Sim Verb"),
        "{}",
        h.state().status()
    );
    // Its parameters (shown when picked) are heard as they turn.
    turn(&mut h, "Mix", 30.0);
    assert!(null(h.state()).lives.iter().any(|(t, v)| *v > 0.5
        && *t
            == LiveTarget::Plugin {
                lane: 1,
                slot: 0,
                id: 7
            }));
    // In the app, its settings kept.
    click(&mut h, "Sim Verb in app");
    let p = plugins(h.state(), 1);
    assert!(model::flag(&p[0], "inApp"));
    assert_eq!(model::text(&p[0], "state"), "UlYzUy1zaW0=");
    // Saving keeps every plug-in's settings in the song, not as an undo step.
    h.state_mut().keep_plugin_states();
    assert!(h
        .state()
        .song()
        .undo_labels()
        .iter()
        .all(|l| l != "Keep plug-in settings"));
    click(&mut h, "Remove Sim Verb");
    assert!(plugins(h.state(), 1).is_empty());
    h.state_mut().run("undo");
    h.run();
    assert_eq!(plugins(h.state(), 1).len(), 1);
}

#[test]
fn an_instrument_slot_lists_instruments_and_a_null_engine_opens_no_window() {
    let mut ws = Workspace::demo_on(Box::new(sim_bridge()));
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    let mut h = harness(ws, 8, "", true);
    click(&mut h, "Add plug-in to slot Inst");
    assert!(h.query_by_label("Choose Sim Keys").is_some());
    assert!(h.query_by_label("Choose Sim Verb").is_none());
    click(&mut h, "Choose Sim Keys");
    assert_eq!(model::num(&plugins(h.state(), 8)[0], "slot", 0.0), -1.0);
    // Without a window of its own there is no Edit; the bridge refuses one.
    if let Some(p) = h
        .state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .unwrap()
        .plugins
        .as_mut()
    {
        p.status.editor = false;
    }
    h.run();
    assert!(h.query_by_label("Edit Sim Keys").is_none());
    h.state_mut()
        .device_acts(vec![ripple_ui::devices::Act::OpenEditor {
            lane: 8,
            slot: -1,
        }]);
    assert!(
        h.state().status().starts_with("No plug-in window"),
        "{}",
        h.state().status()
    );
}
