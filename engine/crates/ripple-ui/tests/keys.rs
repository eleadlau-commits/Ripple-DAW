//! N7c: the keyboard shortcut editor driven through the AccessKit tree: a key added by pressing
//! it works at once and is kept on this computer; a key another command is on asks first; a
//! key taken off or reset; Find by key; a page's shortcuts file imported.

use egui::{Key, Modifiers, Role};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use ripple_ui::settings::keymap;
use ripple_ui::settings::Keys;
use ripple_ui::{tokens, Workspace};

fn demo() -> Harness<'static, Workspace> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 1000.0))
        .with_max_steps(32)
        .with_context_setup(tokens::apply)
        .build_ui_state(|ui, ws: &mut Workspace| ws.ui(ui), Workspace::demo());
    h.run_steps(3);
    h
}

fn key(h: &mut Harness<'static, Workspace>, m: Modifiers, k: Key) {
    h.key_press_modifiers(m, k);
    h.run_steps(3);
}

fn click(h: &mut Harness<'static, Workspace>, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(3);
}

fn search(h: &mut Harness<'static, Workspace>, text: &str) {
    h.state_mut().shell.keys.query = text.into();
    h.run_steps(3);
}

fn keys_of(h: &Harness<'static, Workspace>, id: &str) -> Vec<String> {
    h.state().commands.get(id).unwrap().keys.clone()
}

#[test]
fn a_key_pressed_in_the_editor_runs_its_command_and_is_kept() {
    let mut h = demo();
    key(&mut h, Modifiers::COMMAND, Key::Comma);
    assert!(h.state().shell.keys.open);
    search(&mut h, "metronome on");
    click(&mut h, "Add a key to Metronome on or off");
    assert!(h.state().shell.keys.capture.is_some());
    // The key goes to the editor, not to the song.
    key(&mut h, Modifiers::NONE, Key::F6);
    assert_eq!(keys_of(&h, "metronome"), ["C", "F6"]);
    assert!(!h.state().metronome());
    let kept = keymap::load(&h.state().prefs);
    assert_eq!(kept["metronome"], ["C", "F6"]);
    h.get_by_label("Metronome on or off: C, F6");
    h.get_by_label("Reset Metronome on or off");
    click(&mut h, "Done");
    assert!(!h.state().shell.keys.open);
    // The new key works in the arrangement.
    key(&mut h, Modifiers::NONE, Key::F6);
    assert!(h.state().metronome());
    // Taken off again: F6 does nothing, C still works.
    key(&mut h, Modifiers::COMMAND, Key::Comma);
    search(&mut h, "metronome on");
    click(&mut h, "Take F6 off Metronome on or off");
    assert_eq!(keys_of(&h, "metronome"), ["C"]);
    assert!(keymap::load(&h.state().prefs).is_empty());
    click(&mut h, "Done");
    key(&mut h, Modifiers::NONE, Key::F6);
    assert!(h.state().metronome(), "F6 no longer toggles it");
}

#[test]
fn a_key_another_command_is_on_asks_first() {
    let mut h = demo();
    assert!(h.state_mut().run("keys"));
    h.run_steps(3);
    search(&mut h, "solo the selected");
    click(&mut h, "Add a key to Solo the selected track");
    key(&mut h, Modifiers::NONE, Key::M);
    h.get_by_label("The key is already on another command");
    assert_eq!(keys_of(&h, "solo"), ["S"], "nothing given yet");
    // Esc cancels the choice, not the editor.
    key(&mut h, Modifiers::NONE, Key::Escape);
    assert!(h.state().shell.keys.pending.is_none());
    assert!(h.state().shell.keys.open);
    click(&mut h, "Add a key to Solo the selected track");
    key(&mut h, Modifiers::NONE, Key::M);
    click(&mut h, "Give it to this command only");
    assert_eq!(keys_of(&h, "solo"), ["S", "M"]);
    assert!(keys_of(&h, "mute").is_empty());
    // Keep both.
    search(&mut h, "mute the selected");
    click(&mut h, "Add a key to Mute the selected track");
    key(&mut h, Modifiers::NONE, Key::S);
    click(&mut h, "Keep both");
    assert_eq!(keys_of(&h, "mute"), ["S"]);
    assert_eq!(keys_of(&h, "solo"), ["S", "M"]);
    // Reset all.
    click(&mut h, "Reset all");
    assert_eq!(keys_of(&h, "mute"), ["M"]);
    assert_eq!(keys_of(&h, "solo"), ["S"]);
    assert!(keymap::load(&h.state().prefs).is_empty());
}

#[test]
fn find_by_key_and_changed_only() {
    let mut h = demo();
    assert!(h.state_mut().run("keys"));
    h.run_steps(3);
    search(&mut h, "undo");
    click(&mut h, "Find by key");
    key(&mut h, Modifiers::COMMAND, Key::Z);
    assert_eq!(h.state().shell.keys.query, "Ctrl+Z");
    h.get_by_label("Undo: Ctrl+Z");
    assert!(h.state().shell.keys.open);
    // Nothing undone by the key.
    let ws = h.state_mut();
    keymap::give(&mut ws.commands, "loop", "Ctrl+Shift+O", false);
    ws.shell.keys.query.clear();
    ws.shell.keys.changed_only = true;
    h.run_steps(3);
    h.get_by_label("Loop on or off: Ctrl+L, Ctrl+Shift+O");
    assert!(h.query_by_label("Undo: Ctrl+Z").is_none());
}

#[test]
fn a_pages_shortcuts_file_imports() {
    let mut h = demo();
    let text = r#"{"format":"ripple-keys/1","bindings":{"metronome":["Alt+C"],"gone":["X"]}}"#;
    let ws = h.state_mut();
    let note = Keys::import_text(&mut ws.commands, &mut ws.prefs, text);
    assert_eq!(
        note,
        "Shortcuts imported: 1 changed (1 for commands this version doesn't have were left out)"
    );
    h.run_steps(2);
    key(&mut h, Modifiers::NONE, Key::C);
    assert!(!h.state().metronome(), "C is off it now");
    key(&mut h, Modifiers::ALT, Key::C);
    assert!(h.state().metronome());
    // And the export reads back the same.
    let out = keymap::export(&h.state().commands.list);
    assert!(out.contains(r#""metronome":["Alt+C"]"#), "{out}");
    let _ = Role::Button;
}
