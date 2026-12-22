//! Keeping work safe (N7a), driven as a person would (egui_kittest): the plug-in sandbox and
//! patch isolation settings, Restart for a crashed plug-in and the Stable mark, versions saved,
//! listed, restored and deleted, autosave and crash recovery (a session killed mid-edit, then
//! the next start), and the panic catch that keeps the song before the app closes.

use egui::PointerButton;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_bridge::{PluginClass, PluginStatus};
use ripple_song::json::parse;
use ripple_ui::bridge::{NullBridge, SimPlugins};
use ripple_ui::safety::{self, store};
use ripple_ui::{tokens, Workspace};
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "ripple-ui-n7a-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn sim_bridge() -> NullBridge {
    let mut b = NullBridge::default();
    b.plugins = Some(SimPlugins {
        installed: vec![PluginClass {
            path: "C:/VST3/Verb.vst3".into(),
            cid: "AB".into(),
            name: "Sim Verb".into(),
            vendor: "Sim".into(),
            categories: "Fx|Reverb".into(),
            instrument: false,
            error: None,
        }],
        status: PluginStatus {
            sandboxed: true,
            editor: true,
            ..Default::default()
        },
        ..Default::default()
    });
    b
}

fn sim(ws: &Workspace) -> &SimPlugins {
    ws.bridge()
        .as_any()
        .downcast_ref::<NullBridge>()
        .unwrap()
        .plugins
        .as_ref()
        .unwrap()
}

fn sim_mut(ws: &mut Workspace) -> &mut SimPlugins {
    ws.bridge_mut()
        .as_any_mut()
        .downcast_mut::<NullBridge>()
        .unwrap()
        .plugins
        .as_mut()
        .unwrap()
}

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run_steps(3);
    h
}

/// The plug-in card of track `lane` alone, with this part's frame first (as the window has it).
fn card(ws: Workspace, lane: usize) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1900.0, 1000.0))
        .with_step_dt(0.05)
        .with_context_setup(tokens::apply)
        .build_ui_state(
            move |ui, ws: &mut Workspace| {
                ws.safety_frame();
                ws.plugins_card(ui, lane);
            },
            ws,
        );
    h.run();
    h
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    let p = h.get_by_label(label).rect().center();
    h.hover_at(p);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(2);
}

fn names(ws: &mut Workspace) -> Vec<String> {
    ws.tracks().iter().map(|t| t.name.clone()).collect()
}

