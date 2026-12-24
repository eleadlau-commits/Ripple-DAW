//! The engine bridge: how a native UI (ripple-ui) drives the engine. The UI edits only the song
//! (ripple-song commands, docs/song.md); after each change it hands the bridge the song and the
//! ops the change made, and the bridge brings the engine in line ([`sync::SongSync`], the port
//! of the page's song.js / engine.js sync). Everything else that isn't the song goes through
//! the bridge too: transport, meters and the playhead, live (uncommitted) changes while a knob
//! is dragged, the audio interface, recording, plug-in windows and export.
//!
//! Two bridges implement [`EngineBridge`]:
//! - [`NativeBridge`] (desktop): ripple-native's `Backend` in process, the engine on the audio
//!   interface (or the simulated one, or pulled by hand for tests and offline work).
//! - [`WebBridge`] (browser): today's AudioWorklet engine (`app/web/engine-worklet.js` on
//!   `ripple_wasm.wasm`), over its message port, with the very messages the page sends.
//!
//! docs/bridge.md describes the trait, how a UI adopts it, and what the sync covers.
//!
//! ```no_run
//! use ripple_bridge::{EngineBridge, NativeBridge, SongChange};
//! use ripple_song::{json, Song};
//! let text = std::fs::read_to_string("core/samples/demo.briktion").unwrap();
//! let mut song = Song::open(&text, 0.0, 1).unwrap();
//! song.set_logging(true);
//! let mut bridge = NativeBridge::manual();
//! bridge.open_song(&song);
//! bridge.play();
//! // An edit: a command, then its ops (and renumberings) to the bridge.
//! let cmd = json::parse(r#"{"cmd":"setTrack","lane":0,"changes":{"gain":0.5}}"#).unwrap();
//! let answer = song.apply(&cmd).unwrap();
//! let mut change = SongChange::ops(song.take_log());
//! change.note_answer(&answer);
//! bridge.song_changed(&song, &change);
//! ```

pub mod ara;
pub mod clipenv;
pub mod control;
pub mod decode;
pub mod devices;
pub mod encode;
pub mod external;
pub mod instruments;
pub mod media;
#[cfg(not(target_arch = "wasm32"))]
pub mod midi_in;
pub mod msg;
pub mod pd;
pub mod plugauto;
pub mod registry;
pub mod status;
pub mod sync;
pub mod web;

#[cfg(not(target_arch = "wasm32"))]
pub mod native;
#[cfg(target_arch = "wasm32")]
pub mod worklet;

pub use control::{ControlKind, ControlMsg, LinkEvent, Mapped, SyncSettings, SyncState};
pub use media::Audio;
pub use msg::EngineMsg;
#[cfg(not(target_arch = "wasm32"))]
pub use native::NativeBridge;
pub use ripple_song::Song;
pub use sync::{SongChange, SongSync, StepKind};
pub use web::{Port, WebBridge};

/// Ripple's one sample rate.
pub const RATE: f64 = 48_000.0;

/// The bridge's id for audio it handed the engine.
pub type SampleId = u32;

/// The transport as the engine last told it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    pub playing: bool,
    /// The playhead, frames at 48 kHz (smoothed between the engine's reports while playing).
    pub position: f64,
    /// Counting in (the count-in's frames left), not yet playing the song.
    pub counting: bool,
    pub recording: bool,
}

/// What a track's session does, as the engine's clock last had it (mixwasm.js sessionView;
/// `ripple_engine::session::SessionView`): what plays, from which row, and what waits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotState {
    /// It has launched something: the arrangement is not heard on it.
    pub active: bool,
    /// The launches the engine has taken (a UI counts its own, so a state from before its last
    /// launch is not taken for the answer).
    pub launches: u32,
    pub playing: Option<SlotPlaying>,
    pub next: Option<SlotNext>,
}

/// The clip a track's session plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotPlaying {
    /// Its row (none: a clip sent with its launch).
    pub scene: Option<usize>,
    /// The frame its loop is counted from, and the frame it started on.
    pub base: u64,
    pub start: u64,
    /// The time round its loop the playhead is in: where it began, and its frames.
    pub loop_start: u64,
    pub loop_len: u64,
}

