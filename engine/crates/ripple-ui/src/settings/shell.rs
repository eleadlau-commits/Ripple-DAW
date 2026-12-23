//! Where Settings, the first run, Help, the Info View, Export and the song's files (N5) meet the
//! Workspace: their state ([`Shell`]), their commands, their keys and their drawing, each hooked
//! into the Workspace by one call (`Workspace::shell_run`, `shell_keys`, `shell_ui`).

use super::{Keys, Settings, SettingsAct, SCALE};
use crate::app::Workspace;
use crate::export::files::{Files, Pending};
use crate::export::ExportDialog;
use crate::firstrun::{FirstAct, FirstRun, Flow, Step};
use crate::help::report::Log;
use crate::help::{Help, HelpAct, Info};
use ripple_song::json::{Obj, Value};

/// The commands these parts run (beside the app's own new, open, save and audio-setup, which
/// they take over: New and Open ask before unsaved changes are lost, Save writes a project).
pub const USABLE: [&str; 18] = [
    "settings",
    "keys",
    "tour",
    "whats-new",
    "new-from-template",
    "template-beat",
    "template-song",
    "template-live",
    "template-empty",
    "help",
    "info",
    "report-problem",
    "export",
    "save-as",
    "restart-audio",
    "stop-all-sound",
    "new",
    "open",
];

/// What only the desktop does (files and offline renders).
pub const DESKTOP_ONLY: [&str; 3] = ["report-problem", "export", "save-as"];

#[derive(Default)]
pub struct Shell {
    pub settings: Settings,
    pub keys: Keys,
    pub first: FirstRun,
    pub help: Help,
    pub info: Info,
    pub export: ExportDialog,
    pub files: Files,
    /// The notes the app showed (the status line), and what it did with the audio interface:
    /// a problem report's log.txt and app-log.txt.
    pub log: Log,
    pub app_log: Log,
    status_seen: String,
    /// When the Workspace started (ms), for the logs' times.
    started: f64,
    /// The window is to close (the unsaved question was answered).
    pub close_now: bool,
    /// The interface's size applied.
    scale_applied: Option<f32>,
    /// Start the first run once prefs are read (the app, when it wasn't given a song).
    pub start_wanted: bool,
    /// The Info View is to switch (on the next draw, which has the context).
    pub info_toggle: bool,
    /// Where reports and songs not saved yet keep their exports (tests: a folder of their own;
    /// else Documents\Ripple Workspace).
    #[cfg(not(target_arch = "wasm32"))]
    pub report_dir: Option<std::path::PathBuf>,
    /// Where the last report and export went (tests read them).
    #[cfg(not(target_arch = "wasm32"))]
    pub last_report: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pub last_export: Vec<std::path::PathBuf>,
}

impl Shell {
    fn secs(&mut self) -> f64 {
        let now = crate::open::now_ms();
        if self.started == 0.0 {
            self.started = now;
        }
        (now - self.started) / 1000.0
    }

    /// A line in the app's log (what it did with the audio interface, files).
    pub fn log_note(&mut self, text: impl Into<String>) {
        let t = self.secs();
        self.app_log.add(t, "info", text);
    }

    /// Whether one of these parts holds the keyboard (a dialog, the flow, the tour).
    pub fn modal(&self) -> bool {
        let f = &self.files;
        #[cfg(not(target_arch = "wasm32"))]
        let replace = f.replace.is_some();
        #[cfg(target_arch = "wasm32")]
        let replace = false;
        self.settings.open
            || self.keys.open
            || self.first.showing()
            || self.export.open
            || f.asking.is_some()
            || replace
    }
}

impl Workspace {
    /// Starts the first run at the app's start (the flow on a first run; a note after an
    /// update). Not when the app opened a song it was given.
    pub fn start_first_run(&mut self) {
        if let Some(note) = self.shell.first.start(&mut self.prefs) {
            self.status = note;
        }
    }

