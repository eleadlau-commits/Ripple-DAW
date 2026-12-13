//! The Workspace: the song, its mirror, the engine bridge and the views, as one egui app.
//!
//! Every change is a ripple-song command run on the song (never an edit of the mirror); after
//! each, the song's op log goes to the engine and is replayed on the mirror, which is all the
//! views read. Undo and redo are the song's own.

use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Response, Sense, Stroke, Ui};
use egui::{Role, Vec2, WidgetInfo};
use ripple_song::json::{parse, Value};
use ripple_song::{Error, Song};

use crate::audio_setup::AudioPanel;
use crate::bridge::{self, Bridge, NullBridge, SongChange, RATE};
use crate::commands::{Commands, Place};
use crate::meter::{self, Stereo};
use crate::mirror::{Mirror, TrackRow};
use crate::open;
use crate::tokens::{self as t};

/// The commands this build runs (the rest of the list is shown in the palette, dimmed).
///
/// Not yet: Insert MIDI track (ripple-song asks the device registry for a MIDI track's
/// instrument, and the native registry from the devices' manifests comes with N2).
pub const USABLE: [&str; 19] = [
    "play",
    "metronome",
    "audio-setup",
    "home",
    "undo",
    "redo",
    "palette",
    "up",
    "down",
    "insert-track",
    "delete-track",
    "group",
    "ungroup",
    "fold",
    "mute",
    "solo",
    "new",
    "open",
    "save",
];

/// What the views show that isn't the song: the selected track, the track height, the scroll.
#[derive(Clone, Debug)]
pub struct View {
    pub selected: usize,
    pub track_h: f32,
    /// Where the track list is scrolled to (read back each frame).
    pub scroll_y: f32,
    /// A scroll to make on the next frame (the bench's script, a moved selection).
    pub scroll_to: Option<f32>,
    reveal_selected: bool,
}

impl Default for View {
    fn default() -> Self {
        View {
            selected: 0,
            track_h: t::TRACK_H,
            scroll_y: 0.0,
            scroll_to: None,
            reveal_selected: false,
        }
    }
}

/// The command palette's state.
#[derive(Default)]
struct Palette {
    open: bool,
    query: String,
    /// The highlighted row of the results.
    at: usize,
    focus: bool,
}

/// The path prompt (Open and Save where there is no system dialog).
#[cfg(not(target_arch = "wasm32"))]
struct PathPrompt {
    save: bool,
    text: String,
}

/// The bytes of files dropped on the page, as the browser reads them (or why it couldn't).
#[cfg(target_arch = "wasm32")]
type Dropped = std::rc::Rc<std::cell::RefCell<Vec<Result<Vec<u8>, String>>>>;

pub struct Workspace {
    song: Song,
    mirror: Mirror,
    bridge: Box<dyn Bridge>,
    /// The metronome (this computer's, not the song's: as the page's `ui.metronome`).
    metronome: bool,
    /// The master meter, fed from the engine every frame.
    master: Stereo,
    audio: AudioPanel,
    /// In the browser: the output's latency in ms once the sound runs (`Some(None)` before);
    /// `None` on the desktop. The browser shell sets it.
    pub web_audio: Option<Option<f64>>,
    pub commands: Commands,
    pub view: View,
    palette: Palette,
    status: String,
    #[cfg(not(target_arch = "wasm32"))]
    path: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    prompt: Option<PathPrompt>,
    /// Files dropped on the page, as the browser read them.
    #[cfg(target_arch = "wasm32")]
    dropped: Dropped,
}

impl Workspace {
    /// The Workspace on `song`, playing through `bridge`.
    pub fn new(song: Song, bridge: Box<dyn Bridge>) -> Workspace {
        let mut w = Workspace {
            mirror: Mirror::of(&song),
            song,
            bridge,
            metronome: false,
            master: Stereo::default(),
            audio: AudioPanel::default(),
            web_audio: None,
            commands: Commands::standard(),
            view: View::default(),
            palette: Palette::default(),
            status: String::new(),
            #[cfg(not(target_arch = "wasm32"))]
            path: None,
            #[cfg(not(target_arch = "wasm32"))]
            prompt: None,
            #[cfg(target_arch = "wasm32")]
            dropped: Default::default(),
        };
        w.song.set_logging(true);
        let _ = w.song.take_log();
        w.bridge.open_song(&w.song);
        w.note_skipped();
        w
    }

    /// The demo song on `bridge`.
    pub fn demo_on(bridge: Box<dyn Bridge>) -> Workspace {
        let song = open::open_text(open::DEMO).expect("the demo song opens");
        Workspace::new(song, bridge)
    }

    /// The demo song on the null engine (tests, the browser's first song).
    pub fn demo() -> Workspace {
        Workspace::demo_on(Box::new(NullBridge::default()))
    }

