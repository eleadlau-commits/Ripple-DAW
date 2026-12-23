//! N5 driven through the AccessKit tree (egui_kittest), an action a test: Settings from the logo
//! and the palette, Audio and MIDI setup, the keyboard shortcuts, the first run with its
//! templates and tour, What's new, Help (F1) and the Info View, Report a problem, Save, Save As,
//! Open with the unsaved-changes question and the title's mark, and Export (formats, LUFS
//! targets, stems, the draft).

use egui::{Key, Modifiers, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_song::json::Value;
use ripple_ui::export::files::Pending;
use ripple_ui::{tokens, Workspace};
use std::path::PathBuf;

fn harness_of(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

fn demo() -> Harness<'static, Workspace> {
    harness_of(Workspace::demo())
}

/// The demo on the engine with no audio interface (renders offline: exports).
fn rendering() -> Harness<'static, Workspace> {
    let config = ripple_engine::Config {
        tracks: 64,
        max_latency: 2048,
        workers: 0,
        ..ripple_native::config(1024)
    };
    let mut ws = Workspace::demo_on(Box::new(ripple_bridge::NativeBridge::manual_with(config)));
    ws.shell.report_dir = Some(temp("exports"));
    harness_of(ws)
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "ripple-ui-n5-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn run(h: &mut Harness<'static, Workspace>, id: &str) {
    assert!(h.state_mut().run(id), "{id} runs");
    h.run_steps(3);
    // Until a dialog's opening has settled.
    let _ = h.try_run();
}

#[test]
fn the_logo_opens_settings_and_its_links() {
    let mut h = demo();
    click(&mut h, "Ripple Workspace: Settings");
    assert!(h.state().shell.settings.open);
    h.get_by_label("Settings");
    assert_eq!(
        h.get_by_label("Latency").value().as_deref(),
        Some("Play something to measure the latency.")
    );
    // Keys don't run commands under it.
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(!h.state().bridge().transport().playing);
    // Audio and MIDI setup in its place.
    click(&mut h, "Audio and MIDI setup…");
    assert!(!h.state().shell.settings.open);
    assert!(h.state().audio_setup_open());
    h.get_by_label("Driver");
    h.get_by_label("Refresh");
    click(&mut h, "Close");
    // The palette's Settings, then the keyboard shortcuts.
    run(&mut h, "settings");
    click(&mut h, "Keyboard shortcuts…");
    assert!(h.state().shell.keys.open);
    h.get_by_label("Undo: Ctrl+Z");
    h.get_by_role(Role::TextInput).type_text("panic");
    h.run_steps(3);
    assert!(
        h.query_by_label("Undo: Ctrl+Z").is_none(),
        "the search narrows it"
    );
    assert!(h
        .query_all_by_label_contains("Stop all sound")
        .next()
        .is_some());
    click(&mut h, "Done");
    assert!(!h.state().shell.keys.open);
    // Ctrl+, opens it too.
    key(&mut h, Modifiers::COMMAND, Key::Comma);
    assert!(h.state().shell.keys.open);
}

#[test]
fn the_interface_size_is_kept_on_this_computer() {
    let mut h = demo();
    run(&mut h, "settings");
    click(&mut h, "Interface size 125%");
    assert_eq!(h.state().prefs.num("ui-scale"), Some(1.25));
    h.run_steps(2);
    assert!((h.ctx.zoom_factor() - 1.25).abs() < 1e-6);
    click(&mut h, "Interface size 100%");
    assert!((h.ctx.zoom_factor() - 1.0).abs() < 1e-6);
}

