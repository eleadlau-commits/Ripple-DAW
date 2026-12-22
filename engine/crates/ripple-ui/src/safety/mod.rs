//! Keeping the work safe (N7a, the referee's blockers 2 and 3), each part hooked into the
//! Workspace by one call (`safety_run`, `safety_frame`, `safety_ui`):
//!
//! - **Autosave and crash recovery** (`store.rs`, the page's autosave.js): the song kept about
//!   30 s after a change (Settings: Autosave every…) by a thread of its own; restored at the
//!   next start when the app opens empty, offered ("Recover unsaved changes?") when it opens a
//!   song; a save clears it.
//! - **A panic** in any view ([`catch`], around the window's frame): the song is written as a
//!   recovery copy on the spot, the panic's text kept beside it ([`install_panic_hook`]), and
//!   the app says so and closes; the next start brings the song back.
//! - **Project versions** (`versions.rs`): Save Version (Ctrl+Alt+S) and Versions (Ctrl+Alt+V:
//!   name, save, the list with Restore and delete), files in the song's folder that the
//!   WebView2 app reads too.
//! - **Plug-in and patch isolation**: plug-ins in sandboxes (on by default), the plug-ins
//!   marked stable in the app, Pd patches in processes of their own (Settings' Plug-ins rows and
//!   the commands `plugin-sandbox`, `plugin-stable-in-app`, `pd-isolate`, kept on this
//!   computer), and a crashed plug-in's Restart on its card (`devices::plugin`).

#[cfg(not(target_arch = "wasm32"))]
pub mod store;
#[cfg(not(target_arch = "wasm32"))]
pub mod versions;

use crate::app::Workspace;
use crate::tokens as t;
#[cfg(not(target_arch = "wasm32"))]
use egui::{Id, Role, Stroke, WidgetInfo};
use ripple_song::json::Value;

/// The commands this part runs (desktop: they keep files and talk to the native engine).
pub const USABLE: [&str; 5] = [
    "save-version",
    "versions",
    "plugin-sandbox",
    "plugin-stable-in-app",
    "pd-isolate",
];

/// The prefs' keys (this computer's): the sandbox mode ("all", "stable", "off"), the plug-ins
/// marked stable, isolated patches, autosave's delay (s).
pub const SANDBOX: &str = "plugins-sandbox";
pub const STABLE: &str = "plugins-stable";
pub const PD_ISOLATE: &str = "pd-isolate";
pub const EVERY: &str = "autosave-every";

/// What Settings' rows show and asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    pub sandbox: &'static str,
    pub pd: bool,
    pub every: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowAct {
    Run(&'static str),
    Every(f64),
}

/// Settings' Plug-ins and Autosave rows. What changed.
pub fn rows(ui: &mut egui::Ui, r: &Rows) -> Option<RowAct> {
    let mut out = None;
    ui.label(egui::RichText::new("Plug-ins").strong().color(t::TEXT));
    let row = |ui: &mut egui::Ui, name: &str, text: &str, on: bool, tip: &str| {
        crate::widgets::toggle(ui, name, text, on, t::ACCENT)
            .on_hover_text(tip)
            .clicked()
    };
    ui.horizontal(|ui| {
        if row(
            ui,
            "Run plug-ins in sandboxes",
            "Sandboxes",
            r.sandbox != "off",
            "On: a crashing plug-in is bypassed instead of closing the app",
        ) {
            out = Some(RowAct::Run("plugin-sandbox"));
        }
        if row(
            ui,
            "Stable plug-ins in the app",
            "Stable ones in the app",
            r.sandbox == "stable",
            "Plug-ins you mark Stable on their card run in the app, where they cost nothing to reach",
        ) {
            out = Some(RowAct::Run("plugin-stable-in-app"));
        }
        if row(
            ui,
            "Isolate patches",
            "Isolate patches",
            r.pd,
            "Each Pd patch in a process of its own: a crashing patch is bypassed",
        ) {
            out = Some(RowAct::Run("pd-isolate"));
        }
    });
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Autosave").strong().color(t::TEXT));
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Keep unsaved changes every").color(t::MUTED));
        #[cfg(not(target_arch = "wasm32"))]
        for s in store::EVERY_CHOICES {
            let on = (r.every - s).abs() < 0.5;
            let text = if s < 60.0 {
                format!("{s:.0} s")
            } else {
                format!("{:.0} min", s / 60.0)
            };
            if crate::widgets::toggle(ui, &format!("Autosave every {text}"), &text, on, t::ACCENT)
                .clicked()
                && !on
            {
                out = Some(RowAct::Every(s));
            }
        }
    });
    ui.label(
        egui::RichText::new("Unsaved changes are kept in the settings folder until you save; after a crash they come back when Ripple Workspace starts.")
            .font(t::small())
            .color(t::QUIET),
    );
    out
}

