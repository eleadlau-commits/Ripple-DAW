//! N7f (referee-native-n7e blockers 3 and 6): the return and master heads laid out as the
//! page's (`.ret-row`: the name, mute and solo on one line, volume and pan under them), so their
//! names read in full at the default head width; their lanes name their chains; and the tempo
//! locked while audio records (app.js `song.tempoLocked`).

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::{By, NodeT, Queryable};
use egui_kittest::Harness;
use ripple_bridge::{Audio, Take};
use ripple_song::json::parse;
use ripple_ui::arrange::returns;
use ripple_ui::bridge::NullBridge;
use ripple_ui::record::tempolock::{LOCKED, LOCKED_SLOTS};
use ripple_ui::{tokens, Workspace};

fn harness_at(ws: Workspace, w: f32) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(w, 900.0))
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn cmd(ws: &mut Workspace, c: &str) {
    ws.apply(parse(c).unwrap()).expect(c);
}

fn bpm(ws: &Workspace) -> f64 {
    ws.mirror().bpm()
}

fn key(h: &mut Harness<'static, Workspace>, k: Key, m: Modifiers) {
    h.key_press_modifiers(m, k);
    h.run_steps(2);
}

// ---- The return and master heads ----

/// The text of the return and master heads' names as drawn ("Name" cells) and of their lanes
/// ("Chain" cells), with where each is.
fn cells(h: &Harness<'static, Workspace>, name: &'static str) -> Vec<(String, egui::Rect)> {
    h.query_all(By::new().role(Role::Cell).label(name))
        .filter_map(|n| {
            let r = n.rect();
            n.accesskit_node().value().map(|v| (v.to_string(), r))
        })
        .collect()
}

/// The names each return and the master show in the arrangement's heads, as the screen reader
/// reads them (what is drawn: a cut name ends in "…").
fn shown_names(h: &Harness<'static, Workspace>) -> Vec<(String, String)> {
    returns::rows_of(h.state().song())
        .into_iter()
        .map(|r| {
            let full = if r.letter.is_empty() {
                r.name.clone()
            } else {
                format!("{} {}", r.letter, r.name)
            };
            (full, r.chain)
        })
        .collect()
}

#[test]
fn return_and_master_names_read_in_full_at_the_default_head_width() {
    // 1280 px (a small laptop) up to 1920: the heads' column is the page's 208 px at each.
    for w in [1280.0, 1600.0, 1920.0] {
        let mut ws = Workspace::demo();
        // The page's own names (and one as long as a person might type, which still fits).
        cmd(
            &mut ws,
            r#"{"cmd":"setReturn","index":0,"changes":{"name":"Reverb"}}"#,
        );
        cmd(
            &mut ws,
            r#"{"cmd":"setReturn","index":1,"changes":{"name":"Long Delay"}}"#,
        );
        let h = harness_at(ws, w);
        let names = shown_names(&h);
        assert!(names.len() >= 3, "two returns and the master: {names:?}");
        for (full, _) in &names {
            let texts = cells(&h, "Name");
            assert!(
                texts.iter().any(|(t, _)| t == full),
                "{full:?} isn't shown whole at {w} px"
            );
            let cut: Vec<&String> = texts
                .iter()
                .map(|(t, _)| t)
                .filter(|t| t.ends_with('…') && full.starts_with(t.trim_end_matches('…')))
                .collect();
            assert!(cut.is_empty(), "{full:?} is cut at {w} px: {cut:?}");
        }
        // The value boxes are there, beside nothing they cut.
        assert!(h.query_all_by_label("Volume").count() >= names.len());
    }
}

