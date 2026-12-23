//! N7d: the export and render gaps driven as a person would (egui_kittest) on the desktop's
//! offline engine (`NativeBridge`): stems tapped in one pass without the returns, the render
//! matrix (ranges × tracks, kept with the song), Normalize, Consolidate with audio clips, and
//! freezing a track that has Session clips (and one with only Session clips).

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::NativeBridge;
use ripple_song::json::parse;
use ripple_song::Value;
use ripple_ui::{tokens, Workspace};
use std::path::PathBuf;

fn engine() -> NativeBridge {
    NativeBridge::manual_with(ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    })
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "ripple-ui-n7d-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn rendering(name: &str) -> Harness<'static, Workspace> {
    let mut ws = Workspace::demo_on(Box::new(engine()));
    ws.shell.report_dir = Some(temp(name));
    harness_of(ws)
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn run(h: &mut Harness<'static, Workspace>, id: &str) {
    assert!(h.state_mut().run(id), "{id} runs");
    h.run_steps(3);
    let _ = h.try_run();
}

fn pick(h: &mut Harness<'static, Workspace>, combo: &str, item: &str) {
    click(h, combo);
    h.get_all_by_label(item).last().expect("the item").click();
    h.run_steps(3);
}

fn exported(h: &Harness<'static, Workspace>) -> Vec<PathBuf> {
    h.state().shell.last_export.clone()
}

fn cmd(h: &mut Harness<'static, Workspace>, c: &str) -> Value {
    let v = h.state_mut().apply(parse(c).unwrap()).unwrap();
    h.run_steps(2);
    v
}

/// A 32-bit float WAV's samples (interleaved stereo).
fn samples(path: &PathBuf) -> Vec<f32> {
    let b = std::fs::read(path).unwrap();
    b[44..]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn track(h: &Harness<'static, Workspace>, lane: usize) -> Value {
    h.state()
        .song()
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .and_then(|ts| {
            ts.iter()
                .rev()
                .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))
                .cloned()
        })
        .unwrap_or(Value::Null)
}