/// What waits on a track's session: a row (or a stop) at frame `at`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotNext {
    pub scene: Option<usize>,
    pub stop: bool,
    pub at: u64,
    /// A follow action or a repeat (not shown as waiting).
    pub auto: bool,
    pub follow: bool,
}

impl SlotState {
    /// From the numbers a status carries per track (mixwasm.js sessionView, SESSION_FIELDS).
    pub fn of_numbers(v: &[f64]) -> SlotState {
        let Some(&f) = v.first() else {
            return SlotState::default();
        };
        let n = |i: usize| v.get(i).copied().unwrap_or(0.0);
        let f = f as u32;
        let row = |x: f64| (x >= 0.0).then_some(x as usize);
        SlotState {
            active: f & 1 != 0,
            launches: n(1) as u32,
            playing: (f & 2 != 0).then(|| SlotPlaying {
                scene: row(n(2)),
                base: n(3) as u64,
                start: n(4) as u64,
                loop_start: n(5) as u64,
                loop_len: n(6) as u64,
            }),
            next: (f & 4 != 0).then(|| SlotNext {
                scene: row(n(7)),
                stop: f & 8 != 0,
                at: n(8) as u64,
                auto: f & 16 != 0,
                follow: f & 32 != 0,
            }),
        }
    }
}

/// The bands [`EngineBridge::spectrum`] gives (ripple-engine's `master::BANDS`).
pub const SPECTRUM_BANDS: usize = ripple_engine::master::BANDS;

/// The meters since they were last read: peaks (linear, 0..), gain reductions (dB, ≤ 0) and
/// loudness (LUFS, -inf unmeasured).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meters {
    /// Per track lane.
    pub tracks: Vec<f32>,
    pub reductions: Vec<f32>,
    /// Per return.
    pub returns: Vec<f32>,
    pub master: [f32; 2],
    pub master_reductions: [f32; 2],
    /// Momentary, short-term, integrated.
    pub loudness: [f32; 3],
    /// N7f: the true power since the last read (mean squares, linear: a true RMS meter's
    /// input), where the engine measures it (the native engine); None: the UI makes do with
    /// the peaks.
    pub power: Option<Powers>,
}

/// N7f: mean squares since the last read (linear amplitude squared; the square root is the
/// RMS level): per track lane (the two channels' mean), per return, the master's left and
/// right.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Powers {
    pub tracks: Vec<f32>,
    pub returns: Vec<f32>,
    pub master: [f32; 2],
}

/// The CPU meters (cpumeter.js `status.cpu`): shares of the audio deadline, 1 = all of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuLoads {
    pub load: f32,
    /// Per track lane.
    pub tracks: Vec<f32>,
    /// Per return.
    pub returns: Vec<f32>,
    pub master: f32,
}

/// What a live change moves (a knob or fader dragged, not yet committed as a command). Lanes as
/// the song numbers them: a track, a return at `sync::RETURN_LANE + r`.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveTarget {
    /// A track's or return's fader (linear gain 0..4).
    Gain(usize),
    /// Pan -1..1.
    Pan(usize),
    /// Send `send` (0 = A) of a track or return, 0..1.
    Send { lane: usize, send: usize },
    /// The master fader (linear gain).
    MasterGain,
    /// The crossfader, -1 (A) .. 1 (B).
    Crossfader,
    /// A VST3 plug-in's parameter (normalised 0..1), on the desktop.
    Plugin { lane: usize, slot: i32, id: u32 },
    /// A device's parameter by its id and field (as automation keys name it): its owner's
    /// chain sent with the parameter moved (a track's lane, a return's `RETURN_LANE + r`, the
    /// master's `MASTER_TRACK`).
    Device {
        lane: usize,
        device: String,
        field: String,
    },
}

/// A track's audio input for recording: an interface channel (0-based), one or a pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackInput {
    pub channel: u16,
    pub stereo: bool,
}

