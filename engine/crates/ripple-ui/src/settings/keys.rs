//! The keyboard shortcut editor (Ctrl+,; N7c), as the page's keys-ui.js: every command, by
//! group, searchable by name or key; each key can be taken off (×), another added by clicking +
//! and pressing it, and a command put back on its defaults (Reset). A key another command of
//! the same place is on is flagged before it is given: give it to this one only, or keep both.
//! Find by key shows what a key does; Changed only lists the commands moved; Reset all, Export
//! and Import (the page's `ripple-keys/1` file). The choices are kept on this computer
//! ([`super::keymap`]) and the Workspace's key handling reads the commands' keys, so a key moved
//! here works at once.

use egui::{Event, Id, Key, Role, WidgetInfo};

use super::keymap;
use crate::commands::{Chord, Command, Commands};
use crate::prefs::Prefs;
use crate::tokens as t;

/// What the editor is waiting for.
#[derive(Clone, Debug, PartialEq)]
pub enum Capture {
    /// A key for command `id`.
    Add(String),
    /// Find by key: the key pressed goes into the search.
    Find,
}

/// A key another command is on, waiting on the choice.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub id: String,
    pub key: String,
    pub others: Vec<String>,
}

#[derive(Default)]
pub struct Keys {
    pub open: bool,
    pub query: String,
    pub changed_only: bool,
    pub capture: Option<Capture>,
    pub pending: Option<Pending>,
    focus: bool,
}

/// What a press while capturing did.
enum Pressed {
    None,
    Cancel,
    Key(String),
}

impl Keys {
    pub fn show(&mut self) {
        self.open = true;
        self.query.clear();
        self.focus = true;
        self.capture = None;
        self.pending = None;
    }