    /// Runs one of these parts' commands; None when `id` isn't one of theirs.
    pub(crate) fn shell_run(&mut self, id: &str) -> Option<()> {
        match id {
            "settings" => {
                self.shell.settings.open = true;
                self.shell.settings.note = None;
            }
            "keys" => self.shell.keys.show(),
            "tour" => self.shell.first.tour = Some(0),
            "whats-new" => self.shell.first.open_news(),
            "new-from-template" => self.shell.first.open(Flow {
                step: Step::Start,
                only: true,
            }),
            _ if id.starts_with("template-") => {
                self.guard(Pending::Template(id["template-".len()..].to_string()))
            }
            "new" => self.guard(Pending::New),
            "open" => self.guard(Pending::Open),
            #[cfg(not(target_arch = "wasm32"))]
            "save" | "save-as" => {
                if let Err(e) = self.save_song(id == "save-as") {
                    self.status = e;
                }
            }
            "help" => {
                let target = self.help_target();
                self.shell.help.toggle(target);
            }
            "info" => {
                // Toggled in shell_ui, which has the context.
                self.shell.info_toggle = true;
            }
            #[cfg(not(target_arch = "wasm32"))]
            "report-problem" => match self.report_problem() {
                Ok(p) => {
                    self.status = format!(
                        "Report saved: {}. Nothing was sent: attach it to your message.",
                        p.display()
                    );
                    #[cfg(windows)]
                    if self.shell.files.dialogs {
                        use std::os::windows::process::CommandExt;
                        let _ = std::process::Command::new("explorer")
                            .raw_arg(format!("/select,\"{}\"", p.display()))
                            .spawn();
                    }
                }
                Err(e) => self.status = format!("The report couldn't be made: {e}"),
            },
            "export" => {
                let m = ripple_song::cmd::room::render_matrix_of(
                    self.mirror.song().room().get("renderMatrix"),
                );
                self.shell.export.open_with(&m);
            }
            "restart-audio" => {
                let (note, bad) = crate::audio_setup::restart(self.bridge.as_mut());
                self.shell.log_note(note.clone());
                let _ = bad;
                self.status = note;
            }
            "stop-all-sound" => {
                self.bridge.stop_all_sound();
                self.status = "Stopped all sound".into();
            }
            _ => return None,
        }
        Some(())
    }

    /// F1's page: the device picked (its page in the reference), else the view in front.
    fn help_target(&mut self) -> Option<(String, String)> {
        if let Some((lane, id)) = self.devices.picked.clone() {
            let kind = device_kind(self.mirror.song().room(), lane, &id)?;
            let name = crate::automation::params::KINDS
                .iter()
                .find(|k| k.0 == kind)
                .map_or(kind.clone(), |k| k.1.to_string());
            return Some(("device-reference".into(), crate::help::manual::slug(&name)));
        }
        if self.mixer.open {
            return Some(("mixer".into(), String::new()));
        }
        None
    }

    /// Keys first (before the Workspace's): the tour's and the flow's own; the tour's places are
    /// gathered again this frame.
    pub(crate) fn shell_keys(&mut self, ctx: &egui::Context) {
        self.shell.first.targets.clear();
        self.shell.first.keys(ctx, &mut self.prefs);
    }

    /// Whether one of these parts holds the keyboard.
    pub fn shell_modal(&self) -> bool {
        self.shell.modal()
    }