    /// Says in the status line what the engine doesn't play of this song yet.
    fn note_skipped(&mut self) {
        let skipped = self.bridge.skipped();
        if !skipped.is_empty() {
            self.status = format!("Not played yet: {}", skipped.join(", "));
        }
    }

    /// Opens another song in place of this one.
    pub fn load(&mut self, mut song: Song) {
        song.set_logging(true);
        let _ = song.take_log();
        self.song = song;
        self.mirror = Mirror::of(&self.song);
        self.bridge.stop();
        self.bridge.locate(0);
        self.bridge.open_song(&self.song);
        self.master = Stereo::default();
        self.view = View::default();
        self.status = format!("Opened {}", self.mirror.title());
        self.note_skipped();
    }

    /// Opens a song file or folder (desktop).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        let (song, save) = open::open_path(path)?;
        self.load(song);
        self.path = Some(save);
        Ok(())
    }

    pub fn song(&self) -> &Song {
        &self.song
    }
    pub fn mirror(&self) -> &Mirror {
        &self.mirror
    }
    /// The track list's rows, as the mirror reads them.
    pub fn tracks(&mut self) -> &[TrackRow] {
        self.mirror.tracks()
    }
    pub fn bridge(&self) -> &dyn Bridge {
        self.bridge.as_ref()
    }
    pub fn bridge_mut(&mut self) -> &mut dyn Bridge {
        self.bridge.as_mut()
    }
    /// The master meter as shown.
    pub fn master_meter(&self) -> &Stereo {
        &self.master
    }
    pub fn metronome(&self) -> bool {
        self.metronome
    }
    pub fn audio_setup_open(&self) -> bool {
        self.audio.open
    }
    /// The playhead, seconds.
    pub fn playhead(&self) -> f64 {
        self.bridge.transport().position / RATE
    }
    pub fn set_status(&mut self, text: String) {
        self.status = text;
    }
    pub fn status(&self) -> &str {
        &self.status
    }
    pub fn palette_open(&self) -> bool {
        self.palette.open
    }

    /// Whether this build runs the command.
    pub fn usable(&self, id: &str) -> bool {
        if cfg!(target_arch = "wasm32") && (id == "open" || id == "save") {
            // The browser opens a song dropped on the page; saving comes with the browser's
            // file handling (N5).
            return false;
        }
        USABLE.contains(&id)
    }

    /// The places whose keys work now (only the arrangement's, until the editors come).
    fn active(place: Place) -> bool {
        place == Place::Global
    }

    /// Runs a ripple-song command as one undo step, then lets the engine and the mirror follow.
    pub fn apply(&mut self, cmd: Value) -> Result<Value, Error> {
        let r = self.song.apply(&cmd);
        let mut change = SongChange::ops(self.song.take_log());
        if let Ok(answer) = &r {
            change.note_answer(answer);
        }
        self.follow_change(change);
        r
    }

    /// The song's ops since last asked: to the engine, then replayed on the mirror (made anew if
    /// it ever lost step).
    fn follow(&mut self) {
        let change = SongChange::ops(self.song.take_log());
        self.follow_change(change);
    }

    /// A change to the engine (with the renumberings its command answered), then the mirror.
    fn follow_change(&mut self, change: SongChange) {
        if change.ops.is_empty() {
            return;
        }
        self.bridge.song_changed(&self.song, &change);
        if self.mirror.replay(change.ops).is_err() {
            self.mirror = Mirror::of(&self.song);
        }
    }

    fn selected_row(&mut self) -> Option<TrackRow> {
        let sel = self.view.selected;
        self.mirror.tracks().get(sel).cloned()
    }

    /// Runs a command of the list by id. Whether it ran.
    pub fn run(&mut self, id: &str) -> bool {
        if !self.usable(id) {
            if let Some(c) = self.commands.get(id) {
                self.status = format!("{} isn't in this build yet", c.name);
            }
            return false;
        }
        let sel = self.view.selected;
        let lane = Value::Num(sel as f64);
        let result: Result<(), String> = match id {
            "play" => {
                if self.bridge.transport().playing {
                    self.bridge.stop();
                } else {
                    self.master.reset_heard();
                    self.bridge.play();
                }
                Ok(())
            }
            "home" => {
                self.bridge.locate(0);
                Ok(())
            }
            "metronome" => {
                self.metronome = !self.metronome;
                self.bridge.set_metronome(self.metronome);
                self.status = format!("Metronome {}", if self.metronome { "on" } else { "off" });
                Ok(())
            }
            "audio-setup" => {
                self.audio.show(self.bridge.as_ref());
                Ok(())
            }
            "undo" => {
                let label = self.song.undo();
                self.follow();
                self.status = match label {
                    Some(l) => format!("Undid {l}"),
                    None => "Nothing to undo".into(),
                };
                Ok(())
            }
            "redo" => {
                let label = self.song.redo();
                self.follow();
                self.status = match label {
                    Some(l) => format!("Redid {l}"),
                    None => "Nothing to redo".into(),
                };
                Ok(())
            }
            "palette" => {
                self.toggle_palette();
                Ok(())
            }
            "up" | "down" => {
                self.step_selection(if id == "up" { -1 } else { 1 });
                Ok(())
            }
            "insert-track" => self
                .command(obj(&[
                    ("cmd", "insertTrack".into()),
                    ("lane", Value::Num(sel as f64 + 1.0)),
                    ("label", "Insert track".into()),
                ]))
                .map(|_| {
                    self.view.selected = sel + 1;
                    self.view.reveal_selected = true;
                }),
            "delete-track" => self
                .command(obj(&[
                    ("cmd", "deleteTracks".into()),
                    ("lanes", Value::Arr(vec![lane])),
                    ("label", "Delete track".into()),
                ]))
                .map(|_| {
                    let n = self.mirror.tracks().len();
                    self.view.selected = sel.min(n.saturating_sub(1));
                }),
            "group" => self.command(obj(&[
                ("cmd", "groupTracks".into()),
                ("lanes", Value::Arr(vec![lane])),
                ("label", "Group".into()),
            ])),
            "ungroup" | "fold" => match self.selected_row() {
                Some(r) if r.group => self.command(if id == "ungroup" {
                    obj(&[
                        ("cmd", "ungroup".into()),
                        ("lane", lane),
                        ("label", "Ungroup".into()),
                    ])
                } else {
                    let label = if r.folded {
                        "Unfold group"
                    } else {
                        "Fold group"
                    };
                    obj(&[
                        ("cmd", "setTrack".into()),
                        ("lane", lane),
                        ("changes", obj(&[("folded", Value::Bool(!r.folded))])),
                        ("label", label.into()),
                    ])
                }),
                _ => Err("Select a group first".into()),
            },
            "mute" | "solo" => match self.selected_row() {
                Some(r) => {
                    let on = if id == "mute" { r.mute } else { r.solo };
                    let label = match (id, on) {
                        ("mute", false) => "Mute",
                        ("mute", true) => "Unmute",
                        (_, false) => "Solo",
                        _ => "Unsolo",
                    };
                    self.command(obj(&[
                        ("cmd", "setTrack".into()),
                        ("lane", lane),
                        ("changes", obj(&[(id, Value::Bool(!on))])),
                        ("label", label.into()),
                    ]))
                }
                None => Ok(()),
            },
            "new" => {
                self.load(open::new_song());
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.path = None;
                }
                self.status = "New song".into();
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            "open" => {
                self.ask_open();
                Ok(())
            }
            #[cfg(not(target_arch = "wasm32"))]
            "save" => self.save(),
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.status = e;
        }
        true
    }

    fn command(&mut self, cmd: Value) -> Result<(), String> {
        self.apply(cmd).map(|_| ()).map_err(|e| e.to_string())
    }

    /// Moves the selection to the next shown track up or down.
    fn step_selection(&mut self, by: i32) {
        let sel = self.view.selected;
        let rows = self.mirror.tracks();
        let shown: Vec<usize> = rows.iter().filter(|r| !r.hidden).map(|r| r.lane).collect();
        let at = shown.iter().position(|l| *l >= sel).unwrap_or(0);
        let next = (at as i32 + by).clamp(0, shown.len() as i32 - 1) as usize;
        if let Some(l) = shown.get(next) {
            self.view.selected = *l;
            self.view.reveal_selected = true;
        }
    }

    fn toggle_palette(&mut self) {
        self.palette.open = !self.palette.open;
        if self.palette.open {
            self.palette.query.clear();
            self.palette.at = 0;
            self.palette.focus = true;
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn ask_open(&mut self) {
        #[cfg(windows)]
        {
            if let Some(p) = rfd::FileDialog::new()
                .add_filter("Song", &["ripple", "briktion"])
                .pick_file()
            {
                if let Err(e) = self.open_path(&p) {
                    self.status = e;
                }
            }
        }
        #[cfg(not(windows))]
        {
            self.prompt = Some(PathPrompt {
                save: false,
                text: String::new(),
            });
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn save(&mut self) -> Result<(), String> {
        match self.path.clone() {
            Some(p) => {
                open::save_path(&self.song, &p)?;
                self.status = format!("Saved {}", p.display());
                Ok(())
            }
            None => {
                #[cfg(windows)]
                {
                    let title = self.mirror.title();
                    if let Some(p) = rfd::FileDialog::new()
                        .add_filter("Song", &["ripple"])
                        .set_file_name(format!("{title}.ripple"))
                        .save_file()
                    {
                        self.path = Some(p);
                        return self.save();
                    }
                }
                #[cfg(not(windows))]
                {
                    self.prompt = Some(PathPrompt {
                        save: true,
                        text: format!("{}.ripple", self.mirror.title()),
                    });
                }
                Ok(())
            }
        }
    }

    // ---- Keys ----

    /// Runs the commands the frame's key presses name, taking those presses out of the input
    /// (so a focused button doesn't also take Space).
    fn keys(&mut self, ctx: &egui::Context) {
        let typing = ctx.egui_wants_keyboard_input();
        let palette_open = self.palette.open || self.audio.open;
        let mut run = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                let Some(c) = self.commands.for_key(*key, *modifiers, Workspace::active) else {
                    return true;
                };
                // While typing (the palette's field, a path) only the palette's own keys work.
                if (typing || palette_open) && c.id != "palette" {
                    return true;
                }
                run.push(c.id.clone());
                false
            });
        });
        for id in run {
            self.run(&id);
        }
    }

    // ---- Drawing ----

    /// The whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.bridge.poll();
        let m = self.bridge.meters();
        self.master.feed(m.master, ctx.input(|i| i.stable_dt));
        self.dropped(&ctx);
        self.keys(&ctx);
        egui::Panel::top("transport")
            .exact_size(t::BAR_H)
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .inner_margin(egui::Margin::symmetric(t::PAD as i8, 0))
                    .stroke(Stroke::new(1.0, t::LINE)),
            )
            .show(ui, |ui| self.transport_bar(ui));
        egui::Panel::bottom("status")
            .exact_size(24.0)
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .inner_margin(egui::Margin::symmetric(t::PAD as i8, 0)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(&self.status)
                            .font(t::small())
                            .color(t::MUTED),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let name = bridge::describe(self.bridge.as_ref());
                        let b = ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(&name).font(t::small()).color(t::QUIET),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Audio setup: the driver and buffer");
                        b.widget_info(|| {
                            let mut i = WidgetInfo::labeled(Role::Button, true, "Audio setup");
                            i.current_text_value = Some(name.clone());
                            i
                        });
                        if b.clicked() {
                            self.run("audio-setup");
                        }
                    });
                });
            });
        egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(t::BG))
            .show(ui, |ui| self.track_list(ui));
        self.palette_ui(&ctx);
        self.audio.ui(&ctx, self.bridge.as_mut(), self.web_audio);
        #[cfg(not(target_arch = "wasm32"))]
        self.prompt_ui(&ctx);
        if self.bridge.transport().playing || self.master.moving() {
            ctx.request_repaint();
        }
    }

    /// Songs dropped on the window: opened from their path (the desktop) or their bytes, read
    /// as the browser hands them over (a frame or two later).
    fn dropped(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        for f in files {
            #[cfg(not(target_arch = "wasm32"))]
            if let Err(e) = self.open_path(f.path()) {
                self.status = e;
            }
            #[cfg(target_arch = "wasm32")]
            {
                let slot = self.dropped.clone();
                let ctx = ctx.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let r = f.bytes_async().await;
                    slot.borrow_mut().push(r);
                    ctx.request_repaint();
                });
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let read: Vec<_> = self.dropped.borrow_mut().drain(..).collect();
            for r in read {
                match r.and_then(|b| {
                    String::from_utf8(b).map_err(|_| "This isn't a Ripple room file.".to_string())
                }) {
                    Ok(text) => match open::open_text(&text) {
                        Ok(song) => self.load(song),
                        Err(e) => self.status = e,
                    },
                    Err(e) => self.status = e,
                }
            }
        }
    }

    fn transport_bar(&mut self, ui: &mut Ui) {
        let tr = self.bridge.transport();
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                egui::RichText::new("Ripple Workspace")
                    .strong()
                    .color(t::TEXT),
            );
            ui.add_space(t::GAP);
            if icon_button(ui, Icon::Home, "Back to the start", false, true).clicked() {
                self.run("home");
            }
            if icon_button(ui, Icon::Play, "Play", tr.playing, true).clicked() && !tr.playing {
                self.run("play");
            }
            if icon_button(ui, Icon::Stop, "Stop", false, true).clicked() {
                if tr.playing {
                    self.run("play");
                } else {
                    self.run("home");
                }
            }
            ui.add_space(t::GAP);
            readout(ui, "Position", &clock(tr.position / RATE), 110.0);
            readout(ui, "Tempo", &format!("{:.2}", self.mirror.bpm()), 70.0);
            if icon_button(ui, Icon::Metronome, "Metronome", self.metronome, true).clicked() {
                self.run("metronome");
            }
            ui.add_space(t::GAP);
            meter::stereo_meter(ui, "Master level", &self.master, Vec2::new(72.0, 8.0));
            ui.add_space(t::GAP);
            let can_undo = self.song.can_undo();
            let can_redo = self.song.can_redo();
            if icon_button(ui, Icon::Undo, "Undo", false, can_undo).clicked() {
                self.run("undo");
            }
            if icon_button(ui, Icon::Redo, "Redo", false, can_redo).clicked() {
                self.run("redo");
            }
            ui.add_space(t::GAP);
            ui.label(
                egui::RichText::new(self.mirror.title())
                    .strong()
                    .color(t::TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let keys = self
                    .commands
                    .get("palette")
                    .map(|c| c.keys_label())
                    .unwrap_or_default();
                let b = ui
                    .add(egui::Button::new("Commands").right_text(
                        egui::RichText::new(keys.split(", ").next().unwrap_or("")).color(t::QUIET),
                    ))
                    .on_hover_text("Show all commands (the command palette)");
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Commands"));
                if b.clicked() {
                    self.run("palette");
                }
            });
        });
    }

    /// The tracks: one row each (a folded group's hidden), names and colours, groups indented.
    fn track_list(&mut self, ui: &mut Ui) {
        let h = self.view.track_h.max(t::TRACK_H_MIN);
        let rows: Vec<TrackRow> = self
            .mirror
            .tracks()
            .iter()
            .filter(|r| !r.hidden)
            .cloned()
            .collect();
        let mut area = egui::ScrollArea::vertical()
            .id_salt("tracks")
            .auto_shrink([false, false]);
        if self.view.reveal_selected {
            self.view.reveal_selected = false;
            if let Some(i) = rows.iter().position(|r| r.lane == self.view.selected) {
                let top = i as f32 * h;
                let seen = ui.available_height() - h;
                if top < self.view.scroll_y {
                    self.view.scroll_to = Some(top);
                } else if top > self.view.scroll_y + seen {
                    self.view.scroll_to = Some(top - seen);
                }
            }
        }
        if let Some(y) = self.view.scroll_to.take() {
            area = area.vertical_scroll_offset(y.max(0.0));
        }
        let mut clicked = None;
        let out = area.show_rows(ui, h, rows.len(), |ui, range| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for i in range {
                let r = &rows[i];
                if track_row(ui, r, h, r.lane == self.view.selected, i).clicked() {
                    clicked = Some(r.lane);
                }
            }
        });
        self.view.scroll_y = out.state.clamped_offset().y;
        playhead(ui, out.inner_rect, self.playhead());
        if let Some(l) = clicked {
            self.view.selected = l;
        }
    }

    fn palette_ui(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let hits: Vec<(String, String, String, bool)> = self
            .commands
            .search(&self.palette.query, |id| self.usable(id))
            .into_iter()
            .map(|c| {
                (
                    c.id.clone(),
                    c.name.clone(),
                    c.keys_label(),
                    self.usable(&c.id),
                )
            })
            .collect();
        let mut run = None;
        let (down, up, enter, escape) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if down {
            self.palette.at = (self.palette.at + 1).min(hits.len().saturating_sub(1));
        }
        if up {
            self.palette.at = self.palette.at.saturating_sub(1);
        }
        if enter {
            if let Some(h) = hits.get(self.palette.at) {
                run = Some(h.0.clone());
            }
        }
        // Anchored at the top and always the same height, so it never moves while typing.
        let id = Id::unique("palette");
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, [0.0, 72.0]))
            .frame(
                egui::Frame::new()
                    .fill(t::PANEL)
                    .stroke(Stroke::new(1.0, t::LINE))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(12)),
            )
            .show(ctx, |ui| {
                ui.set_width(560.0);
                let title = ui.label(egui::RichText::new("Commands").strong());
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.palette.query)
                        .hint_text("Search commands")
                        .desired_width(f32::INFINITY),
                );
                let field = field.labelled_by(title.id);
                if self.palette.focus {
                    field.request_focus();
                    self.palette.focus = false;
                }
                if field.changed() {
                    self.palette.at = 0;
                }
                ui.add_space(6.0);
                egui::ScrollArea::vertical()
                    .id_salt("palette-list")
                    .max_height(360.0)
                    .min_scrolled_height(360.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (i, (id, name, keys, usable)) in hits.iter().enumerate() {
                            let here = i == self.palette.at;
                            let text = egui::RichText::new(name).color(if *usable {
                                t::TEXT
                            } else {
                                t::QUIET
                            });
                            let b = ui.add_sized(
                                [ui.available_width(), 26.0],
                                egui::Button::selectable(here, text)
                                    .right_text(egui::RichText::new(keys).color(t::MUTED)),
                            );
                            b.widget_info(|| WidgetInfo::labeled(Role::Button, *usable, name));
                            mark_selected(&b, here);
                            if here && (down || up) {
                                b.scroll_to_me(None);
                            }
                            if b.clicked() {
                                run = Some(id.clone());
                            }
                        }
                        if hits.is_empty() {
                            ui.label(
                                egui::RichText::new("No command has that name").color(t::QUIET),
                            );
                        }
                    });
            });
        if escape || modal.should_close() {
            self.palette.open = false;
        }
        if let Some(id) = run {
            self.palette.open = false;
            self.run(&id);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.prompt.as_mut() else {
            return;
        };
        let mut done = None;
        let save = p.save;
        let modal = egui::Modal::new(Id::unique("path-prompt")).show(ctx, |ui| {
            ui.set_width(520.0);
            let title = ui.label(
                egui::RichText::new(if save {
                    "Save the song as"
                } else {
                    "Open a song (a .ripple or .briktion file, or a song's folder)"
                })
                .strong(),
            );
            let field = ui
                .add(
                    egui::TextEdit::singleline(&mut p.text)
                        .hint_text("Path")
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(title.id);
            if !field.has_focus() && p.text.is_empty() {
                field.request_focus();
            }
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            ui.horizontal(|ui| {
                if ui.button(if save { "Save" } else { "Open" }).clicked() || enter {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
            });
        });
        if modal.should_close() {
            done = Some(false);
        }
        match done {
            Some(true) => {
                let text = self.prompt.take().map(|p| p.text).unwrap_or_default();
                let path = std::path::PathBuf::from(text.trim());
                let r = if save {
                    self.path = Some(path);
                    self.save()
                } else {
                    self.open_path(&path)
                };
                if let Err(e) = r {
                    self.status = e;
                }
            }
            Some(false) => self.prompt = None,
            None => {}
        }
    }
}

/// Tells AccessKit whether a row (a track, a palette hit) is the selected one.
fn mark_selected(resp: &Response, selected: bool) {
    resp.ctx
        .accesskit_node_builder(resp.id, |b| b.set_selected(selected));
}

/// `{k: v, ...}`.
fn obj(fields: &[(&str, Value)]) -> Value {
    let mut o = ripple_song::Obj::new();
    for (k, v) in fields {
        o.insert(*k, v.clone());
    }
    Value::Obj(o)
}

/// A command as JSON text (tests).
pub fn cmd(text: &str) -> Value {
    parse(text).expect("a command's JSON")
}

/// `m:ss.mmm`.
pub fn clock(seconds: f64) -> String {
    let ms = (seconds.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}.{:03}", ms / 60_000, (ms / 1000) % 60, ms % 1000)
}

/// The icons the transport draws (shapes, not glyphs: the same on every platform).
#[derive(Clone, Copy)]
pub enum Icon {
    Metronome,
    Home,
    Play,
    Stop,
    Undo,
    Redo,
}

/// A square transport button: its icon painted in the tokens' colours, its name for AccessKit
/// and the tooltip; `on` lit in the accent (Play while playing).
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, on: bool, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0, 32.0), Sense::click());
    let resp = if enabled {
        resp
    } else {
        resp.interact(Sense::hover())
    };
    let resp = resp.on_hover_text(name);
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, enabled, name);
        info.selected = Some(on);
        info
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (fill, stroke, fg) = if on {
            (t::ACCENT, t::ACCENT, t::ON_ACCENT)
        } else if !enabled {
            (t::PANEL_2, t::LINE, t::QUIET)
        } else if resp.hovered() {
            (t::PANEL_2, t::LINE_HOVER, t::TEXT)
        } else {
            (t::PANEL_2, t::LINE, t::TEXT)
        };
        let rect = if resp.is_pointer_button_down_on() && enabled {
            rect.translate(Vec2::new(0.0, 1.0))
        } else {
            rect
        };
        p.rect(
            rect,
            CornerRadius::same(t::RADIUS),
            fill,
            Stroke::new(1.0, stroke),
            egui::StrokeKind::Inside,
        );
        draw_icon(p, icon, rect.center(), fg);
        if resp.has_focus() {
            p.rect_stroke(
                rect.expand(2.0),
                CornerRadius::same(t::RADIUS + 2),
                Stroke::new(1.0, t::ACCENT),
                egui::StrokeKind::Outside,
            );
        }
    }
    resp
}