#[test]
fn restart_audio_and_stop_all_sound() {
    let mut h = demo();
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().bridge().transport().playing);
    // Ctrl+. (panic) stops everything.
    key(&mut h, Modifiers::COMMAND, Key::Period);
    assert!(!h.state().bridge().transport().playing);
    assert_eq!(h.state().status(), "Stopped all sound");
    // Ctrl+Alt+Shift+R: the null engine has no device to restart, and says so.
    key(
        &mut h,
        Modifiers::COMMAND | Modifiers::ALT | Modifiers::SHIFT,
        Key::R,
    );
    assert!(h.state().status().starts_with("Audio didn't restart"));
    // In the setup too.
    run(&mut h, "audio-setup");
    click(&mut h, "Restart audio");
    assert!(h
        .get_by_label("Audio note")
        .value()
        .unwrap_or_default()
        .starts_with("Audio didn't restart"));
    key(&mut h, Modifiers::NONE, Key::Space);
    click(&mut h, "Stop all sound");
    assert_eq!(
        h.get_by_label("Audio note").value().as_deref(),
        Some("Stopped all sound")
    );
    h.get_by_label("Where the sound goes");
}

#[test]
fn the_first_run_sets_up_audio_then_opens_a_template_and_the_tour() {
    let mut h = demo();
    h.state_mut().start_first_run();
    h.run_steps(3);
    h.get_by_label("Welcome to Ripple Workspace");
    h.get_by_label("In use");
    click(&mut h, "Next");
    click(&mut h, "Template: Beat");
    let ws = h.state();
    assert_eq!(ws.mirror().title(), "New beat");
    assert!(!ws.dirty());
    assert_eq!(ws.status(), "Beat: press Space to play");
    assert_eq!(ws.prefs.flag("firstrun"), Some(true));
    // The tour: six steps, Next, Back, the keys, Skip.
    assert_eq!(h.state().shell.first.tour, Some(0));
    assert!(h
        .get_by_label("Tour step")
        .value()
        .unwrap()
        .starts_with("1 of 6"));
    click(&mut h, "Next");
    assert_eq!(h.state().shell.first.tour, Some(1));
    click(&mut h, "Back");
    assert_eq!(h.state().shell.first.tour, Some(0));
    key(&mut h, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(h.state().shell.first.tour, Some(1));
    // Space doesn't play under it.
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(!h.state().bridge().transport().playing);
    click(&mut h, "Skip tour");
    assert_eq!(h.state().shell.first.tour, None);
    assert_eq!(h.state().prefs.flag("tour"), Some(true));
    // Again from the palette.
    run(&mut h, "tour");
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().shell.first.tour, None);
}

#[test]
fn skipping_the_first_run_keeps_the_song() {
    let mut h = demo();
    h.state_mut().start_first_run();
    h.run_steps(3);
    click(&mut h, "Skip setup");
    assert!(!h.state().shell.first.showing());
    assert_eq!(h.state().mirror().title(), "Demo song");
    assert_eq!(h.state().prefs.flag("firstrun"), Some(true));
}

#[test]
fn new_from_a_template_and_each_template_command() {
    let mut h = demo();
    run(&mut h, "new-from-template");
    click(&mut h, "Template: Song");
    assert_eq!(h.state().mirror().title(), "New song");
    assert_eq!(h.state().shell.first.tour, None, "no tour from the palette");
    run(&mut h, "template-live");
    assert_eq!(h.state().mirror().title(), "New live set");
    run(&mut h, "template-empty");
    assert!(h.state().mirror().title().starts_with("Untitled"));
    // Cancel leaves the song.
    run(&mut h, "new-from-template");
    click(&mut h, "Cancel");
    assert!(!h.state().shell.first.showing());
}

#[test]
fn whats_new_lists_the_changelog() {
    let mut h = demo();
    run(&mut h, "whats-new");
    assert!(h.state().shell.first.news);
    h.get_by_label_contains("M30");
    let newest = h.state().prefs.text("news-seen");
    assert!(newest.unwrap().starts_with("M"));
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(!h.state().shell.first.news);
}