/// A finished recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub lane: usize,
    /// Where it starts on the timeline, frames (latency compensated).
    pub start: u64,
    pub audio: Audio,
}

/// A MIDI message played on an input (a keyboard, pads), as a UI records it (N6).
#[derive(Clone, Debug, PartialEq)]
pub struct MidiIn {
    /// The input's name.
    pub device: String,
    /// Its channel, 0..15.
    pub channel: u8,
    pub kind: MidiInKind,
    /// Where on the timeline it landed, seconds (as recording writes it down; NaN for a
    /// controller, which is written where the playhead is).
    pub t: f64,
    /// When it was played, seconds on a steady clock (Capture MIDI's own timing while stopped).
    pub wall: f64,
}

/// What a [`MidiIn`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MidiInKind {
    /// A note-on, or an off (velocity 0).
    Note { pitch: u8, velocity: u8 },
    /// A controller: `kind` 0 a CC (`number`), 1 pitch bend (-1..1), 2 channel pressure; a
    /// note's own 3 bend, 4 slide, 5 pressure (`number` its pitch). Values in the kind's range.
    Control { kind: u8, number: u8, value: f32 },
}

/// The MIDI ports there are (Settings' Audio and MIDI setup).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MidiPorts {
    /// Every input there is, open or not.
    pub inputs: Vec<String>,
    /// The inputs switched off.
    pub off: Vec<String>,
    pub outputs: Vec<String>,
    /// Why there is no MIDI (off Windows: "native MIDI is Windows only").
    pub error: Option<String>,
}

/// A MIDI clock message from an input (ticks, Start, Continue, Stop, the Song Position
/// Pointer), to follow (N7e: the page's `midiclock` messages, midiclock.js).
#[derive(Clone, Debug, PartialEq)]
pub struct MidiClock {
    /// The input's name.
    pub device: String,
    pub data: Vec<u8>,
    /// When it was played, seconds on the steady clock MIDI is stamped against.
    pub t: f64,
    /// The beat the engine was heard on at `t`, while the transport rolls.
    pub beat: Option<f64>,
}

/// The audio interface as it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioSetup {
    pub device: String,
    /// Frames per callback.
    pub buffer: u32,
    pub in_ms: Option<f64>,
    pub out_ms: Option<f64>,
    pub outputs: u32,
    /// Callbacks the driver reported late (dropouts).
    pub late: u64,
}

/// A change to the audio interface (none: as it is).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioRequest {
    pub device: Option<String>,
    pub buffer: Option<u32>,
}

/// The window a plug-in's editor opens in (an HWND on Windows), or the app window that owns a
/// sandboxed plug-in's own window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowParent(pub isize);

/// An open plug-in window. Dropping it closes the editor (a sandboxed plug-in's own window
/// stays its process's).
pub struct PluginWindow {
    pub name: String,
    /// Its size in pixels (0, 0 for a sandboxed window, which sizes itself).
    pub size: (i32, i32),
    /// Keeps the editor open.
    pub handle: Option<Box<dyn std::any::Any>>,
}

/// A VST3 plug-in found on this computer (the plug-in list a card picks from).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginClass {
    /// The `.vst3` it is in, and its class id (hex): what `setPlugin` saves.
    pub path: String,
    pub cid: String,
    pub name: String,
    pub vendor: String,
    pub categories: String,
    pub instrument: bool,
    /// Why the file couldn't be read (it is listed, but can't be picked).
    pub error: Option<String>,
}

/// A plug-in as the engine runs it (its card's state).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginStatus {
    pub name: String,
    /// Runs in a sandbox of its own (a crash only bypasses it).
    pub sandboxed: bool,
    /// Crashed: bypassed until loaded again.
    pub crashed: bool,
    /// Blocks its sandbox answered too late for, of the blocks it played.
    pub late: (u64, u64),
    /// The delay it adds, frames at 48 kHz (compensated).
    pub latency: u32,
    /// It has a window of its own (`open_plugin_window`).
    pub editor: bool,
    /// Why it didn't load (it isn't running).
    pub error: Option<String>,
}

