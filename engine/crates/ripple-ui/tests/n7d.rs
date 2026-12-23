//! N7d, driven as a person would (egui_kittest): MIDI files imported (the palette's command,
//! a file's bytes) and exported (a clip, a track, the song) and read back; the Bin (its
//! recordings, a drag onto a track, Show or hide the Bin); the track toggles (EQ,
//! Compressor), Insert return track (reverb, delay; the arrangement's "+ Return track"),
//! Hide returns, the master chain (Ctrl+M); the transport bar at 1080p with 125% scaling
//! (1536 points wide) and narrower, and the logo that opens Settings.

use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::Value;
use ripple_ui::automation::{MASTER_LANE, RETURN_LANE};
use ripple_ui::bridge::NullBridge;
use ripple_ui::midifile::smf;
use ripple_ui::{tokens, Workspace};
#[allow(unused_imports)]
use NodeT as _;

fn harness_at(w: f32) -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo_on(Box::new(NullBridge::default()));
    ws.shell.report_dir = Some(temp("exports"));
    let mut h = Harness::builder()
        .with_size(egui::vec2(w, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(4);
    h
}

fn harness() -> Harness<'static, Workspace> {
    harness_at(1920.0)
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!(
        "ripple-n7d-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn palette(h: &mut Harness<'static, Workspace>, id: &str) {
    assert!(h.state_mut().run(id), "{id} runs");
    h.run_steps(2);
}

fn midi_clips(h: &Harness<'static, Workspace>) -> Vec<smf::Clip> {
    smf::Clip::all_of(h.state().song().room())
}

/// A two-part file at 100 bpm in 3/4 with a tempo change, written by the port of smf.js.
fn file_bytes() -> Vec<u8> {
    let tempo = smf::Tempo::of(Some(&ripple_ui::app::cmd(
        r#"{"bpm":100,"beats":3,"points":[{"b":12,"bpm":130}]}"#,
    )));
    smf::write_smf(
        "Groove",
        &tempo,
        &[
            smf::OutTrack {
                name: "Bass".into(),
                channel: 0,
                notes: vec![(40.0, 3.0, 1.0, 90.0)],
                cc: vec![("cc1".into(), vec![(3.0, 20.0)])],
            },
            smf::OutTrack {
                name: "Kit".into(),
                channel: 9,
                notes: vec![(36.0, 0.0, 0.5, 100.0)],
                cc: vec![],
            },
        ],
    )
}

#[test]
fn a_midi_file_imports_as_tracks_with_its_tempo_in_one_undo_step() {
    let mut h = harness();
    let tracks_before = h.state_mut().tracks().len();
    let tempo_before = h.state().song().room().get("tempo").map(|t| t.to_json());
    let r = h
        .state_mut()
        .import_midi_bytes(&file_bytes(), "groove.mid", 0)
        .expect("imports");
    h.run_steps(2);
    assert_eq!(r.tracks, 2);
    assert_eq!(r.notes, 2);
    assert!(r.tempo);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // The demo's tracks 1-3 have audio: the parts go on the first free ones.
    assert!(r.lanes.iter().all(|&l| l >= 3), "{:?}", r.lanes);
    let ws = h.state_mut();
    let rows = ws.tracks().to_vec();
    assert_eq!(rows[r.lanes[0]].name, "Bass");
    assert_eq!(rows[r.lanes[1]].name, "Kit");
    assert!(rows[r.lanes[0]].instrument && rows[r.lanes[1]].instrument);
    let tempo = ws.song().room().get("tempo").cloned().unwrap();
    assert_eq!(tempo.get("bpm").and_then(Value::as_f64), Some(100.0));
    assert_eq!(tempo.get("beats").and_then(Value::as_f64), Some(3.0));
    let clips = midi_clips(&h);
    let bass = clips.iter().find(|c| c.lane == r.lanes[0]).unwrap();
    assert_eq!(bass.notes[0].0, 40.0);
    assert_eq!(bass.cc[0].0, "cc1");
    // One undo takes it all back.
    h.state_mut().run("undo");
    h.run_steps(2);
    assert!(midi_clips(&h).is_empty());
    assert_eq!(h.state_mut().tracks().len(), tracks_before);
    let tempo = h.state().song().room().get("tempo").map(|t| t.to_json());
    assert_eq!(tempo, tempo_before);
    // Not a MIDI file: it says so.
    let e = h
        .state_mut()
        .import_midi_bytes(b"hello", "x.mid", 0)
        .unwrap_err();
    assert_eq!(e, "not a MIDI file");
    // Import from the palette: Windows' file window, else the hint to drop one.
    palette(&mut h, "import-midi");
    if !cfg!(windows) {
        assert!(h.state().status().contains("Drop a MIDI file"));
    }
}

#[test]
fn the_song_a_track_and_a_clip_export_as_midi_files_that_read_back() {
    let mut h = harness();
    let r = h
        .state_mut()
        .import_midi_bytes(&file_bytes(), "groove.mid", 0)
        .unwrap();
    h.run_steps(2);
    // The song: both parts on their beats, the tempo map with it.
    let (name, bytes) = h.state_mut().midi_file_of(&smf::What::Song).unwrap();
    assert_eq!(name, "Demo song.mid");
    let back = smf::smf_to_song(&smf::parse_smf(&bytes).unwrap(), "x");
    let names: Vec<(String, f64)> = back
        .tracks
        .iter()
        .map(|t| (t.name.clone(), t.notes[0].1))
        .collect();
    assert_eq!(names, [("Bass".to_string(), 3.0), ("Kit".to_string(), 0.0)]);
    let t = back.tempo.unwrap();
    assert_eq!(t.get("bpm").and_then(Value::as_f64), Some(100.0));
    assert_eq!(
        t.get("points").map(|p| p.to_json()),
        Some(r#"[{"b":12,"bpm":130}]"#.to_string())
    );
    // The Kit plays a Drum Rack? No: the synth (channel 0); a track's own MIDI only.
    h.state_mut().view.selected = r.lanes[0];
    palette(&mut h, "export-midi-track");
    let note = h.state().status().to_string();
    assert!(
        note.starts_with("Exported ") && note.ends_with("Demo song Bass.mid"),
        "{note}"
    );
    let path = std::path::PathBuf::from(note.trim_start_matches("Exported "));
    let back = smf::smf_to_song(
        &smf::parse_smf(&std::fs::read(&path).unwrap()).unwrap(),
        "x",
    );
    assert_eq!(back.tracks.len(), 1);
    // A clip: from its own start.
    let bass = midi_clips(&h)
        .into_iter()
        .find(|c| c.lane == r.lanes[0])
        .unwrap();
    h.state_mut().view.arrange.sel.only(&bass.id);
    palette(&mut h, "export-midi-clip");
    assert!(
        h.state().status().ends_with("Bass.mid"),
        "{}",
        h.state().status()
    );
    let (_, bytes) = h
        .state_mut()
        .midi_file_of(&smf::What::Clip(bass.id.clone()))
        .unwrap();
    let back = smf::smf_to_song(&smf::parse_smf(&bytes).unwrap(), "x");
    assert_eq!(back.tracks[0].notes[0].1, 0.0, "the bar's first beat");
    // Nothing selected, nothing on a track: says so.
    h.state_mut().view.arrange.sel.clear();
    palette(&mut h, "export-midi-clip");
    assert_eq!(h.state().status(), "Select a MIDI clip first");
    h.state_mut().view.selected = 0;
    palette(&mut h, "export-midi-track");
    assert_eq!(h.state().status(), "The selected track has no MIDI clips");
    // The song (its key, Ctrl+Alt+Shift+M, is the mixer window's in this build).
    palette(&mut h, "export-midi-song");
    assert!(
        h.state().status().ends_with("Demo song.mid"),
        "{}",
        h.state().status()
    );
}

#[test]
fn the_bin_lists_flowstate_recordings_and_a_drag_places_one() {
    let mut h = harness();
    // The demo has "Hook idea" with no place: the Bin shows it.
    assert!(h.state_mut().bin_shown());
    let item = h.get_by_label("Hook idea");
    assert_eq!(item.value().as_deref(), Some("0:02 \u{b7} 1 take"));
    let from = item.rect().center();
    // Dragged onto track 4 (empty) at the start.
    let lanes = h.state().view.arrange.lanes;
    let to = Pos2::new(lanes.min.x + 4.0, lanes.min.y + 3.5 * tokens::TRACK_H);
    h.drag_at(from);
    h.run_steps(1);
    for k in 1..=6 {
        h.hover_at(from + (to - from) * (k as f32 / 6.0));
        h.run_steps(1);
    }
    h.drop_at(to);
    h.run_steps(3);
    let idea = h
        .state()
        .song()
        .items()
        .iter()
        .find(|i| i.get("id").and_then(Value::as_str) == Some("i-m-idea"))
        .cloned()
        .unwrap();
    assert_eq!(idea.get("lane").and_then(Value::as_f64), Some(3.0));
    assert!(idea.get("at").and_then(Value::as_f64).is_some());
    assert!(
        h.query_by_label("Hook idea").is_none()
            || ripple_ui::recbin::bin_of(h.state().song()).is_empty()
    );
    // Empty now: the Bin goes by itself (the demo isn't a Flowstate file on disk).
    assert!(!h.state_mut().bin_shown());
    // Undo: back in the Bin.
    h.state_mut().run("undo");
    h.run_steps(2);
    assert_eq!(ripple_ui::recbin::bin_of(h.state().song()).len(), 1);
    // Show or hide the Bin overrides it.
    palette(&mut h, "show-bin");
    assert!(!h.state_mut().bin_shown());
    assert_eq!(h.state().status(), "The Bin is hidden");
    assert!(h.query_by_label("Hook idea").is_none());
    palette(&mut h, "show-bin");
    assert!(h.state_mut().bin_shown());
}

#[test]
fn eq_and_compressor_toggle_on_the_selected_track() {
    let mut h = harness();
    let on = |h: &Harness<'static, Workspace>, p: &str| h.state().fx_on(0, p);
    let (eq, comp) = (on(&h, "eq"), on(&h, "comp"));
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::E);
    h.run_steps(2);
    assert_eq!(
        h.state().status(),
        format!("EQ {}: Track 1", if eq { "off" } else { "on" })
    );
    assert_eq!(on(&h, "eq"), !eq);
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::C);
    h.run_steps(2);
    assert_eq!(on(&h, "comp"), !comp);
    h.state_mut().run("undo");
    h.run_steps(2);
    assert_eq!(on(&h, "comp"), comp);
    h.state_mut().run("undo");
    h.run_steps(2);
    assert_eq!(on(&h, "eq"), eq);
}

