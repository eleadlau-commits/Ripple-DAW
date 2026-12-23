//! The native check-lite: the Workspace driven through its AccessKit tree (egui_kittest), as a
//! screen reader or a person at the keyboard would. The harness also fails any frame where a
//! control a person can act on has no accessible name.

use egui::accesskit::Toggled;
use egui::{Key, Modifiers, Role};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use ripple_ui::{tokens, Workspace};

fn harness(ws: Workspace) -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        // Tall enough for every head of the demo song above its returns (50 px rows since N7f,
        // as the page's).
        .with_size(egui::vec2(1400.0, 1160.0))
        // The clips' overviews are made on worker threads, each asking for a repaint when it
        // is done: on a slow runner the last can land after the first few frames.
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), ws);
    h.run();
    h
}

fn demo() -> Harness<'static, Workspace> {
    harness(Workspace::demo())
}

#[test]
fn opens_the_demo_song_and_lists_its_tracks() {
    let mut h = demo();
    assert!(h.query_by_label("Demo song").is_some(), "the song's title");
    let names: Vec<String> = h
        .state_mut()
        .tracks()
        .iter()
        .map(|r| r.name.clone())
        .collect();
    assert_eq!(names.len(), 8);
    for name in &names {
        assert!(
            h.query_by_label_contains(name).is_some(),
            "{name} is in the track list"
        );
    }
    // The transport, every control by name.
    for name in [
        "Play",
        "Stop",
        "Back to the start",
        "Undo",
        "Redo",
        "Commands",
        "Metronome",
        "Master level",
        "Playhead",
        "Audio setup",
    ] {
        h.get_by_label(name);
    }
    assert_eq!(h.get_by_label("Tempo").value().as_deref(), Some("120.00"));
}

#[test]
fn space_toggles_play_on_the_null_bridge() {
    let mut h = demo();
    assert!(!h.state().bridge().transport().playing);
    h.key_press(Key::Space);
    h.run_steps(3);
    let tr = h.state().bridge().transport();
    assert!(tr.playing);
    assert!(tr.position > 0.0, "the playhead moves while playing");
    assert_eq!(
        h.get_by_label("Play").accesskit_node().toggled(),
        Some(Toggled::True)
    );
    h.key_press(Key::Space);
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing);
    // The buttons do the same.
    h.get_by_label("Play").click();
    h.run_steps(2);
    assert!(h.state().bridge().transport().playing);
    h.get_by_label("Stop").click();
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing);
    h.get_by_label("Back to the start").click();
    h.run_steps(2);
    assert_eq!(h.state().bridge().transport().position, 0.0);
}

#[test]
fn ctrl_z_undoes_a_command_and_ctrl_shift_z_redoes_it() {
    let mut h = demo();
    let n = h.state_mut().tracks().len();
    // Ctrl+T: Insert an audio track after the selected one, through ripple-song.
    h.key_press_modifiers(Modifiers::COMMAND, Key::T);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n + 1);
    assert_eq!(h.get_all_by_role(Role::ListItem).count(), n + 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n);
    assert_eq!(h.get_all_by_role(Role::ListItem).count(), n);
    assert_eq!(h.state().status(), "Undid Insert audio track");
    h.key_press_modifiers(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n + 1);
    // The mirror stays the song's.
    let ws = h.state();
    assert_eq!(ws.mirror().song().room(), ws.song().room());
}

#[test]
fn groups_fold_and_hide_their_tracks() {
    let mut h = demo();
    // Select the second track, group it (Ctrl+G), fold the group (Alt+Enter).
    // On its name (its knobs and switches are under it).
    let r = h.get_by_label_contains("Track 2").rect();
    let p = egui::pos2(r.left() + 60.0, r.top() + 12.0);
    h.hover_at(p);
    h.run_steps(1);
    h.drag_at(p);
    h.run_steps(1);
    h.drop_at(p);
    h.run_steps(2);
    assert_eq!(h.state().view.selected, 1);
    h.key_press_modifiers(Modifiers::COMMAND, Key::G);
    h.run_steps(2);
    assert!(h.query_by_label_contains(", group").is_some());
    h.key_press_modifiers(Modifiers::ALT, Key::Enter);
    h.run_steps(2);
    assert!(h.query_by_label_contains("group, folded").is_some());
    assert!(
        h.query_by_label_contains("Track 2").is_none(),
        "a folded group hides its tracks"
    );
    // Mute it (M): its row says so.
    h.key_press(Key::M);
    h.run_steps(2);
    assert!(h.query_by_label_contains("folded, muted").is_some());
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(2);
    assert!(h.query_by_label_contains("Track 2").is_some());
}