/// One of a plug-in's parameters (normalised 0..1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginParam {
    pub id: u32,
    pub name: String,
    pub units: String,
    /// 0 continuous, else its number of steps.
    pub steps: i32,
    pub default: f64,
    pub value: f64,
    /// The value as the plug-in writes it ("-6.0 dB").
    pub text: String,
}

/// What a plug-in's own editor did with one of its parameters (VST3 beginEdit, performEdit,
/// endEdit), or a move its audio half reported (a `Move` with no `Begin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditGesture {
    Begin,
    Move,
    End,
}

/// A plug-in's change of its own parameter, for recording automation and overriding it (the
/// page's `onPluginEdits`).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginEdit {
    pub lane: usize,
    /// -1 the instrument, else the effect slot.
    pub slot: i32,
    pub id: u32,
    /// Normalised 0..1 (a `Move`'s; none for `Begin` and `End`).
    pub value: Option<f64>,
    pub gesture: EditGesture,
}

/// What to render: frames from `start`, for `frames`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderRequest {
    pub start: u64,
    pub frames: u64,
}

/// A render: the master at 48 kHz.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    pub audio: Audio,
}

impl Rendered {
    /// As a file in an export format (WAV, FLAC, MP3: [`encode::Format`]), dithered where it
    /// becomes integers.
    pub fn encode(&self, format: encode::Format) -> Result<Vec<u8>, String> {
        encode::encode(&self.audio, format, true)
    }

    /// As a WAV file: 48 kHz, 32-bit float, stereo (the project's own format).
    pub fn wav(&self) -> Vec<u8> {
        let n = self.audio.frames();
        let data = n * 8;
        let mut out = Vec::with_capacity(44 + data);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&48_000u32.to_le_bytes());
        out.extend_from_slice(&(48_000u32 * 8).to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data as u32).to_le_bytes());
        for i in 0..n {
            out.extend_from_slice(&self.audio.left[i].to_le_bytes());
            out.extend_from_slice(&self.audio.right[i].to_le_bytes());
        }
        out
    }
}

/// How a UI drives the engine. One per engine; every call is on the UI thread and returns at
/// once (nothing waits for the audio thread).
pub trait EngineBridge {
    // ---- The song ----

    /// A song was opened (or another one): the engine is brought in line with all of it.
    fn open_song(&mut self, song: &Song);
    /// The song changed: `change` holds the ops `Song::take_log` gave since the last call (undo
    /// and redo included) and the renumberings the commands answered. Only what changed is
    /// sent; renumbered tracks move in the engine in one step where it can.
    fn song_changed(&mut self, song: &Song, change: &SongChange);
    /// Audio the UI decoded itself for media `id` (formats the bridge doesn't read: it reads
    /// WAV from the song's files), or the files it kept after `Song::take_files`.
    fn add_media(&mut self, id: &str, audio: Audio);
    /// What the song has that the bridge doesn't play yet, as of the last sync.
    fn skipped(&self) -> Vec<String>;

    // ---- ARA (the desktop: ripple-vst3's ARA hosting) ----

    /// An archive of the song's (room.ara: a file of its project's ARA folder) for factory
    /// `factory`'s document, restored when its plug-in's clips are there. Call before
    /// [`EngineBridge::open_song`]: it goes ahead of the song's plug-ins (song.js loadAra).
    fn load_ara(&mut self, _factory: &str, _archive: &str, _bytes: &[u8]) {}
    /// Every ARA document's archive now (the plug-ins' edits), to keep with the song when it
    /// is saved (song.js keepAraArchives). Default: none.
    fn ara_archives(&mut self) -> Vec<ara::AraArchive> {
        Vec::new()
    }
    /// The tracks whose clips an ARA plug-in plays, and its slot (lane, slot). Default: none.
    fn ara_lanes(&self, _song: &Song) -> Vec<(usize, i32)> {
        Vec::new()
    }

