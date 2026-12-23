//! Device faces and the N7b device-panel additions driven as a person would, through the
//! AccessKit tree (egui_kittest): every face drawn (and its meter fed from the bridge's
//! meters), EQ Eight's dots dragged (heard live, one undo step) and its band tabs, a sampler's
//! markers dragged, the instrument picker, an Instrument Rack chain's "+" offering instruments,
//! Map to Macro on a switch, a macro renamed and a mapping's Min and Max, and a user preset
//! saved to disk and loaded back.

use egui::{Event, Key, Modifiers, PointerButton, Pos2, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{LiveTarget, Meters};
use ripple_song::devices::song_owners;
use ripple_song::Value;
use ripple_ui::app::cmd;
use ripple_ui::bridge::NullBridge;
use ripple_ui::devices::{faces, model, picker, presets, spec};
use ripple_ui::{tokens, Workspace};

/// A harness drawing device `id` of `lane`'s card, the bridge's meters fed to the faces each
/// frame as the app does.
fn harness(ws: Workspace, lane: usize, id: &str) -> Harness<'static, Workspace> {
    let id = id.to_string();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(
            move |ui, ws: &mut Workspace| {
                let m = ws.bridge_mut().meters();
                ws.devices.faces.feed(&m);
                assert!(ws.device_card(ui, lane, &id), "{id} is drawn");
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

fn null_mut(ws: &mut Workspace) -> &mut NullBridge {
    ws.bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .unwrap()
}

fn last_label(ws: &Workspace) -> Option<String> {
    ws.song().undo_labels().last().cloned()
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

/// The demo with `kind` added to track 2 (lane 1); its id.
fn with(ws: &mut Workspace, lane: usize, kind: &str) -> String {
    let before: Vec<String> = song_owners(ws.song()).unwrap().tracks[lane]
        .devices
        .iter()
        .map(|d| model::id(d).to_string())
        .collect();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"insertDevice","lane":{lane},"kind":"{kind}"}}"#
    )))
    .unwrap();
    song_owners(ws.song()).unwrap().tracks[lane]
        .devices
        .iter()
        .map(|d| model::id(d).to_string())
        .find(|i| !before.contains(i))
        .expect("added")
}

/// Whether a node is checked or selected (egui reports both as toggled).
fn on(n: &egui_kittest::Node<'_>) -> bool {
    n.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
}

/// The face node of the one card drawn.
fn face(h: &Harness<'static, Workspace>) -> (String, Pos2, egui::Rect, Option<f64>) {
    let n = h
        .get_all_by_role(Role::Image)
        .find(|n| n.accesskit_node().label().is_some_and(|l| l.contains(": ")))
        .expect("a face");
    let r = n.rect();
    (
        n.accesskit_node().label().unwrap_or_default(),
        r.center(),
        r,
        n.accesskit_node().numeric_value(),
    )
}

#[test]
fn every_face_is_drawn_and_dynamics_show_the_tracks_reduction() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    let kinds = [
        ("eq8", "EQ curve"),
        ("eq", "EQ curve"),
        ("comp", "Transfer curve and gain reduction"),
        ("gate", "Transfer curve and gain reduction"),
        ("glue", "Transfer curve and gain reduction"),
        ("limiter", "Transfer curve and gain reduction"),
        ("spectrum", "Spectrum"),
        ("utility", "Level and width"),
        ("saturator", "Saturation curve"),
        ("autoFilter", "Filter response"),
        ("echo", "Echoes"),
        ("delay", "Echoes"),
        ("hybrid", "Reverb tail"),
        ("reverb", "Reverb tail"),
    ];
    let ids: Vec<(String, &str, &str)> = kinds
        .iter()
        .map(|(k, what)| (with(&mut ws, 1, k), *k, *what))
        .collect();
    // Track 2 is reduced by 6 dB and peaks at half scale.
    {
        let n = null_mut(&mut ws);
        n.levels = Meters {
            tracks: vec![0.0, 0.5],
            reductions: vec![0.0, 6.0],
            ..Meters::default()
        };
        n.spectrum = Some(vec![-30.0; ripple_bridge::SPECTRUM_BANDS]);
    }
    let mut ws = Some(ws);
    for (id, kind, what) in ids {
        let h = harness(ws.take().unwrap(), 1, &id);
        let (label, _, r, value) = face(&h);
        assert!(label.ends_with(what), "{kind}: {label}");
        assert!(r.width() >= faces::width(kind) - 1.0, "{kind}: {r:?}");
        match kind {
            "comp" | "gate" | "glue" => {
                assert!((value.unwrap() - 6.0).abs() < 0.01, "{kind}: {value:?}")
            }
            // A limiter's own reduction is not among a track's (the engine reports the master's).
            "limiter" => assert_eq!(value, Some(0.0)),
            "utility" => assert!((value.unwrap() + 6.02).abs() < 0.05, "{value:?}"),
            _ => assert_eq!(value, None, "{kind}"),
        }
        ws = Some(h.into_state());
    }
}

