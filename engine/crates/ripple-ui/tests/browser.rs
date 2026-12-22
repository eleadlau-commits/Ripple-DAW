//! The browser driven as a person would, through the AccessKit tree (egui_kittest): shown and
//! hidden (Ctrl+Alt+B), its width dragged and reset, a search typed (Ctrl+F) and its best hit
//! loaded with Enter, a category picked and walked with the arrows (the sample heard on the
//! preview), a sample double-clicked onto the selected track, rows dragged onto a track's lane,
//! the empty space under the tracks (a new track), the device panel, a Drum Rack's pad and a
//! Session View slot (a song's clip entered into the selected slot), an
//! instrument loaded, a device hot-swapped from its card's ⇄, a collection by its key, a
//! folder of this computer in Places. Each load is one ripple-song command, undone with Ctrl+Z.

use egui::accesskit::Role;
use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::devices::song_owners;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::bridge::NullBridge;
use ripple_ui::browser::{self, Target};
use ripple_ui::{tokens, Workspace};
#[allow(unused_imports)]
use NodeT as _;

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn harness() -> Harness<'static, Workspace> {
    harness_of(Workspace::demo_on(Box::new(NullBridge::default())))
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

fn open(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND | Modifiers::ALT, Key::B);
    assert!(h.state().browser.open);
    assert!(h.query_by_label("Browser").is_some());
}

fn button(h: &mut Harness<'static, Workspace>, p: Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click_at(h: &mut Harness<'static, Workspace>, p: Pos2) {
    h.hover_at(p);
    h.run_steps(1);
    button(h, p, true);
    h.run_steps(1);
    button(h, p, false);
    h.run_steps(2);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    click_at(h, p);
}

/// A row of the browser's list.
fn row(h: &Harness<'static, Workspace>, name: &str) -> Pos2 {
    h.get_by_role_and_label(Role::TreeItem, name)
        .rect()
        .center()
}

fn has_row(h: &Harness<'static, Workspace>, name: &str) -> bool {
    h.query_by_role_and_label(Role::TreeItem, name).is_some()
}

/// A category (or a collection) of the browser.
fn tab(h: &mut Harness<'static, Workspace>, name: &str) {
    let p = h.get_by_role_and_label(Role::Tab, name).rect().center();
    click_at(h, p);
}

fn double_click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = row(h, label);
    h.hover_at(p);
    h.run_steps(1);
    for _ in 0..2 {
        button(h, p, true);
        h.run_steps(1);
        button(h, p, false);
        h.run_steps(1);
    }
    h.run_steps(2);
}

/// Presses at `a`, moves to `b` in steps, lets go there.
fn drag(h: &mut Harness<'static, Workspace>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.run_steps(1);
    button(h, a, true);
    h.run_steps(1);
    for i in 1..=6 {
        h.event(egui::Event::PointerMoved(a + (b - a) * (i as f32 / 6.0)));
        h.run_steps(1);
    }
    button(h, b, false);
    h.run_steps(3);
}

fn null<'a>(h: &'a Harness<'static, Workspace>) -> &'a NullBridge {
    h.state()
        .bridge()
        .as_any()
        .downcast_ref::<NullBridge>()
        .unwrap()
}

fn undo(h: &mut Harness<'static, Workspace>) {
    key(h, Modifiers::COMMAND, Key::Z);
}

