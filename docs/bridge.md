# The engine bridge: `ripple-bridge`

The native UI (`ripple-ui`, egui) talks to two things only: the song (`ripple-song`: commands,
queries, the op log; [song.md](song.md) "The API a native client uses") and the engine, through
the `EngineBridge` trait in `engine/crates/ripple-bridge`. The bridge is where the page's
engine sync now lives in Rust (`song.js` `sync`, `engine.js`'s memory of what it sent), so both
UIs could play a song the same way. Today's page is unchanged and keeps its own copy.

Two implementations:

| | `NativeBridge` (desktop) | `WebBridge<P: Port>` (browser) |
|---|---|---|
| Engine | `ripple-native`'s `Backend` in process; the engine on the audio interface (`NativeBridge::open`), the simulated one (`simulated`, feature `sim`) or run by hand (`manual`, `process`) | today's AudioWorklet (`engine-worklet.js` on `ripple_wasm.wasm`) |
| Messages | `EngineMsg::to_native()` → `ripple_native::Msg`, handled at once (no text) | `EngineMsg::to_json()`: the page's own messages, batched as engine.js batches them |
| Port | — | `worklet::WorkletPort` (wasm32): the `AudioWorkletNode`'s port and the audio clock; the shell makes the node as `engine.js` `startNow` does |
| Renumbering tracks | `Backend::relane` (refused while plug-ins or ARA hold lanes: then resent) | the worklet's `relane` message |
| Export | `render`: an offline engine sharing the live one's audio, `ripple_native::render` | `render` errors; `song_messages` gives the list the page's export worker takes |
| Audio interface, plug-in windows | yes | no (the browser picks its output; no VST3) |

## Adopting it

```rust
use ripple_bridge::{EngineBridge, NativeBridge, SongChange};

let mut song = ripple_song::Song::open(&text, now, seed)?;
song.set_logging(true);                    // the bridge follows the op log
let mut engine: Box<dyn EngineBridge> = Box::new(NativeBridge::open(None, 256, true)?);
engine.open_song(&song);

// Every edit is a command; its ops (and its renumberings) go to the bridge.
let answer = song.apply(&cmd)?;
let mut change = SongChange::ops(song.take_log());
change.note_answer(&answer);               // `{ value, relanes }` of track commands
engine.song_changed(&song, &change);

// Undo and redo are ops like any edit.
song.undo();
engine.song_changed(&song, &SongChange::ops(song.take_log()));

// Every UI frame.
engine.poll();
let t = engine.transport();               // playhead (frames), playing, counting, recording
let m = engine.meters();                  // peaks held until read
```

Rules for a UI:

- Call `song_changed` after every call that changed the song (`apply`, `apply_quiet`,
  `undo`, `redo`, `rollback_step`...), with the log taken since the last one. Several changes
  may go as one (concatenate their ops and relanes): only the state at the end is synced.
- Pass the answers' `relanes` (`SongChange::note_answer`): the engine then moves its tracks in
  one step instead of being sent every renumbered track again. Undo and redo of a renumbering
  carry no answer: the sync then sends the renumbered tracks again (correct, only slower).
- A drag that isn't committed yet goes through `live(target, value)` (faders, pan, sends, the
  master, the crossfader, plug-in parameters); `end_live(song, target)` after the drag (after
  `song_changed` if the drag committed a command) puts the song's value back. `live` answers
  false for what can't move live yet (device parameters): commit a quiet command instead.
- A loop brace or tempo dragged: `preview_loop` / `preview_tempo`, then `end_preview` (or the
  command).
- Recordings: `arm`, `record`, then `take_recordings` each frame; the UI puts takes into the
  song with ripple-song's recording commands.
- `open_plugin_window` is `unsafe`: `parent` must be a live window (an HWND) on the UI thread.
  A sandboxed plug-in opens its own window above `parent` (`handle` is none).
- Audio the bridge can't read (it reads WAV of any rate and depth from the song's files and
  converts it to 48 kHz) is decoded by the UI and handed over with `add_media(id, audio)`, as
  are files the UI kept after `Song::take_files`.

## The trait

```rust
pub trait EngineBridge {
    // The song
    fn open_song(&mut self, song: &Song);
    fn song_changed(&mut self, song: &Song, change: &SongChange);
    fn add_media(&mut self, id: &str, audio: Audio);
    fn skipped(&self) -> Vec<String>;
    // Transport
    fn play(&mut self);
    fn stop(&mut self);
    fn locate(&mut self, frame: u64);
    fn preview_loop(&mut self, range: Option<(u64, u64)>);
    fn preview_tempo(&mut self, bpm: f64);
    fn end_preview(&mut self, song: &Song);
    fn set_metronome(&mut self, on: bool);
    fn set_count_in(&mut self, frames: u64);
    // Reading the engine
    fn transport(&self) -> Transport;
    fn meters(&mut self) -> Meters;
    // Live changes
    fn live(&mut self, target: &LiveTarget, value: f64) -> bool;
    fn end_live(&mut self, song: &Song, target: &LiveTarget);
    fn note(&mut self, lane: usize, pitch: u8, velocity: f32, audition: bool);
    // The audio interface
    fn audio_devices(&self) -> Vec<String>;
    fn audio_setup(&self) -> Option<AudioSetup>;
    fn set_audio(&mut self, request: &AudioRequest) -> Result<(), String>;
    // Recording
    fn arm(&mut self, lane: usize, input: Option<TrackInput>);
    fn record(&mut self, on: bool);
    fn take_recordings(&mut self) -> Vec<Take>;
    // Plug-in windows
    unsafe fn open_plugin_window(&mut self, lane: usize, slot: i32, parent: WindowParent)
        -> Result<PluginWindow, String>;
    // Export
    fn render(&mut self, song: &Song, request: &RenderRequest) -> Result<Rendered, String>;
    // Every UI frame
    fn poll(&mut self);
}
```