fn draw_icon(p: &egui::Painter, icon: Icon, c: egui::Pos2, fg: Color32) {
    use egui::{pos2, Shape};
    let s = Stroke::new(1.6, fg);
    match icon {
        Icon::Metronome => {
            // A pyramid's outline and its pendulum.
            p.add(Shape::closed_line(
                vec![
                    pos2(c.x - 2.5, c.y - 7.0),
                    pos2(c.x + 2.5, c.y - 7.0),
                    pos2(c.x + 6.0, c.y + 7.0),
                    pos2(c.x - 6.0, c.y + 7.0),
                ],
                s,
            ));
            p.line_segment([pos2(c.x, c.y + 4.0), pos2(c.x + 5.0, c.y - 6.0)], s);
        }
        Icon::Play => {
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x - 4.0, c.y - 6.0),
                    pos2(c.x + 6.0, c.y),
                    pos2(c.x - 4.0, c.y + 6.0),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        Icon::Stop => {
            p.rect_filled(
                Rect::from_center_size(c, Vec2::splat(10.0)),
                CornerRadius::same(1),
                fg,
            );
        }
        Icon::Home => {
            p.rect_filled(
                Rect::from_center_size(pos2(c.x - 5.0, c.y), Vec2::new(2.0, 12.0)),
                CornerRadius::ZERO,
                fg,
            );
            p.add(Shape::convex_polygon(
                vec![
                    pos2(c.x + 5.0, c.y - 6.0),
                    pos2(c.x + 5.0, c.y + 6.0),
                    pos2(c.x - 3.0, c.y),
                ],
                fg,
                Stroke::NONE,
            ));
        }
        Icon::Undo | Icon::Redo => {
            let dir = if matches!(icon, Icon::Undo) {
                1.0
            } else {
                -1.0
            };
            // An arc over the top, its arrowhead at the start.
            let pts: Vec<egui::Pos2> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 12.0);
                    pos2(c.x - dir * 5.0 * a.cos(), c.y + 2.0 - 5.0 * a.sin())
                })
                .collect();
            let tip = pts[0];
            p.add(Shape::line(pts, s));
            p.add(Shape::convex_polygon(
                vec![
                    pos2(tip.x - 3.5, tip.y),
                    pos2(tip.x + 3.5, tip.y),
                    pos2(tip.x, tip.y + 4.0),
                ],
                fg,
                Stroke::NONE,
            ));
        }
    }
}