#[test]
fn eq_eights_dots_drag_live_and_land_as_one_step() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    let id = with(&mut ws, 1, "eq8");
    let mut h = harness(ws, 1, &id);
    let (_, _, r, _) = face(&h);
    let d0 = device(h.state(), 1, &id);
    let band = 1;
    let dot = faces::eq8_dot(r, &d0, band).expect("band 2's dot");
    let g0 = model::num(&model::list(&d0, "bands")[band], "gain", 0.0);
    let f0 = model::num(&model::list(&d0, "bands")[band], "freq", 0.0);
    let n0 = h.state().song().undo_labels().len();
    drag(&mut h, dot, dot + egui::vec2(30.0, -20.0));
    let lives = &null(h.state()).lives;
    assert!(
        lives.iter().any(
            |(t, _)| matches!(t, LiveTarget::Device { device, field, .. }
            if device == &id && field == &format!("bands.{band}.gain"))
        ),
        "{lives:?}"
    );
    let d = device(h.state(), 1, &id);
    let b = &model::list(&d, "bands")[band];
    assert!(model::num(b, "gain", 0.0) > g0 + 1.0, "{b:?}");
    assert!(model::num(b, "freq", 0.0) > f0, "{b:?}");
    assert_eq!(h.state().song().undo_labels().len(), n0 + 1, "one step");
    h.state_mut().run("undo");
    h.run();
    let b = model::list(&device(h.state(), 1, &id), "bands")[band].clone();
    assert_eq!(model::num(&b, "gain", 0.0), g0);
    // A band tab shows its knobs; clicked again it switches the band off.
    click(&mut h, "Band 4");
    assert!(on(&h.get_by_label("Band 4")));
    assert!(
        h.query_by_label("EQ Eight: Bands freq 4").is_some(),
        "its knobs"
    );
    click(&mut h, "Band 4");
    let b = model::list(&device(h.state(), 1, &id), "bands")[3].clone();
    assert_eq!(b.get("on"), Some(&Value::Bool(false)));
}

/// The demo with a MIDI track (lane 8) playing `kind`; its id.
fn midi_with(kind: &str) -> (Workspace, String) {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(cmd(
        r#"{"cmd":"insertTrack","lane":8,"midi":true,"label":"MIDI"}"#,
    ))
    .unwrap();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"setInstrument","lane":8,"kind":"{kind}"}}"#
    )))
    .unwrap();
    let id = song_owners(ws.song()).unwrap().tracks[8]
        .devices
        .iter()
        .find(|d| model::kind(d) == kind)
        .map(|d| model::id(d).to_string())
        .expect("the instrument");
    (ws, id)
}

#[test]
fn a_samplers_markers_drag_inside_their_partners() {
    let (mut ws, id) = midi_with("sampler");
    ws.apply(cmd(&format!(
        r#"{{"cmd":"setDevice","lane":8,"id":"{id}","changes":{{"media":"m-kick","start":0,"end":1}}}}"#
    )))
    .unwrap();
    let mut h = harness(ws, 8, &id);
    let (label, _, r, _) = face(&h);
    assert!(label.ends_with(": Sample"), "{label}");
    let inner = r.shrink(2.0);
    // The start marker, at the top left, dragged a quarter of the way in.
    let a = egui::pos2(inner.min.x + 1.0, inner.min.y + 4.0);
    drag(&mut h, a, a + egui::vec2(inner.width() / 4.0, 0.0));
    let d = device(h.state(), 8, &id);
    let s = model::num(&d, "start", 0.0);
    assert!((0.2..0.3).contains(&s), "start {s}");
    assert_eq!(last_label(h.state()).as_deref(), Some("Sample start/end"));
    assert!(null(h.state())
        .lives
        .iter()
        .any(|(t, _)| matches!(t, LiveTarget::Device { field, .. } if field == "start")));
    // The end can't pass the start.
    let b = egui::pos2(inner.max.x - 1.0, inner.min.y + 4.0);
    drag(&mut h, b, egui::pos2(inner.min.x, b.y));
    let e = model::num(&device(h.state(), 8, &id), "end", 1.0);
    assert!(e > s, "end {e} after start {s}");
}

