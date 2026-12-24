//! The Workspace: the song, its mirror, the engine bridge and the views, as one egui app.
//!
//! Every change is a ripple-song command run on the song (never an edit of the mirror); after
//! each, the song's op log goes to the engine and is replayed on the mirror, which is all the
//! views read. Undo and redo are the song's own.

use egui::{Align2, Color32, CornerRadius, Id, Key, Modifiers, Rect, Response, Sense, Stroke, Ui};
use egui::{Role, Vec2, WidgetInfo};
use ripple_bridge::TrackInput;
use ripple_song::json::{parse, Value};
use ripple_song::{Error, Song};

use crate::arrange::{self, Action, ClipPainter};
use crate::audio_setup::AudioPanel;
use crate::bridge::{self, Bridge, NullBridge, SongChange, RATE};
use crate::clips;
use crate::commands::{Commands, Place};
use crate::devices::{self, Panel};
use crate::editors;
use crate::editors::midi::{self as roll, Roll};
use crate::meter::{self, Stereo};
use crate::mirror::{Mirror, TrackRow};
use crate::open;
use crate::prefs::Prefs;
use crate::session::{self, Session};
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

/// What the views show that isn't the song: the selected track, the track height, the scroll,
/// the arrangement's zoom and selection.
#[derive(Clone, Debug)]
pub struct View {
    /// The focused track (always among the arrangement's selected ones).
    pub selected: usize,
    /// The tracks' height (a track dragged to its own keeps it: `arrange.heights`).
    pub track_h: f32,
    /// Where the track list is scrolled to (read back each frame).
    pub scroll_y: f32,
    /// A scroll to make on the next frame (the bench's script, a moved selection).
    pub scroll_to: Option<f32>,
    pub(crate) reveal_selected: bool,
    pub arrange: arrange::Arrange,
}

impl Default for View {
    fn default() -> Self {
        View {
            selected: 0,
            track_h: t::TRACK_H,
            scroll_y: 0.0,
            scroll_to: None,
            reveal_selected: false,
            arrange: arrange::Arrange::default(),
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
pub(crate) struct PathPrompt {
    pub(crate) save: bool,
    pub(crate) text: String,
}

/// The bytes of files dropped on the page, as the browser reads them (or why it couldn't).
#[cfg(target_arch = "wasm32")]
type Dropped = std::rc::Rc<std::cell::RefCell<Vec<Result<Vec<u8>, String>>>>;

pub struct Workspace {
    pub(crate) song: Song,
    pub(crate) mirror: Mirror,
    pub(crate) bridge: Box<dyn Bridge>,
    /// The metronome (this computer's, not the song's: as the page's `ui.metronome`).
    metronome: bool,
    /// The master meter, fed from the engine every frame.
    master: Stereo,
    audio: AudioPanel,
    /// In the browser: the output's latency in ms once the sound runs (`Some(None)` before);
    /// `None` on the desktop. The browser shell sets it.
    pub web_audio: Option<Option<f64>>,
    /// Draws the arrangement's clips: ui-clips' painters (waveforms from the recordings'
    /// overviews, MIDI notes), made anew for each song opened.
    clip_painter: Box<dyn ClipPainter>,
    pub commands: Commands,
    pub view: View,
    palette: Palette,
    pub(crate) status: String,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) path: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) prompt: Option<PathPrompt>,
    /// Files dropped on the page, as the browser read them.
    #[cfg(target_arch = "wasm32")]
    dropped: Dropped,
    /// The interface's input count and name when its inputs were last read.
    inputs_seen: Option<(u32, String)>,
    /// The device panel (the selected track's chain; its rack and plug-in cards' state in
    /// `devices.cards`).
    pub devices: Panel,
    /// What this computer remembers (the panel's height...): in memory until
    /// [`Workspace::use_saved_prefs`].
    pub prefs: Prefs,
    /// The audio clip view (N3, `editors::audio`): in the device panel's place while open.
    pub clip_view: editors::audio::ClipView,
    /// How many files the song keeps, as the clip painters last read them (a new one, such as
    /// a reversed recording, makes them read the song again).
    files_seen: usize,
    /// The MIDI clip editor (the piano roll): in the bottom panel while a clip is open.
    pub roll: Roll,
    /// N7c: a MIDI clip's envelopes (Alt+E), in the roll's place while open.
    pub clip_env: editors::clipenv::ClipEnv,
    /// The Session View (Tab): the clip-launch grid in the arrangement's place, or above it.
    pub session: Session,
    /// The mixer (Q, Ctrl+Alt+M): in the arrangement's place, or in a window of its own.
    pub mixer: crate::mixer::Mixer,
    /// N7e: the devices and the browser in windows of their own (`src/windows.rs`).
    pub windows: crate::windows::Windows,
    /// The browser (Ctrl+Alt+B): a sidebar on the left.
    pub browser: crate::browser::Browser,
    /// Settings, the first run, Help, the Info View, Export and the song's files (N5,
    /// `src/settings/shell.rs`).
    pub shell: crate::settings::Shell,
    /// Ableton Link and MIDI clock out (N6, `src/link/`).
    pub link: crate::link::Link,
    /// MIDI map mode (N6, `src/midimap/`).
    pub midimap: crate::midimap::MidiMap,
    /// The grid controller and the Control Surface panel (N6, `src/surfaces/`).
    pub surface: crate::surfaces::Surface,
    /// Recording (N6, `src/record`): the count-in, overdub, what is being recorded, the MIDI
    /// played, Capture's memories.
    pub record: crate::record::Recorder,
    /// N7a: autosave, crash recovery, versions, plug-in and patch isolation (`src/safety/`).
    pub safety: crate::safety::Safety,
    /// N7a: arranging's state (what Cut Time took out: `arrange::arranging`).
    pub arranging: crate::arrange::arranging::Arranging,
    /// The transport bar's tempo field, Tap, time signature and CPU meter (N7a,
    /// `src/transport.rs`).
    pub transport: crate::transport::TransportBar,
    /// N7c: Separate to Stems and Convert to MIDI (`src/tools/`).
    pub tools: crate::tools::Tools,
    /// N7c: the lesson under way (Help → Lessons).
    pub lessons: crate::help::lessons::Lessons,
    /// N7d: the Bin (Flowstate's recordings not yet placed).
    pub recbin: crate::recbin::Bin,
}

impl Workspace {
    /// The Workspace on `song`, playing through `bridge`.
    pub fn new(mut song: Song, bridge: Box<dyn Bridge>) -> Workspace {
        // N7d: audio the page kept as imported (MP3, M4A, Flowstate's memos) becomes the
        // project's WAV as the song opens.
        let converted = crate::import::convert_song(&mut song, None);
        let clip_painter = Box::new(clips::ClipPainter::for_song(&song, None));
        let mut w = Workspace {
            mirror: Mirror::of(&song),
            song,
            bridge,
            metronome: false,
            master: Stereo::default(),
            audio: AudioPanel::default(),
            web_audio: None,
            clip_painter,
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
            inputs_seen: None,
            devices: Panel::default(),
            prefs: Prefs::memory(),
            clip_view: Default::default(),
            files_seen: 0,
            roll: Roll::default(),
            clip_env: Default::default(),
            session: Session::default(),
            mixer: crate::mixer::Mixer::default(),
            windows: Default::default(),
            browser: crate::browser::Browser::default(),
            shell: Default::default(),
            link: Default::default(),
            midimap: Default::default(),
            surface: Default::default(),
            record: Default::default(),
            safety: Default::default(),
            arranging: Default::default(),
            transport: Default::default(),
            tools: Default::default(),
            lessons: Default::default(),
            recbin: Default::default(),
        };
        w.files_seen = w.files_count();
        // ripple-song asks the device registry when it reads returns and devices.
        ripple_bridge::registry::install();
        w.commands.list.extend(arrange::extra_commands());
        w.song.set_logging(true);
        let _ = w.song.take_log();
        w.bridge.open_song(&w.song);
        w.note_skipped();
        w.note_converted(&converted);
        w
    }

