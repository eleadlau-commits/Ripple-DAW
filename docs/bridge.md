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
  one step instead of being sent every renumbered track again. Undo and redo of a step that
  renumbered move them back and again the same way: the sync keeps each undo step's
  renumbering in step with the song's history (song.js keeps `relane` on its steps). It works
  out an undo or redo from the history's depths; a caller that knows can say so
  (`SongChange::step = Some(StepKind::Undo)` / `Redo` / `Made`).
- A drag that isn't committed yet goes through `live(target, value)` (faders, pan, sends, the
  master, the crossfader, plug-in parameters, device parameters: `LiveTarget::Device` sends
  the owner's chain with the parameter moved); `end_live(song, target)` after the drag (after
  `song_changed` if the drag committed a command) puts the song's value back.
- `override_automation(song, lane, Some(key), true)` stops the engine playing a mixer envelope
  (`gain`, `pan`, `sendA`..`sendH`) of a track, return or the master: moved by hand, it is
  overridden (Live's; the page's autorec.js silence) and the fader's own value plays;
  `override_automation(song, _, None, false)` plays every one again (Re-enable Automation).
  The sync keeps the set (`SongSync::set_overridden`, `clear_overridden`).
- `listen(lane, input)` has a track hear the interface's input without arming it (Monitor
  In); `audio_inputs()` is how many inputs the interface has open (the heads' input menu).
- Session view: the sync keeps each track's slot table in the engine (`session.js` syncSlots);
  `launch_slot(lane, row, at)`, `stop_slot(lane, at)` and `back_to_arrangement()` play it
  (rows are `SongSync::scene_rows`; the engine runs follow actions and Repeat on its own
  clock). A quantised launch's frame is the caller's to work out.
  `launch_slot_from(lane, row, at, origin)` is a Legato launch (the new clip picks up at the
  old one's place from `origin`), `repeat_slot(lane, Some(row), [kind, value])` retriggers a
  slot on a grid while held (`None` lets go), and `slot_state(lane)` reads what the engine
  plays (`SlotState`: active, launches taken, the clip playing with its start and loop, the
  next launch or stop and when): the native UI's grid reconciles its rings and blinking with it.
- Export: `render` then `Rendered::encode(Format::Wav32 | Wav { bits } | Flac { bits } |
  Mp3 { kbps })` (`encode.rs`: flac.js ported byte for byte, MP3 through `ripple-mp3`).
- A loop brace or tempo dragged: `preview_loop` / `preview_tempo`, then `end_preview` (or the
  command).
- Recordings: `arm`, `record`, then `take_recordings` each frame; the UI puts takes into the
  song with ripple-song's recording commands. The NativeBridge hands none out while recording
  plays, and ends them with `Backend::finish_takes` once `record(false)`, so a take comes back
  whole. The input a track records is
  `ripple_song::tracks::interface_input(track.input)`; the interface's inputs by name are
  `ripple_native::recording::input_choices`. Ending a recording on `ripple_native::Backend`,
  `finish_takes` turns the record switch off and waits for the engine before handing takes
  out (none cut short), and `take_report` with `recording::take_note` says why one came back
  empty (gaps-found 5 and 7).
- A seek's `seq` in the native status is the engine's `Status::ack`: told once the engine has
  moved, so a status from before it (the old position) is never taken for after it.
- A rack's chains and macros move live by a path in `LiveTarget::Device`'s field:
  `macros.2.value`, `chains.0.volume`, `chains.1.key.lo`, `chains.3.sends.1`, `returns.0.pan`
  (a path that isn't there sends nothing).
- Plug-ins (the desktop; the others answer none): `plugin_list()` scans for VST3 plug-ins
  (`PluginClass`: path, class id, name, vendor, instrument, or why it couldn't be read);
  `plugin_status(lane, slot)` says how one runs (`PluginStatus`: sandboxed, crashed, late
  blocks, latency in frames, whether it has a window, or why it didn't load);
  `plugin_params` its parameters with their text; `plugin_state` its settings for
  `setPluginState`.
  `take_plugin_edits` the plug-ins' own windows' gestures since last asked (`PluginEdit`:
  lane, slot, parameter, value, Begin, Move or End), for recording automation (N7c).
  `NativeBridge` plays plug-in envelopes (`plug:<slot>:<id>`, the track's and its MIDI clips')
  as the page's sync does (`SongSync`, one path), taken off while `override_automation` holds
  them (overridden by hand or being written over) and sent again when the plug-in is reloaded.
- `open_plugin_window` is `unsafe`: `parent` must be a live window (an HWND) on the UI thread.
  A sandboxed plug-in opens its own window above `parent` (`handle` is none).
- The bridge reads every audio kind the page reads from the song's files and converts it to
  48 kHz (`media::decode`; N7d `src/decode/`: WAV, AIFF, FLAC, MP3, Ogg Vorbis and Opus,
  WebM/Matroska with Opus, Vorbis, AAC or PCM, MP4/M4A plain or fragmented with AAC, Opus or
  MP3, ADTS AAC; all pure Rust). A file it can't read is listed in `skipped()` with what it is
  and why. Audio the UI decoded itself (a recording just made) and files the UI kept after
  `Song::take_files` are handed over with `add_media(id, audio)`.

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
    fn override_automation(&mut self, song: &Song, lane: usize, key: Option<&str>, on: bool);
    fn note(&mut self, lane: usize, pitch: u8, velocity: f32, audition: bool);
    // The audio interface
    fn audio_devices(&self) -> Vec<String>;          // keys: an ASIO driver's name, `WASAPI: <name>`
    fn audio_setup(&self) -> Option<AudioSetup>;
    fn set_audio(&mut self, request: &AudioRequest) -> Result<Option<String>, String>; // Some: opened, but not as asked
    fn audio_route(&self) -> Option<String>;          // where the sound goes, in a sentence
    fn restart_audio(&mut self) -> Result<(), String>; // close and reopen the device, song kept
    fn stop_all_sound(&mut self);                      // panic: stop, notes off, tails cleared
    // Recording
    fn arm(&mut self, lane: usize, input: Option<TrackInput>);
    fn listen(&mut self, lane: usize, input: Option<TrackInput>);
    fn audio_inputs(&self) -> u32;
    fn record(&mut self, on: bool);
    fn take_recordings(&mut self) -> Vec<Take>;
    fn take_note(&mut self) -> Option<String>;        // a take the engine missed, in a sentence
    fn arm_notes(&mut self, lane: usize, on: bool);   // live notes into an instrument track
    fn set_midi_targets(&mut self, lanes: &[usize]);  // the armed lanes MIDI input plays
    fn take_midi(&mut self) -> Vec<MidiIn>;           // notes and controls since the last call
    fn midi_ports(&self) -> MidiPorts;                // MIDI inputs, outputs, the ones off
    fn set_midi_off(&mut self, off: Vec<String>);
    // N7e (defaults: off, none, nothing)
    fn set_mpe(&mut self, on: bool);                  // MPE input for every MIDI input
    fn mpe(&self) -> bool;                            // the setting, or a controller that configured itself
    fn take_midi_clock(&mut self) -> Vec<MidiClock>;  // clock in: bytes, stamp, the beat heard then
    fn nudge_phase(&mut self, frames: i64);           // clock in's phase lock (NudgePhase)
    fn device_pitch(&mut self, device: &str) -> Option<(f32, f32)>; // a Tuner's pitch and how sure
    // Plug-in windows
    unsafe fn open_plugin_window(&mut self, lane: usize, slot: i32, parent: WindowParent)
        -> Result<PluginWindow, String>;
    fn plugin_list(&mut self) -> Vec<PluginClass>;                       // default: none
    fn plugin_status(&self, lane: usize, slot: i32) -> Option<PluginStatus>;
    fn plugin_params(&mut self, lane: usize, slot: i32) -> Vec<PluginParam>;
    fn plugin_state(&mut self, lane: usize, slot: i32) -> Option<Vec<u8>>;
    // Export
    fn render(&mut self, song: &Song, request: &RenderRequest) -> Result<Rendered, String>;
    // Every UI frame
    fn poll(&mut self);
    // Controllers, MIDI out and Link (N6 surfaces; every one has a default: none, nothing)
    fn take_controls(&mut self) -> Vec<ControlMsg>;     // CCs, notes, bends since the last call
    fn set_mapped(&mut self, mapped: &[Mapped]);        // messages the mappings take (not played)
    fn midi_out(&mut self, output: &str, bytes: &[u8]); // a grid's lights, SysEx
    fn set_sync(&mut self, s: &SyncSettings);           // Link, Start Stop Sync, MIDI clock out
    fn link_tempo(&mut self, bpm: f64);                 // the song's tempo to the Link session
    fn sync_status(&mut self) -> Option<SyncState>;     // None: no sync side (the browser)
    fn take_link_events(&mut self) -> Vec<LinkEvent>;   // the session's tempo, play, position
}
```

The controller types are in `src/control.rs`. On `NativeBridge` the sync side is
ripple-native's `sync::Sync` (the page's `sync`, `linktempo` and `midiout` messages), started
on first use; `poll` refreshes its outputs and passes its nudges on. The desktop's MIDI inputs
(`midi_in.rs`) reach the UI as `take_midi` events; the UI offers each to its controllers as a
`ControlMsg` (`ControlMsg::of_midi`: the grid controller first, then MIDI mapping, as the page's
midi-input.js offers each message to `onMessage`) and records only those neither takes. What
mappings and the grid controller take is told with `set_mapped`, so the input doesn't also play
it on the armed tracks. `take_controls` / `NativeBridge::push_control` carry messages that come
another way (tests).

Frames are at 48 kHz throughout; lanes are the song's (a track, a return at `0x1000 + r`).
Every call returns at once; nothing waits for the audio thread, and nothing on the audio thread
changed for the bridge (it sends the same messages the page sends).

## What the sync covers

Ported from the page (`sync.rs`, `devices.rs`, `instruments.rs` name each function they port):

- Tracks: fader, pan, mute, solo, Activator (and a deactivated group's tracks), Track Delay,
  sends (pre/post), Audio To (groups), Audio From with its tap, MIDI From/To, crossfader side,
  sidechain sources (`sidechainsOf`, its keys and taps), Monitor, Ext. Out (desktop), mixer
  automation (fader, pan, sends), VST3 plug-ins by slot (desktop), lanes past the song reset
  (`goneLanes`).
- Device chains (`devicesMessage`) on tracks, returns and the master: every device kind's
  numbers (`deviceFloats`, by the registry's layouts), racks with their chains, macros and
  their maps, modulators, MIDI effects (a following Scale takes its clips' key), the chain
  racks' layouts (`chainLayoutFloats`), meter probes, devices' engine slots kept per device
  (`DeviceSlots`); device parameters' automation by slot (`autoTargets`, `dropStaleUnits`);
  the master's EQ/glue/limiter (`masterfx`). The page's device registry
  (`core/song-devices.js` `deviceSchema`, the kinds' layouts and defaults) is
  `page_registry.json`, written by `node scripts/bridge-registry.mjs` (CI checks it is up to
  date) and installed as ripple-song's registry when the client hasn't set one.
- Instruments (`instrumentTargets`, engine.js `instrument`, `sampler`, `zone`, `pad`,
  `wavetable`, `synth2`, `synth3`, `instsample`): the built-in synth, Sampler, Simpler-style
  pads and Drum Rack (with Drum Sampler and Drum Synth pads), Wavetable (its tables, drawn or
  from a WAV), Drift, FM, and every registered instrument (Analog, Electric, Mallet, Tension,
  Collision, Bass, Poli, Meld, Granulator, Looplet...) on its lane, an Instrument Rack's and a
  Drum Rack's chains on their chain lanes.
- Audio clips: place, trims, gain, fades, crossfades with equal-power fades (`crossfaded`),
  clip gain and pan envelopes (through the clip's warp, `clipEnvelopeFrames`); changed clips
  sent, moved ones moved, others left.
- Warped clips (`warpOf`, `placeClips`' live path): every mode (Beats, Tones, Complex, Re-Pitch,
  Complex Pro, Texture) warped by the engine as it plays, from the recording, placed by beats:
  Seg. BPM, warp markers, transposition, Beats' envelope, Complex Pro's formants, Texture's
  grain and flux; the recording's hits (`warpMarks`: the engine's own transient detector, found
  once per recording) and a groove's moved transients (`playedPoints`, ripple-song's groove
  arithmetic). Sent again only when its warp changes (`sameWarp`), not for a tempo change.
- MIDI clips: notes (chance and velocity range packed in the pitch, `notePitchCode`), steady or
  mapped tempo (`midiView`), controller lanes (`controlSteps`), grooves (`playedNotes`, through
  ripple-song's groove arithmetic).
- Returns' mixers, devices and automation; the master fader, its devices, its automation, the
  crossfader.
- The tempo, its map and time signatures (`timingMessage`; a beat-moving change keeps the
  playhead on its beat), the loop, punch-in and punch-out.
- Session view: each track's and return's slot table (`putSlot`, `slotInfo`): MIDI slots (with
  their grooves), audio slots (stretched when warped to another tempo), returns' envelope
  clips, their clip envelopes, follow actions, legato.
- Renumbering (`relaneTable`, `relaneNow`), and undoing and redoing one (`relaneInverse`): what
  the sync remembers per lane moves with the engine's tracks.
- Media no longer played is let go of (engine.js `free`) at the end of a full sync: the engine
  drops its reference on the control side and the audio goes by the engine's garbage path.
  Media a client handed over (`add_media`) is kept.
- Incremental: an edit that touched only items (a clip moved, trimmed, faded, added) compares
  only those clips (and their track's, where crossfades join them or joined them: `syncClips`);
  anything else compares everything, which costs only what changed to send.

- Frozen tracks (N7b): ripple-song's `frozen` module is lite.js frozenLanesOf, frozenAway,
  restingLanes, frozenClipOf and the frozen hits. A frozen track plays its recording in place of
  its clips (plain at the tempo it was rendered at, otherwise a warped Complex clip), its
  instrument, devices, plug-ins and MIDI chain bypassed, its slots replaced by their frozen
  ones; a frozen group's tracks rest, or play only into their sends (`sendsOnly`). While any
  track is frozen every edit compares everything. `EngineBridge::render_track` (NativeBridge:
  the offline engine) renders one track at unity as a freeze hears it (`SongSync::freezing`:
  its fader, pan, mute, delay, gain and pan automation left out, no solo anywhere). The oracle's
  `frozen`, `frozen-tempo` and `comped` songs play bit-identical with the page.

- N7c (`clipenv.rs`, `pd.rs`):
  - Unlinked clip envelopes (`envLoop`): an audio clip's volume and pan loop on their own from
    the clip's start (`loopPoints`, `envLoopSeconds`).
  - MIDI clips' envelopes (`playedAutomation`): device parameters (keys saved under a device's
    old name resolved, `resolveKey`), the track's volume and pan and plug-in parameters play the
    clip's envelope while it plays, linked or unlinked, the track's own automation either side.
  - Plug-in parameters' automation (desktop: `pluginauto`, from the track and from its clips).
  - Per-note expression (MPE: `noteExprSteps`), in arrangement clips (steady or mapped tempo) and
    in MIDI slots (whose controller steps now go in frames, as the page sends them).
  - Pd patches (desktop): Patch Effect, Patch MIDI Effect and Patch Instrument (a track's, and a
    rack chain's) name their patch by its number (`hashFloats`, FNV-1a of `patchSource`, its
    abstractions too) and the patch goes first, once (`pdpatch`, native.js `sendPatches`). In the
    browser they are listed as skipped (the page loads its own Pd).
  - A VST3 instrument on an Instrument or Drum Rack's chain (`chainPlugins`): loaded on the
    chain's lane, slot -1 (desktop).
  - The oracle's `clipenv-unlinked`, `midi-envelopes`, `mpe` (each also under a tempo change),
    `pd` and `chain-plugin` songs play bit-identical with the page.

- N7e (`ara.rs`, `external.rs`):
  - Session slots' clip envelopes (`slotEnvelopes`, `slotEnvelopeFrames`): an audio slot's clip
    volume and pan (`clipGain`, `clipPan`), the track's mixer and its devices' parameters (by
    their engine slots; a key saved under a device's old name resolved), linked or unlinked
    (`envLoop`); returns' envelope clips (their loop and envelopes, nothing to play).
  - Audio slots warped to another tempo than the song's: stretched once per recording and factor
    (`stretched`: `ripple_engine::stretch::stretch`, as the page's warp worker runs it). Its Hann
    window is worked out with `dsp::portable_cos` so the browser's wasm and the desktop give the
    same bits.
  - Hybrid Reverb's own impulse responses (`syncIrs`, `deviceir`) on tracks, in racks, on returns
    and on the master; the bridge's registry keeps a Hybrid's `ir` and `irName` (lite.js
    hybridOf), which no default has.
  - The CV devices and MIDI Monitor (their board slots, cv-card.js `boardSlot`, `reserveSlot`),
    External Audio Effect and External Instrument (their channels and keys, `channelFloats`,
    `keyOf`), as devices and as a track's instrument.
  - ARA (desktop): a plug-in's load answer says whether it joined an ARA document (`Sink::ask`);
    the first such effect slot of a track takes its clips (`araLanes`): they leave the engine
    and go to it in the `ara` message (`araTracks`), a change of those tracks syncs again, and an
    edit then compares everything. `EngineBridge::load_ara` queues the song's archives (sent
    before its plug-ins load, `loadAra`), `ara_archives` reads every document's for saving
    (`keepAraArchives`), `ara_lanes` says which tracks a plug-in plays. Opening a song lets go of
    the plug-ins and the documents (`openRoom`, `araclear`).
  - A device's (`dev:<id>:<field>`) envelope overridden by hand is taken off as a mixer's and a
    plug-in's are (song.js autoMuted).
  - The oracle's `slots`, `slots-warped`, `slots-midi` (each lane's first scene launched at frame
    0 on both sides), `cv-external` and `hybrid-ir` songs play bit-identical with the page, with
    nothing skipped; `tests/ara.rs` plays an ARA plug-in (ripple-testara) through the bridge.

Nothing of the page's sync is left out now; `skipped()` still lists what a song has that can't
be read (a recording that isn't in its files or can't be decoded) and, in the browser, VST3
plug-ins and Pd patches. The browser bridge renders through the page's export worker.

The audio interface: a device whose inputs won't open (another program holds them, a rate it
can't do) opens for playback only and says so: `set_audio` answers `Ok(Some(sentence))` (the
audio setup shows it as a warning) and `audio_route` carries the same sentence
(`ripple_native::audio_devices::inputs_lost`); at start too (`Audio::start` falls back the
same way instead of failing).

## Tests

`engine/crates/ripple-bridge/tests`:

- `demo.rs`: the demo song (`core/samples/demo.briktion`) on the simulated interface (it plays,
  the playhead moves, the meters and the output carry sound), on an engine run by hand (sound
  where each clip is, a live fader move and its end), and rendered.
- `incremental.rs`: random songs through random commands (tracks inserted, moved, deleted,
  grouped, among clip, MIDI, mixer, tempo, loop, automation, return and master edits; devices
  inserted, set, moved, grouped, duplicated and removed on tracks, returns and the master, racks
  and their chains, macros mapped and turned, instruments chosen and set, MIDI effects, device
  automation; Session slots set, changed and cleared; all undone and redone), each synced from
  the op log alone; at checkpoints what the sync remembers equals a fresh open's (devices by
  id: their engine slots depend on history), and at the end both engines play the song bit for
  bit the same (`BRIDGE_RUNS`, `BRIDGE_SEED`). A track insert, and its undo and redo, move the
  engine's tracks in one step and send no clip again; media no longer played is let go of.
  The random devices are those whose sound depends only on what they were told and heard:
  free-running LFOs and noise (Chorus, Phaser, Auto Filter, Redux, Erosion, the Vocoder's
  noise, MIDI Random), Gate (a new one opens from where one that heard silence holds shut),
  tempo-synced delays (their time glides to a new tempo as they play) and Dry/Wet changes (the
  ramp runs when sound first reaches the device) sound different in an engine that ran longer,
  as two page engines do. Clips are warped at random in Beats, Tones and Re-Pitch (with warp
  markers): Complex, Complex Pro and Texture move their hop grid by the clip's number
  (`stretch.rs` `stagger`), which an edited song gives by its history and a fresh one in order,
  so those are compared by the oracle (and `warped_clips_play_warped_and_follow_the_tempo_in_beats`
  checks every mode's message, that a tempo change sends nothing and a warp marker sends it again).
- `oracle.rs`: the page itself as the oracle. `scripts/bridge-oracle.mjs` runs today's page
  (`song.js` on the desktop's message list) in node for the demo, the templates and the songs
  `scripts/bridge-songs.mjs` makes (every instrument, effects on tracks, returns and the master,
  racks with chains, macros and LFOs, MIDI effects, grooves, and the demo's recordings warped
  in every mode with Seg. BPM, transposition, warp markers, clip envelopes, a groove and a
  tempo change), and records what it sends a fresh
  engine; the test plays those messages on one native engine and the bridge's sync on another,
  bit for bit the same (`BRIDGE_ORACLE=<dir>`; without it the test runs the script itself
  when the wasm is built, else skips).
- `demo.rs` also: a device parameter moved live and let go of; a launched Session slot plays as
  the same notes in the arrangement do; the FLAC port writes flac.js's bytes.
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