/// The Versions window's state.
#[derive(Default)]
pub struct VersionsUi {
    pub open: bool,
    pub name: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub list: Vec<versions::Info>,
    /// A version whose ✕ was pressed: asking first.
    pub confirm: Option<String>,
    #[cfg(not(target_arch = "wasm32"))]
    focus: bool,
}

/// The state of this part.
#[derive(Default)]
pub struct Safety {
    /// This session's autosave (none in tests that don't ask for one, and in the browser).
    #[cfg(not(target_arch = "wasm32"))]
    pub store: Option<store::Store>,
    /// When the first change not kept yet came (ms).
    #[cfg(not(target_arch = "wasm32"))]
    changed_at: Option<f64>,
    /// The mirror's version last kept.
    #[cfg(not(target_arch = "wasm32"))]
    kept_version: Option<u64>,
    /// The recovery question: what another session left.
    #[cfg(not(target_arch = "wasm32"))]
    pub offer: Option<store::Record>,
    pub versions: VersionsUi,
    /// A version being written (its thread's answer).
    #[cfg(not(target_arch = "wasm32"))]
    saving: Option<std::sync::mpsc::Receiver<Result<versions::Info, String>>>,
    /// The plug-in settings sent to the engine once.
    applied: bool,
}

/// Runs `f` (the window's frame) and, if it panics, writes the song as a recovery copy before
/// answering the panic's text: the caller says so and closes.
#[cfg(not(target_arch = "wasm32"))]
pub fn catch<R>(ws: &mut Workspace, f: impl FnOnce(&mut Workspace) -> R) -> Result<R, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(ws))) {
        Ok(r) => Ok(r),
        Err(e) => {
            let msg = e
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| "a panic".into());
            let kept =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ws.write_recovery_now()));
            match kept {
                Ok(Ok(())) => Err(msg),
                Ok(Err(e)) => Err(format!("{msg} (the song couldn't be kept: {e})")),
                Err(_) => Err(format!("{msg} (the song couldn't be kept)")),
            }
        }
    }
}

/// Keeps what a panic says (`crash-<when>.txt` beside the autosaves), then lets the panic go on
/// as before (the console, the debugger).
#[cfg(not(target_arch = "wasm32"))]
pub fn install_panic_hook(root: std::path::PathBuf) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        let text = format!(
            "Ripple Workspace (native UI) {}\nthread {thread}: {info}\n\n{bt}\n",
            env!("CARGO_PKG_VERSION")
        );
        let _ = std::fs::create_dir_all(&root);
        let _ = std::fs::write(
            root.join(format!("crash-{}.txt", crate::open::now_ms() as u64)),
            text,
        );
        prev(info);
    }));
}