#[test]
fn returns_are_inserted_from_the_keys_the_palette_and_the_arrangement() {
    let mut h = harness();
    let n = h.state().returns_count();
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::ALT, Key::T);
    h.run_steps(2);
    assert_eq!(h.state().returns_count(), n + 1);
    // Its chain shows in the device panel.
    assert_eq!(h.state().view.arrange.row, Some(RETURN_LANE + n));
    let returns = ripple_song::devices::song_returns(h.state().song()).unwrap();
    assert_eq!(
        returns[n].fields.get("name").and_then(Value::as_str),
        Some("Reverb")
    );
    palette(&mut h, "add-return-delay");
    let returns = ripple_song::devices::song_returns(h.state().song()).unwrap();
    assert_eq!(
        returns[n + 1].fields.get("name").and_then(Value::as_str),
        Some("Delay")
    );
    // The arrangement's "+ Return track".
    h.get_by_label("Add return track").click();
    h.run_steps(3);
    assert_eq!(h.state().returns_count(), n + 3);
    // Hide returns: hidden, and shown again from the foot.
    h.get_by_label("Hide returns").click();
    h.run_steps(3);
    assert!(ripple_song::cmd::view::returns_hidden(
        h.state().song().room()
    ));
    h.get_by_label("Show return tracks").click();
    h.run_steps(3);
    assert!(!ripple_song::cmd::view::returns_hidden(
        h.state().song().room()
    ));
    // Eight at most.
    for _ in 0..8 {
        h.state_mut().run("add-return");
    }
    h.run_steps(2);
    assert_eq!(h.state().returns_count(), 8);
    assert_eq!(h.state().status(), "8 return tracks is the most");
}

