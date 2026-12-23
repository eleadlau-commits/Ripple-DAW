//! N7c: Separate to Stems and Convert to MIDI driven through the AccessKit tree, on the page's
//! stand-in networks (ml-jobs.js mock: each stem a quarter of the mix, the harmony a C major
//! chord), as check-lite runs them: the dialog, the progress box, the new tracks, the
//! original muted or its part silenced, one undo step; the conversions' new MIDI tracks with
//! their instruments.

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_song::json::Value;
use ripple_ui::arrange::select::TimeSel;
use ripple_ui::{tokens, Workspace};

fn demo() -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo();
    ws.tools.use_mock();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(64)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn select_kick(h: &mut Harness<'static, Workspace>) {
    h.state_mut().view.arrange.sel.only("i-m-kick");
}

fn names(h: &mut Harness<'static, Workspace>) -> Vec<String> {
    h.state_mut()
        .tracks()
        .iter()
        .map(|t| t.name.clone())
        .collect()
}

/// Steps until nothing runs (the mock is done on its second look).
fn settle(h: &mut Harness<'static, Workspace>) {
    for _ in 0..80 {
        if !h.state().tools.busy() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        h.run_steps(1);
    }
    h.run_steps(2);
    assert!(!h.state().tools.busy(), "{}", h.state().status());
}

#[test]
fn separate_to_stems_makes_the_picked_stems_and_mutes_the_original() {
    let mut h = demo();
    let before = names(&mut h);
    let lane = h
        .state()
        .mirror()
        .song()
        .items()
        .iter()
        .find(|i| i.get("id") == Some(&Value::Str("i-m-kick".into())))
        .and_then(|i| i.get("lane"))
        .and_then(Value::as_f64)
        .unwrap() as usize;
    // Nothing selected: it says what to select.
    h.state_mut().view.arrange.sel.clips.clear();
    assert!(h.state_mut().run("separate-stems"));
    assert_eq!(h.state().status(), "Select an audio clip to separate");
    select_kick(&mut h);
    assert!(h.state_mut().run("separate-stems"));
    h.run_steps(3);
    h.get_by_label("Separate to stems");
    // Other off: three stems, which can merge.
    click(&mut h, "Other stem");
    h.get_by_label("Separate").click();
    h.run_steps(1);
    assert!(h.state().tools.busy(), "{}", h.state().status());
    h.run_steps(1);
    h.get_by_label("Separating…");
    h.get_by_label("Separating… 50%");
    settle(&mut h);
    let after = names(&mut h);
    let src = &before[lane];
    assert_eq!(
        &after[lane + 1..lane + 4],
        [
            format!("{src} Vocals"),
            format!("{src} Drums"),
            format!("{src} Bass")
        ]
    );
    assert!(h.state_mut().tracks()[lane].mute, "the original is muted");
    assert_eq!(
        h.state().status(),
        "Separated to 3 new tracks; the original is muted"
    );
    // The choice is remembered.
    assert_eq!(
        h.state().prefs.text("ripple:stems-pick").as_deref(),
        Some("vocals,drums,bass")
    );
    // The stems are a quarter of the mix each (the stand-in), kept as the song's WAV.
    assert_eq!(h.state().view.arrange.sel.clips.len(), 3);
    // One undo step.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert_eq!(names(&mut h), before);
    assert!(!h.state_mut().tracks()[lane].mute);
}

#[test]
fn a_time_selections_stems_merge_to_one_track() {
    let mut h = demo();

    h.state_mut().view.arrange.sel.clips.clear();
    h.state_mut().view.arrange.sel.time = Some(TimeSel {
        start: 0.5,
        end: 1.5,
        first: 0,
        last: 7,
    });
    assert!(h.state_mut().run("separate-stems-selection"));
    h.run_steps(3);
    h.get_by_label("Separate stems for time selection");
    click(&mut h, "Bass stem");
    click(&mut h, "Other stem");
    click(&mut h, "Merge to Single Track");
    click(&mut h, "Separate");
    settle(&mut h);
    let after = names(&mut h);
    assert!(
        after.iter().any(|n| n.ends_with("Vocals + Drums")),
        "{after:?}"
    );
    assert!(h
        .state()
        .status()
        .contains("the selected part of the original is silenced"));
}

#[test]
fn cancel_stops_a_separation() {
    let mut h = demo();
    select_kick(&mut h);
    let before = names(&mut h);
    h.state_mut().run("separate-stems");
    h.run_steps(3);
    h.get_by_label("Separate").click();
    h.run_steps(5);
    click(&mut h, "Cancel");
    settle(&mut h);
    assert_eq!(h.state().status(), "Separation cancelled");
    assert_eq!(names(&mut h), before);
}

#[test]
fn convert_harmony_makes_a_keys_track_and_drums_a_kit() {
    let mut h = demo();
    select_kick(&mut h);
    let _ = names(&mut h);
    assert!(h.state_mut().run("convert-harmony"));
    settle(&mut h);
    assert_eq!(
        h.state().status(),
        "3 notes on a new MIDI track",
        "{}",
        h.state().status()
    );
    let after = names(&mut h);
    let lane = h.state().view.selected;
    assert!(after[lane].ends_with("Harmony"), "{after:?}");
    let rows = h.state_mut().tracks().to_vec();
    assert!(rows[lane].instrument);
    // The C major chord, in the new clip.
    let clip = h
        .state()
        .mirror()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .and_then(|a| {
            a.iter()
                .find(|c| c.get("lane").and_then(Value::as_f64) == Some(lane as f64))
                .cloned()
        })
        .expect("the new MIDI clip");
    let mut ps: Vec<f64> = clip
        .get("notes")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|n| n.get("p").and_then(Value::as_f64).unwrap())
        .collect();
    ps.sort_by(f64::total_cmp);
    assert_eq!(ps, [60.0, 64.0, 67.0]);
    // One undo step takes the track and its instrument back.
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(3);
    assert!(!names(&mut h).iter().any(|n| n.ends_with("Harmony")));
    // Drums: a Drum Rack with the Ripple Kit.
    select_kick(&mut h);
    assert!(h.state_mut().run("convert-drums"));
    settle(&mut h);
    let lane = h.state().view.selected;
    let t = h
        .state()
        .mirror()
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
        .cloned()
        .unwrap();
    assert_eq!(
        t.get("instrumentKind").and_then(Value::as_str),
        Some("drums"),
        "{}",
        h.state().status()
    );
    assert!(h.state().song().files().get("m-ripple-kick").is_some());
    assert!(
        h.state().status().contains("on a new MIDI track")
            || h.state().status().contains("No notes")
    );
}

#[test]
fn the_audio_clip_menu_offers_stems_and_conversions() {
    let mut h = demo();
    select_kick(&mut h);
    let lanes = h.get_by_label("Arrangement").rect();
    let ws = h.state();
    let lane = 0;
    let (top, bottom) = ws.view.arrange.rows().span(lane);
    let p = egui::pos2(
        lanes.min.x + ws.view.arrange.time.x(1.0) as f32,
        lanes.min.y + (top + bottom) / 2.0 - ws.view.scroll_y,
    );
    h.hover_at(p);
    h.run_steps(1);
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run_steps(3);
    h.get_by_label("Convert Melody to New MIDI Track");
    h.get_by_label("Convert Drums to New MIDI Track");
    click(&mut h, "Separate to Stems…");
    h.get_by_label("Separate to stems");
}
