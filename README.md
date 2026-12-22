# Ripple Workspace

<img src="app/web/brand/ripple-workspace-wordmark-dark.svg" alt="Ripple Workspace" width="320">

(Formerly Ripple Lite. Code names such as `lite/`, `core/lite.js` and the `ripple-lite:` hand-off
messages keep the old name, so songs and Flowstate keep working.)

A DAW built to Ableton's standard: a Rust audio engine that runs natively on Windows (ASIO) and as
WebAssembly in the browser, with Ripple Flowstate (the songwriting workspace in the `DAW` repo)
sharing its song format.

**Status: M9, automation.** Workspace opens a Flowstate song (`.briktion`) as tracks on a time
scale, drawn on the GPU, and plays it through the engine. Clips drag between tracks and along the
beat grid; tracks mute and solo; everything undoes; Save writes a file Flowstate opens again.
Every action has a key and is in the command palette (Ctrl+K).

## Try it

**Downloads:** every merge to `main` publishes `ripple-host.exe` and the browser app to
[the latest release](https://github.com/eleadlau-commits/Ripple-DAW/releases/latest).

**Ripple Workspace for Windows:** download `RippleWorkspaceSetup.exe` from the latest release and run
it: it installs for you alone (no administrator) in `%LOCALAPPDATA%\Programs\Ripple Workspace`, adds a
Start menu shortcut (and a desktop one if ticked), opens `.ripple` files in the app, installs
WebView2 if Windows lacks it, and is removed from Settings > Apps. It isn't signed yet, so
SmartScreen says "Windows protected your PC": **More info**, then **Run anyway**. Or download
`ripple-workspace-windows.zip`, unzip it anywhere and run `ripple-workspace.exe`
(`installer/ripple-workspace.nsi`, `scripts/build-installer.sh`). Both also carry a preview of the
native UI (`engine/crates/ripple-ui`, `docs/native-ui.md`): **Ripple Workspace (new native UI,
preview)** in the Start menu, or `ripple-workspace-native.exe` beside the app (it needs nothing
else: its manual, templates and fonts are built in; `.ripple` files still open in today's app). It is the same app as the browser's, playing through your
audio interface (ASIO, 128-frame buffer) with its inputs for recording, or through Windows audio
(WASAPI: any device, the PC's speakers too, playback only) where there is no ASIO driver; Audio
and MIDI setup says where the sound goes. It can host VST3
plug-ins. Keep the `web` folder next to the exe. Plug-ins go on the selected track from the **Plug-ins** device in the
bottom panel (+ on a slot: up to four effects, and an instrument on an instrument track); click a
plug-in's name for its parameters, or **Edit** to open its own window. They are saved in the song with their settings; the browser app
keeps them in the song but cannot play them.

**ARA plug-ins** (Melodyne and others that speak ARA 2) work on audio tracks in the desktop app:
put one in an effect slot and it plays that track's arrangement clips itself (the slot shows
**ARA**), reading their recordings through ARA and letting you edit them in its window (**Edit**).
Its edits are saved with the song, as a file in the song's `ARA` folder that the song refers to,
and come back when it opens. Each ARA plug-in in a song has its own document, so several can be
used at once; exports and Freeze play the edits too. Session clips and the track's input pass
through the plug-in unedited. ARA plug-ins always run in the app's own process (not in a
sandbox). `crates/ripple-testara` is the small ARA plug-in the tests host on Linux and Windows.

**Outboard gear** (desktop app): the **External Audio Effect** sends a track's sound out of a
pair (or one) of the interface's outputs and brings it back from its inputs, with a gain each
way, Dry/Wet and a phase invert; the **External Instrument** plays a hardware synth over USB
MIDI (an output and a channel) and hears it back. Each card's **Ping** measures the round trip
(the effect by a cross-correlated burst, the instrument by timing a note's attack) and saves it
as the device's latency, so delay compensation lines the hardware up with every other track.
Meters show what goes out and comes back. In the browser the effect passes its sound through
and the instrument is silent. **Export, Freeze and Flatten** of a song (or track) with outboard
gear (an External device, or CV In, CV Clock In or CV Utility reading an input) play it through
the interface **in real time**, as Live does: a second engine runs in step with the live one in
the audio callback, so the hardware is recorded at its measured latency; a bar shows the time
left and Cancel stops it. The browser refuses such a render ("This track plays hardware: render
it in the desktop app"). See `docs/devices.md` (the interface's own channels).

**Ripple's devices as plug-ins.** Ripple Spectral (Spectral Resonator into Spectral Time) is
also a VST3 and a CLAP plug-in for other hosts, built from the engine's own devices by one
wrapper (`engine/crates/ripple-plugin`) that can export any device; `ripple-plugins-windows.zip`
in the latest release, or `scripts/bundle-plugins.sh`. See `docs/plugin.md`.

The desktop app spreads the mix over every core but one: tracks that don't hear each other render
side by side on a pool of audio workers (made at start; they wait without locks), then are summed
in the same order as on one core, so the mix is bit-for-bit the same (`tests/multicore.rs`). While
the song plays, the tracks nothing live reaches (not armed or monitoring, not keyed, not hearing
another track) are rendered **a block ahead**, between callbacks (Live's
anticipative processing, `src/ahead.rs`): the callback then only sums them beside the live tracks.
On the desktop they go several blocks ahead (four blocks at 64 and 128 frames, two from 256:
at most 10.7 ms), so a moment in which the workers fall behind is made up in the next gaps instead of on the
audio thread; the depth grows by up to two blocks while they fall behind (or a sandboxed plug-in
ahead misses blocks) and comes back after two calm seconds, and each track's ring is sized for the
interface's buffer and that depth; a track with an audio input stays one block ahead, so arming it is heard in the next
block, and while anything is armed or monitoring every track goes back to one block. So does a
track whose device sends to the interface (a CV device's levels, a CV Instrument); one whose device
hears the interface (an External device, CV In) runs live.
A track you touch (a fader, a device, an arm, a note) is live once the blocks it has ahead are
heard, for a second.
Inserting, moving, grouping or deleting tracks renumbers them in one command
(`Command::Relane`, `src/relane.rs`): every per-track index (routing, sidechains, MIDI From and To,
taps, rings ahead) moves with its track, and the page moves what it last sent each lane, so a
500-track insert sends one message instead of every track again (`tests/multicore.rs` checks it
against a full resync bit for bit; the desktop, which keeps plug-ins per lane, still resyncs).
A heavy rack (Instrument, Drum, Audio Effect, Multiband or Mid-Side) runs its chains side by side
on the same workers (`src/parchains.rs`), still summed in chain order. In
the browser the same pool runs on Web Workers when the page is cross-origin isolated (a small
service worker, `app/web/coi-sw.js`, adds the headers GitHub Pages can't; the engine is then the
threads build, `ripple_wasm_threads.wasm`, on shared memory); otherwise, or with `?nothreads`,
the AudioWorklet stays on one thread. Pure Data lives on the AudioWorklet's thread alone, so
while a song has a patch device the threads build plays on that thread too. **Crash isolation.** Plug-ins run in sandboxes by default (palette: *Run plug-ins in
sandboxes* turns it off): each VST3 plug-in in a process of its own. One that crashes is
bypassed (an effect passes its sound on, an instrument is silent), a card under its slot says so
with **Restart** (it comes back with its last settings), and the song plays on. A block crosses
to the plug-in's process and back inside the block, so it adds no latency; one that doesn't
answer in time (a hung plug-in, or a busy machine) is stood in for with the plug-in's own last
sound, mirrored from its last frame so there is no step, crossfaded back after and faded to the
dry input (or silence) if the plug-in stays away (M26, `sandbox/conceal.rs`); the callback never
waits past its share, never for a child still on its last block, and a worker's wait begun ahead
gives up 10% of the block into the next callback. A plug-in late often shows a card with its
late count; plug-ins marked **Stable** can run in the app (palette). A sandboxed plug-in's track is still rendered ahead, so while the song plays its
round trip happens on a worker between callbacks; the sandbox's process is an audio thread as
the app's are (MMCSS on Windows). Sandboxed plug-ins next to each other in a chain play a block
with one round trip: each plug-in's process hands its result straight to the next one's. A
sandboxed plug-in's **Edit** opens its own window in its sandbox: a window of the sandbox's
process, owned by the app's (so it stays above it), placed over it and resizable both ways; a
crash closes only that window. If it can't open there, a card offers **Run in the app**. A
plug-in's **In app** button runs it in the app instead, one undo step, kept in the song. ARA plug-ins
always run in the app. **Isolate patches** (palette, off by default) does the same for Pure
Data patches: each in a process of its own, moved there (and back) while it plays, at the same
64-frame latency; a patch that crashes is bypassed with a card and **Restart**. The cost is
measured by `cargo run --release -p ripple-native --example isolate_bench`.

**Freeze** (Ctrl+Alt+Shift+F) renders a track's instrument and devices to a recording, kept with
the song (and in the project's `Frozen` folder in the desktop app); the track then plays it with
its chain bypassed and greyed, until **Unfreeze**. The recording is warped by beats (in Complex,
starting afresh on its notes' exact starts, so at another tempo every attack lands on its frame),
so it follows tempo changes; each Session slot is rendered too and plays frozen, and a track with
only Session clips can be frozen. A **group** freezes its bus (its tracks through its devices);
its tracks then rest, costing nothing (a group whose tracks have Session clips is not frozen yet).
A frozen track's clips, slots and devices can't be edited (the toast offers Unfreeze), nor a
frozen group's tracks. **Flatten** makes the frozen recording the track's clip (and its frozen
slots audio slots) for good; a flattened group becomes one audio track and its tracks go.
**Deactivate** (Ctrl+Alt+0) switches the selected tracks off: no sound and no cost (the engine
skips them whole, their voices let go of, their delay-compensation rings handed back), a group
taking its tracks with it; ⏻ in the head switches one on again. A device or instrument switched
off is skipped too, its voices let go of. **Versions** (Ctrl+Alt+S saves one with a name, Ctrl+Alt+V lists them) keep
named snapshots of the song, to go back to at any time (undoable); in the desktop app they are
files in the project's `Versions` folder, so copying the folder takes them along.

**Separate to Stems and Convert to MIDI** (Live 12.3's): right-click an audio clip (or a
selection of them). **Separate to Stems…** splits its recording into vocals, drums, bass and
other with Demucs v4 (htdemucs, by Meta, MIT licence) on four new tracks below it, each clip
lined up with the original (same place, trim, warp and fades), the stems kept as 48 kHz 32-bit
float WAV with the song (and in the desktop app in the song's `Stems` folder), and the original
track muted; one undo. Fast is one pass, Best two (about twice as long). **Convert Harmony /
Melody / Drums to New MIDI Track** transcribes what the clip plays onto a new MIDI track below
it: harmony with Spotify's Basic Pitch (Apache-2.0) on Keys, melody with our own pitch tracker
(YIN) on Lead, drums with our own onset detector as kick, snare and hi-hat on the Ripple Kit's
Drum Rack. Everything runs with progress and Cancel: in the browser in a worker, through ONNX
Runtime Web (WebGPU, else WebAssembly); in the desktop app the separation is the app's own
(**Ripple Stems**, `engine/crates/ripple-plugin-stems`: the same Demucs through ONNX Runtime on
every core but one). The stems always add up to the recording (what Demucs misses is shared
out among them by loudness). The first separation downloads the model (and in the browser ONNX
Runtime, about 200 MB in all) after asking, checks them against their SHA-256 and keeps them on
the computer; Basic Pitch's model (230 kB) ships with the app. Ripple Stems is also an **ARA 2
VST3 plug-in** for other hosts (each clip played back as its stems, with a level for each) and
a terminal program, `ripple-stems song.wav` (see `docs/plugin.md`). The
Demucs model is exported by `tools/models/export_htdemucs.py` (the **Models** workflow) and
served with the app under `/models/`. Also in the palette (Ctrl+K).

**Windows, through your audio interface (ASIO):** download `ripple-host.exe`, then in a terminal:

```
ripple-host devices
ripple-host play --demo 32 --buffer 128          32 tracks of test tones
ripple-host play --buffer 64 vocals.wav guitar.wav   48 kHz WAV files, one per track
```

It prints the engine's share of each audio callback, dropouts (`late`) and driver reset requests
once a second; on a reset it reopens the device and carries on. `--device NAME` picks a driver when
several are installed.

```
ripple-host record --input 1 --out takes                   record input 1 for 10 s
ripple-host record --input 1-2 --demo 4 --seconds 30       stereo pair 1-2 over a backing
```

Takes are saved as 48 kHz 32-bit float WAV, moved earlier by the interface's reported latency.

```
ripple-host plugins                                       the VST3 plug-ins installed
ripple-host play --demo 8 --fx "valhalla"                 8 tracks, each through that effect
```

VST3 plug-ins are found in `C:\Program Files\Common Files\VST3`; `--fx` takes part of a name
and can be given up to four times (one insert each).

**Browser (the Workspace app):** live at https://eleadlau-commits.github.io/Ripple-DAW/ (every merge
to `main` publishes it). In Flowstate, **Open in Lite** in a song's top bar opens it here with the
song's recordings as clips (`?from=flowstate`, see `app/web/lite/handoff.js`). To run it locally,
`scripts/serve-web.sh`, then open
http://localhost:8000/app/web/?demo in Chrome (`?demo` opens the sample song). Drop a `.briktion`
from Flowstate or audio files onto the tracks.

**Warping:** an audio clip with warp on follows the song's tempo
(`engine/crates/ripple-engine/src/stretch.rs`, `pvoc.rs`), in one of Ableton's warp modes, chosen
per clip in its Clip device: **Beats** (cut at the transients, each slice at its own speed, with
an envelope), **Tones** (WSOLA), **Complex** (a phase vocoder with identity phase locking; every
frame over an attack is taken one to one, so hits stay whole), **Complex Pro** (Complex that
keeps the formants when transposed) or **Re-Pitch** (varispeed). Beats, Complex and Complex Pro
transpose (Transpose, ±48 semitones; Complex Pro's Formants knob says how much of the voice's
spectral envelope stays put). Every mode is warped by the engine as it plays, from the recording
placed by beats, with its state made with the clip (no allocation on the audio thread), so a
tempo change, a drag, a ramp or a scene's tempo is taken in the block it arrives in, with nothing
rendered again; 64 Complex clips take about 37% of one core here, Beats about 3%. Exports
render Beats and Complex in warp workers side by side. Dropped files with a clear beat warp on
with their detected tempo, and long ones (30 s and more) also get a warp marker on every bar
where their beats really are (auto-warp: beat tracking by dynamic programming); recordings warp
at the tempo they were played to. Transients are found once per recording and show as ticks at
the top of a clip's waveform when zoomed in. **Warp markers:** double-click the waveform (or a
transient) to add one, drag its yellow handle to stretch the audio between its neighbours (on
the grid; Alt: free), Delete removes it; Alt+I adds one at the playhead and Alt+←/→ select the
next, ←/→ move it.

**Tempo map:** Alt+T (or **Tempo** above the track heads) shows the tempo lane. Double-click it
for a tempo change, drag a change up and down (Shift: finer) and along the beats, double-click it
(or Alt+R) to ramp to the next change, Delete removes it; double-click the row at its foot for a
time signature from that bar: any n/d with d 1, 2, 4, 8 or 16 (7/8, 5/16, 6/8...; a plain number is
quarters, as before). Bars of eighths count and click in eighths (the metronome, bar.beat, the
grid and the piano roll); songs saved before denominators keep their meters (`unit` absent is 4). The grid, bar numbers, snapping, MIDI notes, the metronome, session
launches, synced delays and LFOs follow the map in the engine (`dsp.rs` TempoMap), and MIDI clips,
warped clips, automation, sections and the loop keep their bars when it changes. A tempo change
while playing (the header, the lane, a drag of the tempo field, a scene's tempo) never cuts a
note: what sounds carries on and ends on its beat.

**Browser:** Ctrl+Alt+B (or **Browser** in the bar) opens it on the left; Ctrl+F searches
everything as you type. Instruments (the synth with factory Bass, Sub Bass, Pad, Lead, Pluck and
Keys presets, the Sampler, the Drum Rack with the Ripple Kit of synthesized drums), Audio Effects,
Plug-ins (VST3, desktop app), Clips (this song's, and ones you save from the palette), Samples,
and Places: folders you add (the desktop app's folder picker, or the browser's folder access
where it has it), Recordings, and files dropped on the browser. Selecting a sample previews it
(Preview, its volume, and Sync for loops at the song's tempo: warped by the engine's
time-stretch in a warp worker, so the pitch stays); ↑ ↓ move, → ← open and close
folders, Enter loads onto the selected track (or Session slot, or device chain), or drag a row
onto a track, a Drum Rack pad, the Sampler, a slot or the devices. **Save** on a device or an
instrument keeps its settings as a preset under it. Imported files are copied into the song.
**Collections and tags** (Live 12's): 1 to 7 put the selected row in a coloured collection (0
takes it out of all), shown under Collections; T tags it (right-click for the menu), the tags
show as chips above the list (click one to filter) and `#tag` filters a search. **User
Library:** your presets and clips, in folders you make (right-click User Library or a folder:
New Folder; right-click a preset or clip: Move to). **Packs:** + Import Pack… (or drop a .zip
on the browser) takes a pack, a folder with `pack.json` (`{ name, author }`), `Presets/`
(Ripple preset .json files), `Samples/` (audio) and `Clips/` (`{ "format": "ripple-clip",
name, loop, notes }`, or audio), zipped (stored or deflated, `app/web/lite/pack.js`).
Collections, tags, folders and packs are kept in the person's library (IndexedDB, WebView2's in
the desktop app). **Hot-swap:** ⇄ on a device (or an instrument) opens the browser on its
presets; Enter or a double-click loads the selected one in its place (same kind: its settings,
so its automation stays; another device: it takes the device's place in the chain), until Esc.
With a device clicked, ← → (Home, End) move along the chain.
**Show Similar** (Live 12's similar sample search): right-click a sample, a clip or a preset
(or press S on it, or *Show similar sounds* in the palette for the selected clip) and the browser
lists it, then what sounds most like it. Every sound in the browser is analysed in the background
in the ML worker (13 MFCC means and deviations, spectral centroid and flatness, onset rate,
length, loudness, the drums-to-MIDI bands' shares; the same at any sample rate) and kept in the
library, so it is done once; a preset is compared by its settings and its character tags, a MIDI
clip by its notes. **Tag filters** (Filters, by the search): the sounds' own types (kick, snare,
hat, perc, drums, bass, pad, lead, vocal), loop or one-shot, and the built-in presets'
characters (warm, bright, dark, wide, evolving…); any tag of a group, every group, each with how
many it leaves, with a search or on its own. **Contextual Browsing** (Live 13's): click a device's
title and the browser shows only what fits in its place (that device and its presets first,
then the others of its kind of device, then plug-ins); ↑ ↓ pick, ← → jump to the previous or
next device, Enter loads it there, Esc ends. A mixer slot opens it the same way
(`app/web/lite/contextual.js` `openContextual(target)`), and so do the end of the chain
(right-click or Alt-click its "+", or double-click the empty space after it: what fits there)
and a track's header (right-click: a MIDI track's instrument, an audio track's chain end).
**Swap to similar** (Live 12's): ‹ › on the Sampler, the Drum Sampler and the selected Drum Rack
pad load the sample before or after in the list of sounds most like the one the swapping began
from; each swap is one undo step, and after Ctrl+Z › goes on from the sample now loaded
(`swap.js`). The background analysis covers everything in the browser, Packs and Places
included, and shows its progress in the browser's foot (*Analysing 37 of 200*); factory sounds
are made and analysed in the worker, so the page stays free. A row dragged onto a mixer strip's
device slots goes where the line shows (an audio effect or its preset at that place in the
chain; anything else as a drop on the track).

**Master chain:** click the master meter (top right) or press Ctrl+M. The device panel then
shows the master's EQ, glue compressor and limiter (look-ahead, brickwall at its ceiling), then
the loudness of what leaves: momentary, short-term and integrated LUFS (ITU-R BS.1770 with
gating, reset each time play starts) and the peak. Exports go through the same chain.

**Export loudness:** pick a target in Export (-14 LUFS for streaming, -11 loud, -9 club, -16
podcasts, -23 broadcast, or a -0.3 dB peak normalize). For a LUFS target Workspace switches the
master limiter on and sets its drive, render by render, until the song measures the target with
its true peak (4x oversampled) at or under -1 dBTP; the result is shown when it finishes.
In the desktop app those passes run natively on the render the app keeps, beside the page,
which stays responsive. Only the finished audio comes to the page, once. Tick
"Make it the song's draft" and the export becomes the draft Flowstate plays on Home (saved
with the song).

**Render matrix:** tick "Render matrix" in Export and pick any ranges (the whole song, the loop,
the time selection, every section) and any tracks (the master, all individual tracks, any track,
group or return): every range × track file renders in one go, each range in one pass where it
can (the stems tapped while the master renders), named by the pattern (`{range}`, `{track}`,
`{n}`, `{song}`, `{date}`), as one .zip in the browser or into the song's Exports folder on the
desktop. What was ticked is kept with the song. **Exports line up with the timeline:** the delay
compensation the devices and plug-ins need (and the master limiter's look-ahead) is rendered and
skipped, so a click on beat one of the song is on the export's first beat, sample for sample.

**MIDI files:** drop a Standard MIDI File (type 0 or 1) on the timeline, or *Import a MIDI file*
from the palette: each part becomes a MIDI track (a type 0 file's channels each their own), with
its notes and controllers, and the file's tempo map and time signatures as they are, 7/8 included (one undo takes it all
back). *Export the selected MIDI clip / track / the song as a MIDI file* writes type 1 with the
tempo map; tempo ramps go out as 1/16-beat steps that keep every beat where the song has it, and
come back in as ramps. Tempo ramps are worked out in closed form, so bar 100 of a four-minute
song full of ramps plays on the sample the arithmetic gives (`tests/tempo_ramps.rs`).

**Sections:** Flowstate's sections (Intro, Verse...) show in the strip under the bar numbers.
Click one to jump there, drag its mark to move it, double-click the strip to add one, and
double-click a name to rename it (an empty name removes it). Tempo changes keep sections, and
lyrics hung on the time scale, on their bars.

**Automation:** Shift+A switches automation mode. Each track's lane shows one envelope (Volume,
Pan, Send A or Send B, picked in its header). Click to add a point, drag a point (Shift: only
its value, Alt: off the grid) or the line between two, and double-click a point to delete it.
Automated knobs are marked and follow the envelope as it plays. The engine reads envelopes
per block and ramps between them, with no allocation; exports follow them too.
Alt-drag the line between two points to bend it into a curve (the engine plays the same curve,
exact at every frame). **Recording automation:** turn on the Automation Arm (A in the bar, or
Alt+A) and record: every knob, fader, MIDI-mapped controller or plug-in window you move is
written while you hold it, then the envelope goes back to its line (Live's touch writing); each
pass is thinned and is one undo step, and no track needs to be armed. Out of recording, moving
an automated control overrides its automation (the lane greys) until Re-enable Automation (↺,
Alt+Shift+A). A plug-in's own window follows its automation. The palette also has Simplify
Envelope and Clear All Automation.
Next to the arm, **Touch / Latch** picks the write mode: Latch keeps writing the last value after
you let go, until playback stops or the loop comes round. Return tracks' faders, pans, sends and
devices, and the master's fader and devices, are automated the same way, each device by
instance (`dev:<id>:<field>`; the master is lane `MASTER_LANE`, the engine's `MASTER_TRACK`, and
its automation saved before device chains moves to the first device of each kind). They are
written with the arm and play back, exports too. In automation mode their lanes show under the
return rows and the master's row below the arrangement (`retlanes.js`), on the same time scale,
each with its own parameter picker: draw, drag, bend and delete points as on a track, drag in a
lane's top strip for a time selection (Insert shape), and Simplify Envelope and Clear All
Automation act on the master or the return shown. A session
slot's envelopes move its track's devices by instance as well. **Shapes:**
select a time range and run Insert shape (Ramp up, Ramp down, Sine, Triangle, Square, Sawtooth,
ADSR) from the palette: it replaces the shown envelope over the range on each selected track.
**Draw Mode** (B): drag across a lane to draw a step per grid cell. Moving clips takes the
automation under them along (Live's Lock Envelopes off); the palette's Lock Envelopes keeps it in
place. Clip envelopes can be **Unlinked** in the clip view (Alt+E): they then loop on a length of
their own, in beats, across the clip.

**Loop recording and comping:** loop a range (Ctrl+L or drag the brace) and record over it.
Each pass becomes a take, and the takes show as lanes under the track, as in Ableton 12. The last
take plays in the main lane. Drag across a take lane to select part of it (a click selects the
stretch of the comp under it, and a take's name selects all of it). Enter puts the selection in
the comp, and ↑ ↓ give the selected range to the take above or below. Where two parts of the comp
meet they crossfade over 10 ms. Ctrl+Alt+U shows or hides a track's take lanes. The comp is
ordinary clips, so it can be edited, undone and saved, and Flowstate sees one recording with
its takes.

**Autosave:** while the song has unsaved changes it is kept in the app's own storage
(IndexedDB) about 30 s after each change and whenever the window is hidden. If Workspace
crashes, is killed or is closed without saving, the next start that opens empty brings the song
back by itself with a **Recovered** note (OK keeps it, still unsaved; Discard goes back to an
empty song); a start that opens another song (the demo, Flowstate's) offers **Recover unsaved
changes** instead. Nothing is replaced without asking, and saving the song (Ctrl+S) clears the
kept copy. A damaged song file is refused with a message and the open song stays as it was.

**Session View:** Tab (or **Session** in the header) opens Ableton's clip-launch grid above the
arrangement: a column per track, a row per scene, scene launch buttons on the right. Drag a clip
from the arrangement onto a slot to copy it in (it loops its length; MIDI clips need an
instrument track); double-click an empty slot on an instrument track for a new one-bar MIDI clip
in the piano roll. Click a slot's ▶ or press Enter to launch it on the next bar (when stopped,
it starts the transport); a scene launches its whole row, and its empty slots stop their tracks.
Playing slots show their progress, waiting ones blink. 0 stops the track, Delete clears a slot,
Ctrl+D duplicates a scene, Ctrl+I inserts one, double-click (or F2) renames it, drag a slot to
move it (Ctrl: copy). A track that launched or stopped leaves the arrangement until **Back to
Arrangement**, which lights while any track is in the session. Clips launch on the global
quantisation (the 1 Bar menu in the header: None, 8 bars to 1/32, triplets) unless a clip has its
own. The panel under the grid shows the selected slot's settings as Ableton's clip view does:
launch mode (Trigger, Gate and Repeat play while Enter or the mouse is held, Toggle stops a
playing clip), quantisation, legato (carries on from where the clip it replaces had got to) and
velocity; follow actions (Linked after a number of loops or Unlinked after bars.beats.sixteenths;
A and B with chances: Stop, Play Again, Previous, Next, First, Last, Any, Other, Jump to a scene);
and the loop length and gain. A selected scene can set the song's tempo and meter when launched.
The session runs in the engine: follow actions, Repeat and a scene's tempo happen on their frame
whether or not the page is drawing (a hidden window, a busy page), and the page shows what the
engine reports. Under a tempo map a loop counted in beats starts each pass on the map's beat and
plays at the tempo where it was launched. A tempo change while playing (the header, the tempo
lane, a scene) keeps the playhead on its beat. While audio records (an armed audio track, or
Session slots recording) tempo edits wait, with a toast saying why: an audio take keeps the tempo
it was played to. Recording only MIDI (and automation), the tempo changes as in Live: what was
played so far keeps its beats. A scene's own **follow action** (in its properties: after
bars.beats.sixteenths, A and B with their chances: Next, Previous, First, Last, Any, Other,
Again or Stop) launches the scene it picks on its frame (the page asks a moment ahead, so it lands there). **Tab** switches
between the arrangement and the Session View, as Live's (the grid takes the arrangement's place);
Ctrl+Shift+F splits them instead (the grid above the arrangement, to drag clips between them), and
back; the choice is remembered.
On an armed track an empty slot's ● records into it (audio, or MIDI on an instrument track)
from the next quantisation line; press it again and it ends on a line a whole number of lines
later, then loops. **Session Record** does it for every armed track in the selected scene.
**Record length** (Length in the Session bar: Free, or 1 to 16 bars) ends a slot recording after
that many bars (Live's Fixed Length); with **Takes** on it goes round them until you stop it, and
each pass is a **take** of the slot (audio or MIDI). The slot plays the last full pass; its clip
properties show the takes as lanes under a **Comp** lane: drag across a take to comp that
stretch (snapped to sixteenths; Alt: free), click a take to put it in the comp's stretch under
the pointer, ▶ to audition a whole take in the slot (again: back to the comp). Takes meet with
10 ms equal-power crossfades. **Consolidate comp** puts the comp in the next empty slot below as
a clip of its own; **Comp to Arrangement** puts the takes onto the track from the bar the
playhead is in, as take lanes whose main lane plays the comp (MIDI: a clip of the comp's notes).
Each step is one undo.
Slots have **clip envelopes** (Envelopes in the clip properties, or Alt+E): volume and pan of an
audio clip, device parameters, volume, pan and sends of a MIDI clip, looping with the clip or
unlinked on a length of their own. MIDI slots take a **groove** from the pool. **Capture MIDI**
(Ctrl+Shift+C) in Session View puts what you played into the armed track's selected slot (or the
next empty one) and launches it. With the Automation Arm on, Session Record writes the controls
you move into the playing clips as clip envelopes, and recording the Session into the
Arrangement (Shift+F9) writes them as the tracks' automation.
Shift+F9 (or **● Arrangement**) records the session into the arrangement: what plays is written
as clips at its places. Exports render the arrangement. The M0 engine
check page is `app/web/engine-check.html`.

| Key | Does |
| --- | --- |
| Space | Play or stop |
| Home / Enter | Back to the start |
| ← → | Nudge the clip a beat (Shift: a bar), or move the playhead |
| ↑ ↓ | Move the clip to the track above or below, or pick a track |
| Ctrl+E | Split at the playhead |
| Ctrl+D | Duplicate the selection after itself |
| Ctrl+C, Ctrl+X, Ctrl+V | Copy, cut, paste at the playhead on the selected track |
| Ctrl+A, Esc | Select all, deselect |
| Ctrl+L, Ctrl+Shift+L | Loop on/off, loop the selection (or 4 bars) |
| C, Shift+C | Metronome, count-in (none, 1 bar, 2 bars) |
| Ctrl+1 / Ctrl+2 / Ctrl+4 (or Alt+) | Narrower grid, wider grid, snap on/off |
| A | Arm the selected track (input 1) |
| R or F9 | Record from the playhead; again to punch out; Space stops |
| M / S | Mute / solo the selected track |
| Delete | Send the clip to the bin |
| = / - / 0 | Zoom in / out / to fit |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo |
| Ctrl+O, Ctrl+S, Ctrl+Shift+S, Ctrl+I | Open, save (the desktop app: into the song's project folder), save as, add audio |
| Ctrl+Shift+R | Export audio: WAV (16/24/32-bit float), FLAC (16/24), MP3 (320/192); the render matrix |
| Ctrl+Alt+Shift+M | Export the song as a MIDI file |
| Shift+Tab | Show or hide the devices (the bottom panel) |
| Tab | Session View (the clip-launch grid, in the arrangement's place) or back to the arrangement |
| Ctrl+Shift+F | Session View alone, or split above the arrangement (remembered) |
| Ctrl+Shift+M | New MIDI clip (one bar) at the playhead; the track becomes an instrument track |
| Ctrl+Alt+I | Instrument track or audio track |
| Ctrl+Alt+U | Show or hide the selected track's take lanes |
| Enter, ↑ ↓ (take lanes) | Put the selected take range in the comp; the take above or below plays it |
| Ctrl+Shift+E | Open the selected MIDI clip in the piano roll (or double-click it); Esc closes |
| Ctrl+Shift+K | Computer MIDI keyboard: A W S E D F T G Y H U J K O L P, Z X octave, C V velocity |
| Ctrl+Alt+K | MIDI map mode (or the MIDI button in the top bar): click a control, move a knob or press a key |
| Ctrl+Alt+E, Ctrl+Alt+C | EQ, compressor on or off on the selected track |
| Ctrl+Alt+W | Warp on or off on the selected audio clips |
| Q, Ctrl+Alt+M, Alt+M | Mixer (Q, beside Tab: one key, as Tab for the Session View) |
| Ctrl+Alt+Shift+H | Hide or show the return tracks (arrangement, mixer, Session View; saved with the song) |
| Ctrl+., Ctrl+Alt+Shift+R | Stop all sound (panic); Restart audio (desktop app: close the audio device and open it again) |
| Right-click the ruler | The loop bar: Start or End loop here or at the playhead, Loop the selection, Loop on/off, Punch-In/Out. The sections strip: Add a section here or at the playhead, Rename, Delete, Loop this section |
| Ctrl+Alt+T | Insert a return track |
| Ctrl+K, Ctrl+Shift+P | All commands: fuzzy search, the ones you ran last first, each with its keys |
| Click the logo | Settings: audio, Audio and MIDI setup, keyboard shortcuts, sync |
| Ctrl+, | Keyboard shortcuts: change any command's keys (a key in use says where; Reset; Export and Import as JSON; kept on this computer) |
| Ctrl+T, Ctrl+Shift+T | Insert an audio or MIDI track after the selected one; drag a track's head to move it, Ctrl+Alt+↑ ↓; Ctrl+Delete deletes |
| Ctrl+Alt+Shift+M, D, B | The mixer, the devices or the browser in a window of their own (again, or closing it: back) |

The devices along the bottom belong to the selected track: an EQ (low cut, low and high shelves,
a bell, with its curve), a compressor (with its gain reduction) and a send to each return track,
after the fader (like Ableton's) or, with Pre, before it. "+" adds a saturator, gate, utility,
Auto Filter, Chorus, Phaser, Reverb, Delay (each with dry/wet) or Multiband Dynamics, and:

- **Echo**: a tape-style delay (two times, synced or free; stereo, ping-pong or mid/side;
  filters in the loop; wow, flutter, hiss; a reverb in or after the loop; ducking; feedback
  past 100% saturates instead of blowing up).
- **Drum Buss**: trim, compressor, drive (soft, medium, hard), crunch, damping, transients and
  Boom, a resonator tuned to the kick's low end.
- **Roar**: up to three saturation stages (nine curves, each with bias and a filter) in single,
  serial, parallel, mid/side or multiband routing, oversampled 2x or 4x, with feedback.
- **Shifter**: pitch (grains spliced where the waveform matches), frequency (single sideband,
  with a Hilbert transformer) or ring modulation, with feedback and an LFO.
- **Vocoder**: 8 to 40 bands; the carrier is noise, a saw, other tracks (picked on its card,
  summed: each Vocoder its own sidechain, sharing the track's four with its compressors and
  gates) or the sound itself; formant
  shift, unvoiced noise, depth.
- **Hybrid Reverb**: a convolution reverb (partitioned FFT, one block of latency) whose impulse
  responses are made from a space (hall, room, plate, chamber, cathedral, gated), decay, size and
  damping, blended with the algorithmic reverb.

Each is a free-chain kind (codes 16 to 21, each a file in `ripple_engine::kinds`): any number of them, in racks,
with factory presets in the browser, and its main knobs automated and mapped by instance.

**Return tracks** sit under the arrangement, as in Ableton: up to eight (Ctrl+Alt+T adds one; a
song starts with A, a reverb, and B, a delay that follows the tempo). Click one to see its chain
in the device panel: the reverb or delay (the same devices a track has, all wet on a return),
with any other device and VST3 plug-ins beside them. A return can send to the returns after it, never back.
Delay compensation lines sends up at the returns and the returns up at the master, and taps
sidechain keys so they line up with the track they key; a plug-in that changes its latency is
compensated again, mid-play and crossfaded: when it says so (VST3's kLatencyChanged) and when it
has played at a new tempo, for tempo-synced look-aheads that don't say (`ripple-vst3`
`refresh_latency`, `tests/tempo_latency.rs`). Exports run the same returns, and a whole-song export keeps 3 s after the
last clip for their tails.

**Mixer:** Ctrl+Alt+M (or Alt+M) shows every track, group, return and the master as channel
strips: input and output, a send per return with its pre/post switch, pan, the fader with its
meter, and track on/off, solo and arm. **Ext. Out and Cue Out** (desktop app, an interface with
more than two outputs): a track's or return's Out can be an interface pair (Ext. Out 3/4 ...,
saved as `extOut`; it then skips the master, as in Live, so a render leaves it out), and the
master strip's Cue picks the pair previews and the metronome play to (this computer's setting).
The Session View has the same mixer under its clips (sends, pan, volume with its meter,
activator, solo, arm; the master under the scenes), sticky at the bottom, shown or hidden with
its Mixer button. **CPU meters** (as Live's): the top bar's CPU shows how much of each block's
time the audio engine takes (amber past 50%, red past 85%); each mixer and Session mixer strip
shows its track's **Performance Impact** in five bars (0.5%, 2%, 5%, 10% and 20% of the deadline;
the exact share on hover); each device card's title, and each loaded plug-in slot, shows that
device's load. The engine times one callback every 4,096 frames (about 12 a second), and each
device, instrument and track in it, with the CPU's cycle counter (`ripple_engine::cpu`), so the
meters cost under 1% even with hundreds of tracks; in the browser the AudioWorklet's clock is
whole milliseconds, so there the readings average over about a second and a light device reads 0.
**Monitor In / Auto / Off** (Live's switch, on each track
header and strip; the track's `monitor` field): In always plays what the track listens to (the
interface's input, or its Audio From, so one track can be heard through another unarmed), Auto
while it is armed, Off never.

**Info View:** Shift+? shows a panel at the bottom left that says what the control under the
mouse is and does (the timeline and the automation lanes describe what is under the pointer).

**Routing, as in Live:** a track's Audio From can be another track (Pre FX, Post FX or Post
Mixer), a return, or Resampling (the master); armed, it records that instead of the interface,
and monitors it (or always, with Monitor In). An instrument track's MIDI From can be another instrument track, and its MIDI
To can play another track's instrument. Every compressor and gate in a track's chain (racks'
too) has its own sidechain (`sidechain: { from, pre }` on the device), hearing up to three tracks
summed; the engine keys up to four of them per track (`routing::SIDECHAINS`), and each device
names the one it hears in its last number (`chain::KEY_FLOAT`). Each track and return can sit on the A or B side of the master's crossfader (mappable).
Loops are refused. **Punch-In/Punch-Out** (toggles in the loop settings, the ▾ beside the loop button, and in the
loop bar's right-click menu) hold recording to the loop brace's ends. With the loop off and no
punch on, the brace is hidden: a click in its strip moves the playhead (as the ruler), a drag
still sets a new loop. **Sync:** follow MIDI clock from any input (tempo, Start/Stop/Continue, song
position), phase-locked: the tempo from a line fitted through 8 beats of ticks, and the beat kept
on the clock's by small nudges of the transport (`Command::NudgePhase`: slewed a frame every 64
frames, each step declicked, so audio never clicks; the page leaves alone any error within the
measured noise of its beat estimate); in the desktop app, send
MIDI clock with song position to the MIDI outputs (with a sync delay in the Audio box), and
Ableton Link (tempo, start/stop and the beat's phase at a quantum of 1, 2, 4 or 8 beats, set in
the Audio box; with **Link Arrangement Sync** ticked there, as in Live 13, a start or a jump in one
app plays the others from the same bar. Live 13's wire format for it isn't published, so it runs
between Ripples, in an entry of Ripple's own that other Link apps skip; **Link Start Stop Sync**
unticked shares only tempo and beat, Live 13's Tempo Only, and **Link Follow Only** follows the
session without ever changing it; `link_testplan.rs` runs Ableton's published Link test plan on
pretend networks of Ripples). Outside tempos never add undo steps: switching following off leaves one step back
to the tempo the song had. While recording the outside tempo is held (the takes keep the beat
they were played to) and lands when recording stops. **Control surfaces** (`app/web/lite/surfaces/`,
controllers as data): a Launchpad X, Mini MK3 or Pro MK3 is put into programmer mode by SysEx
when it is plugged in, and plays an 8 by 8 session box (outlined in Session View, pads lit; the
box moves with its arrows or mapped commands), a note mode in the track's scale (in key or
chromatic) and drum pads (top-row buttons 5, 6 and 7). Knob controllers (MIDI Fighter Twister,
X-Touch Mini, Launch Control XL, BeatStep) control the selected device, eight parameters a bank,
with their LED rings following. In the desktop app the browser's preview plays through the audio
interface, on the engine's cue bus.

Instrument tracks play MIDI clips and live notes (a USB MIDI keyboard, or the computer keyboard)
through the built-in synth: two band-limited oscillators and a sub, a resonant low-pass with its
own envelope, sixteen voices; or **Drift** (an analogue-style synth: a shaped oscillator, a
second one, noise, 12 or 24 dB filters that wander a little per voice, two envelopes, an LFO, a
modulation slot; poly, mono with glide, or stereo) or **FM** (four operators in eleven
algorithms, feedback, a filter with its own envelope), each with factory presets. Arm one (A) to play it; record (R) writes what you play into a
MIDI clip. In the desktop app MIDI keyboards are opened by the app itself and go straight into
the engine, each note on its own frame a block after it was played (from the message's
timestamp), whatever the page is doing; the browser uses Web MIDI. Pitch bend (±2 semitones),
the mod wheel (vibrato), the sustain pedal and channel pressure play too, and recording writes
them into the clip's lanes. VST3 instruments get controllers through their own MIDI mapping.

**Capture, overdub, loop recording into MIDI:** Capture MIDI (Ctrl+Shift+C, or ⤓ in the top bar)
turns what you just played on the armed tracks into a clip without having recorded it: played
with the transport running, the clip goes where you played (whole bars); played while stopped,
it becomes a new loop at the playhead, its tempo and length (a power of two bars) found from
your playing and set as the song's when the song has no clips yet. With **+** (MIDI Arrangement
Overdub) on, recording over a MIDI clip adds its notes to that clip. With the loop on, every pass
adds its notes to one clip over the loop. The record quantisation menu (next to +) puts recorded
notes' starts on a grid as they are written.

**Capture Automation** (Ctrl+Alt+A, or ⤓A in the top bar), as Live 13's: while the song plays and
nothing records, every move of a knob, fader, macro, device or plug-in parameter (by hand or
from a controller) is kept for the last 8 bars (the palette's *Capture Automation: how many
bars* picks 2 to 32). Capture writes them as the tracks' automation, or as the envelopes of the
Session clips the tracks were playing, each loop pass written over the one before; one undo step.

**Step sequencer** (Steps in the piano roll's bar, or Alt+S), as Live 13's: a MIDI clip as a grid
of steps. Drum mode has a lane per drum, melodic mode one lane with a pitch on each step (on the
clip's scale when it is on). Click or paint steps; the bars underneath set the picked lane's
velocity, chance, length, repeats (ratchets), offset, velocity range or pitch. Each lane has its
own length (1 to 128 steps; lanes of different lengths drift: polymeter), rate, direction
(forward, backward, ping-pong) and swing, and turns round with ◂ ▸. Steps write ordinary notes
into the clip (`core/steps.js`), so it plays, exports and launches as any clip and every note
edit still works; a clip of notes converts to steps (notes off the grid stay notes), and To notes
drops the pattern and keeps the notes.

**MIDI effects:** an instrument track's device panel (+, or the browser's MIDI Effects category)
takes an Arpeggiator (up, down, up/down, random, as played; rate on the tempo, gate, octaves,
hold), Chord (six shifts), Scale (the clip's scale, or a root and scale of its own), Note Length,
Random and Velocity, before the instrument. They run in the engine (`midifx.rs`) on the clips'
notes and on live input, and their knobs automate like any device's.

**Grooves** (Live's groove pool): the piano roll's groove menu gives a clip a groove from the
pool, ten generated swings (8ths and 16ths, 54 to 71%) and any added to it, applied as it plays;
▾ opens the pool: Global Amount (to 130%) and the groove's Base, Quantize, Timing, Random and
Velocity (-100 to 100%), Extract (this clip's timing and accents as a new groove), Import and
Export (`.agr`: Ripple's own groove file, since Live's format isn't published), Rename and Remove.
Commit writes it into the notes. A warped audio clip takes a groove too (the Clip device's Groove,
Commit and Pool): its transients move with it as it plays, and Commit makes them warp markers.

**MIDI map mode** (Ctrl+Alt+K, or MIDI in the top bar) works like Ableton's: the controls you can
map turn blue (volumes, pans, sends, mute, solo, arm, device knobs, plug-in parameters, the
transport, session slots and scenes). Click one and move a knob or press a key: a CC moves a
knob or fader between its Min and Max (it glides there, one undo step when it rests), a key or a
CC past half way presses a button or launches a slot. The mappings are saved with the song and
listed while map mode is on, with their ranges to edit; Delete removes the selected control's
mappings, Esc leaves. A mapped key or CC moves only its control; it isn't played. Pitch bend can be mapped too.
Each mapping keeps the controller and channel it was learnt from (the desktop app swallows only
those), and has a takeover mode for a knob that doesn't match its control (None, Pick-up, Value
scaling) or reads a relative encoder (two's complement, sign-magnitude, offset).

The piano roll works like Ableton's. Drag empty space to select with a box (Shift adds), Ctrl+A
selects all, Shift-click adds a note; double-click adds or removes a note, or turn on Draw (B) to
draw with a click and drag the length. Drag notes to move them, their right edge to resize,
Alt+drag for velocity; the velocity lane underneath edits one bar, or the whole selection by the
same amount, and the Vel field (Alt+V) types it. With nothing selected, edits apply to the clip.
Under it, Lane picks a controller lane (pitch bend, the mod wheel, volume, expression, sustain or
any CC; lanes with points are marked •): click adds a point, drag moves it (Shift: value only,
Alt: off the grid), double-click removes it, and in Draw mode a drag paints steps on the grid.
The lanes copy, duplicate and split with the notes, and go along into session slots.

| Key (piano roll) | Does |
| --- | --- |
| ↑ ↓, Shift+↑ ↓ | Transpose a semitone (a scale degree in scale mode), an octave |
| ← →, Shift+← → | Move by the grid; longer or shorter by the grid |
| Alt+↑ ↓ | Velocity up or down |
| Ctrl+U, Ctrl+Shift+U | Quantise; its settings (grid, amount %, start and/or end) |
| Ctrl+D, Ctrl+L | Duplicate after the selection; legato |
| Ctrl+E, Ctrl+J | Split at the grid; join notes of a pitch |
| Alt+R, Alt+I | Reverse; invert |
| Alt+K | Scale mode: the clip's root and scale are lit, new notes snap to it |
| Alt+F, Alt+Shift+F | Fold to the rows with notes; fold to the scale |
| Ctrl+1 / Ctrl+2 | Narrower or wider grid |

Wheel scrolls, Shift+wheel scrolls sideways, Ctrl+wheel zooms; Alt while dragging turns off snapping.
Drag a track's volume or pan box (or the master's, top right) up and down; Shift is finer and
double-click resets. Drag a clip's edges to trim it and the small squares at its top corners to fade it. Shift-click
or drag a box to select several; Alt+Shift-drag copies. Drag in the ruler's top strip to set the
loop; click inside the loop to switch it on or off.

## Device chains

Every track, return and the master holds a free chain: `devices: [{ id, kind, on, ...settings }]`
(core/lite.js). Any kind can appear any number of times; MIDI effects come before the instrument,
audio effects after it, and VST3 inserts sit in the same list as `{ kind: 'plugin', slot }`. An
Audio Effect Rack (`kind: 'rack'`) holds up to 8 parallel chains (volume, pan, mute, solo, each
with its own devices), summed, and up to 32 macros (Live 13's; − and + show 1 to 32, songs from
before show their 8), each mapped to any parameters inside it between a min and a max on a
mapping curve (a power or an S-curve, `ripple_engine::dsp::macro_curve`). Drag a macro's grip onto
another to reorder them (their automation, clip envelopes, MIDI mappings and variations follow).
A macro mapped to another macro of the same rack modulates it: it adds its range to that macro's
value before that macro's own mappings read it. Drag a device's title to move it (into a rack's chain too), click it and press Ctrl+D to
duplicate or Delete to remove it, and Save keeps its settings (a rack with everything in it) as a
preset.

Ids start with the kind (`comp`, `comp-2`, ...). Automation and MIDI mapping address one device
by `dev:<id>:<field>` (a rack's macro n is `dev:<rack>:macro<n>`). Songs from before keep loading:
their per-kind fields (`eq`, `comp`, ..., `chain`, `midiChain`) become `devices[]` on read and old
automation keys move to the new form; on save the per-kind fields are still written, from the
first device of each kind, so older readers and Flowstate keep working. No saved field is renamed
or removed.

An instrument track's instrument is a device too: a built-in instrument (`synth`, `sampler`,
`wavetable`, `drift`, `fm`), an **Instrument Rack** or a **Drum Rack**, after the MIDI effects. Its
per-kind track fields (`instrument`, `instrumentKind`, `sampler`, `drums`, ...) are still written
from it for older readers, and a song without the device gets it from those fields on read (an old
Drum Rack's 16 pads become a pad chain each on notes 36 to 51).

- **Instrument Rack** (`instrumentRack`): up to 16 chains, each an instrument and its own audio
  effects (VST3 inserts too), with key, velocity and chain-select zones (`lo`, `hi`, and fades
  inside the ends that scale the velocity, or for chain select the chain's level), volume, pan,
  mute and solo. The chains a note falls in play it, summed.
- **Drum Rack** (`drumRack`): up to 128 pad chains, one per note, each with its instrument (a
  `drumSampler`, or any built-in instrument, which hears C3), effects, a choke group (16), and
  sends to up to 6 return chains inside the rack.
- **MIDI Effect Rack** (`midiRack`): up to 16 chains of MIDI effects, with zones; what they play
  is merged for the instrument.

Each has up to 32 macros, as an Audio Effect Rack's (mapped to any parameter inside, a plug-in's
`param:<id>` too, with curves, reordering and macro-to-macro modulation), a chain selector
(0..127), Randomize (the mapped macros) and up to 16 stored variations of the macros (Live 12's;
one from before keeps its 8 values, and recalling it leaves the other macros). An Instrument or
MIDI Effect Rack can play **Round Robin** (RR beside its zone tabs, Live 13's): each note-on goes
to the next chain in turn among those whose key and velocity zones take it, in place of the
chain selector.
A chain's instrument plays on the engine lane `racks::chain_lane(track, chain)`
(`0x2000 + track * 128 + chain`), so every per-kind instrument command reaches it; the rack's
layout comes by `Command::SetChainLayout` (`racks::ChainLayout::from_floats`, page side
`chainLayoutFloats`). Limits, all preallocated: 128 chains and 6 returns per rack in the engine;
a chain's effects hear no sidechains; racks of chains do not nest (an Audio Effect Rack may sit
in a chain). Macros map a built-in instrument's parameters as they map effects' and plug-ins':
every instrument has a parameters' holder (`instparams.rs` for the six first kinds,
`KindInfo::instrument_params` for each registered one: Analog 102, Electric 103, Granulator 104,
Tension 105, Looplet 106, Collision 107, Meld 108, Drum Synth 120, Mallet 121), so automation, clip
envelopes and knob surfaces reach them too.
**Delay compensation inside racks:** every rack (Audio Effect, Instrument, Drum) holds its faster
chains back to its slowest (built-in devices, VST3 inserts and a chain's VST3 instrument
counted), so parallel chains sum sample-aligned (`racks::Pdc`: chains needing the same delay
share one line; 4 different delays a rack, up to 4,096 frames; Drum Rack sends are taken before
it). **VST3 instruments in chains** (desktop app): a chain of an Instrument or Drum Rack can be
played by a VST3 instrument (the chain's VST3 button; saved as the chain's `plugin`), loaded on the
chain's lane in the instrument slot (`Command::SetPlugin` on `chain_lane`); its automation lanes
are not available yet (macros and its own window are).

The engine gives each owner 64 preallocated slots (`ripple_engine::chain`), each holding any kind,
set by `Command::SetDevice` and run in the order of `Command::SetDeviceOrder`; a rack's layout comes
by `Command::SetRackLayout`. What a command replaces goes back to the controller to be freed. The
page assigns slots (`DeviceSlots`) and sends one `devices` message per owner
(`core/lite.js devicesMessage`), which the worklet (`mixwasm.js applyDevices`) and the desktop
engine (`ripple-native/src/devices.rs`) turn into those commands, sending only what changed.

### Adding a device kind

1. **Engine.** Write a `Unit` (`ripple_engine::chain::Unit`: `set` reads its numbers, `process`
   runs a block in place, and `tail`, `latency`, `reduction` where it has them; nothing in them
   may allocate, free, lock or block) and add a `KindInfo { code, name, floats, role, make }` to
   `chain::KINDS`. Codes 16 to 21 are effects round two, 22 to 29 effects round three (each a file in `src/kinds/`),
   30 and 31 are free for audio kinds, 38 to 63 for MIDI kinds. Add the kind to the free-chain block of `tests/realtime_safety.rs`. Big
   buffers are made with the unit (`make` runs on the control side); buffers that follow the
   settings (the Hybrid Reverb's impulse response) are made by `chain::memory` when
   `chain::memory_key` changes and arrive by `Command::SetDeviceMemory` (`Unit::give`). A unit
   that hears other tracks (compressor, gate, Vocoder) names one of its track's sidechains in
   a number (`chain::key_at`) and reads it with `Ctx::key`; the page gives it a `sidechain`
   (`KEYED_KINDS` in core/lite.js) and `routeOf` sends the sources.
2. **Song format.** Add an entry to `DEVICE_KINDS` in core/lite.js: `{ code, name, role,
   settings(x, wet) (the defaults, made valid), layout: [fields in the order the engine reads
   them] }`, and `params` (or `AUTOMATABLE` rows) for what can be automated and mapped. The
   `layout` is the float layout: the n-th field is the n-th number `set` gets (`[field, list]`
   sends a choice as its index).
3. **Card.** Add a function `kind(x, live, commit, t)` to `EFFECT_CARDS` in
   app/web/lite/devices.js. Until there is one, the kind gets a plain card with a knob per
   parameter, so it already works from "+", the browser, presets, automation and macros.
4. **Racks.** An audio kind goes into any rack's chain as it is. A new built-in instrument also
   needs `Builtin` (ripple_engine::instrument) to hold it, an entry in `INSTRUMENT_DEVICES`,
   `INST_FIELD` and `INST_SETTINGS` (core/lite.js, so `instrumentTargets` sends it to a chain's
   lane and `instrumentFields` writes its per-kind field), and a branch in devices.js
   `instrumentCard`; its card edits it through `setInst` and sounds on `laneOf(t)`, so the same
   card works on the track and in a chain. A new MIDI kind goes into MIDI Effect Racks' chains
   with no more work. Add what is new to `racks_never_allocate` in `tests/realtime_safety.rs`.

## Build

```
cd engine
cargo test --workspace                       # includes the no-allocation check
cargo test --release -p ripple-engine        # adds the speed gate
cargo run --release -p ripple-engine --example bench
cargo build --release -p ripple-host --features asio   # Windows; needs Visual Studio and LLVM
cd ..
scripts/build-web.sh && node app/web/worklet.test.mjs
node --test core/tests/*.test.js app/web/lite/*.test.mjs
node scripts/check-lite.cjs                  # headless browser check; serve the repo root on :8765 first
SOAK_MINUTES=30 node scripts/check-soak.cjs  # the soak (nightly in CI: .github/workflows/soak.yml)
```

The robustness sweeps (M24) are seeded and bounded on every PR, and run longer on request:
`FUZZ_RUNS=5000 node --test core/tests/fuzz.test.js` (damaged songs open or are refused cleanly),
`PROPS_RUNS=200 node --test app/web/lite/props.test.mjs` (random edits undo and redo to the same
song, and the engine holds what a fresh open does), `AHEAD_RANDOM_SEEDS=20 cargo test --release
-p ripple-engine --test ahead_random` (tracks ahead and the worker threads under random arm and
disarm, bit for bit).

See `CLAUDE.md` for the standard setup and the rules.