/// The app's window after a panic: says the song was kept, then the process ends.
#[cfg(not(target_arch = "wasm32"))]
pub fn crashed(msg: &str) -> ! {
    let text = format!(
        "Ripple Workspace hit a problem and has to close ({msg}).\n\nYour song was kept: it comes back when you start Ripple Workspace again."
    );
    eprintln!("{text}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_title("Ripple Workspace")
        .set_description(text)
        .set_level(rfd::MessageLevel::Error)
        .show();
    std::process::exit(1)
}

impl Workspace {
    /// The sandbox mode kept on this computer: "all" (the default), "stable" or "off".
    pub fn sandbox_mode(&self) -> &'static str {
        match self.prefs.text(SANDBOX).as_deref() {
            Some("off") => "off",
            Some("stable") => "stable",
            _ => "all",
        }
    }

    /// The plug-in settings to the engine (`reload`: the song's plug-ins loaded again where the
    /// settings move them, their settings kept first).
    fn apply_plugin_settings(&mut self, reload: bool) {
        let mode = self.sandbox_mode();
        self.bridge.set_plugin_sandbox(mode != "off");
        self.bridge
            .set_stable_plugins((mode == "stable").then(|| self.prefs.strings(STABLE)));
        if reload {
            self.keep_plugin_states();
            self.bridge.reload_plugins(&self.song, None);
        }
    }

    /// Runs one of [`USABLE`]; None when `id` isn't one of them.
    pub(crate) fn safety_run(&mut self, id: &str) -> Option<()> {
        match id {
            "plugin-sandbox" | "plugin-stable-in-app" => {
                let mode = self.sandbox_mode();
                let next = match (id, mode) {
                    ("plugin-sandbox", "off") => "all",
                    ("plugin-sandbox", _) => "off",
                    (_, "stable") => "all",
                    _ => "stable",
                };
                self.prefs.set(SANDBOX, Some(Value::from(next)));
                self.apply_plugin_settings(true);
                self.status = match next {
                    "off" => "Plug-ins run in the app: a crashing plug-in can close it",
                    "stable" => "Plug-ins marked stable run in the app; the rest in sandboxes. Mark one from its card",
                    _ if id == "plugin-sandbox" => "Plug-ins run in sandboxes: one that crashes is bypassed and the song plays on",
                    _ => "Every plug-in runs in a sandbox, stable or not",
                }
                .into();
            }
            "pd-isolate" => {
                let on = !self.prefs.flag(PD_ISOLATE).unwrap_or(false);
                self.prefs.set(PD_ISOLATE, Some(Value::Bool(on)));
                let failed = self.bridge.set_patch_isolation(on);
                self.status = if !failed.is_empty() {
                    format!(
                        "{} patch{} couldn't move and play on where they were",
                        failed.len(),
                        if failed.len() > 1 { "es" } else { "" }
                    )
                } else if on {
                    "Patches run in processes of their own: one that crashes is bypassed and the song plays on".into()
                } else {
                    "Patches run in the app again".into()
                };
            }
            #[cfg(not(target_arch = "wasm32"))]
            "save-version" => {
                let name = std::mem::take(&mut self.safety.versions.name);
                self.save_version(&name);
            }
            #[cfg(not(target_arch = "wasm32"))]
            "versions" => {
                let v = &mut self.safety.versions;
                v.open = !v.open;
                v.focus = v.open;
                v.confirm = None;
                self.refresh_versions();
            }
            _ => return None,
        }
        Some(())
    }

    // ---- Versions ----

    /// The song's own Versions folder: its project's, else the folder it would be saved in.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn versions_folder(&self) -> std::path::PathBuf {
        let base = self
            .shell
            .report_dir
            .clone()
            .unwrap_or_else(crate::export::files::projects_dir);
        ripple_native::project::song_dir(
            self.shell.files.project.as_ref(),
            &base,
            &self.mirror.title(),
        )
        .join(versions::FOLDER)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn refresh_versions(&mut self) {
        if self.safety.versions.open {
            let folder = self.versions_folder();
            self.safety.versions.list = versions::list(&folder, &self.song.room_id());
        }
    }

    /// Keeps the song as it is now as a version named `name` (a default name when empty),
    /// written by a thread of its own; the status line says when it is.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_version(&mut self, name: &str) {
        self.keep_plugin_states();
        let folder = self.versions_folder();
        let p = versions::prepare(&folder, &self.song, name, crate::open::now_ms());
        let rid = self.song.room_id();
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("ripple-version".into())
            .spawn(move || {
                let _ = tx.send(p.write(&rid));
            });
        self.safety.saving = Some(rx);
        self.status = "Saving a version…".into();
    }

    /// Waits for a version being written (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn settle_versions(&mut self) {
        if let Some(rx) = self.safety.saving.take() {
            let r = rx.recv_timeout(std::time::Duration::from_secs(20));
            self.version_saved(r.unwrap_or_else(|_| Err("it took too long".into())));
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn version_saved(&mut self, r: Result<versions::Info, String>) {
        self.status = match r {
            Ok(v) => format!("Saved version \u{201c}{}\u{201d}", v.name),
            Err(e) => format!("The version couldn't be saved: {e}"),
        };
        self.refresh_versions();
    }

    /// Restores version `file` of the Versions folder (one undo step).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn restore_version(&mut self, file: &str) {
        let folder = self.versions_folder();
        match versions::restore_command(&folder, file, &self.song) {
            Some((cmd, name)) => match self.apply(cmd) {
                Ok(_) => {
                    self.status =
                        format!("Restored \u{201c}{name}\u{201d} (Undo brings back what was there)")
                }
                Err(e) => self.status = format!("The version couldn't be restored: {e}"),
            },
            None => self.status = "That version is gone".into(),
        }
    }

    /// Deletes version `file`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn delete_version(&mut self, file: &str) {
        versions::delete(&self.versions_folder(), file);
        self.refresh_versions();
    }

    // ---- Autosave and recovery ----

    /// Starts autosaving under `root` (the app: the settings folder's Autosave; tests: their
    /// own folder).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn use_autosave(&mut self, root: &std::path::Path) {
        self.safety.store = Some(store::Store::open(root));
    }

    /// What the record says of the song.
    #[cfg(not(target_arch = "wasm32"))]
    fn autosave_record(&self, crashed: bool) -> ripple_song::Obj {
        let mut r = ripple_song::Obj::new();
        r.insert("title", Value::from(self.mirror.title().as_str()));
        let source = self
            .shell
            .files
            .project
            .as_ref()
            .map(|p| p.file.display().to_string());
        r.insert("source", source.map_or(Value::Null, Value::from));
        r.insert("crashed", Value::Bool(crashed));
        r
    }

    /// Autosave's clock: keeps the song `every` seconds after the first change not kept, and
    /// takes the copy away once the song is saved (or left).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn autosave_tick(&mut self, now: f64) {
        if self.safety.store.is_none() {
            return;
        }
        if !self.dirty() {
            self.safety.changed_at = None;
            self.safety.kept_version = None;
            // Waited for: the app may close right after a save, and the copy mustn't outlive it.
            if let Some(s) = self.safety.store.as_mut().filter(|s| s.has_record) {
                s.clear();
                s.settle();
            }
            return;
        }
        if self.safety.kept_version == Some(self.mirror.version) {
            return;
        }
        let at = *self.safety.changed_at.get_or_insert(now);
        let every = self.prefs.num(EVERY).unwrap_or(store::EVERY_S).max(1.0);
        if now - at >= every * 1000.0 {
            self.autosave_now(now);
        }
    }

    /// Keeps the song now (the writer thread does the disk).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn autosave_now(&mut self, now: f64) {
        let rec = self.autosave_record(false);
        if let Some(s) = &mut self.safety.store {
            s.write(&self.song, &rec, now);
            self.safety.kept_version = Some(self.mirror.version);
            self.safety.changed_at = None;
        }
    }

    /// The copy of the unsaved changes goes now (Don't save): they were left deliberately.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn forget_autosave(&mut self) {
        self.safety.changed_at = None;
        self.safety.kept_version = None;
        if let Some(s) = &mut self.safety.store {
            s.clear();
            s.settle();
        }
    }

    /// Waits for the autosave writer (tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn settle_autosave(&self) {
        if let Some(s) = &self.safety.store {
            s.settle();
        }
    }

    /// The song written as a recovery copy on this thread (a panic): only if it has unsaved
    /// changes.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn write_recovery_now(&mut self) -> Result<(), String> {
        if !self.dirty() {
            return Ok(());
        }
        let rec = self.autosave_record(true);
        let now = crate::open::now_ms();
        match &mut self.safety.store {
            Some(s) => s.write_now(&self.song, &rec, now),
            None => Ok(()),
        }
    }

    /// At the start: restores what a crashed (or killed) session left when the app opens empty
    /// (`opening`: it was given a song), else offers it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start_recovery(&mut self, opening: bool) {
        let Some(s) = &self.safety.store else {
            return;
        };
        let pending = s.pending();
        let untouched = !self.dirty();
        match store::recovery_plan(pending.len(), opening, untouched) {
            store::Plan::None => {}
            store::Plan::Restore => {
                if let Err(e) = self.recover(&pending[0]) {
                    self.status = format!("The unsaved song couldn't be brought back: {e}");
                    self.safety.offer = None;
                }
            }
            store::Plan::Offer => self.safety.offer = pending.into_iter().next(),
        }
    }

    /// Opens what `r` kept as the song (unsaved, belonging to its project if it had one); it is
    /// kept by this session from now on.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn recover(&mut self, r: &store::Record) -> Result<(), String> {
        let text = store::load(r)?;
        let song = crate::open::open_text(&text)?;
        self.load(song);
        self.forget_files();
        if let Some(src) = r.source.as_ref().filter(|p| p.is_file()) {
            if let Some(p) = ripple_native::project::project_of(src) {
                self.path = Some(p.file.clone());
                self.shell.files.project = Some(p);
            }
        }
        let folder = self.song_folder_for_recovery();
        let painter = crate::clips::ClipPainter::for_song(&self.song, folder.as_deref());
        self.set_clip_painter(Box::new(painter));
        // Unsaved: the copy is this session's now, kept at once.
        self.shell.files.saved_version = u64::MAX;
        self.shell.start_wanted = false;
        self.autosave_now(crate::open::now_ms());
        self.settle_autosave();
        store::discard(r);
        self.safety.offer = None;
        let when = versions::when(r.saved_at, crate::open::now_ms());
        self.status = format!(
            "Recovered \u{201c}{}\u{201d} (kept {when}{}): save it to keep it",
            r.title,
            if r.crashed { ", as the app closed" } else { "" }
        );
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn song_folder_for_recovery(&self) -> Option<std::path::PathBuf> {
        self.path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
    }

    // ---- Each frame ----

    /// Before the views: the plug-in settings sent once, the cards' Stable marks, autosave's
    /// clock, a version written.
    pub fn safety_frame(&mut self) {
        if !self.safety.applied {
            self.safety.applied = true;
            // Plug-ins load sandboxed by default: only another mode moves them.
            let moved = self.sandbox_mode() != "all";
            self.apply_plugin_settings(moved);
            if self.prefs.flag(PD_ISOLATE) == Some(true) {
                self.bridge.set_patch_isolation(true);
            }
        }
        self.devices.cards.stable_marks =
            (self.sandbox_mode() == "stable").then(|| self.prefs.strings(STABLE));
        let asked = std::mem::take(&mut self.devices.cards.stable_asked);
        if !asked.is_empty() {
            let mut marks = self.prefs.strings(STABLE);
            for (id, on) in asked {
                marks.retain(|m| *m != id);
                if on {
                    marks.push(id);
                }
            }
            self.prefs.set(
                STABLE,
                Some(Value::Arr(
                    marks.iter().map(|m| Value::from(m.as_str())).collect(),
                )),
            );
            self.apply_plugin_settings(true);
            self.status = "Plug-ins marked stable run in the app".into();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.autosave_tick(crate::open::now_ms());
            if let Some(rx) = &self.safety.saving {
                if let Ok(r) = rx.try_recv() {
                    self.safety.saving = None;
                    self.version_saved(r);
                }
            }
        }
    }

    /// Settings' rows (set each frame for Settings to draw).
    pub(crate) fn safety_rows(&self) -> Rows {
        Rows {
            sandbox: self.sandbox_mode(),
            pd: self.prefs.flag(PD_ISOLATE).unwrap_or(false),
            every: self.prefs.num(EVERY).unwrap_or(30.0),
        }
    }

    /// What Settings' rows asked for.
    pub(crate) fn safety_row_act(&mut self, a: RowAct) {
        match a {
            RowAct::Run(id) => {
                self.run(id);
            }
            RowAct::Every(s) => {
                self.prefs.set(EVERY, Some(Value::Num(s)));
                self.status = format!("Unsaved changes are kept {s:.0} s after a change");
            }
        }
    }

    /// The recovery question and the Versions window.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn safety_ui(&mut self, ctx: &egui::Context) {
        if let Some(r) = self.safety.offer.clone() {
            let mut answer = None;
            let when = versions::when(r.saved_at, crate::open::now_ms());
            egui::Modal::new(Id::unique("recover"))
                .frame(frame())
                .show(ctx, |ui| {
                    ui.set_width(440.0);
                    let head = ui.label(
                        egui::RichText::new("Recover unsaved changes?")
                            .strong()
                            .size(15.0),
                    );
                    head.widget_info(|| {
                        WidgetInfo::labeled(Role::Dialog, true, "Recover unsaved changes")
                    });
                    ui.label(
                        egui::RichText::new(format!(
                            "\u{201c}{}\u{201d} had changes that weren't saved (kept {when}{}).",
                            r.title,
                            if r.crashed { ", as the app closed" } else { "" }
                        ))
                        .color(t::MUTED),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if crate::widgets::button(ui, "Discard", "Discard", true).clicked() {
                            answer = Some(1);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::firstrun::primary(ui, "Recover").clicked() {
                                answer = Some(0);
                            }
                            if crate::widgets::button(ui, "Later", "Later", true).clicked() {
                                answer = Some(2);
                            }
                        });
                    });
                });
            match answer {
                Some(0) => {
                    if let Err(e) = self.recover(&r) {
                        self.safety.offer = None;
                        self.status = format!("The unsaved song couldn't be brought back: {e}");
                    }
                }
                Some(1) => {
                    store::discard(&r);
                    self.safety.offer = None;
                    self.status = "Discarded the unsaved changes".into();
                }
                Some(_) => self.safety.offer = None,
                None => {}
            }
        }
        if self.safety.versions.open {
            self.versions_window(ctx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn versions_window(&mut self, ctx: &egui::Context) {
        enum Do {
            Save,
            Restore(String),
            Ask(String),
            Delete(String),
            Close,
        }
        let mut act = None;
        let now = crate::open::now_ms();
        let v = &mut self.safety.versions;
        let modal = egui::Modal::new(Id::unique("versions"))
            .frame(frame())
            .show(ctx, |ui| {
                ui.set_width(480.0);
                let head = ui.label(egui::RichText::new("Versions").strong().size(15.0));
                head.widget_info(|| WidgetInfo::labeled(Role::Dialog, true, "Versions"));
                ui.label(
                    egui::RichText::new("Named snapshots of the song, kept in its folder's Versions. Restore one to go back to it (Undo brings back what was there).")
                        .font(t::small())
                        .color(t::QUIET),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let hint = format!("Version {}", v.list.len() + 1);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut v.name)
                            .hint_text(hint)
                            .desired_width(300.0),
                    );
                    r.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Version name"));
                    if std::mem::take(&mut v.focus) {
                        r.request_focus();
                    }
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        act = Some(Do::Save);
                    }
                    if crate::firstrun::primary(ui, "Save version").clicked() {
                        act = Some(Do::Save);
                    }
                });
                ui.add_space(6.0);
                if v.list.is_empty() {
                    ui.label(
                        egui::RichText::new("No versions yet: name one and save it.")
                            .color(t::MUTED),
                    );
                }
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for info in &v.list {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(&info.name).color(t::TEXT));
                                ui.label(
                                    egui::RichText::new(versions::when(info.saved_at, now))
                                        .font(t::small())
                                        .color(t::MUTED),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if v.confirm.as_deref() == Some(info.file.as_str()) {
                                            if crate::widgets::button(
                                                ui,
                                                &format!("Delete {} for good", info.name),
                                                "Delete",
                                                true,
                                            )
                                            .clicked()
                                            {
                                                act = Some(Do::Delete(info.file.clone()));
                                            }
                                        } else if crate::widgets::button(
                                            ui,
                                            &format!("Delete {}", info.name),
                                            "×",
                                            true,
                                        )
                                        .on_hover_text("Delete this version")
                                        .clicked()
                                        {
                                            act = Some(Do::Ask(info.file.clone()));
                                        }
                                        if crate::widgets::button(
                                            ui,
                                            &format!("Restore {}", info.name),
                                            "Restore",
                                            true,
                                        )
                                        .clicked()
                                        {
                                            act = Some(Do::Restore(info.file.clone()));
                                        }
                                    },
                                );
                            });
                        }
                    });
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::widgets::button(ui, "Close versions", "Done", true).clicked() {
                        act = Some(Do::Close);
                    }
                });
            });
        if modal.should_close() && act.is_none() {
            act = Some(Do::Close);
        }
        match act {
            Some(Do::Save) => {
                self.run("save-version");
            }
            Some(Do::Restore(f)) => self.restore_version(&f),
            Some(Do::Ask(f)) => self.safety.versions.confirm = Some(f),
            Some(Do::Delete(f)) => {
                self.safety.versions.confirm = None;
                self.delete_version(&f);
            }
            Some(Do::Close) => self.safety.versions.open = false,
            None => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn frame() -> egui::Frame {
    egui::Frame::new()
        .fill(t::PANEL)
        .stroke(Stroke::new(1.0, t::LINE))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16))
}