    /// Draws these parts (after the Workspace), and runs what they asked.
    pub(crate) fn shell_ui(&mut self, ctx: &egui::Context) {
        // The interface's size, as kept on this computer.
        let scale = self.prefs.num(SCALE).map_or(1.0, |s| s as f32);
        if self.shell.scale_applied != Some(scale) {
            ctx.set_zoom_factor(scale);
            self.shell.scale_applied = Some(scale);
        }
        // The status line's notes go into the log.
        if self.status != self.shell.status_seen {
            self.shell.status_seen = self.status.clone();
            if !self.status.is_empty() {
                let t = self.shell.secs();
                let level = if self.status.contains("couldn't")
                    || self.status.contains("Couldn't")
                    || self.status.contains("failed")
                    || self.status.contains("didn't")
                {
                    "warn"
                } else {
                    "info"
                };
                self.shell.log.add(t, level, self.status.clone());
            }
        }
        let web = self.web_audio.is_some();
        self.shell.settings.sync = self.link.state.clone().map(|st| (self.link.now(), st));
        self.shell.settings.safety = (!web).then(|| self.safety_rows());
        for a in self
            .shell
            .settings
            .ui(ctx, self.bridge.as_mut(), scale, web)
        {
            match a {
                SettingsAct::AudioSetup => {
                    self.shell.settings.open = false;
                    self.run("audio-setup");
                }
                SettingsAct::Keys => {
                    self.shell.settings.open = false;
                    self.shell.keys.show();
                }
                SettingsAct::Scale(s) => self.prefs.set(SCALE, Some(Value::Num(s as f64))),
                SettingsAct::Sync(s) => self.set_sync(s),
                SettingsAct::Safety(a) => self.safety_row_act(a),
            }
        }
        // N7c: the shortcut editor changes the commands' keys and keeps them.
        if let Some(note) = self.shell.keys.ui(ctx, &mut self.commands, &mut self.prefs) {
            self.status = note;
        }
        let web_audio = self.web_audio;
        let acts = self
            .shell
            .first
            .ui(ctx, self.bridge.as_mut(), web_audio, &mut self.prefs);
        for a in acts {
            match a {
                FirstAct::Template(id) => self.guard(Pending::Template(id)),
            }
        }
        for a in self.shell.help.ui(ctx, &self.commands.list) {
            match a {
                HelpAct::OpenUrl(u) => ctx.open_url(egui::OpenUrl::new_tab(u)),
                HelpAct::Lesson(id) => self.start_lesson(id),
            }
        }
        if std::mem::take(&mut self.shell.info_toggle) {
            self.shell.info.toggle(ctx);
        }
        self.shell.info.ui(ctx);
        let choices = if self.shell.export.open {
            Some(self.export_choices())
        } else {
            None
        };
        if let Some(job) = choices.and_then(|c| self.shell.export.ui(ctx, &c)) {
            #[cfg(not(target_arch = "wasm32"))]
            {
                let r = self.run_export(&job);
                let note = match r {
                    Ok(n) => {
                        self.status = n.clone();
                        (n, false)
                    }
                    Err(e) => {
                        self.status = format!("Export failed: {e}");
                        (format!("Export failed: {e}"), true)
                    }
                };
                self.shell.export.note = Some(note);
                if !self.shell.export.note.as_ref().is_some_and(|n| n.1) {
                    self.shell.export.open = false;
                }
            }
            #[cfg(target_arch = "wasm32")]
            let _ = job;
        }
        self.files_ui(ctx);
    }

    /// The title the transport bar shows: the song's, `•` before it while unsaved.
    pub fn title_text(&self) -> String {
        let t = self.mirror.title();
        if self.dirty() {
            format!("\u{2022} {t}")
        } else {
            t
        }
    }

    // ---- Report a problem ----