    /// The commands the list shows for `query` (name, id or keys; with `changed`, only those
    /// off their defaults), by group, each once.
    pub fn rows<'a>(
        list: &'a [Command],
        query: &str,
        changed: bool,
    ) -> Vec<(&'static str, Vec<&'a Command>)> {
        let q = query.trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut groups: Vec<(&'static str, Vec<&Command>)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for c in list {
            if !seen.insert(c.id.as_str()) || (changed && keymap::is_default(c)) {
                continue;
            }
            let hay = format!(
                "{} {} {} {}",
                c.name.to_lowercase(),
                c.id,
                c.keys_label().to_lowercase(),
                c.keys.join(" ").to_lowercase()
            );
            if !words.iter().all(|w| hay.contains(w)) {
                continue;
            }
            let g = crate::help::manual::shortcut_group(&c.id);
            match groups.iter_mut().find(|(n, _)| *n == g) {
                Some((_, v)) => v.push(c),
                None => groups.push((g, vec![c])),
            }
        }
        groups
    }

    /// Takes a key press from the frame's input while one is awaited (nothing else sees it).
    fn take_press(&self, ctx: &egui::Context) -> Pressed {
        if self.capture.is_none() {
            return Pressed::None;
        }
        let mut out = Pressed::None;
        ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    if matches!(out, Pressed::None) {
                        out = if *key == Key::Escape && modifiers.is_none() {
                            Pressed::Cancel
                        } else {
                            Pressed::Key(Chord::of_press(*key, *modifiers).web_name())
                        };
                    }
                    false
                }
                // Typed text goes nowhere while a key is awaited.
                Event::Text(_) | Event::Key { .. } => false,
                _ => true,
            })
        });
        out
    }

    /// Applies a key pressed for command `id`: given at once, or held for the choice when
    /// another command of its place is on it.
    pub fn press(&mut self, commands: &mut Commands, prefs: &mut Prefs, id: &str, key: &str) {
        let Some(c) = commands.get(id) else { return };
        if c.keys.iter().any(|k| k == key) {
            return;
        }
        let others: Vec<String> = keymap::conflicts(&commands.list, id, key)
            .iter()
            .map(|c| c.name.clone())
            .collect();
        if others.is_empty() {
            keymap::give(commands, id, key, false);
            keymap::save(prefs, &commands.list);
        } else {
            self.pending = Some(Pending {
                id: id.into(),
                key: key.into(),
                others,
            });
        }
    }

    /// The pending key given (`take`: to this command only).
    pub fn decide(&mut self, commands: &mut Commands, prefs: &mut Prefs, take: bool) {
        if let Some(p) = self.pending.take() {
            keymap::give(commands, &p.id, &p.key, take);
            keymap::save(prefs, &commands.list);
        }
    }

    /// A shortcuts file read in (Import): what to say.
    pub fn import_text(commands: &mut Commands, prefs: &mut Prefs, text: &str) -> String {
        match keymap::import(text) {
            Ok((o, dropped)) => {
                keymap::apply(commands, &o);
                keymap::save(prefs, &commands.list);
                let extra = if dropped > 0 {
                    format!(" ({dropped} for commands this version doesn't have were left out)")
                } else {
                    String::new()
                };
                format!("Shortcuts imported: {} changed{extra}", o.len())
            }
            Err(e) => e,
        }
    }

    /// Draws the editor; returns what to say in the status line.
    pub fn ui(
        &mut self,
        ctx: &egui::Context,
        commands: &mut Commands,
        prefs: &mut Prefs,
    ) -> Option<String> {
        if !self.open {
            return None;
        }
        let mut note = None;
        match self.take_press(ctx) {
            Pressed::None => {}
            Pressed::Cancel => self.capture = None,
            Pressed::Key(k) => match self.capture.take() {
                Some(Capture::Find) => {
                    self.query = k;
                    self.focus = true;
                }
                Some(Capture::Add(id)) => self.press(commands, prefs, &id, &k),
                None => {}
            },
        }
        // Esc with a choice waiting cancels the choice (not the editor).
        if self.pending.is_some()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.pending = None;
        }
        let mut close = false;
        let mut set: Vec<Edit> = Vec::new();
        let modal = egui::Modal::new(Id::unique("keys-editor"))
            .frame(super::frame())
            .show(ctx, |ui| {
                ui.set_width(680.0);
                let head = ui.label(
                    egui::RichText::new("Keyboard shortcuts")
                        .strong()
                        .size(16.0),
                );
                head.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Keyboard shortcuts"));
                ui.label(
                    egui::RichText::new(
                        "Every command, on the keys you choose. Click + and press a key to add one; × takes one off. Kept on this computer.",
                    )
                    .font(t::small())
                    .color(t::MUTED),
                );
                ui.horizontal(|ui| {
                    let f = ui
                        .add(
                            egui::TextEdit::singleline(&mut self.query)
                                .hint_text("Search by name or key (ctrl+d)")
                                .desired_width(400.0),
                        )
                        .labelled_by(head.id);
                    if f.changed() {
                        self.capture = None;
                    }
                    if std::mem::take(&mut self.focus) {
                        f.request_focus();
                    }
                    let finding = self.capture == Some(Capture::Find);
                    let b = ui
                        .button(if finding { "Press a key…" } else { "Find by key" })
                        .on_hover_text("Press a key to see what it does");
                    b.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Find by key"));
                    if b.clicked() {
                        self.capture = Some(Capture::Find);
                        self.pending = None;
                        f.surrender_focus();
                    }
                    ui.checkbox(&mut self.changed_only, "Changed only");
                });
                if let Some(p) = self.pending.clone() {
                    let c_name = commands
                        .get(&p.id)
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                    egui::Frame::new()
                        .fill(t::PANEL_2)
                        .corner_radius(egui::CornerRadius::same(t::RADIUS))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            let w = ui.label(
                                egui::RichText::new(format!(
                                    "{} is already on: {}.",
                                    crate::commands::Chord::parse(&p.key)
                                        .map_or(p.key.clone(), |c| c.label()),
                                    p.others.join("; ")
                                ))
                                .color(t::TEXT),
                            );
                            w.widget_info(|| {
                                WidgetInfo::labeled(Role::Alert, true, "The key is already on another command")
                            });
                            ui.horizontal(|ui| {
                                let short: String = if c_name.chars().count() > 40 {
                                    format!("{}…", c_name.chars().take(40).collect::<String>())
                                } else {
                                    c_name.clone()
                                };
                                let give = ui.button(format!("Give it to “{short}” only"));
                                give.widget_info(|| {
                                    WidgetInfo::labeled(Role::Button, true, "Give it to this command only")
                                });
                                if give.clicked() {
                                    set.push(Edit::Decide(true));
                                }
                                if ui
                                    .button("Keep both")
                                    .on_hover_text("Both keep it: the one that applies to what is picked runs")
                                    .clicked()
                                {
                                    set.push(Edit::Decide(false));
                                }
                                if ui.button("Cancel").clicked() {
                                    set.push(Edit::Cancel);
                                }
                            });
                        });
                }
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.55)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let groups = Keys::rows(&commands.list, &self.query, self.changed_only);
                        if groups.is_empty() {
                            ui.label(
                                egui::RichText::new("No command has those keys").color(t::QUIET),
                            );
                        }
                        for (g, cs) in groups {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(g).strong().color(t::ACCENT));
                            for c in cs {
                                self.row(ui, c, &mut set);
                            }
                        }
                    });
                ui.label(
                    egui::RichText::new(
                        "Keys are shared by place: a piano roll key works while the roll has the keyboard.",
                    )
                    .font(t::small())
                    .color(t::QUIET),
                );
                ui.horizontal(|ui| {
                    if ui.button("Reset all").clicked() {
                        set.push(Edit::ResetAll);
                    }
                    if ui.button("Export…").clicked() {
                        set.push(Edit::Export);
                    }
                    if ui.button("Import…").clicked() {
                        set.push(Edit::Import);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::firstrun::primary(ui, "Done").clicked() {
                            close = true;
                        }
                    });
                });
            });
        for e in set {
            match e {
                Edit::Add(id) => {
                    self.capture = Some(Capture::Add(id));
                    self.pending = None;
                    ctx.memory_mut(|m| {
                        if let Some(f) = m.focused() {
                            m.surrender_focus(f);
                        }
                    });
                }
                Edit::Off(id, k) => {
                    keymap::take_off(commands, &id, &k);
                    keymap::save(prefs, &commands.list);
                }
                Edit::Reset(id) => {
                    keymap::reset(commands, &id);
                    keymap::save(prefs, &commands.list);
                }
                Edit::Decide(take) => self.decide(commands, prefs, take),
                Edit::Cancel => self.pending = None,
                Edit::ResetAll => {
                    if keymap::overrides_of(&commands.list).is_empty() {
                        note = Some("Every shortcut is on its default already".into());
                    } else {
                        keymap::apply(commands, &Default::default());
                        keymap::save(prefs, &commands.list);
                        note = Some("Every shortcut back on its default".into());
                    }
                }
                Edit::Export => note = Some(export_file(&keymap::export(&commands.list))),
                Edit::Import => {
                    note = import_file().map(|text| Keys::import_text(commands, prefs, &text))
                }
            }
        }
        let escape = modal.should_close() && self.capture.is_none() && self.pending.is_none();
        if close || escape {
            self.open = false;
            self.capture = None;
            self.pending = None;
        }
        note
    }

    fn row(&self, ui: &mut egui::Ui, c: &Command, set: &mut Vec<Edit>) {
        ui.horizontal(|ui| {
            let keys = c.keys_label();
            let label = if keys.is_empty() {
                format!("{}: no key", c.name)
            } else {
                format!("{}: {keys}", c.name)
            };
            let name = ui.add_sized(
                [300.0, 18.0],
                egui::Label::new(egui::RichText::new(&c.name).color(t::MUTED)).truncate(),
            );
            name.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
            let scope = keymap::scope(c.place);
            if !scope.is_empty() {
                ui.label(
                    egui::RichText::new(scope)
                        .italics()
                        .font(t::small())
                        .color(t::QUIET),
                );
            }
            for (k, ch) in c.keys.iter().zip(&c.chords) {
                ui.label(egui::RichText::new(ch.label()).monospace().color(t::TEXT));
                let x = ui.small_button("×").on_hover_text(format!("Take {k} off"));
                let what = format!("Take {} off {}", ch.label(), c.name);
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, &what));
                if x.clicked() {
                    set.push(Edit::Off(c.id.clone(), k.clone()));
                }
            }
            let waiting = self.capture == Some(Capture::Add(c.id.clone()));
            let add = ui
                .small_button(if waiting { "Press a key…" } else { "+" })
                .on_hover_text("Add a key: click, then press it (Esc: cancel)");
            let what = format!("Add a key to {}", c.name);
            add.widget_info(|| WidgetInfo::labeled(Role::Button, true, &what));
            if add.clicked() {
                set.push(Edit::Add(c.id.clone()));
            }
            if !keymap::is_default(c) {
                let d = keymap::default_keys(&c.id);
                let r = ui.small_button("Reset").on_hover_text(if d.is_empty() {
                    "Back to no key".to_string()
                } else {
                    format!("Back to {}", d.join(", "))
                });
                let what = format!("Reset {}", c.name);
                r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &what));
                if r.clicked() {
                    set.push(Edit::Reset(c.id.clone()));
                }
            }
        });
    }
}