#[test]
fn the_instrument_picker_swaps_what_the_track_plays() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(cmd(r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#))
        .unwrap();
    ws.view.selected = 0;
    let mut h = Harness::builder()
        .with_size(egui::vec2(2400.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.step();
    assert!(h
        .state_mut()
        .settle_peaks(std::time::Duration::from_secs(30)));
    h.run();
    let group = h.get_by_label("Instrument");
    assert_eq!(group.accesskit_node().role(), Role::RadioGroup);
    let analog = spec::kind_name("analog");
    let checked = |h: &Harness<'static, Workspace>, l: &str| {
        h.get_all_by_role(Role::RadioButton)
            .find(|n| n.accesskit_node().label().as_deref() == Some(l))
            .is_some_and(|n| on(&n))
    };
    assert!(checked(&h, &analog), "the analog is checked");
    // Drift picked.
    let first = picker::choices()
        .into_iter()
        .find(|c| c.kind == "drift")
        .expect("Drift listed");
    let p = h
        .get_all_by_role(Role::RadioButton)
        .find(|n| n.accesskit_node().label().as_deref() == Some(first.text.as_str()))
        .expect("listed")
        .rect()
        .center();
    press(&mut h, p, PointerButton::Primary);
    let o = song_owners(h.state().song()).unwrap();
    assert!(
        o.tracks[0]
            .devices
            .iter()
            .any(|d| model::kind(d) == first.kind),
        "plays {}",
        first.kind
    );
    assert_eq!(last_label(h.state()), Some(first.text.clone()));
    assert!(checked(&h, &first.text));
    h.state_mut().run("undo");
    h.run();
    assert!(checked(&h, &analog));
}

#[test]
fn an_instrument_racks_empty_chain_offers_instruments_first() {
    let (mut ws, rack) = midi_with("instrumentRack");
    let n = model::list(&device(&ws, 8, &rack), "chains").len();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"addRackChain","lane":8,"rack":"{rack}","chain":{{}}}}"#
    )))
    .unwrap();
    let mut h = harness(ws, 8, &rack);
    click(&mut h, &format!("Show Chain {}", n + 1));
    click(&mut h, "Add a device to this chain");
    assert!(h.query_by_label("Find a device").is_some());
    let wanted = spec::kind_name("drift");
    assert!(
        h.get_all_by_role(Role::Button)
            .any(|b| b.accesskit_node().label().as_deref() == Some(wanted.as_str())),
        "{wanted} offered"
    );
    h.event(Event::Text("drift".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    let chains = model::list(&device(h.state(), 8, &rack), "chains").to_vec();
    let devs = model::list(&chains[n], "devices");
    assert!(devs.iter().any(|d| model::kind(d) == "drift"), "{devs:?}");
}

/// An effect's first automatable switch or menu shown on its card's first page: (kind, key,
/// name). Spectral Time's Freeze, today.
fn a_switch() -> (String, String, String) {
    let mut kinds: Vec<&String> = ripple_bridge::registry::data().kinds.keys().collect();
    kinds.sort();
    for k in kinds {
        if model::is_instrument(k) || k.contains("ack") || k.starts_with("midi") || k == "plugin" {
            continue;
        }
        let sp = spec::spec(k);
        if let Some(c) =
            sp.controls.iter().take(6).find(|c| {
                c.automatable && !matches!(c.ctl, spec::Ctl::Knob(_)) && !c.key.contains('.')
            })
        {
            return (k.clone(), c.key.clone(), c.name.clone());
        }
    }
    panic!("no automatable switch or menu");
}

#[test]
fn a_switch_maps_to_a_macro_and_a_macro_is_renamed_and_ranged() {
    let (kind, key, name) = a_switch();
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(cmd(
        r#"{"cmd":"insertDevice","lane":1,"kind":"rack","label":"Rack"}"#,
    ))
    .unwrap();
    ws.apply(cmd(&format!(
        r#"{{"cmd":"insertDevice","lane":1,"kind":"{kind}","into":{{"rack":"rack","chain":0}}}}"#
    )))
    .unwrap();
    let mut h = harness(ws, 1, "rack");
    let title = spec::kind_name(&kind);
    right_click(&mut h, &format!("{title}: {name}"));
    click(&mut h, "Map to Macro 1");
    let maps = |h: &Harness<'static, Workspace>| {
        model::list(
            &model::list(&device(h.state(), 1, "rack"), "macros")[0],
            "maps",
        )
        .to_vec()
    };
    let m = maps(&h);
    assert_eq!(m.len(), 1, "{m:?}");
    assert_eq!(model::text(&m[0], "field"), key);
    // Its mapping's Max, turned down while Map is on (listed under the macros).
    click(&mut h, "Map Macro 1");
    let max = h
        .get_all_by_role(Role::Slider)
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.ends_with(&format!("{key} Max")))
        })
        .map(|n| n.rect().center())
        .expect("the mapping's Max");
    drag(&mut h, max, max + egui::vec2(0.0, 60.0));
    let m = maps(&h);
    let top = model::num(&m[0], "max", 1.0);
    assert!(m[0].get("max").is_some() && top < 1.0, "{m:?}");
    click(&mut h, "Map Macro 1");
    // Rename from the macro's right-click.
    right_click(&mut h, "Macro 1");
    click(&mut h, "Rename…");
    assert!(h.query_by_label("Macro name").is_some());
    h.event(Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    });
    h.event(Event::Text("Bite".into()));
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    let mac = model::list(&device(h.state(), 1, "rack"), "macros")[0].clone();
    assert_eq!(model::text(&mac, "name"), "Bite");
    assert!(h.query_by_label("Macro name").is_none());
    // Renamed, the macro shows its name.
    assert!(h.query_by_label("Bite").is_some());
}