#[test]
fn ctrl_m_shows_the_master_chain_and_again_the_tracks() {
    let mut h = harness();
    h.key_press_modifiers(Modifiers::COMMAND, Key::M);
    h.run_steps(2);
    assert!(h.state().master_shown());
    assert_eq!(h.state().view.arrange.row, Some(MASTER_LANE));
    assert!(h.state().devices.shown);
    h.key_press_modifiers(Modifiers::COMMAND, Key::M);
    h.run_steps(2);
    assert!(!h.state().master_shown());
}

/// The bar's controls that must stay on it, by their AccessKit names.
const ALWAYS: [&str; 8] = [
    "Show Browser",
    "Show Session",
    "Show Mixer",
    "Show Help",
    "Open a song",
    "Save the song",
    "Export audio",
    "Commands",
];

fn assert_bar_fits(h: &Harness<'static, Workspace>, w: f32) {
    let mut rects = Vec::new();
    for name in ALWAYS {
        let r = h.get_by_label(name).rect();
        assert!(
            r.min.x >= 0.0 && r.max.x <= w + 0.5,
            "{name} at {r:?} in {w}"
        );
        assert!(r.max.y <= tokens::BAR_H, "{name} on the bar");
        rects.push((name, r));
    }
    // Nothing overlaps.
    for (i, (a, ra)) in rects.iter().enumerate() {
        for (b, rb) in &rects[i + 1..] {
            assert!(
                !ra.shrink(0.5).intersects(rb.shrink(0.5)),
                "{a} overlaps {b}"
            );
        }
    }
    let title = h.get_by_label("Demo song").rect();
    let browser = h.get_by_label("Show Browser").rect();
    assert!(
        title.max.x <= browser.min.x + 0.5,
        "the title before the views"
    );
    let more = h.query_by_label("More controls").map(|n| n.rect());
    let help = h.get_by_label("Commands").rect();
    if let Some(m) = more {
        assert!(m.min.x >= help.max.x - 0.5 && m.max.x <= w + 0.5, "⋯ last");
    }
}