/// The song's recordings on lane `lane` (item media ids).
fn media_on(h: &Harness<'static, Workspace>, lane: usize) -> Vec<String> {
    h.state()
        .song()
        .items()
        .iter()
        .filter(|i| i.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        .filter_map(|i| i.get("media").and_then(Value::as_str).map(String::from))
        .collect()
}

fn kinds_on(ws: &Workspace, lane: usize) -> Vec<String> {
    let o = song_owners(ws.song()).unwrap();
    o.tracks[lane]
        .devices
        .iter()
        .map(|d| {
            d.get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

fn tracks(h: &Harness<'static, Workspace>) -> usize {
    ripple_song::lite::track_count(h.state().song())
}

fn type_search(h: &mut Harness<'static, Workspace>, text: &str) {
    key(h, Modifiers::COMMAND, Key::F);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(3);
}

#[test]
fn ctrl_alt_b_shows_and_hides_it_and_its_width_is_dragged_and_reset() {
    let mut h = harness();
    assert!(h.query_by_label("Browser").is_none());
    open(&mut h);
    let w0 = h.state().browser.width;
    let edge = h.get_by_label("Browser width").rect().center();
    drag(&mut h, edge, edge + egui::vec2(120.0, 0.0));
    let w1 = h.state().browser.width;
    assert!(w1 > w0 + 100.0, "{w0} -> {w1}");
    assert_eq!(
        h.state().prefs.num("browser.width"),
        Some(w1 as f64),
        "remembered"
    );
    // The arrangement moved over.
    assert!(h.state().view.arrange.lanes.min.x > w1);
    let edge = h.get_by_label("Browser width").rect().center();
    h.hover_at(edge);
    h.run_steps(1);
    for _ in 0..2 {
        button(&mut h, edge, true);
        h.run_steps(1);
        button(&mut h, edge, false);
        h.run_steps(1);
    }
    h.run_steps(2);
    assert_eq!(
        h.state().browser.width,
        browser::DEFAULT_W,
        "double-click resets"
    );
    key(&mut h, Modifiers::COMMAND | Modifiers::ALT, Key::B);
    assert!(!h.state().browser.open);
    assert!(h.query_by_label("Browser").is_none());
}

#[test]
fn a_search_ranks_the_name_first_and_enter_loads_it_on_the_chain() {
    let mut h = harness();
    type_search(&mut h, "reverb");
    assert!(h.state().browser.open, "Ctrl+F shows it");
    let first = h.state().browser.rows[0].id.clone();
    assert_eq!(&*first, "dev-reverb");
    let before = kinds_on(h.state(), 0);
    // Down leaves the field for the list; Enter loads the selected row.
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert!(h.state().browser.has_keys);
    key(&mut h, Modifiers::NONE, Key::Enter);
    let after = kinds_on(h.state(), 0);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert!(after.contains(&"reverb".to_string()));
    undo(&mut h);
    assert_eq!(kinds_on(h.state(), 0), before, "one step");
}

#[test]
fn a_category_is_walked_with_the_arrows_and_its_samples_are_heard() {
    let mut h = harness();
    open(&mut h);
    tab(&mut h, "Samples");
    assert!(has_row(&h, "Drum Hits"));
    let p = row(&h, "Drum Hits");
    click_at(&mut h, p);
    assert!(h.state().browser.has_keys);
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert!(has_row(&h, "Kick"), "the folder opened");
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().browser.selected().unwrap().name, "Kick");
    assert_eq!(
        null(&h).previews.last(),
        Some(&Some((28_800, 0.7))),
        "heard on the cue"
    );
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().browser.selected().unwrap().name, "Snare");
    assert_eq!(null(&h).previews.len(), 2);
    // Preview off: the sound stops and the next isn't heard.
    click(&mut h, "Preview");
    assert!(!h.state().browser.preview_on);
    assert_eq!(null(&h).previews.last(), Some(&None));
    // (The button took the keyboard: a click on the row gives it back.)
    let p = row(&h, "Snare");
    click_at(&mut h, p);
    key(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().browser.selected().unwrap().name, "Clap");
    assert_eq!(null(&h).previews.len(), 3);
    // Left steps out to the folder, again closes it.
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(h.state().browser.selected().unwrap().name, "Drum Hits");
    key(&mut h, Modifiers::NONE, Key::ArrowLeft);
    assert!(!has_row(&h, "Kick"));
}

#[test]
fn a_sample_double_clicked_goes_on_the_selected_track_as_one_step() {
    let mut h = harness();
    open(&mut h);
    h.state_mut().view.selected = 1;
    h.state_mut().browser.show("smp-kick");
    h.run_steps(2);
    let before = media_on(&h, 1);
    double_click(&mut h, "Kick");
    let after = media_on(&h, 1);
    assert_eq!(after.len(), before.len() + 1);
    assert!(after.contains(&"m-ripple-kick".to_string()));
    assert!(
        h.state().song().files().get("m-ripple-kick").is_some(),
        "kept with the song"
    );
    undo(&mut h);
    assert_eq!(media_on(&h, 1), before);
    assert!(
        h.state().song().files().get("m-ripple-kick").is_none(),
        "the file too"
    );
}

#[test]
fn rows_dragged_onto_a_lane_and_onto_the_empty_space() {
    let mut h = harness();
    open(&mut h);
    h.state_mut().browser.show("smp-snare");
    h.run_steps(2);
    let lanes = h.state().view.arrange.lanes;
    let r0 = row(&h, "Snare");
    // Track 3's lane, some way in.
    let rows = h.state().view.arrange.rows().clone();
    let (top, bottom) = rows.span(rows.row(2).unwrap());
    let y = lanes.min.y + (top + bottom) / 2.0 - h.state().view.scroll_y;
    let before = media_on(&h, 2);
    drag(&mut h, r0, egui::pos2(lanes.min.x + 300.0, y));
    let after = media_on(&h, 2);
    assert_eq!(after.len(), before.len() + 1, "on track 3");
    let clip = h
        .state()
        .song()
        .items()
        .iter()
        .find(|i| i.get("media").and_then(Value::as_str) == Some("m-ripple-snare"))
        .cloned()
        .unwrap();
    assert!(
        clip.get("at").and_then(Value::as_f64).unwrap() > 0.0,
        "where it was let go"
    );
    // Below the last track: a new track named after it.
    let n = tracks(&h);
    let below = lanes.min.y + rows.total() - h.state().view.scroll_y + 30.0;
    if below < lanes.max.y {
        let r1 = row(&h, "Snare");
        drag(&mut h, r1, egui::pos2(lanes.min.x + 100.0, below));
        assert_eq!(tracks(&h), n + 1, "a new track");
        assert_eq!(media_on(&h, n).len(), 1);
        undo(&mut h);
        assert_eq!(tracks(&h), n);
    }
}

#[test]
fn a_device_dropped_on_the_panel_and_an_instrument_double_clicked() {
    let mut h = harness();
    open(&mut h);
    h.state_mut().browser.show("dev-chorus");
    h.run_steps(2);
    let panel = h.state().devices.rect;
    assert!(panel.is_positive(), "the device panel shows");
    let r = row(&h, "Chorus");
    drag(&mut h, r, panel.center());
    assert!(kinds_on(h.state(), 0).contains(&"chorus".to_string()));
    // An instrument: the track becomes an instrument track.
    h.state_mut().view.selected = 3;
    h.state_mut().browser.show("inst-sampler");
    h.run_steps(2);
    double_click(&mut h, "Sampler");
    assert!(
        h.state_mut().tracks()[3].instrument,
        "track 4 plays the Sampler"
    );
    undo(&mut h);
    assert!(!h.state_mut().tracks()[3].instrument);
}

#[test]
fn a_sample_dropped_on_a_drum_racks_pad_loads_there() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(parse(r#"{"cmd":"insertTrack","lane":4,"midi":true}"#).unwrap())
        .unwrap();
    ws.apply(parse(r#"{"cmd":"insertDevice","lane":4,"kind":"drumRack"}"#).unwrap())
        .unwrap();
    ws.view.selected = 4;
    let mut h = harness_of(ws);
    open(&mut h);
    h.state_mut().browser.show("smp-clap");
    h.run_steps(3);
    // The top row of pads (the bottom row is under the panel's edge at this height).
    let pad = h.get_by_label("Pad C2").rect().center();
    assert!(h.state().devices.rect.contains(pad));
    let r = row(&h, "Clap");
    drag(&mut h, r, pad);
    let o = song_owners(h.state().song()).unwrap();
    let rack = o.tracks[4]
        .devices
        .iter()
        .find(|d| d.get("kind").and_then(Value::as_str) == Some("drumRack"))
        .cloned()
        .unwrap();
    let chains = rack.get("chains").and_then(Value::as_arr).unwrap();
    let c = chains
        .iter()
        .find(|c| c.get("note").and_then(Value::as_f64) == Some(48.0))
        .unwrap_or_else(|| {
            panic!(
                "pad C2 has a chain: {} / {}",
                h.state().status(),
                rack.to_json()
            )
        });
    let text = c.to_json();
    assert!(text.contains("m-ripple-clap"), "{text}");
}

#[test]
fn a_devices_hot_swap_button_puts_the_browsers_row_in_its_place() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(parse(r#"{"cmd":"insertDevice","lane":0,"kind":"chorus"}"#).unwrap())
        .unwrap();
    let mut h = harness_of(ws);
    click(&mut h, "Hot-Swap Chorus");
    let hot = h.state().browser.hot.clone().expect("hot-swapping");
    assert_eq!(hot.kind.as_deref(), Some("chorus"));
    assert!(h.state().browser.open);
    assert_eq!(
        &*h.state().browser.rows[h.state().browser.sel].id,
        "dev-chorus",
        "its own kind first"
    );
    // → the next kind; Enter puts it in the chorus's place.
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    let next = h.state().browser.selected().unwrap().item.clone();
    let k = browser::content::row_kind(&next).unwrap();
    assert_ne!(k, "chorus");
    key(&mut h, Modifiers::NONE, Key::Enter);
    let kinds = kinds_on(h.state(), 0);
    assert!(!kinds.contains(&"chorus".to_string()), "{kinds:?}");
    assert!(kinds.contains(&k), "{kinds:?}");
    assert_eq!(
        h.state().browser.hot.as_ref().unwrap().kind.as_deref(),
        Some(k.as_str()),
        "swaps the new one next"
    );
    undo(&mut h);
    assert!(
        kinds_on(h.state(), 0).contains(&"chorus".to_string()),
        "one step"
    );
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().browser.hot.is_none(), "Esc ends it");
}

#[test]
fn a_row_goes_in_a_collection_by_its_key() {
    let mut h = harness();
    open(&mut h);
    h.state_mut().browser.show("smp-kick");
    h.run_steps(2);
    let p = row(&h, "Kick");
    click_at(&mut h, p);
    key(&mut h, Modifiers::NONE, Key::Num1);
    assert_eq!(h.state().browser.marks.get("smp-kick").unwrap().colors, [1]);
    tab(&mut h, "Favorites");
    let rows: Vec<String> = h
        .state()
        .browser
        .rows
        .iter()
        .map(|r| r.id.to_string())
        .collect();
    assert_eq!(rows, ["smp-kick"]);
    assert!(
        h.state().prefs.value("browser.marks").is_some(),
        "remembered"
    );
}

#[test]
fn a_folder_of_this_computer_is_listed_searched_and_loaded() {
    let dir = std::env::temp_dir().join(format!("ripple-browser-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("Loops")).unwrap();
    std::fs::write(dir.join("Big Kick.wav"), browser::kit::wav("kick").unwrap()).unwrap();
    std::fs::write(
        dir.join("Loops").join("Beat 120.wav"),
        browser::kit::wav("beat").unwrap(),
    )
    .unwrap();
    std::fs::write(dir.join("readme.txt"), "x").unwrap();
    let mut h = harness();
    open(&mut h);
    let id = h.state_mut().browser.add_place(dir.clone());
    h.run_steps(2);
    assert!(has_row(&h, "Loops"));
    assert!(has_row(&h, "Big Kick"));
    assert!(!has_row(&h, "readme"));
    assert!(h
        .state()
        .prefs
        .strings("browser.places")
        .iter()
        .any(|p| p.contains("ripple-browser-test")));
    // Search finds what is inside its folders once they are listed.
    h.state_mut().browser.scan_places();
    type_search(&mut h, "beat 120");
    let hits: Vec<String> = h
        .state()
        .browser
        .rows
        .iter()
        .map(|r| r.id.to_string())
        .collect();
    assert!(hits.iter().any(|x| x.ends_with("Beat 120.wav")), "{hits:?}");
    // Loaded: a copy kept with the song as the project's WAV.
    h.state_mut().view.selected = 2;
    let files = h.state().song().files().as_obj().unwrap().len();
    h.state_mut().browser_load(
        &hits[0],
        Some(Target::Track {
            lane: 2,
            at: Some(4.0),
        }),
    );
    h.run_steps(2);
    assert_eq!(h.state().song().files().as_obj().unwrap().len(), files + 1);
    // Taken away from Places, the folder stays.
    h.state_mut().browser.remove_place(&id);
    assert!(dir.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loads_that_dont_fit_say_why() {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.apply(parse(r#"{"cmd":"groupTracks","lanes":[2,3]}"#).unwrap())
        .unwrap();
    ws.browser.ensure_built();
    let steps = ws.song().undo_labels().len();
    ws.browser_load(
        "dev-reverb",
        Some(Target::Chain {
            lane: 2,
            index: None,
            into: None,
        }),
    );
    assert!(ws.status().contains("group"), "{}", ws.status());
    ws.browser_load(
        "mfx-midiArp",
        Some(Target::Chain {
            lane: browser_return(),
            index: None,
            into: None,
        }),
    );
    assert_eq!(ws.song().undo_labels().len(), steps, "nothing changed");
}

fn browser_return() -> usize {
    ripple_ui::automation::RETURN_LANE
}

/// The Session View's slot (`lane`, scene `scene`), if it holds a clip.
fn session_slot(ws: &Workspace, lane: usize, scene: &str) -> Option<ripple_song::Obj> {
    ripple_song::session::session_slot(
        ws.song().room().as_obj().unwrap(),
        &Value::Num(lane as f64),
        &Value::Str(scene.into()),
    )
}

fn first_scene(ws: &Workspace) -> String {
    let ses = ripple_song::session::session_of(ws.song().room().as_obj().unwrap());
    ses.get("scenes")
        .and_then(Value::as_arr)
        .and_then(|a| a.first())
        .and_then(|s| s.get("id"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string()
}

#[test]
fn a_sample_dropped_on_a_session_slot_and_a_song_clip_entered_into_the_selected_one() {
    let mut h = harness();
    open(&mut h);
    assert!(h.state_mut().run("session"));
    h.run_steps(3);
    assert!(h.state().session.open);
    // An audio track's first slot.
    let lane = h
        .state_mut()
        .tracks()
        .iter()
        .position(|r| !r.instrument && !r.group)
        .unwrap();
    let name = h.state_mut().tracks()[lane].name.clone();
    let scene = first_scene(h.state());
    assert!(session_slot(h.state(), lane, &scene).is_none(), "empty");
    let target = h.get_by_label(&format!("Slot {name} 1")).rect().center();
    h.state_mut().browser.show("smp-snare");
    h.run_steps(2);
    let r = row(&h, "Snare");
    drag(&mut h, r, target);
    let x = session_slot(h.state(), lane, &scene).expect("the sample went into the slot");
    assert_eq!(x.get("kind").and_then(Value::as_str), Some("audio"));
    assert_eq!(
        x.get("media").and_then(Value::as_str),
        Some("m-ripple-snare")
    );
    assert!(h.state().song().files().get("m-ripple-snare").is_some());
    assert_eq!(h.state().session.sel.lane, lane, "the slot is selected");
    undo(&mut h);
    assert!(session_slot(h.state(), lane, &scene).is_none(), "one step");
    assert!(h.state().song().files().get("m-ripple-snare").is_none());

    // A song's audio clip, Enter with that slot selected: a copy goes in (clipToSlot).
    let clip = {
        let s = h.state().song();
        let ix = ripple_ui::arrange::clips::Index::of(s);
        ix.lanes
            .iter()
            .flatten()
            .find(|c| !c.is_midi())
            .map(|c| c.id.clone())
            .expect("the demo has an audio clip")
    };
    h.state_mut().session.sel.lane = lane;
    h.state_mut().session.sel.scene = 0;
    h.state_mut().session.sel.scene_col = false;
    h.state_mut().browser.ensure_built();
    h.state_mut().browser_load(&format!("sc-{clip}"), None);
    h.run_steps(2);
    assert!(
        session_slot(h.state(), lane, &scene).is_some(),
        "{}",
        h.state().status()
    );
    undo(&mut h);
    assert!(session_slot(h.state(), lane, &scene).is_none());

    // A MIDI clip doesn't go on an audio track; a return holds envelope clips only.
    let midi = {
        let s = h.state().song();
        let ix = ripple_ui::arrange::clips::Index::of(s);
        ix.lanes
            .iter()
            .flatten()
            .find(|c| c.is_midi())
            .map(|c| c.id.clone())
    };
    let steps = h.state().song().undo_labels().len();
    if let Some(midi) = midi {
        h.state_mut().browser_load(
            &format!("sc-{midi}"),
            Some(Target::Slot {
                lane,
                scene: scene.clone(),
            }),
        );
        assert!(
            h.state().status().contains("audio clips"),
            "{}",
            h.state().status()
        );
    }
    h.state_mut().browser_load(
        "smp-snare",
        Some(Target::Slot {
            lane: browser_return(),
            scene: scene.clone(),
        }),
    );
    assert!(
        h.state().status().contains("envelope"),
        "{}",
        h.state().status()
    );
    assert_eq!(
        h.state().song().undo_labels().len(),
        steps,
        "nothing changed"
    );
}