fn scene_ids(h: &Harness<'static, Workspace>) -> Vec<String> {
    let room = h
        .state()
        .song()
        .room()
        .as_obj()
        .cloned()
        .unwrap_or_default();
    match ripple_song::session::session_of(&room).get("scenes") {
        Some(Value::Arr(a)) => a
            .iter()
            .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn stems_are_tapped_in_one_pass_without_the_returns_and_named_once_each() {
    let mut h = rendering("stems");
    run(&mut h, "export");
    pick(&mut h, "Format", "WAV, 32-bit float");
    pick(&mut h, "Rendered track", "All individual tracks");
    // The returns' effects are left out unless asked for (the page's default).
    assert!(!h.state().shell.export.job.with_fx);
    h.get_by_label("Include return and master effects");
    click(&mut h, "Export");
    let files = exported(&h);
    assert!(files.len() >= 2, "{}", h.state().status());
    let mut names: Vec<String> = files
        .iter()
        .map(|f| f.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    let n = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), n, "each file named once: {names:?}");
    // Every stem is the song's length and something sounds in one of them.
    let lens: Vec<usize> = files.iter().map(|f| samples(f).len()).collect();
    assert!(lens.iter().all(|l| *l == lens[0]), "{lens:?}");
    assert!(files.iter().any(|f| peak(&samples(f)) > 1e-3));
    // With Normalize each stem peaks at -0.3 dB.
    run(&mut h, "export");
    pick(&mut h, "Rendered track", "All individual tracks");
    click(&mut h, "Normalize");
    click(&mut h, "Export");
    let target = 10f32.powf(-0.3 / 20.0);
    for f in exported(&h) {
        let p = peak(&samples(&f));
        assert!(p == 0.0 || (p - target).abs() < 0.01, "{f:?} peaks at {p}");
    }
}

#[test]
fn the_render_matrix_renders_ranges_by_tracks_and_is_kept_with_the_song() {
    let mut h = rendering("matrix");
    cmd(
        &mut h,
        r#"{"cmd":"setLoop","changes":{"start":0,"end":2,"on":true}}"#,
    );
    run(&mut h, "export");
    pick(&mut h, "Format", "WAV, 32-bit float");
    click(&mut h, "Render matrix");
    assert!(h.state().shell.export.job.matrix);
    // Song × Master ticked to start with; the loop and the first track besides.
    click(&mut h, "Ranges: Loop");
    let first = h.state_mut().tracks()[0].name.clone();
    click(&mut h, &format!("Tracks: {first}"));
    assert!(
        h.get_by_label("Render matrix count")
            .value()
            .unwrap_or_default()
            .starts_with("4 files"),
        "{:?}",
        h.get_by_label("Render matrix count").value()
    );
    click(&mut h, "Export");
    let files = exported(&h);
    assert_eq!(files.len(), 4, "{}", h.state().status());
    // The loop's files are two seconds long.
    let short = files
        .iter()
        .filter(|f| samples(f).len() == 2 * 48_000 * 2)
        .count();
    assert_eq!(short, 2, "{files:?}");
    // The matrix is kept with the song and opens as it was.
    let m = h
        .state()
        .song()
        .room()
        .get("renderMatrix")
        .cloned()
        .unwrap();
    assert_eq!(m.get("on"), Some(&Value::Bool(true)));
    let ranges = m.get("ranges").and_then(Value::as_arr).unwrap();
    assert!(ranges.iter().any(|r| r.as_str() == Some("loop")));
    run(&mut h, "export");
    assert!(h.state().shell.export.job.matrix);
    assert!(h.state().shell.export.job.ranges.contains(&"loop".into()));
}

#[test]
fn consolidate_renders_audio_clips_into_one_recording() {
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    // The kick duplicated: two audio clips on the first track.
    h.state_mut().view.selected = 0;
    h.state_mut().view.arrange.sel.clips = ["i-m-kick".to_string()].into_iter().collect();
    run(&mut h, "duplicate");
    let ix = ripple_ui::arrange::clips::Index::of(h.state().mirror().song());
    let kicks: Vec<String> = ix
        .all()
        .filter(|e| e.lane == 0)
        .map(|e| e.id.clone())
        .collect();
    assert_eq!(kicks.len(), 2);
    h.state_mut().view.arrange.sel.clips = kicks.iter().cloned().collect();
    run(&mut h, "consolidate");
    assert!(
        h.state()
            .status()
            .starts_with("Consolidated 2 clips into 1"),
        "{}",
        h.state().status()
    );
    let ix = ripple_ui::arrange::clips::Index::of(h.state().mirror().song());
    let now: Vec<_> = ix.all().filter(|e| e.lane == 0).collect();
    assert_eq!(now.len(), 1);
    assert!(!kicks.contains(&now[0].id), "a new recording");
    assert!(h.state().view.arrange.sel.clips.contains(&now[0].id));
    // One undo step back to the two clips.
    h.state_mut().run("undo");
    h.run_steps(2);
    let ix = ripple_ui::arrange::clips::Index::of(h.state().mirror().song());
    assert_eq!(ix.all().filter(|e| e.lane == 0).count(), 2);
}

fn with_slot(h: &mut Harness<'static, Workspace>) -> String {
    let ids = scene_ids(h);
    cmd(h, r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#);
    cmd(
        h,
        &format!(
            r#"{{"cmd":"setSlot","lane":0,"scene":"{}","slot":{{"kind":"midi","name":"Beat","loop":4,"notes":[{{"p":60,"t":0,"d":1,"v":100}},{{"p":64,"t":2,"d":1,"v":100}}]}}}}"#,
            ids[0]
        ),
    );
    ids[0].clone()
}

#[test]
fn a_track_with_session_clips_freezes_its_slots_too() {
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    let scene = with_slot(&mut h);
    h.state_mut().view.selected = 0;
    run(&mut h, "freeze");
    let f = track(&h, 0).get("frozen").cloned().unwrap_or(Value::Null);
    assert!(f.get("media").is_some(), "{}", h.state().status());
    let s = f.get("slots").and_then(|s| s.get(&scene)).cloned().unwrap();
    let media = s.get("media").and_then(Value::as_str).unwrap();
    assert!(h.state().song().files().get(media).is_some());
    // One loop (4 beats at the song's tempo) as it sounds looping, keyed to the slot's sound.
    let bpm = s.get("bpm").and_then(Value::as_f64).unwrap();
    let len = s.get("len").and_then(Value::as_f64).unwrap();
    assert!((len - 4.0 * 60.0 / bpm).abs() < 1e-3, "{len} at {bpm}");
    assert_eq!(
        s.get("key").and_then(Value::as_str).map(str::len),
        Some(16),
        "{s:?}"
    );
    // Undo takes the freeze back in one step.
    h.state_mut().run("undo");
    h.run_steps(2);
    assert!(track(&h, 0).get("frozen").is_none_or(Value::is_null));
}

#[test]
fn a_track_with_only_session_clips_freezes() {
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    let scene = with_slot(&mut h);
    cmd(&mut h, r#"{"cmd":"removeItem","id":"i-m-kick"}"#);
    h.state_mut().view.selected = 0;
    run(&mut h, "freeze");
    let f = track(&h, 0).get("frozen").cloned().unwrap_or(Value::Null);
    assert!(f.get("media").is_none(), "no arrangement to freeze: {f:?}");
    assert!(
        f.get("slots").and_then(|s| s.get(&scene)).is_some(),
        "{}",
        h.state().status()
    );
    assert!(h.state_mut().tracks()[0].frozen);
}

#[test]
fn a_long_import_with_a_beat_gets_warp_markers_on_its_bars() {
    use ripple_bridge::encode::{encode, Format};
    // 32 s of clicks at 120 bpm: a beat every half second, louder on each bar.
    let n = 32 * 48_000;
    let left: Vec<f32> = (0..n)
        .map(|i| {
            let k = i % 24_000;
            let bar = (i / 24_000) % 4 == 0;
            if k < 480 {
                let env = 1.0 - k as f32 / 480.0;
                env * if bar { 0.9 } else { 0.5 } * ((k as f32 * 0.3).sin())
            } else {
                0.0
            }
        })
        .collect();
    let a = ripple_bridge::Audio {
        right: left.clone(),
        left,
    };
    // 24-bit FLAC: more than 127 frames (their numbers coded in two bytes).
    let bytes = encode(&a, Format::Flac { bits: 24 }, false).unwrap();
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    let lane = h.state_mut().tracks()[0].lane;
    h.state_mut()
        .add_audio_bytes(&bytes, "Clicks.flac", lane, 0.0)
        .unwrap();
    h.run_steps(2);
    let item = h
        .state()
        .song()
        .items()
        .iter()
        .rev()
        .find(|i| i.get("text").and_then(Value::as_str) == Some("Clicks"))
        .cloned()
        .unwrap();
    let warp = item.get("warp").cloned().unwrap_or(Value::Null);
    let bpm = warp.get("bpm").and_then(Value::as_f64).unwrap_or(0.0);
    assert!((bpm - 120.0).abs() < 1.0, "{warp:?}");
    let ms = warp
        .get("markers")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    assert!(ms.len() >= 4, "a marker on each bar: {warp:?}");
    let b0 = ms[1].get("b").and_then(Value::as_f64).unwrap()
        - ms[0].get("b").and_then(Value::as_f64).unwrap();
    assert!((b0 - 4.0).abs() < 1e-9, "{ms:?}");
}

#[test]
fn save_clip_keeps_midi_and_audio_clips_in_user_clips_and_they_load_back() {
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    let dir = temp("clips");
    h.state_mut().browser.clips_dir = Some(dir.clone());
    h.state_mut().browser.set_open(true);
    h.run_steps(3);
    // Nothing selected: says so.
    h.state_mut().view.arrange.sel.clips.clear();
    run(&mut h, "save-clip");
    assert_eq!(h.state().status(), "Select a clip to save");
    // A MIDI clip: its notes and loop as a file, shown under User Clips.
    cmd(
        &mut h,
        r#"{"cmd":"addMidiClip","lane":1,"at":2,"len":2,"name":"Riff","notes":[{"t":0,"d":1,"p":60,"v":100}]}"#,
    );
    let midi = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .and_then(|a| a.first())
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    h.state_mut().view.arrange.sel.clips = [midi].into_iter().collect();
    run(&mut h, "save-clip");
    assert!(
        h.state().status().starts_with("Saved "),
        "{}",
        h.state().status()
    );
    let json: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    assert_eq!(json.len(), 1);
    let row = ripple_ui::browser::userclips::row_id(&json[0]);
    assert!(
        h.state().browser.node(&row).is_some(),
        "listed under User Clips"
    );
    // The kick: the part of the recording it plays, as a float WAV.
    h.state_mut().view.arrange.sel.clips = ["i-m-kick".to_string()].into_iter().collect();
    run(&mut h, "save-clip");
    let wav: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "wav"))
        .collect();
    assert_eq!(wav.len(), 1, "{}", h.state().status());
    let b = std::fs::read(&wav[0]).unwrap();
    assert_eq!(&b[..4], b"RIFF");
    assert!(b.len() > 44 + 48_000, "audio in it");
    // The MIDI one loads back onto a track as a new clip.
    let before = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map_or(0, |a| a.len());
    let lane = h.state_mut().tracks().len() - 1;
    h.state_mut().browser_load(
        &row,
        Some(ripple_ui::browser::Target::Track {
            lane,
            at: Some(0.0),
        }),
    );
    h.run_steps(2);
    let after = h
        .state()
        .song()
        .room()
        .get("midi")
        .and_then(Value::as_arr)
        .map_or(0, |a| a.len());
    assert_eq!(after, before + 1, "{}", h.state().status());
}

#[test]
fn save_preset_keeps_the_selected_tracks_instrument() {
    let mut h = harness_of(Workspace::demo_on(Box::new(engine())));
    let dir = temp("presets");
    h.state_mut().devices.presets_dir = Some(dir.clone());
    cmd(
        &mut h,
        r#"{"cmd":"setInstrument","lane":0,"kind":"analog"}"#,
    );
    h.state_mut().view.selected = 0;
    run(&mut h, "save-preset");
    assert!(
        h.state().status().starts_with("Saved "),
        "{}",
        h.state().status()
    );
    let list = ripple_ui::devices::presets::list(Some(&dir));
    assert_eq!(list.len(), 1);
    assert!(h.state().browser.open);
}

fn null<'a>(h: &'a Harness<'static, Workspace>) -> &'a ripple_ui::bridge::NullBridge {
    h.state()
        .bridge()
        .as_any()
        .downcast_ref::<ripple_ui::bridge::NullBridge>()
        .unwrap()
}

/// The beat loop heard: (frames the cue got).
fn hear_the_beat(h: &mut Harness<'static, Workspace>) -> usize {
    h.state_mut().browser.set_open(true);
    h.run_steps(2);
    h.state_mut().browser.show("smp-beat");
    h.state_mut().browser.has_keys = true;
    h.run_steps(2);
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(2);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(
        h.state()
            .browser
            .selected()
            .map(|n| n.id.to_string())
            .as_deref(),
        Some("smp-beat")
    );
    null(h).previews.last().cloned().flatten().unwrap().0
}

#[test]
fn sync_previews_a_loop_at_the_songs_tempo_on_the_next_beat() {
    let ws = Workspace::demo_on(Box::new(ripple_ui::bridge::NullBridge::default()));
    let mut h = harness_of(ws);
    cmd(&mut h, r#"{"cmd":"setTempo","changes":{"bpm":100}}"#);
    // Sync off: as it is.
    h.state_mut().browser.sync = false;
    let plain = hear_the_beat(&mut h);
    // Sync on (the default): 120 bpm brought to 100, its length 1.2 times (pitch kept).
    h.get_by_label("Sync").click();
    h.run_steps(2);
    assert!(h.state().browser.sync);
    let synced = hear_the_beat(&mut h);
    let ratio = synced as f64 / plain as f64;
    assert!((ratio - 1.2).abs() < 0.02, "{plain} → {synced}");
    // While the song plays it waits for the next beat (0.6 s a beat: the playhead at 0.1 s).
    {
        let b = h
            .state_mut()
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<ripple_ui::bridge::NullBridge>()
            .unwrap();
        b.transport.playing = true;
        b.transport.position = 0.1 * 48_000.0;
    }
    let n = null(&h).previews.len();
    h.state_mut().browser.show("smp-beat");
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(2);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    let waiting = null(&h).previews[n..]
        .iter()
        .filter(|p| p.is_some())
        .count();
    assert_eq!(waiting, 0, "not yet: {:?}", &null(&h).previews[n..]);
    {
        let b = h
            .state_mut()
            .bridge_mut()
            .as_any_mut()
            .downcast_mut::<ripple_ui::bridge::NullBridge>()
            .unwrap();
        b.transport.position = 0.6 * 48_000.0;
    }
    h.run_steps(2);
    assert!(
        null(&h).previews.last().cloned().flatten().is_some(),
        "on the beat"
    );
}

#[test]
fn show_similar_lists_the_nearest_sounds_and_the_type_filter_hears_them() {
    let ws = Workspace::demo_on(Box::new(ripple_ui::bridge::NullBridge::default()));
    let mut h = harness_of(ws);
    h.state_mut().browser.set_open(true);
    h.run_steps(2);
    h.state_mut().browser.show("smp-kick");
    h.run_steps(2);
    run(&mut h, "show-similar");
    assert!(
        h.state().status().contains("like Kick"),
        "{}",
        h.state().status()
    );
    let (name, rows) = h.state().browser.similar.clone().unwrap();
    assert_eq!(name, "Kick");
    assert_eq!(&*rows[0], "smp-kick");
    assert!(rows.len() >= 3, "{rows:?}");
    h.get_by_label("End Show Similar");
    // The Kick type: the kick is one.
    click(&mut h, "End Show Similar");
    assert!(h.state().browser.similar.is_none());
    click(&mut h, "Sound types");
    click(&mut h, "Sound kick");
    h.run_steps(2);
    let shown: Vec<String> = h
        .state()
        .browser
        .rows
        .iter()
        .map(|r| r.id.to_string())
        .collect();
    assert!(shown.contains(&"smp-kick".to_string()), "{shown:?}");
    assert!(!shown.contains(&"smp-hatClosed".to_string()), "{shown:?}");
}