enum Edit {
    Add(String),
    Off(String, String),
    Reset(String),
    Decide(bool),
    Cancel,
    ResetAll,
    Export,
    Import,
}

/// The file Export writes: where the person picks (Windows), else `ripple-shortcuts.json` in
/// this computer's settings folder.
fn export_file(text: &str) -> String {
    #[cfg(windows)]
    {
        let Some(p) = rfd::FileDialog::new()
            .set_file_name("ripple-shortcuts.json")
            .add_filter("Shortcuts", &["json"])
            .save_file()
        else {
            return "Export cancelled".into();
        };
        match std::fs::write(&p, text) {
            Ok(()) => format!("Shortcuts exported to {}", p.display()),
            Err(e) => format!("Couldn't write {}: {e}", p.display()),
        }
    }
    #[cfg(all(not(windows), not(target_arch = "wasm32")))]
    {
        let Some(p) = default_file() else {
            return "Couldn't find a settings folder to export to".into();
        };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        match std::fs::write(&p, text) {
            Ok(()) => format!("Shortcuts exported to {}", p.display()),
            Err(e) => format!("Couldn't write {}: {e}", p.display()),
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = text;
        "Export the shortcuts from the desktop app".into()
    }
}

/// The file Import reads (None: nothing picked).
fn import_file() -> Option<String> {
    #[cfg(windows)]
    {
        let p = rfd::FileDialog::new()
            .add_filter("Shortcuts", &["json"])
            .pick_file()?;
        Some(std::fs::read_to_string(p).unwrap_or_default())
    }
    #[cfg(all(not(windows), not(target_arch = "wasm32")))]
    {
        std::fs::read_to_string(default_file()?).ok()
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

#[cfg(all(not(windows), not(target_arch = "wasm32")))]
fn default_file() -> Option<std::path::PathBuf> {
    crate::safety::store::settings_dir().map(|d| d.join("ripple-shortcuts.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_finds_by_name_and_key_and_shows_changed_ones() {
        let c = Commands::standard();
        let all = Keys::rows(&c.list, "", false);
        assert!(all.iter().any(|(g, _)| *g == "Transport and recording"));
        // Commands without keys are listed too: any can be given one.
        assert!(all
            .iter()
            .flat_map(|(_, v)| v.iter())
            .any(|c| c.id == "lessons"));
        let hits = Keys::rows(&c.list, "ctrl+.", false);
        assert!(hits
            .iter()
            .flat_map(|(_, v)| v.iter())
            .any(|c| c.id == "stop-all-sound"));
        assert!(Keys::rows(&c.list, "zzqq", false).is_empty());
        assert!(Keys::rows(&c.list, "", true).is_empty());
    }
}