    // ---- Transport ----

    fn play(&mut self);
    fn stop(&mut self);
    /// Moves the playhead to `frame`.
    fn locate(&mut self, frame: u64);
    /// The loop heard now, while a loop brace is dragged (none: off); the song's comes back at
    /// the next sync or [`EngineBridge::end_preview`].
    fn preview_loop(&mut self, range: Option<(u64, u64)>);
    /// The tempo heard now, while the tempo is dragged; as `preview_loop`.
    fn preview_tempo(&mut self, bpm: f64);
    /// The song's loop and tempo back (a preview ended without a command).
    fn end_preview(&mut self, song: &Song);
    /// The browser's preview (Live's cue): plays `audio` once from its start straight to the
    /// output, after the master and its meters, at `gain`; `None` stops it. The desktop plays it
    /// on the engine's cue bus (`Command::SetCue`); an engine without one plays nothing.
    fn preview(&mut self, _audio: Option<Audio>, _gain: f32) {}
    /// N7f: Cue Out (Live's, on the master): where the browser's previews and the metronome
    /// play, the interface's output pair `pair` past 1/2 (0: 1/2 with the master). This
    /// computer's setting, never the song's. Default: an engine with one output pair.
    fn set_cue_out(&mut self, _pair: u8) {}
    fn set_metronome(&mut self, on: bool);
    /// The count-in before recording or playing, frames (0: none).
    fn set_count_in(&mut self, frames: u64);

    // ---- Reading the engine ----

    fn transport(&self) -> Transport;
    /// The meters since the last read (peaks are held until read).
    fn meters(&mut self) -> Meters;
    /// The master output's spectrum now (the page's `engine.spectrum()`): [`SPECTRUM_BANDS`]
    /// bands log-spaced from 20 Hz to 20 kHz, dB (a full-scale sine about 0 in its band).
    /// Default: none (an engine that can't read its output).
    fn spectrum(&mut self) -> Option<Vec<f32>> {
        None
    }
    /// What Spectrum or Tuner device `device` hears now (its probe), as [`EngineBridge::spectrum`].
    /// Default: none.
    fn device_spectrum(&mut self, _device: &str) -> Option<Vec<f32>> {
        None
    }
    /// The pitch Tuner device `device` hears now (Hz, and how sure: 0..1; N7e: the page's
    /// probe `pitch`), or None (silence, or no probe). Default: none.
    fn device_pitch(&mut self, _device: &str) -> Option<(f32, f32)> {
        None
    }
    /// The CPU meters (shares of the audio deadline: the engine's, and each track's, return's
    /// and the master's Performance Impact), where the engine measures them. Default: none.
    fn cpu(&mut self) -> Option<CpuLoads> {
        None
    }

    // ---- Live changes ----

