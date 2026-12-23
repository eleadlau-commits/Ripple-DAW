//! Save (Ctrl+S), Save As (Ctrl+Shift+S) and Open (Ctrl+O) on ripple-native's project folders
//! (`ripple_native::project`, as the desktop app's #179): a song is saved as a folder holding
//! its `.ripple` file and its media (`Media/`), each recording written once; a song opened from
//! a project saves back there, one from anywhere else asks where its project folder goes the
//! first time. Save As copies the project (its media and folders) to the new one. The window's
//! title is the song's name, `•` before it while there are unsaved changes (the transport bar's
//! title too), and closing the window, New, Open or a template with unsaved changes asks first:
//! Save, Don't save or Cancel. On Windows the system's Save and Open windows; elsewhere a path
//! typed in.

use crate::app::Workspace;
use crate::tokens as t;
use egui::{Id, Role, Stroke, WidgetInfo};
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};

/// What waits on the unsaved-changes question.
#[derive(Clone, Debug, PartialEq)]
pub enum Pending {
    Close,
    New,
    Open,
    #[cfg(not(target_arch = "wasm32"))]
    OpenPath(PathBuf),
    Template(String),
}

/// The files' state.
#[derive(Debug, Default)]
pub struct Files {
    /// The mirror's version when the song was last saved or opened.
    pub saved_version: u64,
    /// The project the song is saved in (Save writes there).
    #[cfg(not(target_arch = "wasm32"))]
    pub project: Option<ripple_native::project::SongFile>,
    /// Asking whether to save before this.
    pub asking: Option<Pending>,
    /// To do once the save under way is done (a Save window, a path typed).
    pub after_save: Option<Pending>,
    /// A Save As that would replace another song: asking first.
    #[cfg(not(target_arch = "wasm32"))]
    pub replace: Option<ripple_native::project::Target>,
    /// The title last sent to the window.
    title_sent: String,
    /// The window may close (the question was answered).
    closing: bool,
    /// The system's Open and Save windows (the app on Windows; off in the tests, where a
    /// path is typed instead).
    pub dialogs: bool,
}

/// Where songs keep their files on this computer: Documents\Ripple Workspace (the desktop app's
/// own folder), each song in a folder of its own.
#[cfg(not(target_arch = "wasm32"))]
pub fn projects_dir() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    home.join("Documents").join("Ripple Workspace")
}

/// The window's title: the song's name, marked while it has unsaved changes.
pub fn window_title(name: &str, dirty: bool) -> String {
    let name = if name.trim().is_empty() {
        "Untitled song"
    } else {
        name
    };
    format!(
        "{}{name} \u{b7} Ripple Workspace",
        if dirty { "\u{2022} " } else { "" }
    )
}

impl Workspace {
    /// Whether the song has changes not saved yet.
    pub fn dirty(&self) -> bool {
        self.mirror.version != self.shell.files.saved_version
    }

    /// The song as it is now counts as saved (opened, saved).
    pub fn mark_saved(&mut self) {
        self.shell.files.saved_version = self.mirror.version;
    }

    /// The name the title bar shows: the song file's (saved), else the song's title.
    pub fn song_name(&self) -> String {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(p) = &self.shell.files.project {
            return p.name();
        }
        self.mirror.title()
    }

    pub fn window_title(&self) -> String {
        window_title(&self.song_name(), self.dirty())
    }