Frames are at 48 kHz throughout; lanes are the song's (a track, a return at `0x1000 + r`).
Every call returns at once; nothing waits for the audio thread, and nothing on the audio thread
changed for the bridge (it sends the same messages the page sends).

## What the sync covers

Ported from the page (`sync.rs` names each function it ports):

- Tracks: fader, pan, mute, solo, Activator (and a deactivated group's tracks), Track Delay,
  sends (pre/post), Audio To (groups), Audio From with its tap, MIDI From/To, crossfader side,
  Monitor, Ext. Out (desktop), mixer automation (fader, pan, sends), the built-in synth
  (`synthOf`), VST3 plug-ins by slot (desktop), lanes past the song reset (`goneLanes`).
- Audio clips (unwarped): place, trims, gain, fades, crossfades with equal-power fades
  (`crossfaded`), clip gain and pan envelopes; changed clips sent, moved ones moved, others left.
- MIDI clips: notes (chance and velocity range packed in the pitch, `notePitchCode`), steady or
  mapped tempo (`midiView`), controller lanes (`controlSteps`).
- Returns' mixers and automation; the master fader, its automation, the crossfader.
- The tempo, its map and time signatures (`timingMessage`; a beat-moving change keeps the
  playhead on its beat), the loop, punch-in and punch-out.
- Renumbering (`relaneTable`, `relaneNow`): what the sync remembers per lane moves with the
  engine's tracks.
- Incremental: an edit that touched only items (a clip moved, trimmed, faded, added) compares
  only those clips (and their track's, where crossfades join them: `syncClips`); anything else
  compares everything, which costs only what changed to send.

Not yet (listed by `skipped()` when a song has them, so a UI can say so): warped clips,
frozen tracks, device chains (`devicesMessage`: the free devices, racks, MIDI effects, the
master's EQ/glue/limiter chain, returns' reverb and delay) and so device parameters live, the
instruments other than the built-in synth (Sampler, Drum Rack, Wavetable, Drift, FM and the
registered ones), sidechain sources, clip envelopes of MIDI clips on mixer parameters,
unlinked clip envelopes, grooves and per-note expression, the Session view, ARA, Pd patches,
Hybrid Reverb impulse responses. The browser bridge renders through the page's export worker.

## Tests

`engine/crates/ripple-bridge/tests`:

- `demo.rs`: the demo song (`core/samples/demo.briktion`) on the simulated interface (it plays,
  the playhead moves, the meters and the output carry sound), on an engine run by hand (sound
  where each clip is, a live fader move and its end), and rendered.
- `incremental.rs`: random songs through random commands (tracks inserted, moved, deleted,
  grouped, among clip, MIDI, mixer, tempo, loop, automation, return and master edits, undone
  and redone), each synced from the op log alone; at checkpoints what the sync remembers equals
  a fresh open's, and at the end both engines play the song bit for bit the same
  (`BRIDGE_RUNS`, `BRIDGE_SEED`). A track insert moves the engine's tracks in one step and
  sends no clip again.
- `web_protocol.rs`: the WebBridge's messages read by `ripple_native::Msg` (the protocol the
  worklet takes), samples answered late as the worklet answers; after random edits its engine
  plays as a fresh NativeBridge's does.

## Saving and opening a song (project folders)

A song on disk is a project folder (`ripple_native::project`, shared with the desktop app's
page): `My Song/My Song.ripple` with each file entry `{ mime, path: "Media/<id>.<ext>" }` in place
of inline `data`, the audio in `Media/`, and the song's `Exports`, `Frozen`, `Versions`, `Stems`,
`ARA`, `Patches` beside it. A native UI uses the same calls:

- `project::plan(chosen)` turns the Save window's choice into a `Target` (a new folder `D\N`, or
  the project `D` the person chose inside); ask before replacing when `replaces`.
- `project::save(&song_file, &text, copy_from)` writes the song (`Song::save`'s text, files
  inline or left out when `media_ids` says the folder has them) and its media; `copy_from` is the
  old project for Save As (or the song's folder before its first save).
- `project::open(path)` reads a project's song with its media inline (a loose `.ripple` from
  anywhere comes back as it is) for `Song::open`; `project` says where later saves go.
- `project::song_dir` is the folder for exports and versions; `window_title` the title bar.