/// How far the playhead goes a second across the lanes, until the arrangement's timeline (with
/// its own zoom) draws it.
pub const PX_PER_SECOND: f32 = 40.0;

/// The playhead across the track list's lanes (right of the headers), at `seconds`; AccessKit
/// reads it as a status named "Playhead", its value in seconds.
fn playhead(ui: &mut Ui, area: Rect, seconds: f64) {
    let x0 = area.min.x + t::HEAD_W.min(area.width());
    let x = x0 + seconds as f32 * PX_PER_SECOND;
    let rect = Rect::from_min_max(
        egui::pos2(x - 1.0, area.min.y),
        egui::pos2(x + 1.0, area.max.y),
    );
    let resp = ui.interact(rect, Id::unique("playhead"), Sense::hover());
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, "Playhead");
        info.value = Some(seconds);
        info.current_text_value = Some(clock(seconds));
        info
    });
    if x >= x0 && x <= area.max.x {
        ui.painter()
            .with_clip_rect(area)
            .vline(x, area.y_range(), Stroke::new(1.5, t::ACCENT));
    }
}

/// A labelled readout (position, tempo): its name for AccessKit, its value in monospace.
fn readout(ui: &mut Ui, name: &str, value: &str, width: f32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, name);
        info.current_text_value = Some(value.to_string());
        info
    });
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(t::RADIUS_FIELD), t::SUNKEN);
        p.text(
            rect.left_center() + Vec2::new(8.0, 0.0),
            Align2::LEFT_CENTER,
            value,
            t::readout(),
            t::TEXT,
        );
    }
}