    /// The project the song is saved in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn project(&self) -> Option<&ripple_native::project::SongFile> {
        self.shell.files.project.as_ref()
    }

    /// Runs `p` now, or asks first when there are unsaved changes.
    pub fn guard(&mut self, p: Pending) {
        if self.dirty() {
            self.shell.files.asking = Some(p);
        } else {
            self.perform(p);
        }
    }

    /// Does what waited.
    pub fn perform(&mut self, p: Pending) {
        match p {
            Pending::Close => {
                self.shell.files.closing = true;
                self.shell.close_now = true;
            }
            Pending::New => {
                self.load(crate::open::new_song());
                self.forget_files();
                self.status = "New song".into();
            }
            Pending::Open => {
                #[cfg(not(target_arch = "wasm32"))]
                self.ask_open_file();
            }
            #[cfg(not(target_arch = "wasm32"))]
            Pending::OpenPath(path) => {
                if let Err(e) = self.open_file(&path) {
                    self.status = e;
                }
            }
            Pending::Template(id) => self.open_template(&id),
        }
    }

    /// A song that isn't saved anywhere yet (New, a template).
    pub fn forget_files(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.path = None;
            self.shell.files.project = None;
        }
        self.mark_saved();
    }

    /// Opens a template in place of the song (the first run, New from Template).
    pub fn open_template(&mut self, id: &str) {
        match crate::firstrun::templates::song(id) {
            Ok(song) => {
                let tpl = crate::firstrun::templates::get(id);
                self.load(song);
                self.forget_files();
                self.status = tpl.map_or_else(|| "New song".into(), |t| t.hint);
                self.shell.first.opened(&mut self.prefs);
            }
            Err(e) => self.status = e,
        }
    }

    /// Opens a song file or folder: a project's (its media read from its folder; Save writes
    /// back there) or a .ripple from anywhere (Save asks where its project goes).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_file(&mut self, path: &Path) -> Result<(), String> {
        use ripple_native::project;
        let file = crate::open::song_file(path)?;
        let opened = project::open(&file)?;
        let song = crate::open::open_text(&opened.text)?;
        // N7d: its recordings in other formats are converted and kept in its Media folder.
        let dir = opened.project.as_ref().map(|p| p.dir.clone());
        self.load_from(song, dir.as_deref());
        let painter = crate::clips::ClipPainter::for_song(&self.song, file.parent());
        self.set_clip_painter(Box::new(painter));
        self.path = Some(file.clone());
        self.shell.files.project = opened.project;
        self.mark_saved();
        if !opened.missing.is_empty() {
            // What else opening said (not played, converted) stays after it.
            let opened_as = format!("Opened {}", self.mirror.title());
            let before = std::mem::take(&mut self.status);
            let rest = before.strip_prefix(&opened_as).unwrap_or(&before);
            let rest = rest.trim_start_matches(". ");
            self.status = format!(
                "{opened_as}: {} recordings are missing from its Media folder{}{rest}",
                opened.missing.len(),
                if rest.is_empty() { "" } else { ". " }
            );
        }
        Ok(())
    }

    /// Open: the system's Open window (Windows), else a path typed in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn ask_open_file(&mut self) {
        #[cfg(windows)]
        if self.shell.files.dialogs {
            let mut d = rfd::FileDialog::new().add_filter("Song", &["ripple", "briktion"]);
            if let Some(dir) = self.start_dir() {
                d = d.set_directory(dir);
            }
            if let Some(p) = d.pick_file() {
                if let Err(e) = self.open_file(&p) {
                    self.status = e;
                }
            }
            return;
        }
        self.prompt = Some(crate::app::PathPrompt {
            save: false,
            text: String::new(),
        });
    }

    /// Where the Save and Open windows start: the song's project folder's parent, else the
    /// projects folder.
    #[cfg(not(target_arch = "wasm32"))]
    fn start_dir(&self) -> Option<PathBuf> {
        let dir = match &self.shell.files.project {
            Some(p) => p.dir.parent().map(Path::to_path_buf),
            None => Some(self.projects_at().unwrap_or_else(projects_dir)),
        }?;
        let _ = std::fs::create_dir_all(&dir);
        Some(dir)
    }

    /// Save (`as_new`: Save As). Saved at once into its project; otherwise a window (or a
    /// prompt) asks where, and the save happens when it answers.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_song(&mut self, as_new: bool) -> Result<(), String> {
        if !as_new {
            if let Some(p) = self.shell.files.project.clone() {
                return self.write_project(&p, None);
            }
        }
        let name = ripple_native::project::suggested_name(&self.mirror.title());
        #[cfg(windows)]
        if self.shell.files.dialogs {
            let mut d = rfd::FileDialog::new()
                .add_filter("Song", &["ripple"])
                .set_file_name(format!("{name}.ripple"));
            if let Some(dir) = self.start_dir() {
                d = d.set_directory(dir);
            }
            return match d.save_file() {
                Some(p) => self.save_to(&p),
                None => {
                    self.shell.files.after_save = None;
                    Ok(())
                }
            };
        }
        let dir = self.start_dir().unwrap_or_default();
        self.prompt = Some(crate::app::PathPrompt {
            save: true,
            text: dir.join(format!("{name}.ripple")).display().to_string(),
        });
        Ok(())
    }

    /// Saves where the Save window (or the path typed) chose: a new project folder there, or
    /// into the project it names. Replacing another song asks first.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_to(&mut self, chosen: &Path) -> Result<(), String> {
        let target = ripple_native::project::plan(chosen)
            .ok_or_else(|| "That name has nothing left in it to save as".to_string())?;
        let same = self
            .shell
            .files
            .project
            .as_ref()
            .is_some_and(|p| p.file == target.song.file);
        if target.replaces && !same {
            self.shell.files.replace = Some(target);
            return Ok(());
        }
        self.save_as_project(target.song)
    }

    /// Saves into `song` (a new project: copying the one it was in).
    #[cfg(not(target_arch = "wasm32"))]
    fn save_as_project(&mut self, song: ripple_native::project::SongFile) -> Result<(), String> {
        let from = self
            .shell
            .files
            .project
            .as_ref()
            .map(|p| p.dir.clone())
            .filter(|d| *d != song.dir);
        self.write_project(&song, from.as_deref())
    }

    /// Writes the song into its project folder.
    #[cfg(not(target_arch = "wasm32"))]
    fn write_project(
        &mut self,
        song: &ripple_native::project::SongFile,
        copy_from: Option<&Path>,
    ) -> Result<(), String> {
        self.keep_plugin_states();
        // ARA (song.js keepAraArchives): each plug-in's edits into the project's ARA folder.
        let list = self.bridge.ara_archives();
        match crate::ara::keep(&self.song, &list, &song.dir) {
            Ok(Some(c)) => {
                let _ = self.song.apply_quiet(&c);
                self.follow();
            }
            Ok(None) => {}
            Err(e) => self.shell.log_note(e),
        }
        let text = self.song.save(crate::open::now_ms());
        let r = ripple_native::project::save(song, &text, copy_from);
        match r {
            Ok(saved) => {
                self.shell.files.project = Some(song.clone());
                self.path = Some(song.file.clone());
                self.keep_projects_at(&song.dir);
                self.mark_saved();
                self.status = format!(
                    "Saved {}{}",
                    song.file.display(),
                    if saved.written > 0 {
                        format!(" ({} recordings written)", saved.written)
                    } else {
                        String::new()
                    }
                );
                self.shell
                    .log_note(format!("saved {}", song.file.display()));
                if let Some(p) = self.shell.files.after_save.take() {
                    self.perform(p);
                }
                Ok(())
            }
            Err(e) => {
                self.shell.files.after_save = None;
                Err(format!("Couldn't save: {e}"))
            }
        }
    }

    /// The prompts: save before losing changes, replace another song; the window's title, and
    /// its close button.
    pub(crate) fn files_ui(&mut self, ctx: &egui::Context) {
        // The close button with unsaved changes asks first.
        let close = ctx.input(|i| i.viewport().close_requested());
        if close && !self.shell.files.closing && self.dirty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.shell.files.asking = Some(Pending::Close);
        }
        if std::mem::take(&mut self.shell.close_now) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let title = self.window_title();
        if title != self.shell.files.title_sent {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shell.files.title_sent = title;
        }
        if let Some(p) = self.shell.files.asking.clone() {
            let name = self.song_name();
            let mut answer = None;
            let modal = egui::Modal::new(Id::unique("unsaved"))
                .frame(frame())
                .show(ctx, |ui| {
                    ui.set_width(420.0);
                    let head = format!("Save the changes to {name}?");
                    let r = ui.label(egui::RichText::new(&head).strong().size(15.0));
                    r.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Unsaved changes"));
                    ui.label(
                        egui::RichText::new("Your changes are lost if you don't save them.")
                            .color(t::MUTED),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if crate::widgets::button(ui, "Don't save", "Don't save", true).clicked() {
                            answer = Some(1);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::firstrun::primary(ui, "Save").clicked() {
                                answer = Some(0);
                            }
                            if crate::widgets::button(ui, "Cancel", "Cancel", true).clicked() {
                                answer = Some(2);
                            }
                        });
                    });
                });
            if modal.should_close() && answer.is_none() {
                answer = Some(2);
            }
            match answer {
                Some(0) => {
                    self.shell.files.asking = None;
                    self.shell.files.after_save = Some(p);
                    #[cfg(not(target_arch = "wasm32"))]
                    if let Err(e) = self.save_song(false) {
                        self.status = e;
                    }
                }
                Some(1) => {
                    self.shell.files.asking = None;
                    // N7a: changes left deliberately aren't recovered next time.
                    #[cfg(not(target_arch = "wasm32"))]
                    self.forget_autosave();
                    self.perform(p);
                }
                Some(_) => self.shell.files.asking = None,
                None => {}
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(target) = self.shell.files.replace.clone() {
            let mut answer = None;
            egui::Modal::new(Id::unique("replace-song"))
                .frame(frame())
                .show(ctx, |ui| {
                    ui.set_width(420.0);
                    let head = format!("Replace {}?", target.song.name());
                    let r = ui.label(egui::RichText::new(&head).strong().size(15.0));
                    r.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Replace a song"));
                    ui.label(
                        egui::RichText::new(format!(
                            "{} is there already. Saving replaces it.",
                            target.song.file.display()
                        ))
                        .color(t::MUTED),
                    );
                    ui.horizontal(|ui| {
                        if crate::widgets::button(ui, "Cancel", "Cancel", true).clicked() {
                            answer = Some(false);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::firstrun::primary(ui, "Replace").clicked() {
                                answer = Some(true);
                            }
                        });
                    });
                });
            match answer {
                Some(true) => {
                    self.shell.files.replace = None;
                    if let Err(e) = self.save_as_project(target.song) {
                        self.status = e;
                    }
                }
                Some(false) => {
                    self.shell.files.replace = None;
                    self.shell.files.after_save = None;
                }
                None => {}
            }
        }
    }
}

fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(t::PANEL)
        .stroke(Stroke::new(1.0, t::LINE))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_marks_unsaved_changes() {
        assert_eq!(window_title("My Song", false), "My Song · Ripple Workspace");
        assert_eq!(
            window_title("My Song", true),
            "• My Song · Ripple Workspace"
        );
        assert_eq!(window_title(" ", false), "Untitled song · Ripple Workspace");
        #[cfg(not(target_arch = "wasm32"))]
        assert_eq!(
            window_title("X", true),
            ripple_native::project::window_title("X", true)
        );
    }
}