    /// Moves `target` to `value` now, without a command (a drag under way). False if the
    /// bridge can't move it live (commit a command instead).
    fn live(&mut self, target: &LiveTarget, value: f64) -> bool;
    /// The drag ended: `target` goes back to what the song says (if the drag committed a
    /// command, call after `song_changed`).
    fn end_live(&mut self, song: &Song, target: &LiveTarget);
    /// A mixer (`gain`, `pan`, `sendA`..), device (`dev:<id>:<field>`) or plug-in
    /// (`plug:<slot>:<id>`) envelope of `lane`
    /// overridden by hand or being written over (`on`: the
    /// engine stops playing it, Live's override) or played again; `key` None: every one played
    /// again (Re-enable Automation).
    fn override_automation(&mut self, _song: &Song, _lane: usize, _key: Option<&str>, _on: bool) {}
    /// A note played now on a track's instrument (velocity 0..1; 0 lets it go): `audition`
    /// plays it armed or not.
    fn note(&mut self, lane: usize, pitch: u8, velocity: f32, audition: bool);
    /// Session view: plays row `scene` (the song's scenes top to bottom,
    /// [`SongSync::scene_rows`]) of the track on `lane` from frame `at` (a quantised launch is
    /// the caller's frame; the engine then runs its follow actions and Repeat itself).
    fn launch_slot(&mut self, lane: usize, scene: usize, at: u64);
    /// Session view: the track on `lane` stops at frame `at`.
    fn stop_slot(&mut self, lane: usize, at: u64);
    /// Session view: every track back to the arrangement.
    fn back_to_arrangement(&mut self);
    /// Session view: as [`EngineBridge::launch_slot`], its loop counted from frame `origin`
    /// (Legato: it carries on from where the clip it takes over has got to).
    fn launch_slot_from(&mut self, lane: usize, scene: usize, at: u64, origin: Option<u64>) {
        let _ = origin;
        self.launch_slot(lane, scene, at);
    }
    /// Session view (N7f): as [`EngineBridge::launch_slot_from`], the slot's clip played as one
    /// of its own: its level scaled by `gain` (a launch's velocity on the slot's Velocity
    /// amount, session.js clipFor), or its take `take` in its place (auditioning a take).
    /// Default: the slot as it is.
    #[allow(clippy::too_many_arguments)]
    fn launch_slot_as(
        &mut self,
        song: &Song,
        lane: usize,
        scene: usize,
        at: u64,
        origin: Option<u64>,
        gain: f64,
        take: Option<&str>,
    ) {
        let _ = (song, gain, take);
        self.launch_slot_from(lane, scene, at, origin);
    }
    /// Session view: Repeat held on row `scene` of the track on `lane` (none: let go): the
    /// engine launches it again on each line of `quant` ([kind: 0 a sixteenth, 1 bars, 2
    /// beats; value], session.js repeatQuant).
    fn repeat_slot(&mut self, _lane: usize, _scene: Option<usize>, _quant: [f64; 2]) {}
    /// Session view: what the track on `lane` (a return's at `sync::RETURN_LANE + r`) plays
    /// and what waits, as the engine last said; none where the bridge can't tell.
    fn slot_state(&self, _lane: usize) -> Option<SlotState> {
        None
    }

    // ---- The audio interface ----

    /// The drivers there are (empty in the browser, which picks its own output).
    fn audio_devices(&self) -> Vec<String>;
    /// The interface as it runs (none when no device is open).
    fn audio_setup(&self) -> Option<AudioSetup>;
    /// Opens another driver or buffer size. `Ok(Some(sentence))`: it opened, but not as asked
    /// (a device whose inputs were refused plays without them): the UI shows the sentence.
    fn set_audio(&mut self, request: &AudioRequest) -> Result<Option<String>, String>;
    /// Where the sound goes, in a sentence (the device, its driver, the outputs; that ASIO
    /// doesn't play through the PC's speakers). None where the UI can't say.
    fn audio_route(&self) -> Option<String> {
        None
    }
    /// Closes the audio device and opens it again, the song carrying on (Restart audio).
    fn restart_audio(&mut self) -> Result<(), String> {
        Err("there is no audio device to restart here".into())
    }
    /// Stop all sound (panic): the transport stops, every note is released and the effects'
    /// tails are cleared.
    fn stop_all_sound(&mut self) {}

    // ---- Recording ----

    /// Arms a track with its input (none disarms it).
    fn arm(&mut self, lane: usize, input: Option<TrackInput>);
    /// A track hears the interface's `input` without being armed (Monitor In; None: it
    /// hears none). The engine's own input routing, as the page's `trackInput`.
    fn listen(&mut self, _lane: usize, _input: Option<TrackInput>) {}
    /// How many inputs the audio interface has open (0: none, or no interface).
    fn audio_inputs(&self) -> u32 {
        0
    }
    /// Recording on or off (with the transport: Live's arrangement record).
    fn record(&mut self, on: bool);
    /// The recordings finished since the last call (the UI adds them to the song).
    fn take_recordings(&mut self) -> Vec<Take>;

    /// Why the recording just handed out lost audio, in words (an armed track's input isn't
    /// on the interface, blocks dropped), or None when nothing was lost (gaps-found 5 and 7).
    fn take_note(&mut self) -> Option<String> {
        None
    }