    /// Remembers this computer's choices (the device panel's height, whether it shows, the
    /// devices added lately) between visits: the app does; tests keep them in memory.
    pub fn use_saved_prefs(&mut self) {
        self.prefs = Prefs::load();
        self.devices = Panel::from_prefs(&self.prefs);
        self.mixer = crate::mixer::Mixer::from_prefs(&self.prefs);
        self.windows = crate::windows::Windows::from_prefs(&self.prefs);
        self.browser = crate::browser::Browser::from_prefs(&self.prefs);
        self.roll.use_prefs(&self.prefs);
        // N7e: MPE input, as set on this computer.
        if self.prefs.flag(crate::record::mpe::PREFS) == Some(true) {
            self.set_mpe(true);
        }
        // N7c: the keyboard shortcuts chosen on this computer.
        crate::settings::keymap::apply(
            &mut self.commands,
            &crate::settings::keymap::load(&self.prefs),
        );
    }

    /// The demo song on `bridge`.
    pub fn demo_on(bridge: Box<dyn Bridge>) -> Workspace {
        let song = open::open_text(open::DEMO).expect("the demo song opens");
        Workspace::new(song, bridge)
    }

    /// Draws the arrangement's clips with `painter` from now on (until another song opens:
    /// each gets its own painter, reading its own recordings).
    pub fn set_clip_painter(&mut self, painter: Box<dyn ClipPainter>) {
        self.clip_painter = painter;
    }

    /// Waits until the clips' overviews asked for so far are made (or `timeout` passes): a
    /// test's frames then settle without a peaks thread's late repaint. True if settled.
    pub fn settle_peaks(&mut self, timeout: std::time::Duration) -> bool {
        self.clip_painter.settle(timeout)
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

    /// Puts what opening converted (or couldn't read) before the status line's note.
    pub fn note_converted(&mut self, c: &crate::import::SongConversion) {
        let note = c.note();
        if note.is_empty() {
            return;
        }
        let note = format!("{}{}", note[..1].to_uppercase(), &note[1..]);
        self.status = if self.status.is_empty() {
            note
        } else {
            format!("{}. {note}", self.status)
        };
    }

    /// Opens another song in place of this one.
    pub fn load(&mut self, song: Song) {
        self.load_from(song, None);
    }

    /// Opens another song in place of this one, from the project folder `project` (where
    /// its converted recordings are kept: [`crate::import::convert_song`]).
    pub fn load_from(&mut self, mut song: Song, project: Option<&std::path::Path>) {
        let converted = crate::import::convert_song(&mut song, project);
        song.set_logging(true);
        let _ = song.take_log();
        self.song = song;
        self.mirror = Mirror::of(&self.song);
        self.browser.song_loaded();
        self.bridge.stop();
        self.bridge.locate(0);
        // ARA (desktop): the song's archives from its project, ahead of its plug-ins.
        #[cfg(not(target_arch = "wasm32"))]
        let ara_missing = match project {
            Some(d) => {
                let bridge = &mut self.bridge;
                crate::ara::load(&self.song, d, |f, a, b| bridge.load_ara(f, a, b))
            }
            None => Vec::new(),
        };
        self.bridge.open_song(&self.song);
        self.master = Stereo::default();
        self.view = View::default();
        self.devices.forget();
        self.roll.close();
        self.clip_env.close();
        self.session.forget();
        self.mixer.forget();
        self.record.forget();
        self.clip_painter = Box::new(clips::ClipPainter::for_song(&self.song, None));
        self.clip_view = Default::default();
        self.files_seen = self.files_count();
        self.status = format!("Opened {}", self.mirror.title());
        #[cfg(not(target_arch = "wasm32"))]
        if !ara_missing.is_empty() {
            self.status.push_str(&format!(
                ". The ARA edits of {} aren't in its ARA folder",
                ara_missing.join(", ")
            ));
        }
        self.note_skipped();
        self.note_converted(&converted);
        self.mark_saved();
    }

    /// Opens a song file or folder (desktop).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn open_path(&mut self, path: &std::path::Path) -> Result<(), String> {
        // A project's media from its folder (`export::files`).
        self.open_file(path)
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
            || arrange::USABLE.contains(&id)
            || devices::USABLE.contains(&id)
            || editors::audio::USABLE.contains(&id)
            || roll::USABLE.contains(&id)
            || session::USABLE.contains(&id)
            || crate::mixer::USABLE.contains(&id)
            || crate::browser::USABLE.contains(&id)
            || crate::browser::save::USABLE.contains(&id)
            || crate::link::USABLE.contains(&id)
            || crate::midimap::USABLE.contains(&id)
            || crate::surfaces::USABLE.contains(&id)
            || crate::record::USABLE.contains(&id)
            || (crate::safety::USABLE.contains(&id) && !cfg!(target_arch = "wasm32"))
            || self.arranging_usable(id)
            || crate::make::USABLE.contains(&id)
            || crate::automation::keys::USABLE.contains(&id)
            || arrange::tempo::USABLE.contains(&id)
            || crate::freeze::USABLE.contains(&id)
            || crate::freeze::comp::USABLE.contains(&id)
            || crate::tools::USABLE.contains(&id)
            || crate::help::lessons::USABLE.contains(&id)
            // N7d: MIDI files (export: desktop only), the Bin, track toggles and returns.
            || (crate::midifile::USABLE.contains(&id)
                && !(cfg!(target_arch = "wasm32") && id.starts_with("export-midi")))
            || crate::recbin::USABLE.contains(&id)
            || crate::trackfx::USABLE.contains(&id)
            || crate::windows::USABLE.contains(&id)
            || (crate::settings::shell::USABLE.contains(&id)
                && !(cfg!(target_arch = "wasm32")
                    && crate::settings::shell::DESKTOP_ONLY.contains(&id)))
    }

    /// How many files the song keeps.
    fn files_count(&self) -> usize {
        self.song.files().as_obj().map_or(0, |o| o.len())
    }