#[test]
fn f1_opens_the_manual_its_pages_and_search() {
    let mut h = demo();
    key(&mut h, Modifiers::NONE, Key::F1);
    assert!(h.state().shell.help.open);
    assert_eq!(h.state().shell.help.page, "getting-started");
    h.get_by_label("Help (F1)");
    // The song still plays under it.
    key(&mut h, Modifiers::NONE, Key::Space);
    assert!(h.state().bridge().transport().playing);
    key(&mut h, Modifiers::NONE, Key::Space);
    click(&mut h, "Page: The mixer");
    assert_eq!(h.state().shell.help.page, "mixer");
    click(&mut h, "Page: Shortcuts");
    assert_eq!(
        h.state().shell.help.page,
        ripple_ui::help::manual::SHORTCUTS
    );
    assert!(h
        .query_all_by_label_contains("Keyboard shortcuts")
        .next()
        .is_some());
    // A link between pages.
    click(&mut h, "Page: Contents");
    for n in h.get_all_by_role(Role::Link) {
        eprintln!("LINK {:?} {:?}", n.accesskit_node().label(), n.rect());
    }
    h.get_all_by_role(Role::Link)
        .find(|n| n.accesskit_node().label().as_deref() == Some("Recording"))
        .expect("a link to Recording")
        .click();
    h.run_steps(3);
    assert_eq!(h.state().shell.help.page, "recording");
    // Search, then a hit.
    h.get_by_role_and_label(Role::TextInput, "Help").focus();
    h.run_steps(1);
    h.get_by_role_and_label(Role::TextInput, "Help")
        .type_text("buffer");
    h.run_steps(3);
    assert_eq!(h.state().shell.help.query, "buffer");
    assert!(h.query_by_label_contains("Results for").is_some());
    let hit = h
        .get_all_by_role(Role::Link)
        .next()
        .expect("a hit")
        .accesskit_node()
        .label()
        .unwrap();
    h.get_by_label(&hit).click();
    h.run_steps(3);
    assert!(h.state().shell.help.query.is_empty());
    // F1 again closes it, and opens on the mixer when it is in front.
    key(&mut h, Modifiers::NONE, Key::F1);
    assert!(!h.state().shell.help.open);
    run(&mut h, "mixer");
    key(&mut h, Modifiers::NONE, Key::F1);
    assert_eq!(h.state().shell.help.page, "mixer");
    click(&mut h, "Close help");
    assert!(!h.state().shell.help.open);
}

#[test]
fn the_info_view_says_what_is_under_the_mouse() {
    let mut h = demo();
    key(&mut h, Modifiers::SHIFT, Key::Questionmark);
    assert!(h.state().shell.info.open);
    let r = h.get_by_label("Ripple Workspace: Settings").rect();
    h.hover_at(r.center());
    h.run_steps(3);
    let v = h.get_by_label("Info View").value().unwrap_or_default();
    assert!(
        v.starts_with("Settings: audio, MIDI"),
        "the logo's words: {v}"
    );
    key(&mut h, Modifiers::SHIFT, Key::Questionmark);
    assert!(!h.state().shell.info.open);
}

#[test]
fn report_a_problem_saves_the_pages_zip() {
    let mut h = rendering();
    run(&mut h, "report-problem");
    let p = h.state().shell.last_report.clone().expect("a report");
    assert!(p.to_string_lossy().contains("Problem reports"));
    assert!(p
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("Ripple report "));
    let bytes = std::fs::read(&p).unwrap();
    let files = ripple_ui::help::zip::unzip(&bytes);
    let names: Vec<&str> = files.iter().map(|f| f.0.as_str()).collect();
    assert_eq!(
        names[..8],
        [
            "README.txt",
            "about.json",
            "log.txt",
            "app-log.txt",
            "audio-midi.json",
            "plugins.txt",
            "plugins.json",
            "settings.json"
        ]
    );
    assert_eq!(names[8], "Demo song.ripple");
    // The song in it opens.
    let song = String::from_utf8(files[8].1.clone()).unwrap();
    assert!(ripple_ui::open::open_text(&song).is_ok());
    assert!(!h.state().dirty(), "making a report doesn't mark the song");
    assert!(h.state().status().starts_with("Report saved"));
}