    /// The report's zip, made now: (its name, its bytes).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn make_report(&mut self) -> (String, Vec<u8>) {
        use crate::help::report::{self as rep, Inputs, PluginRow};
        let when = rep::utc_now();
        // The song as Save would write it (plug-in states kept), without marking it saved.
        let dirty = self.dirty();
        self.keep_plugin_states();
        if !dirty {
            self.mark_saved();
        }
        let text = self.song.save(crate::open::now_ms());
        let title = self.mirror.title();
        let song_file = format!("{}.ripple", ripple_native::project::suggested_name(&title));
        let num = |x: f64| Value::Num(x);
        let s = |x: &str| Value::Str(x.to_string());
        let mut about = Obj::new();
        about.insert("app", s("Ripple Workspace"));
        about.insert("build", s("desktop (native UI)"));
        about.insert(
            "page",
            crate::firstrun::parse_changelog(crate::firstrun::CHANGELOG)
                .first()
                .map_or(Value::Null, |r| s(&r.title)),
        );
        about.insert("desktopApp", s(env!("CARGO_PKG_VERSION")));
        about.insert("made", s(&rep::iso(when)));
        about.insert(
            "platform",
            s(&format!(
                "{} {}",
                std::env::consts::OS,
                std::env::consts::ARCH
            )),
        );
        about.insert(
            "cores",
            std::thread::available_parallelism().map_or(Value::Null, |n| num(n.get() as f64)),
        );
        let tracks = self.mirror.tracks().len();
        let clips = crate::arrange::clips::Index::of(self.mirror.song())
            .lanes
            .iter()
            .map(Vec::len)
            .sum::<usize>();
        let mut song = Obj::new();
        song.insert("title", s(&title));
        song.insert("tracks", num(tracks as f64));
        song.insert("clips", num(clips as f64));
        about.insert("song", Value::Obj(song));
        // The audio as it runs.
        let mut audio = Obj::new();
        if let Some(a) = self.bridge.audio_setup() {
            audio.insert("device", s(&a.device));
            audio.insert("buffer", num(a.buffer as f64));
            audio.insert("outMs", a.out_ms.map_or(Value::Null, num));
            audio.insert("inMs", a.in_ms.map_or(Value::Null, num));
            audio.insert("outputs", num(a.outputs as f64));
            audio.insert("late", num(a.late as f64));
        }
        audio.insert("engine", s(&crate::bridge::describe(self.bridge.as_ref())));
        audio.insert(
            "route",
            self.bridge.audio_route().map_or(Value::Null, |r| s(&r)),
        );
        audio.insert(
            "devices",
            Value::Arr(self.bridge.audio_devices().iter().map(|d| s(d)).collect()),
        );
        audio.insert("inputs", num(self.bridge.audio_inputs() as f64));
        let mut am = Obj::new();
        am.insert("audio", Value::Obj(audio));
        am.insert("midi", Value::Null);
        // The plug-ins: each track's slots, with what the engine says of each.
        let mut plugins = Vec::new();
        let room = self.mirror.song().room().clone();
        for t in room
            .get("tracks")
            .and_then(Value::as_arr)
            .cloned()
            .unwrap_or_default()
        {
            let lane = t.get("lane").and_then(Value::as_f64).unwrap_or(0.0) as usize;
            let tname = t
                .get("name")
                .and_then(Value::as_str)
                .map_or(format!("Track {}", lane + 1), String::from);
            for p in t
                .get("plugins")
                .and_then(Value::as_arr)
                .cloned()
                .unwrap_or_default()
            {
                let slot = p.get("slot").and_then(Value::as_f64).unwrap_or(0.0) as i32;
                let st = self.bridge.plugin_status(lane, slot);
                let get = |k: &str| p.get(k).and_then(Value::as_str).map(String::from);
                plugins.push(PluginRow {
                    track: lane,
                    track_name: tname.clone(),
                    slot,
                    name: get("name").unwrap_or_default(),
                    vendor: get("vendor"),
                    path: get("path"),
                    runs: match &st {
                        Some(s) if s.error.is_none() => {
                            if s.sandboxed { "sandbox" } else { "app" }.to_string()
                        }
                        _ => "not loaded".into(),
                    },
                    in_app: matches!(p.get("inApp"), Some(Value::Bool(true))),
                    crashed: st.as_ref().is_some_and(|s| s.crashed),
                    late: st.as_ref().map(|s| s.late),
                    error: st.and_then(|s| s.error),
                });
            }
        }
        let mut settings = Obj::new();
        settings.insert("app", self.prefs.to_value());
        let inputs = Inputs {
            about: Value::Obj(about),
            log: self.shell.log.text(),
            app_log: self.shell.app_log.text(),
            audio_midi: Value::Obj(am),
            plugins,
            settings: Value::Obj(settings),
            song: (song_file, text),
        };
        (rep::report_name(&title, when), rep::make(inputs, when))
    }

    /// Makes the report and saves it in Documents\Ripple Workspace\Problem reports.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn report_problem(&mut self) -> Result<std::path::PathBuf, String> {
        let base = self
            .shell
            .report_dir
            .clone()
            .unwrap_or_else(crate::export::files::projects_dir);
        let (name, bytes) = self.make_report();
        let path =
            crate::help::report::report_path(&base, &name).ok_or("the report has no name")?;
        let at = ripple_native::export::write_export(&path, &bytes).map_err(|e| e.to_string())?;
        self.shell
            .log_note(format!("report saved: {}", at.display()));
        self.shell.last_report = Some(at.clone());
        Ok(at)
    }

    // ---- Export ----

    /// Where the song's exports go: its project's Exports folder, else the projects folder's
    /// folder for its title.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn exports_dir(&self) -> std::path::PathBuf {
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
        .join("Exports")
    }

    /// The lanes with clips or Session slots (what "All individual tracks" exports).
    #[cfg(not(target_arch = "wasm32"))]
    fn used_lanes(&self) -> std::collections::BTreeSet<usize> {
        let index = crate::arrange::clips::Index::of(self.mirror.song());
        let mut used: std::collections::BTreeSet<usize> = index
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_empty())
            .map(|(l, _)| l)
            .collect();
        used.extend(ripple_song::lite::session_lanes(self.mirror.song().room()));
        used
    }

    /// The song's end for an export (exporter.js songEnd): its last clip and the tail.
    #[cfg(not(target_arch = "wasm32"))]
    fn export_end(&self) -> f64 {
        let room = self.mirror.song().room();
        let index = crate::arrange::clips::Index::of(self.mirror.song());
        index.end + song_tail(room, &index)
    }

    /// What the Export dialog offers for this song.
    pub fn export_choices(&mut self) -> crate::export::Choices {
        use crate::automation::RETURN_LANE;
        let model = crate::mixer::model::Model::of(self.mirror.song());
        let mut tracks: Vec<(usize, String)> = self
            .mirror
            .tracks()
            .iter()
            .map(|r| (r.lane, r.name.clone()))
            .collect();
        tracks.extend(
            model
                .returns
                .iter()
                .enumerate()
                .map(|(i, s)| (RETURN_LANE + i, s.title())),
        );
        let lp = crate::arrange::menus::LoopState::of_room(self.mirror.song().room());
        let sel = self
            .view
            .arrange
            .sel
            .time
            .filter(|t| t.is_range())
            .map(|t| (t.start, t.end));
        #[cfg(not(target_arch = "wasm32"))]
        let (end, used) = (self.export_end(), self.used_lanes());
        #[cfg(target_arch = "wasm32")]
        let (end, used) = (0.0, std::collections::BTreeSet::new());
        let sections: Vec<(String, f64, String)> =
            crate::arrange::sections_of(self.mirror.song().room())
                .into_iter()
                .map(|(id, t, n)| (ripple_song::js::to_string(Some(&id)), t, n))
                .collect();
        let ranges = crate::export::stems::matrix_ranges(
            &sections,
            end,
            lp.has().then_some((lp.start, lp.end)),
            sel,
        )
        .into_iter()
        .map(|r| (r.key, r.name))
        .collect();
        let sources = crate::export::stems::matrix_choices(&model);
        crate::export::Choices {
            tracks,
            has_loop: lp.has(),
            has_selection: sel.is_some(),
            ranges,
            sources,
            matrix_count: Box::new(move |keys: &[String]| {
                let (m, l) = crate::export::stems::matrix_sources(&model, &used, keys);
                (m, l.len())
            }),
        }
    }

    /// Renders and writes an export; the note for the status line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_export(&mut self, job: &crate::export::Job) -> Result<String, String> {
        use crate::export::loudness;
        use crate::export::stems::{self, Stem, Unique};
        use crate::export::{Range, Source};
        let room = self.mirror.song().room().clone();
        let end = self.export_end();
        let lp = crate::arrange::menus::LoopState::of_room(&room);
        let sel = self
            .view
            .arrange
            .sel
            .time
            .filter(|t| t.is_range())
            .map(|t| (t.start, t.end));
        let format = crate::export::format_of(&job.format);
        let ext = format.ext().0;
        let target = match job.loudness.as_str() {
            "none" if job.normalise => loudness::Target::Peak,
            "none" => loudness::Target::None,
            "peak" => loudness::Target::Peak,
            n => loudness::Target::Lufs(n.parse().unwrap_or(-14.0)),
        };
        let title = self.mirror.title();
        let dir = self.exports_dir();
        let w = crate::help::report::utc_now();
        let date = format!("{:04}-{:02}-{:02}", w.0, w.1, w.2);
        self.keep_plugin_states();
        let model = crate::mixer::model::Model::of(self.mirror.song());
        let used = self.used_lanes();
        // The song keeps the matrix as ticked (exporter.js: no undo step); a plain export
        // turns a kept one off.
        let kept = ripple_song::cmd::room::render_matrix_of(room.get("renderMatrix"));
        if job.matrix || matches!(kept.get("on"), Some(Value::Bool(true))) {
            let mut m = Obj::new();
            m.insert("on", Value::Bool(job.matrix));
            let list = |v: &[String]| Value::Arr(v.iter().map(|x| Value::Str(x.clone())).collect());
            if job.matrix {
                m.insert("ranges", list(&job.ranges));
                m.insert("sources", list(&job.sources));
                m.insert("pattern", Value::Str(job.pattern.clone()));
            } else {
                for k in ["ranges", "sources", "pattern"] {
                    if let Some(v) = kept.get(k) {
                        m.insert(k, v.clone());
                    }
                }
            }
            let mut c = Obj::new();
            c.insert("cmd", "setRenderMatrix");
            c.insert("matrix", Value::Obj(m));
            let _ = self.song.apply_quiet(&Value::Obj(c));
            self.follow();
        }
        // The (range, its name, start, end) list and the files of each.
        let (ranges, master, list): (Vec<(String, f64, f64)>, bool, Vec<Stem>) = if job.matrix {
            let sections: Vec<(String, f64, String)> = crate::arrange::sections_of(&room)
                .into_iter()
                .map(|(id, t, n)| (ripple_song::js::to_string(Some(&id)), t, n))
                .collect();
            let all =
                stems::matrix_ranges(&sections, end, lp.has().then_some((lp.start, lp.end)), sel);
            let ranges: Vec<(String, f64, f64)> = all
                .into_iter()
                .filter(|r| job.ranges.contains(&r.key) && r.end > r.start)
                .map(|r| (r.name, r.start, r.end))
                .collect();
            let (master, list) = stems::matrix_sources(&model, &used, &job.sources);
            (ranges, master, list)
        } else {
            let (start, stop, name) = match job.range {
                Range::Song => (0.0, end, "Song"),
                Range::Loop => (lp.start, lp.end, "Loop"),
                Range::Selection => {
                    sel.map_or((0.0, 0.0, "Selection"), |(a, b)| (a, b, "Selection"))
                }
            };
            let choice = match job.source {
                Source::Master => "master".to_string(),
                Source::All => "all".to_string(),
                Source::Selected => "selected".to_string(),
                Source::Track(l) => format!("track:{l}"),
            };
            let selected = self.view.arrange.sel.lanes_or(self.view.selected);
            let list = stems::stem_list(&model, &used, &choice, &selected);
            if job.source != Source::Master && list.is_empty() {
                return Err("no tracks to export: pick tracks with clips on them".into());
            }
            (
                vec![(name.to_string(), start, stop)],
                job.source == Source::Master,
                list,
            )
        };
        let per = usize::from(master) + list.len();
        if ranges.is_empty() || per == 0 {
            return Err(if job.matrix {
                "tick at least one range and one track with something on it".into()
            } else {
                "there is nothing to render in that range".into()
            });
        }
        let pattern = if job.matrix {
            stems::matrix_pattern(&job.pattern, ranges.len(), per)
        } else {
            job.pattern.clone()
        };
        let rate = crate::bridge::RATE;
        let mut unique = Unique::default();
        let mut written = Vec::new();
        let mut loud_note = String::new();
        let mut draft = None;
        for (rname, start, stop) in &ranges {
            let request = ripple_bridge::RenderRequest {
                start: (start * rate).round() as u64,
                frames: ((stop - start) * rate).round() as u64,
            };
            // (file name, its audio, whether it is the master)
            let mut files: Vec<(String, ripple_bridge::Rendered, bool)> = Vec::new();
            let lanes: Vec<usize> = list.iter().map(|s| s.lane).collect();
            let stem_name = |i: usize, s: &Stem| {
                crate::export::stem_name(
                    &pattern,
                    &title,
                    &s.name,
                    i + 1 + usize::from(master && job.matrix),
                    rname,
                    &date,
                    ext,
                )
            };
            let master_name = if job.matrix {
                crate::export::stem_name(&pattern, &title, "Master", 1, rname, &date, ext)
            } else {
                format!("{}.{ext}", ripple_native::project::suggested_name(&title))
            };
            if !job.with_fx && !lanes.is_empty() {
                // One pass: the master and every stem tapped after its fader.
                let (m, taps) = self.bridge.render_stems(&self.song, &request, &lanes)?;
                if master {
                    files.push((master_name.clone(), m, true));
                }
                for (i, (s, a)) in list.iter().zip(taps).enumerate() {
                    files.push((stem_name(i, s), a, false));
                }
            } else {
                if master {
                    let m = self.bridge.render(&self.song, &request)?;
                    files.push((master_name.clone(), m, true));
                }
                for (i, s) in list.iter().enumerate() {
                    let a = self.bridge.render(&soloed(&self.song, s.lane), &request)?;
                    files.push((stem_name(i, s), a, false));
                }
            }
            for (name, mut out, is_master) in files {
                let t = if is_master {
                    target
                } else if job.normalise {
                    loudness::Target::Peak
                } else {
                    loudness::Target::None
                };
                let (m, _) = loudness::to_target(&mut out.audio, t);
                let bytes = out.encode(format)?;
                let name = unique.name(&name);
                let path = ripple_native::export::folder_path(
                    dir.parent().unwrap_or(&dir),
                    "Exports",
                    &name,
                )
                .ok_or("the file has no name")?;
                let at = ripple_native::export::write_export(&path, &bytes)
                    .map_err(|e| e.to_string())?;
                if is_master && m.lufs.is_finite() {
                    loud_note = format!(
                        " · {:.1} LUFS, {:.1} dBTP",
                        m.lufs,
                        20.0 * m.true_peak.max(1e-9).log10()
                    );
                }
                if is_master && m.peak > 1.0 {
                    loud_note.push_str(" (it clipped: turn the master down, or pick a loudness)");
                }
                if is_master && job.draft && !job.matrix {
                    draft = Some((bytes, format.ext().1, name.clone(), stop - start));
                }
                written.push(at);
            }
        }
        if let Some((bytes, mime, name, secs)) = draft {
            self.make_draft(&bytes, mime, &name, secs)?;
        }
        let note = match written.as_slice() {
            [one] => format!("Exported {}{loud_note}", one.display()),
            many if job.matrix => format!(
                "Exported {} files ({} range{} × {per} track{}) to {}",
                many.len(),
                ranges.len(),
                if ranges.len() == 1 { "" } else { "s" },
                if per == 1 { "" } else { "s" },
                dir.display()
            ),
            many => format!("Exported {} files to {}", many.len(), dir.display()),
        };
        self.shell.log_note(note.clone());
        self.shell.last_export = written;
        Ok(note)
    }

    /// The export becomes the song's draft (Flowstate's finished track): its file kept with the
    /// song and `setDraft`, one undo step.
    pub fn make_draft(
        &mut self,
        bytes: &[u8],
        mime: &str,
        name: &str,
        seconds: f64,
    ) -> Result<(), String> {
        let t = crate::open::now_ms() as u64;
        let media = format!("m-draft-{t:x}");
        let mut file = Obj::new();
        file.insert("mime", Value::Str(mime.into()));
        file.insert("data", Value::Str(crate::devices::plugin::base64(bytes)));
        let mut set_file = Obj::new();
        set_file.insert("cmd", Value::Str("setFile".into()));
        set_file.insert("media", Value::Str(media.clone()));
        set_file.insert("file", Value::Obj(file));
        let mut set_draft = Obj::new();
        set_draft.insert("cmd", Value::Str("setDraft".into()));
        set_draft.insert("media", Value::Str(media));
        set_draft.insert("mime", Value::Str(mime.into()));
        set_draft.insert("seconds", Value::Num((seconds * 1000.0).round() / 1000.0));
        set_draft.insert("name", Value::Str(name.into()));
        let mut batch = Obj::new();
        batch.insert("cmd", Value::Str("batch".into()));
        batch.insert("label", Value::Str("Make the draft".into()));
        batch.insert(
            "cmds",
            Value::Arr(vec![Value::Obj(set_file), Value::Obj(set_draft)]),
        );
        self.apply(Value::Obj(batch))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// How long the song rings on after its last clip (exporter.js songEnd): 3 s when anything is
/// sent to a return, or a reverb, delay or plug-in may ring; 1 s with MIDI clips; else none.
#[cfg(not(target_arch = "wasm32"))]
fn song_tail(room: &Value, index: &crate::arrange::clips::Index) -> f64 {
    let tracks = room
        .get("tracks")
        .and_then(Value::as_arr)
        .cloned()
        .unwrap_or_default();
    let rings = tracks.iter().any(|t| {
        let sends = t
            .get("sends")
            .and_then(Value::as_arr)
            .is_some_and(|s| s.iter().any(|x| x.as_f64().is_some_and(|v| v > 0.0)));
        let plugins = t
            .get("plugins")
            .and_then(Value::as_arr)
            .is_some_and(|p| !p.is_empty());
        let fx = t.get("devices").and_then(Value::as_arr).is_some_and(|d| {
            d.iter().any(|d| {
                matches!(
                    d.get("kind").and_then(Value::as_str),
                    Some("reverb" | "delay")
                ) && !matches!(d.get("on"), Some(Value::Bool(false)))
            })
        });
        sends || plugins || fx
    });
    if rings {
        3.0
    } else if index.lanes.iter().flatten().any(|e| e.is_midi()) {
        1.0
    } else {
        0.0
    }
}

/// A copy of the song with only `lane` soloed (its stem, through the returns and the master):
/// a track, group or return (`RETURN_LANE + r`; stems.js soloJob).
#[cfg(not(target_arch = "wasm32"))]
fn soloed(song: &ripple_song::Song, lane: usize) -> ripple_song::Song {
    use crate::automation::RETURN_LANE;
    let mut s = song.clone();
    let lanes: Vec<f64> = s
        .room()
        .get("tracks")
        .and_then(Value::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|t| t.get("lane").and_then(Value::as_f64))
                .collect()
        })
        .unwrap_or_default();
    let solo = |on: bool| {
        let mut changes = Obj::new();
        changes.insert("solo", Value::Bool(on));
        Value::Obj(changes)
    };
    for l in lanes {
        let mut c = Obj::new();
        c.insert("cmd", Value::Str("setTrack".into()));
        c.insert("lane", Value::Num(l));
        c.insert("changes", solo(l as usize == lane));
        let _ = s.apply_quiet(&Value::Obj(c));
    }
    let n = crate::mixer::model::Model::of(&s).returns.len();
    for r in 0..n {
        let mut c = Obj::new();
        c.insert("cmd", Value::Str("setReturn".into()));
        c.insert("index", Value::Num(r as f64));
        c.insert("changes", solo(RETURN_LANE + r == lane));
        let _ = s.apply_quiet(&Value::Obj(c));
    }
    s
}

/// The kind of device `id` on `lane`'s track (top level or inside a rack's chains).
fn device_kind(room: &Value, lane: usize, id: &str) -> Option<String> {
    fn find(list: &[Value], id: &str) -> Option<String> {
        for d in list {
            if d.get("id").and_then(Value::as_str) == Some(id) {
                return d.get("kind").and_then(Value::as_str).map(String::from);
            }
            for c in d
                .get("chains")
                .and_then(Value::as_arr)
                .into_iter()
                .flatten()
            {
                if let Some(k) = c
                    .get("devices")
                    .and_then(Value::as_arr)
                    .and_then(|l| find(l, id))
                {
                    return Some(k);
                }
            }
        }
        None
    }
    let tracks = room.get("tracks")?.as_arr()?;
    let t = tracks
        .iter()
        .find(|t| t.get("lane").and_then(Value::as_f64) == Some(lane as f64))?;
    if let Some(k) = t
        .get("devices")
        .and_then(Value::as_arr)
        .and_then(|l| find(l, id))
    {
        return Some(k);
    }
    let inst = t.get("instrument")?;
    (inst.get("id").and_then(Value::as_str) == Some(id))
        .then(|| inst.get("kind").and_then(Value::as_str).map(String::from))
        .flatten()
}