    /// The song's own folder (desktop: where its recordings are), if it has one.
    pub(crate) fn song_folder(&self) -> Option<std::path::PathBuf> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| p.to_path_buf())
        }
        #[cfg(target_arch = "wasm32")]
        {
            None
        }
    }

    /// Hands the clip view a recording's overview (the bench, tests: no file to read).
    pub fn clip_view_peaks(&mut self, media: &str, peaks: std::sync::Arc<clips::Peaks>) {
        self.clip_view.insert_peaks(&self.mirror, media, peaks);
    }

    /// Opens clip `id` in its editor in the bottom panel (a MIDI clip: the piano roll; an
    /// audio clip: the clip view). One editor is open at a time.
    pub fn open_clip(&mut self, id: &str) {
        // The editor takes the keys from the grid (the page's openRoll: session.blur()).
        // N7b: with several MIDI clips selected, opening one opens them all (multi-clip).
        let others: Vec<String> = self.view.arrange.sel.clips.iter().cloned().collect();
        let multi = others.len() > 1 && others.iter().any(|c| c == id);
        let opened = if multi {
            self.roll.open_multi(id, &others, &mut self.mirror)
        } else {
            self.roll.open(id, &mut self.mirror)
        };
        if opened {
            self.session.focused = false;
            self.clip_view.close();
            self.clip_env.close();
            if self.roll.multi.is_none() {
                self.view.arrange.sel.only(id);
            }
        } else if editors::audio::model::ClipInfo::read(self.mirror.song(), id).is_some() {
            self.roll.close();
            self.clip_env.close();
            let folder = self.song_folder();
            self.session.focused = false;
            self.clip_view.open(id, folder);
            self.view.arrange.sel.only(id);
        } else if editors::clipenv::EnvClip::read(&self.mirror, id).is_some() {
            // N7f: a slot's audio clip or a return's envelope clip opens in the clip
            // envelope editor (the page's openEnv('slot:<lane>:<scene>')).
            self.roll.close();
            self.clip_view.close();
            self.session.focused = false;
            self.clip_env.folder = self.song_folder();
            self.clip_env.open(id, &self.mirror);
        }
    }

    /// The Session View's selected slot as a clip id, while the grid has the keys (Alt+E
    /// opens its envelopes).
    fn session_slot_clip(&self) -> Option<String> {
        if !self.session.focused {
            return None;
        }
        let (lane, scene) = self.session.selected_slot()?;
        Some(session::slot_clip_id(lane, &scene))
    }

    /// The places whose keys work now (only the arrangement's, until the editors come).
    fn active(place: Place) -> bool {
        place == Place::Global
    }

    /// Runs a ripple-song command as one undo step, then lets the engine and the mirror follow.
    pub fn apply(&mut self, cmd: Value) -> Result<Value, Error> {
        // A frozen track's clips, instrument and devices can't be edited (N7b: song.js
        // refuseFrozen).
        // N7f: and while audio records, a change that would move the beats (song.js apply).
        let r = match self.apply_tempo_locked(&cmd) {
            Some(r) => r,
            None => match self.apply_guarded(&cmd) {
                Some(r) => r,
                None => self.song.apply(&cmd),
            },
        };
        let mut change = SongChange::ops(self.song.take_log());
        if let Ok(answer) = &r {
            change.note_answer(answer);
        }
        self.follow_change(change);
        r
    }

    /// The song's ops since last asked: to the engine, then replayed on the mirror (made anew if
    /// it ever lost step).
    pub(crate) fn follow(&mut self) {
        let change = SongChange::ops(self.song.take_log());
        self.follow_change(change);
    }

    /// A change to the engine (with the renumberings its command answered), then the mirror.
    fn follow_change(&mut self, change: SongChange) {
        if change.ops.is_empty() {
            return;
        }
        self.bridge.song_changed(&self.song, &change);
        self.view.arrange.song_changed(&change.ops);
        if self.mirror.replay(change.ops).is_err() {
            // A new mirror, its version still moving on (views keyed on it read it again).
            let version = self.mirror.version + 1;
            self.mirror = Mirror::of(&self.song);
            self.mirror.version = version;
            self.view.arrange.invalidate();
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
        // N7e: the devices and the browser in windows of their own.
        if self.windows_run(id).is_some() {
            return true;
        }
        // N7a: making tracks and MIDI clips by hand.
        if self.make_run(id).is_some() {
            return true;
        }
        if self.shell_run(id).is_some() {
            return true;
        }
        // N7d: MIDI files, the Bin, track toggles, returns and the master chain.
        if self
            .midifile_run(id)
            .or_else(|| self.bin_run(id))
            .or_else(|| self.trackfx_run(id))
            .is_some()
        {
            return true;
        }
        // N7c: Separate to Stems, Convert to MIDI.
        if self.tools_run(id).is_some() {
            return true;
        }
        // N7d: Consolidate renders the audio clips it takes (MIDI alone: the arrangement's).
        if id == "consolidate" {
            if let Some(note) = self.consolidate_audio() {
                self.status = note;
                return true;
            }
        }
        // N7b: freeze, flatten, the bounce family, Deactivate; comping on the take lanes.
        if self.freeze_run(id).or_else(|| self.takes_run(id)).is_some() {
            return true;
        }
        // N7a: safety (versions, isolation) and arranging (tracks, time, crop, crossfade, add).
        if self
            .safety_run(id)
            .or_else(|| self.arranging_run(id))
            .is_some()
        {
            return true;
        }
        // N6: Link and clock out (and Play held while the session leads), MIDI map mode, the
        // grid controller and the Control Surface panel.
        if let Some(r) = self
            .link_run(id)
            .or_else(|| self.midimap_run(id))
            .or_else(|| self.surfaces_run(id))
        {
            return r;
        }
        if self.record_run(id).is_some() {
            return true;
        }
        // N7b: automation round 2 (shapes, Draw Mode, Lock Envelopes, Simplify, Clear All, the
        // lane's keys).
        if self.auto_run(id).is_some() {
            return true;
        }
        if self
            .with_session(|s, cx, prefs| s.run(id, cx, prefs))
            .is_some()
        {
            // The grid opened takes the keys from the piano roll (the page's toggleSession).
            if self.session.open && self.session.focused {
                self.roll.focus = false;
            }
            return true;
        }
        // N7c: a MIDI clip's envelopes (Alt+E) in the roll's place.
        let roll_clip = self.roll.clip.as_ref().map(|c| c.id.clone());
        let slot_clip = self.session_slot_clip();
        self.clip_env.folder = self.song_folder();
        if let Some(acts) = editors::clipenv::run(
            id,
            &mut self.clip_env,
            &self.view,
            &self.mirror,
            roll_clip.as_deref(),
            slot_clip.as_deref(),
        ) {
            if self.clip_env.showing() {
                self.roll.close();
                self.clip_view.close();
            }
            self.act(acts);
            return true;
        }
        if let Some(acts) = roll::run(id, &mut self.roll, &mut self.view, &mut self.mirror) {
            // One editor at a time: the roll opened from the selection closes the clip view.
            if self.roll.is_open() {
                self.clip_view.close();
                self.clip_env.close();
            }
            self.act(acts);
            return true;
        }
        let folder = self.song_folder();
        if let Some(acts) = editors::audio::run(
            id,
            &mut self.clip_view,
            &mut self.view,
            &self.mirror,
            self.bridge.transport(),
            folder,
        ) {
            self.act(acts);
            return true;
        }
        // N7d: the User Library's Save from the palette.
        if let Some(note) = self.save_run(id) {
            self.status = note;
            return true;
        }
        if let Some(acts) = crate::browser::run(id, &mut self.browser) {
            self.browser_acts(acts);
            return true;
        }
        if let Some(acts) = crate::mixer::run(id, &mut self.mixer, &self.mirror) {
            self.act(acts);
            return true;
        }
        if let Some(acts) = devices::run(id, &mut self.devices) {
            self.act(acts);
            return true;
        }
        let tr = self.bridge.transport();
        if let Some(acts) = arrange::run(id, &mut self.view, &mut self.mirror, tr) {
            self.act(acts);
            return true;
        }
        let sel = self.view.selected;
        let lane = Value::Num(sel as f64);
        // The selected tracks (the focused one when only it is).
        let lanes = Value::Arr(
            self.view
                .arrange
                .sel
                .lanes_or(sel)
                .into_iter()
                .map(|l| Value::Num(l as f64))
                .collect(),
        );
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
                let label = self.undo_redo_locked(true);
                self.follow();
                match label {
                    Ok(Some(l)) => self.status = format!("Undid {l}"),
                    // N7f: refused while the tempo is locked (the status says so).
                    Err(()) => {}
                    Ok(None) => self.status = "Nothing to undo".into(),
                }
                Ok(())
            }
            "redo" => {
                let label = self.undo_redo_locked(false);
                self.follow();
                match label {
                    Ok(Some(l)) => self.status = format!("Redid {l}"),
                    // N7f: refused while the tempo is locked (the status says so).
                    Err(()) => {}
                    Ok(None) => self.status = "Nothing to redo".into(),
                }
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
                    ("lanes", lanes),
                    ("label", "Delete track".into()),
                ]))
                .map(|_| {
                    let n = self.mirror.tracks().len();
                    self.view.selected = sel.min(n.saturating_sub(1));
                }),
            "group" => self.command(obj(&[
                ("cmd", "groupTracks".into()),
                ("lanes", lanes),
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
            _ => Ok(()),
        };
        if let Err(e) = result {
            self.status = e;
        }
        true
    }

    fn command(&mut self, cmd: Value) -> Result<(), String> {
        // N7a: a moved track keeps the focus (a head dragged).
        let moved = cmd.get("cmd").and_then(Value::as_str) == Some("moveTracks");
        let v = self.apply(cmd).map_err(|e| e.to_string())?;
        self.view.arrange.answered(&v);
        if moved {
            self.view.selected = crate::arrange::arranging::relaned(&v, self.view.selected);
        }
        Ok(())
    }

    /// Does what the arrangement asked.
    pub(crate) fn act(&mut self, acts: Vec<Action>) {
        for a in acts {
            match a {
                Action::Seek(t) => self.bridge.locate((t.max(0.0) * RATE).round() as u64),
                Action::Apply(cmd) => {
                    if let Err(e) = self.command(cmd) {
                        self.status = e;
                    }
                }
                Action::Status(s) => self.status = s,
                Action::Arm(lane, on) => self.arm(lane, on),
                Action::Live(target, v) => {
                    self.record_live(&target, v);
                    self.bridge.live(&target, v);
                }
                Action::EndLive(target) => self.bridge.end_live(&self.song, &target),
                Action::Override(lane, key, on) => {
                    self.bridge
                        .override_automation(&self.song, lane, key.as_deref(), on)
                }
                Action::Listen(lane) => self.listen(lane),
                Action::Run(id) => {
                    self.run(&id);
                }
                Action::OpenClip(id) => self.open_clip(&id),
                Action::RecordSlot(lane, row) => self.record_slot(lane, row),
                Action::NewMidiClip(lane, t) => self.double_click_lane(lane, t),
            }
        }
    }

    /// Runs `f` on the Session View with what it works with, then does what it asked.
    pub fn with_session<R>(
        &mut self,
        f: impl FnOnce(&mut Session, &mut session::Cx<'_>, &mut Prefs) -> R,
    ) -> R {
        let tr = self.bridge.transport();
        let mut cx = session::Cx {
            view: &mut self.view,
            mirror: &mut self.mirror,
            bridge: self.bridge.as_mut(),
            tr,
            out: Vec::new(),
        };
        let r = f(&mut self.session, &mut cx, &mut self.prefs);
        let out = cx.out;
        self.act(out);
        r
    }

    /// Arms a track for recording or not: the engine listens to the interface's input 1, mono,
    /// as the page's listenToInput (a frozen track records nothing, so it isn't armed: Live's).
    pub(crate) fn arm(&mut self, lane: usize, on: bool) {
        let frozen = self.mirror.tracks().get(lane).is_some_and(|r| r.frozen);
        if on && frozen {
            self.view.arrange.armed.remove(&lane);
            self.status = "A frozen track records nothing: unfreeze it to arm it".into();
            return;
        }
        // An instrument track hears the MIDI keyboards and records notes, no audio input
        // (the page's toggleArm).
        if self.mirror.tracks().get(lane).is_some_and(|r| r.instrument) {
            self.bridge.arm_notes(lane, on);
            if on && self.bridge.midi_ports().inputs.is_empty() && !self.record.computer {
                self.status =
                    "No MIDI keyboard found: Ctrl+Shift+K plays notes on the computer keyboard"
                        .into();
            }
            return;
        }
        let input = on.then(|| self.track_input(lane));
        self.bridge.arm(lane, input);
    }

    /// The interface input a track records (input 1, mono, when it hears another source).
    fn track_input(&mut self, lane: usize) -> TrackInput {
        let (channel, stereo) = self
            .mirror
            .tracks()
            .get(lane)
            .and_then(|r| r.input)
            .unwrap_or((0, false));
        TrackInput { channel, stereo }
    }

    /// A track's input or monitor changed: an armed track listens to its input again, one
    /// monitoring In (an audio track) hears its input, any other none (the page's
    /// listenToInput).
    fn listen(&mut self, lane: usize) {
        if self.view.arrange.armed.contains(&lane) {
            self.arm(lane, true);
            return;
        }
        let Some(r) = self.mirror.tracks().get(lane).cloned() else {
            return;
        };
        let input =
            (r.monitor == "in" && !r.instrument && !r.group).then(|| self.track_input(lane));
        self.bridge.listen(lane, input);
    }

    /// The interface's inputs by name for the heads' menus, read again when the interface
    /// changes (gaps-found 7: "Focusrite In 1", "Focusrite In 1+2").
    fn refresh_inputs(&mut self) {
        let count = self.bridge.audio_inputs();
        let device = self
            .bridge
            .audio_setup()
            .map(|s| s.device)
            .unwrap_or_default();
        if self.inputs_seen.as_ref() == Some(&(count, device.clone())) {
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        let list: Vec<arrange::InputChoice> =
            ripple_native::recording::input_choices(&device, &[], count as usize)
                .into_iter()
                .map(|c| arrange::InputChoice {
                    channel: c.channel as u16,
                    stereo: c.stereo,
                    name: c.name,
                })
                .collect();
        #[cfg(target_arch = "wasm32")]
        let list: Vec<arrange::InputChoice> = Vec::new();
        self.view.arrange.inputs = list;
        self.inputs_seen = Some((count, device));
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

    /// Whether the path prompt is up (desktop without a system dialog).
    pub(crate) fn prompt_open(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.prompt.is_some()
        }
        #[cfg(target_arch = "wasm32")]
        {
            false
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

    // ---- Rack and plug-in cards (`src/devices`; the device panel draws them) ----

    /// Draws the card of device `id` of the owner on `lane` (a track, a return at
    /// `RETURN_LANE + r`, the master at `MASTER_LANE`) as the device panel draws it (its head,
    /// its body, the devices in its chains), sized to what it shows, and runs what it asked.
    /// Whether there is such a device.
    pub fn device_card(&mut self, ui: &mut Ui, lane: usize, id: &str) -> bool {
        let tr = self.bridge.transport();
        let acts = devices::standalone(
            ui,
            &mut self.devices,
            &mut self.view,
            &mut self.mirror,
            self.bridge.as_mut(),
            tr,
            lane,
            id,
        );
        match acts {
            Some(acts) => {
                self.device_acts(acts);
                true
            }
            None => false,
        }
    }

    /// Draws a track's Plug-ins card (its VST3 slots) and runs what it asked.
    pub fn plugins_card(&mut self, ui: &mut Ui, lane: usize) {
        self.with_devices(lane, crate::devices::plugin::plugins_card, ui);
    }

    fn with_devices<R>(
        &mut self,
        lane: usize,
        f: impl FnOnce(&mut Ui, &mut crate::devices::Cx<'_>) -> R,
        ui: &mut Ui,
    ) -> Option<R> {
        let version = self.mirror.version;
        let mut state = std::mem::take(&mut self.devices.cards);
        let playhead = self.playhead();
        state.see_auto(&self.view.arrange.auto, playhead);
        let owner = state
            .owners
            .owner(self.mirror.song(), version, lane)
            .cloned();
        let Some(owner) = owner else {
            self.devices.cards = state;
            return None;
        };
        let instrument = owner.inst_track();
        let (r, out) = {
            let mut cx = crate::devices::Cx {
                song: self.mirror.song(),
                lane,
                devices: &owner.devices,
                plugins: &owner.plugins,
                instrument,
                bridge: self.bridge.as_mut(),
                state: &mut state,
                out: Vec::new(),
            };
            let r = f(ui, &mut cx);
            (r, cx.out)
        };
        self.devices.cards = state;
        self.device_acts(out);
        Some(r)
    }

    /// Does what the cards asked.
    pub fn device_acts(&mut self, acts: Vec<crate::devices::Act>) {
        use crate::devices::Act;
        for a in acts {
            match a {
                Act::Do(a) => self.act(vec![a]),
                Act::Note {
                    lane,
                    pitch,
                    velocity,
                } => self.bridge.note(lane, pitch, velocity, true),
                Act::OpenEditor { lane, slot } => {
                    match crate::devices::plugin::open_editor(
                        self.bridge.as_mut(),
                        &mut self.devices.cards,
                        lane,
                        slot,
                    ) {
                        Ok(name) if !name.is_empty() => self.status = format!("Opened {name}"),
                        Ok(_) => {}
                        Err(e) => self.status = format!("No plug-in window: {e}"),
                    }
                }
                Act::PlugTurn {
                    lane,
                    slot,
                    id,
                    name,
                    value,
                    shown,
                    done,
                } => self.plug_turn(lane, slot, id, &name, value, shown, done),
                Act::PlugShowAuto {
                    lane,
                    slot,
                    id,
                    name,
                    value,
                } => self.plug_show_auto(lane, slot, id, &name, value),
            }
        }
    }

    /// Every running plug-in's settings into the song (before saving; not an undo step).
    pub fn keep_plugin_states(&mut self) {
        let cmds = crate::devices::plugin::keep_states(&self.song, self.bridge.as_mut());
        for c in cmds {
            let _ = self.song.apply_quiet(&c);
        }
        self.follow();
    }

    // ---- Keys ----

    /// Runs the commands the frame's key presses name, taking those presses out of the input
    /// (so a focused button doesn't also take Space).
    pub(crate) fn keys(&mut self, ctx: &egui::Context) {
        // A clicked knob or slider (or the panel's edge) has the arrows, and only them; a
        // picked device takes its own keys first (Ctrl+D, Delete: `device-*`).
        let knob_keys = crate::knob::has_keys(ctx);
        let typing = (ctx.egui_wants_keyboard_input() && !knob_keys)
            || self.devices.typing()
            || self.mixer.typing()
            || roll::typing(ctx);
        let palette_open =
            self.palette.open || self.audio.open || self.shell_modal() || self.tools.modal();
        let picked = self.devices.picked.is_some();
        let marker = self.clip_view.marker_selected();
        // A tempo change selected in the tempo lane takes the arrows and Delete (N7a).
        let tempo_sel = self.view.arrange.tempo.sel.is_some();
        let point = self.clip_view.point_selected();
        let clip_view = self.clip_view.showing() && self.clip_view.menu.is_none();
        let clip_env = self.clip_env.showing();
        // Shift+Tab switches the clip view and the devices even when the last one moved the
        // keyboard's focus to a control (egui's Tab), as long as nothing is being typed.
        let clip_open = self.clip_view.open.is_some() && !palette_open && !self.devices.typing();
        let roll_keys = self.roll.has_keys();
        // N7b: Enter and the arrows are the take lanes' while a take range or a comp's segment
        // is selected.
        let take_keys = self.takes_have_keys();
        // N7b: an automation lane clicked in automation mode has the keys (autokeys.js), after
        // the roll's.
        let auto_keys =
            !roll_keys && self.view.arrange.auto.on && self.view.arrange.auto.focus.is_some();
        let auto_works: Vec<&'static str> = if auto_keys {
            crate::automation::keys::USABLE
                .iter()
                .copied()
                .filter(|id| id.starts_with("auto-key-") && self.auto_key_works(id))
                .collect()
        } else {
            Vec::new()
        };
        // Shift+Tab also moves egui's focus (to whatever is focusable): only a text field
        // focused keeps it from switching the panel.
        let text_field = ctx.text_edit_focused();
        // The Session View's own keys first, while it has the keyboard (not while the mixer
        // stands in its place: the page's mixer covers the grid too).
        if !palette_open && !self.mixer.inline() {
            self.with_session(|s, cx, _| s.keys(ctx, cx));
        }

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
                if knob_keys
                    && matches!(
                        key,
                        Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
                    )
                {
                    return true;
                }
                // The clip view's own keys: Esc closes it, Delete takes the envelope point
                // selected, Alt+Left and Alt+Right pick a warp marker.
                if clip_open && *key == Key::Tab && modifiers.shift && !modifiers.command {
                    run.push(("devices".to_string(), *modifiers));
                    return false;
                }
                // N7c: the clip envelopes' own keys: Esc closes, Delete clears.
                if clip_env && !typing && !palette_open {
                    let own = match key {
                        Key::Escape if modifiers.is_none() => Some("clipenv-close"),
                        Key::Delete | Key::Backspace if !modifiers.command => Some("clipenv-clear"),
                        _ => None,
                    };
                    if let Some(id) = own {
                        run.push((id.to_string(), *modifiers));
                        return false;
                    }
                }
                if clip_view && !typing && !palette_open {
                    let own = match key {
                        Key::Escape if modifiers.is_none() => Some("clip-view-close"),
                        Key::Delete | Key::Backspace if point && !modifiers.command => {
                            Some("env-point-delete")
                        }
                        Key::ArrowLeft if modifiers.alt && !marker => Some("warp-prev"),
                        Key::ArrowRight if modifiers.alt && !marker => Some("warp-next"),
                        _ => None,
                    };
                    if let Some(id) = own {
                        run.push((id.to_string(), *modifiers));
                        return false;
                    }
                }
                let device = picked
                    .then(|| {
                        self.commands
                            .for_key(*key, *modifiers, |p| p == Place::Device)
                    })
                    .flatten();
                let device = device.or_else(|| {
                    marker
                        .then(|| {
                            self.commands
                                .for_key(*key, *modifiers, |p| p == Place::WarpMarker)
                        })
                        .flatten()
                });
                let device = device.or_else(|| {
                    tempo_sel
                        .then(|| {
                            self.commands
                                .for_key(*key, *modifiers, |p| p == Place::TempoChange)
                        })
                        .flatten()
                        .filter(|c| arrange::tempo::key_works(&self.view.arrange, &c.id))
                });
                let device = device.or_else(|| {
                    (take_keys && !roll_keys)
                        .then(|| {
                            self.commands
                                .for_key(*key, *modifiers, |p| p == Place::Take)
                        })
                        .flatten()
                });
                // The piano roll's keys stay in the roll while it has the keyboard.
                let device = roll_keys
                    .then(|| {
                        self.commands
                            .for_key(*key, *modifiers, |p| p == Place::PianoRoll)
                    })
                    .flatten()
                    .or(device);
                let device = if device.is_none() && auto_keys && !typing && !palette_open {
                    self.commands
                        .for_key(*key, *modifiers, |p| p == Place::AutomationLane)
                        .filter(|c| auto_works.contains(&c.id.as_str()))
                        .or_else(|| {
                            // Two commands of the lane on one key (Backspace and a typed
                            // character): the one that works now.
                            self.commands.list.iter().find(|c| {
                                c.place == Place::AutomationLane
                                    && auto_works.contains(&c.id.as_str())
                                    && c.chords.iter().any(|ch| ch.matches(*key, *modifiers))
                            })
                        })
                } else {
                    device
                };
                if let Some(c) = device.filter(|c| c.id == "auto-key-type") {
                    if let Some(ch) = crate::automation::keys::key_char(*key) {
                        run.push((format!("{}:{ch}", c.id), *modifiers));
                        return false;
                    }
                }
                // N7a: Ctrl+I inserts time while a range is selected, else adds audio (the
                // page's later command wins while it is available).
                let device = device.or_else(|| {
                    self.commands
                        .get("insert-time")
                        .filter(|c| c.chords.iter().any(|ch| ch.matches(*key, *modifiers)))
                        .filter(|_| self.usable("insert-time"))
                });
                let Some(c) = device
                    .or_else(|| {
                        // Two commands on one key (the list has Ctrl+Alt+Shift+M twice):
                        // the one this build runs. The mixer's window keeps the key; the
                        // song's MIDI export runs from the palette.
                        self.commands.list.iter().find(|c| {
                            Workspace::active(c.place)
                                && self.usable(&c.id)
                                && !(c.id == "export-midi-song" && self.usable("window-mixer"))
                                && c.chords.iter().any(|ch| ch.matches(*key, *modifiers))
                        })
                    })
                    .or_else(|| self.commands.for_key(*key, *modifiers, Workspace::active))
                else {
                    return true;
                };
                // While typing (the palette's field, a path) only the palette's own keys work.
                let tab = (c.id == "devices" || c.id == "session") && !text_field && !palette_open;
                if (typing || palette_open) && c.id != "palette" && !tab {
                    return true;
                }
                run.push((c.id.clone(), *modifiers));
                false
            });
        });
        // Shift+Tab is a command (the devices or the clip's editor), not egui's focus move:
        // whatever that focused lets go, or the keys after it would be taken for typing.
        if run.iter().any(|(id, _)| {
            id == "devices" || id == "session" || id == "auto-key-tab" || id == "auto-key-shift-tab"
        }) {
            ctx.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
                // Nor does egui's own Tab move the focus to the next field.
                m.move_focus(egui::FocusDirection::None);
            });
        }
        for (id, m) in run {
            // Escape closes the mixer's open menu first.
            if id == "deselect" && self.mixer.escape() {
                continue;
            }
            self.view.arrange.mods = m;
            match id.as_str() {
                "clip-view-close" => {
                    self.clip_view.close();
                    self.status = "Clip view closed".into();
                }
                "clipenv-close" | "clipenv-clear" => {
                    let roll_clip = self.roll.clip.as_ref().map(|c| c.id.clone());
                    if let Some(acts) = editors::clipenv::run(
                        &id,
                        &mut self.clip_env,
                        &self.view,
                        &self.mirror,
                        roll_clip.as_deref(),
                        None,
                    ) {
                        self.act(acts);
                    }
                }
                "env-point-delete" => {
                    let folder = self.song_folder();
                    let tr = self.bridge.transport();
                    if let Some(acts) = editors::audio::run(
                        &id,
                        &mut self.clip_view,
                        &mut self.view,
                        &self.mirror,
                        tr,
                        folder,
                    ) {
                        self.act(acts);
                    }
                }
                _ if id.starts_with("auto-key-type:") => {
                    self.view.arrange.auto.typed_key = id.chars().last();
                    self.run("auto-key-type");
                }
                _ => {
                    self.run(&id);
                }
            }
        }
        self.view.arrange.mods = Modifiers::NONE;
    }

    // ---- Drawing ----

    /// The whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.bridge.poll();
        let m = self.bridge.meters();
        // N7b: the device faces' meters (gain reduction, levels).
        self.devices.faces.feed(&m);
        self.master.feed(m.master, ctx.input(|i| i.stable_dt));
        // N7f: Cue Out to the engine; Contextual Browsing asked last frame (a header, the
        // chain's end, a mixer slot).
        self.cue_frame();
        self.contextual_frame();
        if self.mixer.open {
            self.mixer.feed(&m, ctx.input(|i| i.stable_dt));
            // Performance Impact, while its section shows.
            self.mixer.loads = if self.mixer.view.shows("impact") {
                self.bridge.cpu()
            } else {
                None
            };
        }
        self.dropped(&ctx);
        // N6: Link's news, the Control Surface panel's keys, map mode's keys and the
        // controllers' messages, before the Workspace's own keys.
        self.link_frame();
        // N7f: a tempo held through a recording lands once it ends.
        self.release_tempo();
        // N7e: MIDI clock in is read even while nothing else moves (a Start may come).
        if self.link.clock_in.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(15));
        }
        self.surfaces_keys(&ctx);
        self.midimap_begin(&ctx);
        self.shell_keys(&ctx);
        self.record_frame(&ctx);
        self.safety_frame();
        self.with_session(|s, cx, _| s.tick(cx));
        // The browser's list takes its keys first while it has the keyboard (not under a
        // settings, help or export window).
        if !self.shell_modal() {
            let acts = crate::browser::view::keys(&ctx, &mut self.browser);
            self.browser_acts(acts);
        }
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
        let bar = ui.ctx().content_rect();
        self.shell.first.targets.push((
            "transport",
            Rect::from_min_size(bar.min, Vec2::new(bar.width(), t::BAR_H)),
        ));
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
        self.browser_ui(ui);
        // A new file in the song (a reversed recording): the clip painters read it again.
        let files = self.files_count();
        if files != self.files_seen {
            self.files_seen = files;
            let folder = self.song_folder();
            self.clip_painter =
                Box::new(clips::ClipPainter::for_song(&self.song, folder.as_deref()));
        }
        // N7b: an automation lane's keys and what it queued.
        self.auto_frame();
        // N7c: Latch's passes, the plug-in windows' edits.
        self.auto_rec_frame(&ctx);
        // The bottom panel: a MIDI clip's envelopes, the piano roll, the clip view or the
        // devices.
        if self.clip_env.showing() {
            let enabled = !self.palette.open && !self.prompt_open();
            let acts = editors::clipenv::show(ui, &mut self.clip_env, &self.mirror, enabled);
            self.act(acts);
        } else if self.roll.showing() {
            let tr = self.bridge.transport();
            let enabled = !self.palette.open && !self.prompt_open();
            let acts = roll::show(
                ui,
                &mut self.roll,
                &mut self.view,
                &mut self.mirror,
                self.bridge.as_mut(),
                tr,
                enabled,
            );
            self.act(acts);
            self.roll.keep(&mut self.prefs);
        } else {
            let tr = self.bridge.transport();
            let enabled = !self.palette.open && !self.prompt_open();
            if let Some(lane) = self.clip_view.refresh(&self.mirror).map(|c| c.lane) {
                if let Some(r) = self.mirror.tracks().get(lane) {
                    self.clip_view.color = r.color;
                }
            }
            let acts = editors::audio::show(ui, &mut self.clip_view, &self.mirror, tr, enabled);
            self.act(acts);
        }
        if !self.roll.showing()
            && !self.clip_view.showing()
            && !self.clip_env.showing()
            && !self.windows.devices
        {
            self.devices_ui(ui, false);
        }
        // N7d: the Bin at the arrangement's right.
        self.bin_ui(ui);
        let central = egui::CentralPanel::no_frame()
            .frame(egui::Frame::new().fill(t::BG))
            .show(ui, |ui| {
                self.refresh_inputs();
                let tr = self.bridge.transport();
                let enabled = !self.palette.open && !self.prompt_open();
                if self.mixer.inline() {
                    crate::help::lessons::spot(ui, "mixer", ui.max_rect());
                    self.mixer_ui(ui, enabled);
                    return;
                }
                // The Session View: the grid in the arrangement's place, or above it (split).
                if self.session.open {
                    self.session.browser_drag = self.browser.dragging.is_some();
                    let all = ui.max_rect();
                    let grid = if self.session.full {
                        all
                    } else {
                        all.with_max_y(all.min.y + (all.height() * 0.6).round())
                    };
                    crate::help::lessons::spot(ui, "session", grid);
                    let mut g = ui.new_child(egui::UiBuilder::new().max_rect(grid));
                    g.set_clip_rect(grid.intersect(ui.clip_rect()));
                    self.with_session(|s, cx, prefs| s.show(&mut g, cx, enabled, prefs));
                    // N7f: the selected slot's take lanes under its properties.
                    self.slot_takes_ui(&mut g, enabled);
                    if self.session.full {
                        return;
                    }
                    let rest = all.with_min_y(grid.max.y + 1.0);
                    ui.painter()
                        .hline(all.x_range(), grid.max.y + 0.5, Stroke::new(1.0, t::LINE));
                    let mut a = ui.new_child(egui::UiBuilder::new().max_rect(rest));
                    a.set_clip_rect(rest.intersect(ui.clip_rect()));
                    let acts = arrange::show(
                        &mut a,
                        &mut self.view,
                        &mut self.mirror,
                        self.clip_painter.as_mut(),
                        tr,
                        enabled,
                    );
                    self.act(acts);
                    let seconds = self.playhead();
                    let lanes = self.view.arrange.lanes;
                    playhead(&mut a, lanes, self.view.arrange.screen_x(seconds), seconds);
                    return;
                }
                let acts = arrange::show(
                    ui,
                    &mut self.view,
                    &mut self.mirror,
                    self.clip_painter.as_mut(),
                    tr,
                    enabled,
                );
                self.act(acts);
                let seconds = self.playhead();
                let lanes = self.view.arrange.lanes;
                playhead(ui, lanes, self.view.arrange.screen_x(seconds), seconds);
            });
        // The tour's places: the arrangement, and the bottom panel under it.
        let c = central.response.rect;
        self.shell.first.targets.push(("arrangement", c));
        let screen = ctx.content_rect();
        self.shell.first.targets.push((
            "devices",
            Rect::from_min_max(
                egui::pos2(screen.min.x, c.max.y),
                egui::pos2(screen.max.x, screen.max.y - 24.0),
            ),
        ));
        if self.mixer.open && self.mixer.detached {
            self.mixer_window(&ctx);
        }
        self.windows_ui(&ctx);
        self.mixer.keep(&mut self.prefs);
        // N7a: the device, buffer and MIDI inputs off, remembered between launches.
        self.remember_audio();
        self.palette_ui(&ctx);
        self.audio.ui(&ctx, self.bridge.as_mut(), self.web_audio);
        #[cfg(not(target_arch = "wasm32"))]
        self.prompt_ui(&ctx);
        self.shell_ui(&ctx);
        self.tools_ui(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.safety_ui(&ctx);
        self.surfaces_frame();
        self.surfaces_ui(&ctx);
        self.midimap_end(&ctx);
        if self.bridge.transport().playing || self.master.moving() || self.mixer.moving() {
            ctx.request_repaint();
        }
    }

    /// The devices at the bottom of the main window, or filling their own (`window`).
    pub(crate) fn devices_ui(&mut self, ui: &mut Ui, window: bool) {
        let tr = self.bridge.transport();
        let enabled = !self.palette.open && !self.prompt_open();
        self.devices.faces.folder = self.song_folder();
        let acts = devices::show_in(
            ui,
            &mut self.devices,
            &mut self.view,
            &mut self.mirror,
            self.bridge.as_mut(),
            tr,
            enabled,
            window,
        );
        self.device_acts(acts);
        self.devices.keep(&mut self.prefs);
        if let Some(h) = self.devices.hot_swap.take() {
            self.hot_swap(h);
        }
    }

    /// The mixer in `ui` (the arrangement's place, or its own window), and what it asked.
    fn mixer_ui(&mut self, ui: &mut Ui, enabled: bool) {
        let tr = self.bridge.transport();
        let acts = crate::mixer::show(
            ui,
            &mut self.mixer,
            &mut self.view,
            &self.mirror,
            self.bridge.as_ref(),
            tr,
            enabled,
        );
        self.act(acts);
    }

    /// The mixer in a window of its own (a second native window on the desktop; a window
    /// inside this one where there is only one, as in the browser).
    fn mixer_window(&mut self, ctx: &egui::Context) {
        let enabled = !self.palette.open && !self.prompt_open();
        let id = egui::ViewportId::from_hash_of("ripple-mixer");
        let builder = egui::ViewportBuilder::default()
            .with_title("Mixer")
            .with_inner_size([1280.0, 640.0]);
        let closed = ctx.show_viewport_immediate(id, builder, |ui, class| {
            let closed = ui.input(|i| i.viewport().close_requested());
            egui::CentralPanel::no_frame()
                .frame(egui::Frame::new().fill(t::BG))
                .show(ui, |ui| {
                    // Its keys work in its own window too (Q, Ctrl+Alt+Shift+M, undo...); an
                    // embedded one shares the main window's.
                    if class != egui::ViewportClass::EmbeddedWindow {
                        self.keys(&ui.ctx().clone());
                    }
                    ui.horizontal(|ui| {
                        if crate::widgets::button(
                            ui,
                            "Back into the main window",
                            "Back into the main window",
                            enabled,
                        )
                        .clicked()
                        {
                            self.run("window-mixer");
                        }
                    });
                    // The strips under the button row (their area takes clicks of its own).
                    let rest = egui::Rect::from_min_max(
                        egui::pos2(ui.max_rect().min.x, ui.cursor().min.y + 4.0),
                        ui.max_rect().max,
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(rest), |ui| {
                        self.mixer_ui(ui, enabled)
                    });
                });
            closed
        });
        if closed {
            self.mixer.open = false;
            self.mixer.detached = false;
        }
    }

    /// Songs dropped on the window: opened from their path (the desktop) or their bytes, read
    /// as the browser hands them over (a frame or two later).
    fn dropped(&mut self, ctx: &egui::Context) {
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        // Audio dropped on the browser is browsed there.
        let at = ctx.input(|i| i.pointer.latest_pos());
        #[cfg(not(target_arch = "wasm32"))]
        if !files.is_empty() && self.browser_dropped(&files, at) {
            return;
        }
        // N7d: MIDI files dropped are imported (on the track under them).
        #[cfg(not(target_arch = "wasm32"))]
        if !files.is_empty() && self.midi_dropped(&files, at) {
            return;
        }
        // N7a: audio dropped on a track's lane is added there (converted to the project's WAV).
        #[cfg(not(target_arch = "wasm32"))]
        if !files.is_empty() && self.arrange_dropped(&files, at) {
            return;
        }
        let _ = at;
        // Audio files are for the devices (a Drum Rack's pads), not songs.
        let files = files
            .into_iter()
            .filter(|f| !crate::devices::is_audio_file(f));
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
        // N7d: the controls that don't fit give way to the ⋯ menu, the least used first
        // (layout.js); the transport, views and files always stay.
        self.transport.fold.fit(ui.available_width());
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let left0 = ui.cursor().min.x;
            // The logo opens Settings (E's ask, #181); tight, only its mark.
            self.logo_item(ui);
            ui.add_space(4.0);
            if icon_button(ui, Icon::Home, "Back to the start", false, true).clicked() {
                self.run("home");
            }
            let r = icon_button(ui, Icon::Play, "Play", tr.playing, true);
            crate::help::lessons::spot(ui, "play", r.rect);
            crate::midimap::mark_resp(ui, &r, || "transport:play".into());
            if r.clicked() && !tr.playing {
                self.run("play");
            }
            let r = icon_button(ui, Icon::Stop, "Stop", false, true);
            crate::midimap::mark_resp(ui, &r, || "transport:stop".into());
            if r.clicked() {
                if tr.playing {
                    self.run("play");
                } else {
                    self.run("home");
                }
            }
            self.record_buttons(ui);
            ui.add_space(6.0);
            // N7a: bars.beats.sixteenths and the time, the tempo field, Tap, the signature.
            self.transport_readouts(ui);
            self.fold_item(ui, "link", |w, ui| w.link_button(ui));
            let r = icon_button(ui, Icon::Metronome, "Metronome", self.metronome, true);
            crate::help::lessons::spot(ui, "metronome", r.rect);
            crate::midimap::mark_resp(ui, &r, || "transport:metronome".into());
            if r.clicked() {
                self.run("metronome");
            }
            // Loop and its settings (Punch-In, Punch-Out).
            let acts = arrange::menus::loop_bar(ui, &mut self.view.arrange, &self.mirror);
            self.act(acts);
            // Automation Arm and Re-enable Automation (the page's #auto-arm, #reenable).
            let auto = &self.view.arrange.auto;
            let (armed, overridden) = (auto.armed, !auto.overrides.is_empty());
            self.fold_item(ui, "auto-arm", |w, ui| {
                if icon_button(ui, Icon::AutoArm, "Automation Arm", armed, true).clicked() {
                    w.run("automation-arm");
                }
            });
            // N7c: Touch or Latch.
            self.fold_item(ui, "auto-mode", |w, ui| w.write_mode_button(ui));
            self.fold_item(ui, "reenable", |w, ui| {
                if icon_button(
                    ui,
                    Icon::Reenable,
                    "Re-enable Automation",
                    false,
                    overridden,
                )
                .clicked()
                {
                    w.run("reenable-automation");
                }
            });
            ui.add_space(6.0);
            self.fold_item(ui, "meter", |w, ui| {
                meter::stereo_meter(ui, "Master level", &w.master, Vec2::new(72.0, 8.0));
                ui.add_space(6.0);
            });
            let can_undo = self.song.can_undo();
            let can_redo = self.song.can_redo();
            self.fold_item(ui, "undo", |w, ui| {
                if icon_button(ui, Icon::Undo, "Undo", false, can_undo).clicked() {
                    w.run("undo");
                }
                if icon_button(ui, Icon::Redo, "Redo", false, can_redo).clicked() {
                    w.run("redo");
                }
                ui.add_space(6.0);
            });
            // The song's title (`•` before it while unsaved, cut short where the bar has no
            // room), then Browser, Session and Mixer (N7a).
            self.title_and_views(ui);
            let left = ui.cursor().min.x - left0;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The ⋯ menu, last, when anything gave way.
                self.more_menu(ui);
                let keys = self
                    .commands
                    .get("palette")
                    .map(|c| c.keys_label())
                    .unwrap_or_default();
                let b = ui
                    .add(egui::Button::new(
                        egui::RichText::new(keys.split(", ").next().unwrap_or("Ctrl+K"))
                            .font(t::small())
                            .color(t::MUTED),
                    ))
                    .on_hover_text("Show all commands (the command palette)");
                b.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Commands"));
                self.shell.first.targets.push(("palette", b.rect));
                if b.clicked() {
                    self.run("palette");
                }
                self.fold_item(ui, "midimap", |w, ui| w.midimap_button(ui));
                self.fold_item(ui, "cpu", |w, ui| w.cpu_meter(ui));
                // Right to left: Help, Export, Save, Open read left to right.
                ui.add_space(4.0);
                self.file_buttons(ui);
                self.transport.right_w = ui.min_rect().width();
            });
            let right = self.transport.right_w;
            self.fold_measure(left, right);
        });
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
                    self.save_to(&path)
                } else {
                    self.open_file(&path)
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
    /// The Automation Arm: an "A", red while on.
    AutoArm,
    /// Re-enable Automation: an arrow round.
    Reenable,
    /// Record: a dot, red while recording.
    Record,
    /// Capture MIDI: a dot in a square's corners.
    Capture,
}