/// One track's row: its colour strip, its name (indented by its groups), a group's fold
/// arrow, mute and solo when on; selected in the accent.
fn track_row(ui: &mut Ui, r: &TrackRow, h: f32, selected: bool, i: usize) -> Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
    let mut label = r.name.clone();
    if r.group {
        label.push_str(if r.folded {
            ", group, folded"
        } else {
            ", group"
        });
    }
    if r.mute {
        label.push_str(", muted");
    }
    if r.solo {
        label.push_str(", soloed");
    }
    resp.widget_info(|| WidgetInfo::labeled(Role::ListItem, true, &label));
    mark_selected(&resp, selected);
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let head = Rect::from_min_size(rect.min, Vec2::new(t::HEAD_W.min(w), h));
    let lane = Rect::from_min_max(egui::pos2(head.max.x, rect.min.y), rect.max);
    p.rect_filled(
        lane,
        CornerRadius::ZERO,
        if i.is_multiple_of(2) {
            t::BG
        } else {
            t::SUNKEN
        },
    );
    p.rect_filled(
        head,
        CornerRadius::ZERO,
        if selected { t::SELECTED } else { t::PANEL },
    );
    p.hline(rect.x_range(), rect.max.y - 0.5, Stroke::new(1.0, t::LINE));
    let indent = r.depth as f32 * t::INDENT;
    p.rect_filled(
        Rect::from_min_size(
            egui::pos2(head.min.x + indent, head.min.y),
            Vec2::new(t::STRIP_W, h - 1.0),
        ),
        CornerRadius::ZERO,
        r.color,
    );
    if selected {
        p.vline(
            head.max.x - 1.0,
            head.y_range(),
            Stroke::new(2.0, t::ACCENT),
        );
    }
    let top = head.min.y + 14.0f32.min(h / 2.0);
    let mut x = head.min.x + indent + t::STRIP_W + 8.0;
    if r.group {
        let c = egui::pos2(x + 5.0, top);
        let pts = if r.folded {
            vec![
                egui::pos2(c.x - 3.0, c.y - 5.0),
                egui::pos2(c.x + 3.0, c.y),
                egui::pos2(c.x - 3.0, c.y + 5.0),
            ]
        } else {
            vec![
                egui::pos2(c.x - 5.0, c.y - 3.0),
                egui::pos2(c.x + 5.0, c.y - 3.0),
                egui::pos2(c.x, c.y + 3.0),
            ]
        };
        p.add(egui::Shape::convex_polygon(pts, t::MUTED, Stroke::NONE));
        x += 14.0;
    }
    let name_rect = Rect::from_min_max(
        egui::pos2(x, head.min.y),
        egui::pos2(head.max.x - 48.0, head.max.y),
    );
    p.with_clip_rect(name_rect).text(
        egui::pos2(x, top),
        Align2::LEFT_CENTER,
        &r.name,
        t::body(),
        if r.group {
            t::TEXT
        } else {
            t::TEXT.gamma_multiply(0.92)
        },
    );
    let mut chip_x = head.max.x - 8.0;
    for (on, text, col) in [(r.solo, "S", t::SOLO), (r.mute, "M", t::MUTE)] {
        if on {
            let chip = Rect::from_min_max(
                egui::pos2(chip_x - 18.0, top - 8.0),
                egui::pos2(chip_x, top + 8.0),
            );
            p.rect_filled(chip, CornerRadius::same(t::RADIUS_CHIP), col);
            p.text(
                chip.center(),
                Align2::CENTER_CENTER,
                text,
                t::small(),
                t::ON_ACCENT,
            );
            chip_x -= 22.0;
        }
    }
    resp
}