#[test]
fn at_1080p_with_125_percent_scaling_the_views_and_files_stay_on_the_bar() {
    // 1920 × 1080 at 125%: 1536 points.
    let mut h = harness_at(1536.0);
    h.run_steps(4);
    assert_bar_fits(&h, 1536.0);
    let fold = &h.state().transport.fold;
    // Little gives way: the logo to its mark first, then the least used.
    assert!(!fold.shows("logo"), "{:?}", fold.hidden);
    assert!(
        fold.shows("meter") && fold.shows("undo") && fold.shows("cpu"),
        "{:?}",
        fold.hidden
    );
    // The logo still opens Settings.
    h.get_by_label("Ripple Workspace: Settings").click();
    h.run_steps(2);
    assert!(h.state().shell.settings.open);
}

#[test]
fn the_bar_fits_at_every_width_and_folds_in_order() {
    for w in [1280.0, 1366.0, 1440.0, 1536.0, 1600.0, 1920.0] {
        let h = harness_at(w);
        assert_bar_fits(&h, w);
        let fold = &h.state().transport.fold;
        // What is hidden is always the first of the order (those with a width).
        let order = &ripple_ui::transport::GIVE_WAY;
        for (i, id) in order.iter().enumerate() {
            if !fold.shows(id) {
                for x in &order[..i] {
                    assert!(
                        !fold.shows(x) || fold.width(x) == 0.0,
                        "{w}: {x} before {id}"
                    );
                }
            }
        }
        if w >= 1920.0 {
            assert!(fold.hidden.is_empty(), "{w}: {:?}", fold.hidden);
            h.get_by_label("Ripple Workspace: Settings");
        }
    }
}

#[test]
fn the_fold_plan_is_layout_js_plan() {
    use ripple_ui::transport::{plan, FoldItem};
    let it = |id, save, hidden| FoldItem {
        id,
        save,
        hidden,
        menu: id != "logo",
    };
    let items = [
        it("logo", 60.0, false),
        it("a", 40.0, false),
        it("b", 30.0, false),
    ];
    assert!(plan(&items, 900.0, 1000.0, 30.0).is_empty());
    // 50 short: the logo shrinks (no ⋯ needed).
    assert_eq!(plan(&items, 1050.0, 1000.0, 30.0), ["logo"]);
    // 70 short: the logo, then "a" (and room for ⋯).
    assert_eq!(plan(&items, 1070.0, 1000.0, 30.0), ["logo", "a"]);
    // 110 short: all three.
    assert_eq!(plan(&items, 1110.0, 1000.0, 30.0), ["logo", "a", "b"]);
    // Brought back when there is room again, the last to go first.
    let hidden = [
        it("logo", 60.0, true),
        it("a", 40.0, true),
        it("b", 30.0, false),
    ];
    assert_eq!(plan(&hidden, 930.0, 1000.0, 30.0), ["logo"]);
}