    // ---- MIDI input (N6) ----

    /// Arms an instrument track or not: it hears the MIDI keyboards (and live notes) and
    /// records no audio (no interface input).
    fn arm_notes(&mut self, _lane: usize, _on: bool) {}
    /// The tracks the MIDI keyboards play (the armed instrument tracks).
    fn set_midi_targets(&mut self, _lanes: &[usize]) {}
    /// The MIDI notes and controllers played since the last call (the desktop's own inputs).
    fn take_midi(&mut self) -> Vec<MidiIn> {
        Vec::new()
    }
    /// The MIDI inputs and outputs there are.
    fn midi_ports(&mut self) -> MidiPorts {
        MidiPorts {
            error: Some("no MIDI here".into()),
            ..MidiPorts::default()
        }
    }
    /// Switches the inputs named in `off` off (every other on).
    fn set_midi_off(&mut self, _off: Vec<String>) {}
    /// MPE input on or off for every MIDI input (the page's `midimpe`): a member channel's
    /// bend, slide and pressure are its note's own (a controller that sends its MPE
    /// Configuration Message is MPE either way).
    fn set_mpe(&mut self, _on: bool) {}
    /// Whether an input plays MPE now: the setting, or a controller that configured itself.
    fn mpe(&self) -> bool {
        false
    }
    /// The MIDI clock messages heard since the last call (to follow: midiclock.js).
    fn take_midi_clock(&mut self) -> Vec<MidiClock> {
        Vec::new()
    }
    /// Moves the playing transport by `frames` (MIDI clock in's phase lock; the engine's
    /// `NudgePhase`).
    fn nudge_phase(&mut self, _frames: i64) {}

    // ---- Plug-in windows ----

    /// Opens the editor of the plug-in in `slot` (-1 the instrument) of `lane`, inside `parent`
    /// (or, sandboxed, above it). Errors where there is none or it has no window.
    ///
    /// # Safety
    /// `parent` must be a live window of the caller's (an HWND), and this is called on the UI
    /// thread that owns it.
    unsafe fn open_plugin_window(
        &mut self,
        lane: usize,
        slot: i32,
        parent: WindowParent,
    ) -> Result<PluginWindow, String>;

    // ---- Plug-ins (the desktop; others have none) ----

    /// The VST3 plug-ins on this computer (a scan of the standard folders: slow the first
    /// time, so call it when the list is opened, not every frame).
    fn plugin_list(&mut self) -> Vec<PluginClass> {
        Vec::new()
    }
    /// The plug-in in `slot` (-1 the instrument) of `lane` as it runs, or why it doesn't; none
    /// where the song has none there (or on a bridge without plug-ins).
    fn plugin_status(&self, _lane: usize, _slot: i32) -> Option<PluginStatus> {
        None
    }
    /// Its parameters, with their values now.
    fn plugin_params(&mut self, _lane: usize, _slot: i32) -> Vec<PluginParam> {
        Vec::new()
    }
    /// The plug-ins' own edits since last asked (their windows' gestures), oldest first.
    fn take_plugin_edits(&mut self) -> Vec<PluginEdit> {
        Vec::new()
    }
    /// Its settings as the song keeps them (`setPluginState`, before saving).
    fn plugin_state(&mut self, _lane: usize, _slot: i32) -> Option<Vec<u8>> {
        None
    }
    /// Whether plug-ins loaded from now on run in sandboxes of their own (crash isolation; the
    /// page's `plugin-sandbox`). Loaded ones move when [`EngineBridge::reload_plugins`] runs.
    fn set_plugin_sandbox(&mut self, _on: bool) {}
    /// The plug-ins marked stable on this computer (class id, or path for one without), which
    /// run in the app while sandboxes are on (the page's `plugin-stable-in-app`); None: every
    /// plug-in sandboxed unless its own "In app" says otherwise.
    fn set_stable_plugins(&mut self, _ids: Option<Vec<String>>) {}
    /// Loads the song's plug-ins again (one slot, or all): a crashed one's Restart, or after
    /// the sandbox settings changed. Their settings are the song's (`setPluginState` first).
    fn reload_plugins(&mut self, _song: &Song, _which: Option<(usize, i32)>) {}
    /// Pure Data patches in processes of their own (`pd-isolate`): the patches that couldn't
    /// move (they play on where they were).
    fn set_patch_isolation(&mut self, _on: bool) -> Vec<String> {
        Vec::new()
    }