#[test]
fn arrows_move_the_selection() {
    let mut h = demo();
    h.key_press(Key::ArrowDown);
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().view.selected, 2);
    assert_eq!(
        h.get_by_label_contains("Track 3")
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    h.key_press(Key::ArrowUp);
    h.run_steps(2);
    assert_eq!(h.state().view.selected, 1);
}

/// The palette's search field (the only text field while it is open).
fn search(h: &Harness<'static, Workspace>, text: &str) {
    let field = h.get_by_role(Role::TextInput);
    field.focus();
    field.type_text(text);
}

#[test]
fn the_palette_finds_and_runs_a_command() {
    let mut h = demo();
    let n = h.state_mut().tracks().len();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    assert!(h.state().palette_open());
    search(&h, "insert audio");
    h.run_steps(2);
    let hit = h.get_by_label("Insert an audio track (after the selected one)");
    assert_eq!(
        hit.accesskit_node().is_selected(),
        Some(true),
        "the first hit"
    );
    // Enter runs it and closes the palette.
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert!(!h.state().palette_open());
    assert_eq!(h.state_mut().tracks().len(), n + 1);
    // Escape closes it; clicking a hit runs it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    h.key_press(Key::Escape);
    h.run_steps(2);
    assert!(!h.state().palette_open());
    h.get_by_label("Commands").click();
    h.run_steps(2);
    assert!(h.state().palette_open());
    search(&h, "insert audio");
    h.run_steps(2);
    h.get_by_label("Insert an audio track (after the selected one)")
        .click();
    h.run_steps(2);
    assert!(!h.state().palette_open());
    assert_eq!(h.state_mut().tracks().len(), n + 2);
    // Undo through the palette: the first hit for "undo" is Undo.
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    search(&h, "undo");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(2);
    assert_eq!(h.state_mut().tracks().len(), n + 1);
}

#[test]
fn the_palette_lists_commands_this_build_cant_run_disabled() {
    let mut h = demo();
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    // Typing never runs the keys' commands (Space plays, 0 zooms to fit).
    search(&h, "switch the selected tracks 0 ");
    h.run_steps(2);
    assert!(!h.state().bridge().transport().playing);
    assert_eq!(h.state().view.arrange.time.pps, 60.0);
    // Switching tracks off runs in this build (N7b).
    let hit = h.get_by_label_contains("Switch the selected tracks off or on");
    assert!(!hit.accesskit_node().is_disabled());
    h.key_press(Key::Escape);
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::K);
    h.run_steps(2);
    // A command this build doesn't run yet (if any is left) is listed, disabled.
    let missing = {
        let ws = h.state();
        ws.commands
            .list
            .iter()
            .find(|c| !ws.usable(&c.id) && !c.id.ends_with("-time"))
            .map(|c| c.name.clone())
    };
    if let Some(name) = missing {
        search(&h, &name.to_lowercase());
        h.run_steps(2);
        let hit = h.get_by_label_contains(&name);
        assert!(hit.accesskit_node().is_disabled());
    }
}

/// N7e: every command of the page's list runs in this build (the desktop's; the browser build
/// leaves out what needs the desktop).
#[test]
fn every_command_of_the_list_runs_in_this_build() {
    let ws = ripple_ui::Workspace::demo();
    let missing: Vec<&str> = ws
        .commands
        .list
        .iter()
        .map(|c| c.id.as_str())
        .filter(|id| !ws.usable(id))
        // These two run when there is something to run them on (a time selection, time cut).
        .filter(|id| !matches!(*id, "insert-time" | "paste-time"))
        .collect();
    assert!(missing.is_empty(), "not yet: {missing:?}");
}