/// The desktop window: 1600 x 900 to start, DX12 on Windows (the standard setup; wgpu's
/// other backends elsewhere). `vsync: false` for the bench (frames as fast as they come).
#[cfg(not(target_arch = "wasm32"))]
pub fn native_options_with(vsync: bool) -> eframe::NativeOptions {
    use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
    use eframe::wgpu;
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    if cfg!(windows) {
        setup.instance_descriptor.backends = wgpu::Backends::DX12;
    }
    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    };
    wgpu_options.surface.present_mode = if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    };
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Ripple Workspace")
            .with_inner_size([1600.0, 900.0])
            .with_min_inner_size([960.0, 540.0])
            .with_drag_and_drop(true),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        ..Default::default()
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn native_options() -> eframe::NativeOptions {
    native_options_with(true)
}

/// The desktop and browser app around the Workspace.
pub struct App {
    pub ws: Workspace,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, ws: Workspace) -> App {
        t::apply(&cc.egui_ctx);
        App { ws }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.ws.ui(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_reads_minutes_seconds_and_ms() {
        assert_eq!(clock(0.0), "0:00.000");
        assert_eq!(clock(61.5), "1:01.500");
        assert_eq!(clock(-1.0), "0:00.000");
    }

    #[test]
    fn every_usable_command_is_in_the_list() {
        let c = Commands::standard();
        for id in USABLE {
            assert!(c.get(id).is_some(), "{id}");
        }
    }

    #[test]
    fn commands_edit_through_the_song_and_undo() {
        let mut w = Workspace::demo();
        let n = w.tracks().len();
        assert!(w.run("insert-track"));
        assert_eq!(w.tracks().len(), n + 1);
        assert_eq!(w.view.selected, 1);
        w.run("group");
        assert!(w.tracks()[1].group);
        w.run("fold");
        assert!(w.tracks()[1].folded);
        assert!(w.tracks()[2].hidden);
        w.run("mute");
        assert!(w.tracks()[1].mute);
        for _ in 0..4 {
            w.run("undo");
        }
        assert_eq!(w.tracks().len(), n);
        assert_eq!(w.mirror().song().room(), w.song().room());
        assert!(!w.song().can_undo());
        w.run("redo");
        assert_eq!(w.tracks().len(), n + 1);
        assert!(!w.run("zoom-in"));
        assert!(w.status().contains("isn't in this build yet"));
    }
}