    // ---- Export ----

    /// Renders the song offline (faster than real time, plug-ins in offline mode), on this
    /// thread: the master at 48 kHz.
    fn render(&mut self, song: &Song, request: &RenderRequest) -> Result<Rendered, String>;

    /// Renders track `lane` as a freeze or bounce hears it (freeze.js renderSpan): the song
    /// offline with the track at unity, nothing soloed (a group's tracks playing for it), tapped
    /// after its fader. `song` may be a copy edited for the render (a bounce of some clips).
    /// None where there is no offline engine (the browser).
    fn render_track(
        &mut self,
        _song: &Song,
        _request: &RenderRequest,
        _lane: usize,
    ) -> Result<Rendered, String> {
        Err("rendering a track needs the desktop app".into())
    }

    /// Renders the song offline as [`EngineBridge::render`] does, with the stems of `lanes`
    /// (tracks, groups, returns as `RETURN_LANE + r`) tapped after their faders in the same
    /// pass (N7d: stems without the return and master effects, exporter.js nativeStems): the
    /// master's render and each stem's, in `lanes`' order. Err where there is no offline
    /// engine (the browser).
    fn render_stems(
        &mut self,
        _song: &Song,
        _request: &RenderRequest,
        _lanes: &[usize],
    ) -> Result<(Rendered, Vec<Rendered>), String> {
        Err("rendering stems needs the desktop app".into())
    }

    /// Call every UI frame: frees what the engine let go of, reads its status.
    fn poll(&mut self);

    // ---- Controllers and sync (N6 surfaces: `control`) ----

    /// The controller messages (CCs, notes, bends) heard since last asked, for MIDI mapping and
    /// control surfaces. None where there is no MIDI input.
    fn take_controls(&mut self) -> Vec<ControlMsg> {
        Vec::new()
    }
    /// The messages mappings take: the MIDI path swallows them rather than playing them.
    fn set_mapped(&mut self, _list: &[Mapped]) {}
    /// Bytes to a MIDI output by name (a grid controller's lights).
    fn midi_out(&mut self, _device: &str, _data: &[u8]) {}
    /// Link, MIDI clock out and their settings.
    fn set_sync(&mut self, _settings: &SyncSettings) {}
    /// The song's tempo, for the Link session.
    fn link_tempo(&mut self, _bpm: f64) {}
    /// What the sync side says now; None where there is none (the browser).
    fn sync_status(&self) -> Option<SyncState> {
        None
    }
    /// Link's news since last asked (its tempo, starts and stops, where to play from).
    fn take_link_events(&mut self) -> Vec<LinkEvent> {
        Vec::new()
    }
}

/// The engine message for a live change the bridges send as it is (sends and devices need the
/// sync's memory or aren't live yet).
pub(crate) fn live_message(target: &LiveTarget, value: f64) -> Option<EngineMsg> {
    Some(match *target {
        LiveTarget::Gain(lane) => EngineMsg::Gain {
            track: lane,
            gain: value as f32,
        },
        LiveTarget::Pan(lane) => EngineMsg::Pan {
            track: lane,
            pan: value as f32,
        },
        LiveTarget::MasterGain => EngineMsg::Master { gain: value as f32 },
        LiveTarget::Crossfader => EngineMsg::Crossfader { pos: value as f32 },
        LiveTarget::Plugin { lane, slot, id } => EngineMsg::Param {
            track: lane,
            slot,
            id,
            value,
        },
        LiveTarget::Send { .. } | LiveTarget::Device { .. } => return None,
    })
}