/// A square transport button: its icon painted in the tokens' colours, its name for AccessKit
/// and the tooltip; `on` lit: Play in white (with a glow), the Automation Arm in red, the rest in
/// the accent.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, on: bool, enabled: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 30.0), Sense::click());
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
            match icon {
                Icon::Play => (t::PLAY_ON, t::PLAY_ON, t::ON_PLAY),
                Icon::AutoArm | Icon::Record => (t::RECORD, t::RECORD, t::ON_RECORD),
                _ => (t::ACCENT, t::ACCENT, t::ON_ACCENT),
            }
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
        if on && matches!(icon, Icon::Play) {
            p.add(
                egui::epaint::Shadow {
                    offset: [0, 0],
                    blur: 12,
                    spread: 0,
                    color: t::PLAY_GLOW,
                }
                .as_shape(rect, CornerRadius::same(t::RADIUS)),
            );
        }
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
        Icon::Record => {
            let col = if fg == t::ON_RECORD { fg } else { t::RECORD };
            p.circle_filled(c, 6.0, col);
        }
        Icon::Capture => {
            p.circle_filled(c, 3.0, fg);
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = pos2(c.x + dx * 7.0, c.y + dy * 7.0);
                p.line_segment([corner, pos2(corner.x - dx * 4.0, corner.y)], s);
                p.line_segment([corner, pos2(corner.x, corner.y - dy * 4.0)], s);
            }
        }
        Icon::AutoArm => {
            p.text(
                c,
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::proportional(15.0),
                fg,
            );
        }
        Icon::Reenable => {
            // Most of a circle, its arrowhead at the open end.
            let pts: Vec<egui::Pos2> = (0..=16)
                .map(|i| {
                    let a = -0.6 + 1.6 * std::f32::consts::PI * (i as f32 / 16.0);
                    pos2(c.x + 6.0 * a.cos(), c.y + 6.0 * a.sin())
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

/// The playhead's node for AccessKit: a status named "Playhead", its value in seconds, where
/// the arrangement draws it (`x`, at the arrangement's zoom and scroll; at the lanes' edge when
/// it is off to one side).
fn playhead(ui: &mut Ui, lanes: Rect, x: f32, seconds: f64) {
    if !lanes.is_positive() {
        return;
    }
    let x = x.clamp(lanes.min.x, lanes.max.x);
    let rect = Rect::from_min_max(
        egui::pos2(x - 1.0, lanes.min.y),
        egui::pos2(x + 1.0, lanes.max.y),
    );
    let resp = ui.interact(rect, Id::unique("playhead"), Sense::hover());
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Status, true, "Playhead");
        info.value = Some(seconds);
        info.current_text_value = Some(clock(seconds));
        info
    });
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
            .with_drag_and_drop(true)
            .with_icon(crate::icon::icon()),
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
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut ws = ws;
        ws.use_saved_prefs();
        // The system's Open and Save windows (the tests type a path instead).
        ws.shell.files.dialogs = true;
        // The first run, once prefs are read (not when the app opened a song it was given).
        if ws.shell.start_wanted {
            ws.start_first_run();
        }
        // Plug-in windows open in (or above) the app's window.
        #[cfg(windows)]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = cc.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    ws.devices.cards.parent = Some(ripple_bridge::WindowParent(w.hwnd.get()));
                }
            }
        }
        App { ws }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        // N7a: a panic in any view writes the song as a recovery copy, then the app closes.
        #[cfg(not(target_arch = "wasm32"))]
        if let Err(e) = crate::safety::catch(&mut self.ws, |ws| ws.ui(ui)) {
            crate::safety::crashed(&e);
        }
        #[cfg(target_arch = "wasm32")]
        self.ws.ui(ui);
    }
}

#[path = "browser/work.rs"]
mod browser_work;
#[path = "record/work.rs"]
mod record_work;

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
        // A command of the list this build doesn't run yet says so (none may be left).
        let missing = w
            .commands
            .list
            .iter()
            .map(|c| c.id.clone())
            .find(|id| !w.usable(id));
        if let Some(id) = missing {
            assert!(!w.run(&id));
            assert!(w.status().contains("isn't in this build yet"));
        }
    }
}