#[test]
fn a_device_saved_as_a_preset_is_listed_and_loads_back() {
    let dir = std::env::temp_dir().join(format!("ripple-presets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    let id = with(&mut ws, 1, "echo");
    ws.apply(cmd(&format!(
        r#"{{"cmd":"setDevice","lane":1,"id":"{id}","changes":{{"feedback":0.77}}}}"#
    )))
    .unwrap();
    ws.devices.presets_dir = Some(dir.clone());
    let mut h = harness(ws, 1, &id);
    let title = spec::kind_name("echo");
    click(&mut h, &format!("Save {title} as a preset"));
    let list = presets::list(Some(&dir));
    assert_eq!(list.len(), 1, "{list:?}");
    let p = list[0].clone();
    assert_eq!(p.kind, "echo");
    assert_eq!(p.name, format!("{title} 1"));
    let text = std::fs::read_to_string(&p.path).unwrap();
    assert!(text.contains(r#""format":"ripple-preset""#), "{text}");
    assert_eq!(
        h.state().devices.preset_saved.as_deref(),
        Some(p.path.as_path())
    );
    // Saved again: the next name.
    click(&mut h, &format!("Save {title} as a preset"));
    assert_eq!(presets::list(Some(&dir)).len(), 2);
    // Loaded onto another track: an echo with its settings, one step (applyPreset).
    let ws = h.state_mut();
    let n = ws.song().undo_labels().len();
    let c = presets::load_command(&p, ws.song(), 2, None);
    ws.apply(c).unwrap();
    assert_eq!(ws.song().undo_labels().len(), n + 1, "one step");
    let o = song_owners(ws.song()).unwrap();
    let d = o.tracks[2]
        .devices
        .iter()
        .find(|d| model::kind(d) == "echo")
        .expect("the echo added");
    assert_eq!(model::num(d, "feedback", 0.0), 0.77);
    let _ = std::fs::remove_dir_all(&dir);
}