#[test]
fn a_name_too_long_for_the_head_ends_in_an_ellipsis_not_under_the_buttons() {
    let mut ws = Workspace::demo();
    let long = "A very long return name that no head could ever hold";
    cmd(
        &mut ws,
        &format!(r#"{{"cmd":"setReturn","index":0,"changes":{{"name":"{long}"}}}}"#),
    );
    let h = harness_at(ws, 1600.0);
    let texts = cells(&h, "Name");
    assert!(!texts.iter().any(|(t, _)| t == &format!("A {long}")));
    let (_, cut) = texts
        .iter()
        .find(|(t, _)| t.starts_with("A A very") && t.ends_with('…'))
        .unwrap_or_else(|| panic!("the name, cut: {texts:?}"));
    let cut = *cut;
    // It ends before mute (the first of the row's buttons).
    let mute = h
        .query_all_by_label("Mute")
        .map(|n| n.rect())
        .filter(|r| (r.center().y - cut.center().y).abs() < 4.0)
        .min_by(|a, b| a.min.x.total_cmp(&b.min.x))
        .expect("the return's mute on the name's line");
    assert!(cut.max.x <= mute.min.x, "{cut:?} {mute:?}");
}

#[test]
fn return_and_master_lanes_name_their_chains_as_the_page_does() {
    let mut ws = Workspace::demo();
    // Return B's devices taken out.
    let lane = ripple_ui::automation::RETURN_LANE + 1;
    let ids: Vec<String> = ripple_song::devices::song_returns(ws.song()).unwrap()[1]
        .owner
        .devices
        .iter()
        .filter_map(|d| {
            d.get("id")
                .and_then(ripple_song::Value::as_str)
                .map(String::from)
        })
        .collect();
    for id in ids {
        cmd(
            &mut ws,
            &format!(r#"{{"cmd":"deleteDevice","lane":{lane},"id":"{id}"}}"#),
        );
    }
    let h = harness_at(ws, 1600.0);
    let rows = returns::rows_of(h.state().song());
    let chains: Vec<&str> = rows.iter().map(|r| r.chain.as_str()).collect();
    assert_ne!(chains[0], "No devices", "{chains:?}");
    assert_eq!(chains[1], "No devices");
    // The master's chain: an EQ, a glue compressor and a limiter to start with (masterOf).
    let master = chains.last().unwrap();
    assert!(master.contains(" › "), "{master:?}");
    let texts = cells(&h, "Chain");
    for c in &chains {
        assert!(texts.iter().any(|(t, _)| t == c), "{c:?} isn't on its lane");
    }
}

#[test]
fn chain_text_is_mixer_js_with_plugins_by_name() {
    let devices = parse(
        r#"[{"kind":"eq","id":"eq"},{"kind":"plugin","slot":0},{"kind":"reverb","id":"reverb-2"}]"#,
    )
    .unwrap();
    let plugins = parse(r#"[{"slot":0,"name":"Valhalla"}]"#).unwrap();
    let text = returns::chain_text(devices.as_arr().unwrap(), plugins.as_arr().unwrap());
    assert!(text.contains("Valhalla"), "{text}");
    assert!(text.ends_with(" 2"), "{text}");
    assert_eq!(text.matches(" › ").count(), 2, "{text}");
    assert_eq!(returns::chain_text(&[], &[]), "No devices");
}

// ---- The tempo lock ----

/// The demo song on the null engine: track 0 an instrument track, track 1 an audio track.
fn rec_workspace() -> Workspace {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    cmd(
        &mut ws,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    ws
}

fn null<'a>(h: &'a mut Harness<'static, Workspace>) -> &'a mut NullBridge {
    h.state_mut()
        .bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .expect("the null engine")
}

fn set_tempo(h: &mut Harness<'static, Workspace>, bpm: f64) -> bool {
    h.state_mut()
        .apply(
            parse(&format!(
                r#"{{"cmd":"setTempo","changes":{{"bpm":{bpm}}}}}"#
            ))
            .unwrap(),
        )
        .is_ok()
}

#[test]
fn the_tempo_is_locked_while_audio_records_and_free_again_after() {
    let mut ws = rec_workspace();
    ws.view.selected = 1;
    let mut h = harness_at(ws, 1600.0);
    let was = bpm(h.state());
    // A tempo change before recording: one undo step to take back later.
    assert!(set_tempo(&mut h, was + 4.0));
    let before = was + 4.0;
    assert_eq!(bpm(h.state()), before);
    // R: the audio track records.
    key(&mut h, Key::R, Modifiers::NONE);
    assert!(h.state().record.rec.is_some());
    assert!(h.state_mut().tempo_locked());
    // A tempo change is refused, and the status says why.
    assert!(!set_tempo(&mut h, 90.0));
    assert_eq!(bpm(h.state()), before);
    assert_eq!(h.state().status(), LOCKED);
    // So is a tempo lane edit that would move the beats.
    assert!(h
        .state_mut()
        .apply(parse(r#"{"cmd":"addTempoPoint","b":8,"bpm":100}"#).unwrap())
        .is_err());
    assert_eq!(bpm(h.state()), before);
    // An edit that isn't the tempo's goes through.
    assert!(h
        .state_mut()
        .apply(parse(r#"{"cmd":"setTrack","lane":1,"changes":{"name":"Vox"}}"#).unwrap())
        .is_ok());
    // An undo of the tempo change waits (the rename is undone first, then the tempo's waits).
    key(&mut h, Key::Z, Modifiers::COMMAND);
    key(&mut h, Key::Z, Modifiers::COMMAND);
    assert_eq!(bpm(h.state()), before, "the undo waits");
    assert_eq!(h.state().status(), LOCKED);
    // A tempo from outside (Link, MIDI clock in) is held, and lands once recording stops.
    assert!(!h.state_mut().follow_tempo(133.0, "Tempo (Link)"));
    assert_eq!(bpm(h.state()), before);
    null(&mut h).takes.push(Take {
        lane: 1,
        start: 0,
        audio: Audio {
            left: vec![0.1; 4800],
            right: vec![0.1; 4800],
        },
    });
    key(&mut h, Key::F9, Modifiers::NONE);
    h.run_steps(2);
    assert!(h.state().record.rec.is_none());
    assert!(!h.state_mut().tempo_locked());
    assert_eq!(bpm(h.state()), 133.0, "the held tempo landed");
    assert!(set_tempo(&mut h, 95.0));
    assert_eq!(bpm(h.state()), 95.0);
}

#[test]
fn recording_midi_alone_the_tempo_may_change() {
    let mut ws = rec_workspace();
    ws.view.selected = 0;
    let mut h = harness_at(ws, 1600.0);
    key(&mut h, Key::R, Modifiers::NONE);
    assert!(h.state().record.rec.is_some());
    assert!(h.state().view.arrange.armed.contains(&0));
    assert!(!h.state_mut().tempo_locked());
    assert!(set_tempo(&mut h, 101.0));
    assert_eq!(bpm(h.state()), 101.0);
    key(&mut h, Key::F9, Modifiers::NONE);
}

#[test]
fn the_slots_message_is_the_pages() {
    assert!(LOCKED_SLOTS.contains("Session slots"));
    assert!(LOCKED.contains("recording audio"));
}