/// An edit: the second track moved to the top.
fn edit(ws: &mut Workspace) {
    ws.apply(parse(r#"{"cmd":"moveTracks","lanes":[1],"to":0}"#).unwrap())
        .unwrap();
}

#[test]
fn settings_turn_sandboxes_stable_plug_ins_and_patch_isolation() {
    let mut h = harness(Workspace::demo_on(Box::new(sim_bridge())));
    // Sandboxes by default: sent once, nothing reloaded.
    assert_eq!(sim(h.state()).sandbox, Some(true));
    assert!(sim(h.state()).reloads.is_empty());
    h.get_by_label("Ripple Workspace: Settings").click();
    h.run_steps(3);
    click(&mut h, "Run plug-ins in sandboxes");
    assert_eq!(h.state().sandbox_mode(), "off");
    assert_eq!(sim(h.state()).sandbox, Some(false));
    // The song's plug-ins loaded again where they now run.
    assert_eq!(sim(h.state()).reloads, [None]);
    click(&mut h, "Stable plug-ins in the app");
    assert_eq!(h.state().sandbox_mode(), "stable");
    assert_eq!(sim(h.state()).sandbox, Some(true));
    assert_eq!(sim(h.state()).stable, Some(Vec::new()));
    click(&mut h, "Run plug-ins in sandboxes");
    assert_eq!(h.state().sandbox_mode(), "off");
    click(&mut h, "Run plug-ins in sandboxes");
    assert_eq!(h.state().sandbox_mode(), "all");
    assert_eq!(sim(h.state()).stable, None);
    // Patches.
    click(&mut h, "Isolate patches");
    assert_eq!(sim(h.state()).isolated, Some(true));
    assert!(h.state().status().contains("processes of their own"));
    click(&mut h, "Isolate patches");
    assert_eq!(sim(h.state()).isolated, Some(false));
    // Autosave's delay.
    click(&mut h, "Autosave every 10 s");
    assert_eq!(h.state().prefs.num(safety::EVERY), Some(10.0));
    // The same as commands.
    assert!(h.state().usable("plugin-sandbox"));
    h.state_mut().run("pd-isolate");
    assert_eq!(sim(h.state()).isolated, Some(true));
}

#[test]
fn a_crashed_plug_in_restarts_and_a_stable_one_is_marked() {
    let ws = Workspace::demo_on(Box::new(sim_bridge()));
    let mut h = card(ws, 1);
    click(&mut h, "Add plug-in to slot 1");
    click(&mut h, "Choose Sim Verb");
    assert!(h.query_by_label("Restart Sim Verb").is_none());
    // It crashed: the engine bypassed it.
    sim_mut(h.state_mut()).status.crashed = true;
    h.run_steps(2);
    assert!(
        h.query_by_label_contains("crash").is_some()
            || h.query_by_label("Restart Sim Verb").is_some()
    );
    click(&mut h, "Restart Sim Verb");
    assert_eq!(sim(h.state()).reloads.last(), Some(&Some((1, 0))));
    assert!(!sim(h.state()).status.crashed);
    assert!(h.query_by_label("Restart Sim Verb").is_none());
    // Stable marks show only with "stable plug-ins in the app" on.
    assert!(h.query_by_label("Sim Verb stable").is_none());
    h.state_mut().run("plugin-stable-in-app");
    h.run_steps(2);
    click(&mut h, "Sim Verb stable");
    // By its path when the song has no class id (as the engine side reads it).
    let id = "C:/VST3/Verb.vst3".to_string();
    assert_eq!(
        h.state().prefs.strings(safety::STABLE),
        std::slice::from_ref(&id)
    );
    assert_eq!(sim(h.state()).stable, Some(vec![id]));
    click(&mut h, "Sim Verb stable");
    assert!(h.state().prefs.strings(safety::STABLE).is_empty());
}

#[test]
fn versions_are_saved_listed_restored_and_deleted() {
    let dir = temp("versions");
    let mut ws = Workspace::demo();
    ws.shell.report_dir = Some(dir.clone());
    let mut h = harness(ws);
    let first = names(h.state_mut());
    h.state_mut().run("versions");
    h.run_steps(3);
    h.get_by_label("Versions");
    h.get_by_label("Version name").type_text("Before the move");
    h.run_steps(2);
    click(&mut h, "Save version");
    h.state_mut().settle_versions();
    h.run_steps(2);
    assert!(
        h.state().status().contains("Saved version"),
        "{}",
        h.state().status()
    );
    let folder = h.state().versions_folder();
    assert!(folder.starts_with(&dir));
    let files: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        files
            .iter()
            .any(|f| f.contains(" Before the move ") && f.ends_with(".version.json")),
        "{files:?}"
    );
    // The demo's recordings kept beside it, once.
    assert!(files.iter().any(|f| f.ends_with(".media")), "{files:?}");
    edit(h.state_mut());
    h.run_steps(2);
    assert_ne!(names(h.state_mut()), first);
    click(&mut h, "Restore Before the move");
    assert_eq!(names(h.state_mut()), first);
    // One undo step brings back what was there.
    h.state_mut().run("undo");
    h.run_steps(2);
    assert_ne!(names(h.state_mut()), first);
    // A second version, then the first deleted (asked first).
    h.state_mut().save_version("Second");
    h.state_mut().settle_versions();
    h.run_steps(2);
    assert_eq!(h.state().safety.versions.list.len(), 2);
    click(&mut h, "Delete Before the move");
    click(&mut h, "Delete Before the move for good");
    let list = &h.state().safety.versions.list;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Second");
    click(&mut h, "Close versions");
    assert!(!h.state().safety.versions.open);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_killed_mid_edit_comes_back_on_the_next_start() {
    let root = temp("recover");
    let edited = {
        let mut ws = Workspace::demo();
        ws.use_autosave(&root);
        let t0 = 1_000_000.0;
        ws.autosave_tick(t0);
        // Nothing to keep yet.
        assert!(!ws.safety.store.as_ref().unwrap().has_record);
        edit(&mut ws);
        ws.autosave_tick(t0);
        // Not before the delay (30 s by default).
        assert!(!ws.safety.store.as_ref().unwrap().has_record);
        ws.autosave_tick(t0 + 31_000.0);
        assert!(ws.safety.store.as_ref().unwrap().has_record);
        ws.settle_autosave();
        // While it runs, nobody else takes its copy.
        assert!(store::pending(&root, "another").is_empty());
        let n = names(&mut ws);
        // Killed: no save, no clean-up (the lock goes with the process).
        drop(ws);
        n
    };
    assert_eq!(store::pending(&root, "another").len(), 1);
    // The next start, opening nothing: brought back at once, unsaved.
    let mut ws = Workspace::demo();
    ws.use_autosave(&root);
    ws.start_recovery(false);
    assert_eq!(names(&mut ws), edited);
    assert!(ws.dirty());
    assert!(ws.status().contains("Recovered"), "{}", ws.status());
    ws.settle_autosave();
    // Its copy is this session's now (kept at once), the old one gone.
    let left: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().collect();
    assert_eq!(left.len(), 1, "{left:?}");
    // Saved: the copy goes.
    ws.mark_saved();
    ws.autosave_tick(2_000_000.0);
    assert!(!ws.safety.store.as_ref().unwrap().has_record);
    drop(ws);
    assert!(store::pending(&root, "another").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn opening_a_song_offers_the_recovery_instead() {
    let root = temp("offer");
    {
        let mut ws = Workspace::demo();
        ws.use_autosave(&root);
        edit(&mut ws);
        ws.autosave_now(5_000.0);
        ws.settle_autosave();
    }
    let mut ws = Workspace::demo();
    let before = names(&mut ws);
    ws.use_autosave(&root);
    ws.start_recovery(true);
    assert!(ws.safety.offer.is_some());
    let mut h = harness(ws);
    h.get_by_label("Recover unsaved changes");
    // Later: asked again next start.
    click(&mut h, "Later");
    assert!(h.state().safety.offer.is_none());
    assert_eq!(names(h.state_mut()), before);
    assert_eq!(store::pending(&root, "another").len(), 1);
    h.state_mut().start_recovery(true);
    h.run_steps(3);
    click(&mut h, "Recover");
    assert_ne!(names(h.state_mut()), before);
    assert!(h.state().dirty());
    // Discarded: gone for good.
    drop(h);
    let mut ws = Workspace::demo();
    ws.use_autosave(&root);
    ws.start_recovery(true);
    let mut h = harness(ws);
    click(&mut h, "Discard");
    drop(h);
    assert!(store::pending(&root, "another").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_panic_keeps_the_song_before_the_app_closes() {
    let root = temp("panic");
    let mut ws = Workspace::demo();
    ws.use_autosave(&root);
    edit(&mut ws);
    let edited = names(&mut ws);
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = safety::catch(&mut ws, |_| -> () { panic!("a bug in a view") });
    std::panic::set_hook(prev);
    let e = r.unwrap_err();
    assert!(e.contains("a bug in a view"), "{e}");
    drop(ws);
    let p = store::pending(&root, "another");
    assert_eq!(p.len(), 1);
    assert!(p[0].crashed);
    let mut ws = Workspace::demo();
    ws.use_autosave(&root);
    ws.start_recovery(false);
    assert_eq!(names(&mut ws), edited);
    assert!(ws.status().contains("as the app closed"), "{}", ws.status());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn changes_left_deliberately_are_not_recovered() {
    let root = temp("left");
    let mut ws = Workspace::demo();
    ws.use_autosave(&root);
    edit(&mut ws);
    ws.autosave_now(1.0);
    ws.settle_autosave();
    // Don't save (closing, or opening another song).
    ws.forget_autosave();
    drop(ws);
    assert!(store::pending(&root, "another").is_empty());
    let _ = std::fs::remove_dir_all(&root);
}