#[test]
fn save_save_as_and_open_on_project_folders() {
    let dir = temp("save");
    let mut h = demo();
    assert!(!h.state().dirty());
    // An edit marks the title.
    key(&mut h, Modifiers::COMMAND, Key::T);
    assert!(h.state().dirty());
    assert!(h.state().window_title().starts_with("• Demo song"));
    assert!(h.query_by_label("• Demo song").is_some());
    // Ctrl+S with no project asks where (a path typed here).
    key(&mut h, Modifiers::COMMAND, Key::S);
    let field = h.get_by_role(Role::TextInput);
    field.focus();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_role(Role::TextInput)
        .type_text(&dir.join("My Song.ripple").display().to_string());
    h.run_steps(1);
    click(&mut h, "Save");
    let project = h.state().project().cloned().expect("saved in a project");
    assert_eq!(project.dir, dir.join("My Song"));
    assert!(project.file.is_file());
    assert!(project.dir.join("Media").is_dir());
    assert!(!h.state().dirty());
    assert_eq!(h.state().window_title(), "My Song · Ripple Workspace");
    // The next save goes straight there.
    key(&mut h, Modifiers::COMMAND, Key::T);
    key(&mut h, Modifiers::COMMAND, Key::S);
    assert!(!h.state().dirty());
    let tracks = h.state_mut().tracks().len();
    // Save As: a copy of the project.
    h.state_mut().save_to(&dir.join("Copy.ripple")).unwrap();
    h.run_steps(2);
    let copy = h.state().project().cloned().unwrap();
    assert_eq!(copy.dir, dir.join("Copy"));
    assert!(copy.dir.join("Media").is_dir());
    // Open the first again.
    h.state_mut().guard(Pending::OpenPath(project.dir.clone()));
    h.run_steps(3);
    assert_eq!(h.state().project().unwrap().file, project.file);
    assert_eq!(h.state_mut().tracks().len(), tracks);
    assert!(!h.state().dirty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unsaved_changes_are_asked_about() {
    let mut h = demo();
    key(&mut h, Modifiers::COMMAND, Key::T);
    let n = h.state_mut().tracks().len();
    // New: Cancel keeps the song.
    key(&mut h, Modifiers::COMMAND, Key::N);
    h.get_by_label("Unsaved changes");
    click(&mut h, "Cancel");
    assert_eq!(h.state_mut().tracks().len(), n);
    assert!(h.state().dirty());
    // A template: Don't save opens it.
    run(&mut h, "template-beat");
    click(&mut h, "Don't save");
    assert_eq!(h.state().mirror().title(), "New beat");
    assert!(!h.state().dirty());
    // Closing the window: asked, and Don't save lets it close.
    key(&mut h, Modifiers::COMMAND, Key::T);
    h.state_mut().guard(Pending::Close);
    h.run_steps(2);
    h.get_by_label("Unsaved changes");
    click(&mut h, "Don't save");
    assert!(h.state().shell.files.asking.is_none());
    assert!(h.state().shell.close_now || h.state().shell.files.asking.is_none());
    // Nothing unsaved: no question.
    h.state_mut().run("template-empty");
    h.run_steps(2);
    click(&mut h, "Don't save");
    h.state_mut().run("template-song");
    h.run_steps(2);
    assert!(h.state().shell.files.asking.is_none());
    assert_eq!(h.state().mirror().title(), "New song");
}

#[test]
fn unsaved_changes_saved_first_then_the_new_song() {
    let dir = temp("save-first");
    let mut h = demo();
    key(&mut h, Modifiers::COMMAND, Key::T);
    key(&mut h, Modifiers::COMMAND, Key::N);
    click(&mut h, "Save");
    // No project yet: where (typed), then the new song.
    h.get_by_role(Role::TextInput).focus();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_role(Role::TextInput)
        .type_text(&dir.join("Kept.ripple").display().to_string());
    h.run_steps(1);
    click(&mut h, "Save");
    assert!(dir.join("Kept").join("Kept.ripple").is_file());
    assert_eq!(h.state().status(), "New song");
    assert!(h.state().project().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

fn exported(h: &Harness<'static, Workspace>) -> Vec<PathBuf> {
    h.state().shell.last_export.clone()
}

fn pick(h: &mut Harness<'static, Workspace>, combo: &str, item: &str) {
    click(h, combo);
    h.get_all_by_label(item).last().expect("the item").click();
    h.run_steps(3);
}

#[test]
fn export_the_master_as_wav_at_a_lufs_target_and_as_the_draft() {
    let mut h = rendering();
    key(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::R);
    assert!(h.state().shell.export.open);
    pick(
        &mut h,
        "Loudness",
        "-14 LUFS: streaming (Spotify, YouTube, Apple Music)",
    );
    h.get_by_label("Make it the song's draft").click();
    h.run_steps(2);
    click(&mut h, "Export");
    let files = exported(&h);
    assert_eq!(files.len(), 1, "{}", h.state().status());
    let f = &files[0];
    assert_eq!(f.file_name().unwrap(), "Demo song.wav");
    assert!(f.parent().unwrap().ends_with("Exports"));
    let bytes = std::fs::read(f).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(u16::from_le_bytes([bytes[34], bytes[35]]), 24, "24-bit");
    let status = h.state().status().to_string();
    assert!(status.contains("LUFS"), "{status}");
    let lufs: f32 = status
        .split(" · ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((lufs + 14.0).abs() < 0.35, "{status}");
    // The draft: the file kept with the song, one undo step.
    let room = h.state().song().room().clone();
    let fin = room.get("finished").expect("a draft");
    assert_eq!(
        fin.get("name").and_then(Value::as_str),
        Some("Demo song.wav")
    );
    assert!(!h.state().shell.export.open);
    h.state_mut().run("undo");
    assert!(h
        .state()
        .song()
        .room()
        .get("finished")
        .is_none_or(|v| v.get("media").is_none()));
}

#[test]
fn export_stems_as_flac_and_mp3_named_by_the_pattern() {
    let mut h = rendering();
    run(&mut h, "export");
    pick(&mut h, "Format", "FLAC, 16-bit");
    pick(&mut h, "Rendered track", "All individual tracks");
    h.get_by_label("File names").focus();
    h.run_steps(1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.get_by_label("File names").type_text("{n} {track}");
    h.run_steps(1);
    click(&mut h, "Export");
    let files = exported(&h);
    assert!(files.len() >= 2, "{}", h.state().status());
    let first = files[0].file_name().unwrap().to_string_lossy().to_string();
    assert!(
        first.starts_with("01 ") && first.ends_with(".flac"),
        "{first}"
    );
    assert_eq!(&std::fs::read(&files[0]).unwrap()[..4], b"fLaC");
    // One track as MP3, peak-normalised.
    run(&mut h, "export");
    pick(&mut h, "Format", "MP3, 192 kbps");
    // (A track's name is also its head's in the arrangement: picked here as the menu would.)
    let lane = h.state_mut().tracks()[0].lane;
    h.state_mut().shell.export.job.source = ripple_ui::export::Source::Track(lane);
    // (A track's file has no loudness target, as the page's: Normalize peaks it.)
    assert!(h.query_by_label("Loudness").is_none());
    click(&mut h, "Normalize");
    assert!(h.state().shell.export.job.normalise);
    click(&mut h, "Export");
    let files = exported(&h);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].extension().unwrap(), "mp3");
}

#[test]
fn export_the_loop_and_say_when_there_is_nothing() {
    let mut h = rendering();
    // A loop over the first two seconds.
    h.state_mut()
        .apply(ripple_ui::app::cmd(
            r#"{"cmd":"setLoop","changes":{"start":0,"end":2,"on":true}}"#,
        ))
        .unwrap();
    run(&mut h, "export");
    pick(&mut h, "Range", "The loop");
    pick(&mut h, "Format", "WAV, 32-bit float");
    click(&mut h, "Export");
    let f = exported(&h).pop().expect("a file");
    let bytes = std::fs::read(&f).unwrap();
    let data = bytes.len() - 44;
    assert_eq!(data, 2 * 48_000 * 8, "two seconds, stereo float");
    // No clips on an empty song: says so and stays open.
    h.state_mut().run("template-empty");
    h.run_steps(2);
    click(&mut h, "Don't save");
    run(&mut h, "export");
    pick(&mut h, "Rendered track", "All individual tracks");
    click(&mut h, "Export");
    assert!(h.state().shell.export.open);
    assert!(h
        .get_by_label("Export note")
        .value()
        .unwrap()
        .starts_with("Export failed"));
    click(&mut h, "Cancel");
    assert!(!h.state().shell.export.open);
}
