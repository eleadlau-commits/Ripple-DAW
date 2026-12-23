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
                self.shell.export.open = true;
                self.shell.export.note = None;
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
        let choices = crate::export::Choices {
            tracks: self
                .mirror
                .tracks()
                .iter()
                .map(|r| (r.lane, r.name.clone()))
                .collect(),
            has_loop: crate::arrange::menus::LoopState::of_room(self.mirror.song().room()).has(),
            has_selection: self.view.arrange.sel.time.is_some_and(|t| t.is_range()),
        };
        if let Some(job) = self.shell.export.ui(ctx, &choices) {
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

    /// Renders and writes an export; the note for the status line.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn run_export(&mut self, job: &crate::export::Job) -> Result<String, String> {
        use crate::export::{loudness, stem_name, Range, Source};
        let room = self.mirror.song().room().clone();
        let index = crate::arrange::clips::Index::of(self.mirror.song());
        let (start, end) = match job.range {
            Range::Song => (0.0, index.end + song_tail(&room, &index)),
            Range::Loop => {
                let l = crate::arrange::menus::LoopState::of_room(&room);
                (l.start, l.end)
            }
            Range::Selection => self
                .view
                .arrange
                .sel
                .time
                .map(|t| (t.start, t.end))
                .unwrap_or((0.0, 0.0)),
        };
        if end <= start {
            return Err("there is nothing to render in that range".into());
        }
        let rate = crate::bridge::RATE;
        let request = ripple_bridge::RenderRequest {
            start: (start * rate).round() as u64,
            frames: ((end - start) * rate).round() as u64,
        };
        let format = crate::export::format_of(&job.format);
        let ext = format.ext().0;
        let target = match job.loudness.as_str() {
            "none" => loudness::Target::None,
            "peak" => loudness::Target::Peak,
            n => loudness::Target::Lufs(n.parse().unwrap_or(-14.0)),
        };
        let title = self.mirror.title();
        let dir = self.exports_dir();
        let w = crate::help::report::utc_now();
        let date = format!("{:04}-{:02}-{:02}", w.0, w.1, w.2);
        self.keep_plugin_states();
        // What is rendered: the master, or each stem (the track soloed, the rest not).
        let rows: Vec<(usize, String)> = self
            .mirror
            .tracks()
            .iter()
            .map(|r| (r.lane, r.name.clone()))
            .collect();
        let lanes: Vec<(usize, String)> = match job.source {
            Source::Master => Vec::new(),
            Source::All => rows
                .iter()
                .filter(|(l, _)| index.lanes.get(*l).is_some_and(|v| !v.is_empty()))
                .cloned()
                .collect(),
            Source::Selected => {
                let sel = self.view.arrange.sel.lanes_or(self.view.selected);
                rows.iter()
                    .filter(|(l, _)| sel.contains(l))
                    .cloned()
                    .collect()
            }
            Source::Track(lane) => rows.iter().filter(|(l, _)| *l == lane).cloned().collect(),
        };
        if job.source != Source::Master && lanes.is_empty() {
            return Err("no tracks to export: pick tracks with clips on them".into());
        }
        let mut written = Vec::new();
        let mut loud_note = String::new();
        let renders: Vec<(Option<usize>, String)> = if lanes.is_empty() {
            vec![(
                None,
                format!("{}.{ext}", ripple_native::project::suggested_name(&title)),
            )]
        } else {
            lanes
                .iter()
                .enumerate()
                .map(|(i, (l, n))| {
                    (
                        Some(*l),
                        stem_name(&job.pattern, &title, n, i + 1, job.range.name(), &date, ext),
                    )
                })
                .collect()
        };
        let mut draft = None;
        for (lane, name) in renders {
            let song = match lane {
                None => self.song.clone(),
                Some(l) => soloed(&self.song, l),
            };
            let mut out = self.bridge.render(&song, &request)?;
            let (m, _) = loudness::to_target(&mut out.audio, target);
            let bytes = out.encode(format)?;
            let path =
                ripple_native::export::folder_path(dir.parent().unwrap_or(&dir), "Exports", &name)
                    .ok_or("the file has no name")?;
            let at =
                ripple_native::export::write_export(&path, &bytes).map_err(|e| e.to_string())?;
            if m.lufs.is_finite() {
                loud_note = format!(
                    " · {:.1} LUFS, {:.1} dBTP",
                    m.lufs,
                    20.0 * m.true_peak.max(1e-9).log10()
                );
            }
            if m.peak > 1.0 {
                loud_note.push_str(" (it clipped: turn the master down, or pick a loudness)");
            }
            if lane.is_none() && job.draft {
                draft = Some((bytes, format.ext().1, name.clone()));
            }
            written.push(at);
        }
        if let Some((bytes, mime, name)) = draft {
            self.make_draft(&bytes, mime, &name, end - start)?;
        }
        let note = match written.as_slice() {
            [one] => format!("Exported {}{loud_note}", one.display()),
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

/// A copy of the song with only `lane` soloed (its stem, through the returns and the master).
#[cfg(not(target_arch = "wasm32"))]
fn soloed(song: &ripple_song::Song, lane: usize) -> ripple_song::Song {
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
    for l in lanes {
        let mut changes = Obj::new();
        changes.insert("solo", Value::Bool(l as usize == lane));
        let mut c = Obj::new();
        c.insert("cmd", Value::Str("setTrack".into()));
        c.insert("lane", Value::Num(l));
        c.insert("changes", Value::Obj(changes));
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
