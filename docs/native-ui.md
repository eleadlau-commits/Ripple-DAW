# The native UI (`engine/crates/ripple-ui`, N0)

Workspace's UI rewritten in egui on wgpu: one UI for the desktop (`ripple-workspace-native`,
DX12 on Windows) and the browser (wasm32: WebGPU, or WebGL2). Today's web UI (`app/web/lite`)
stays the daily driver until N7.

It talks only to **ripple-song** (commands, queries, the op log: `docs/song.md`, "The API a
native client uses") and to the engine through ripple-bridge's **`EngineBridge`** ([bridge.md](bridge.md);
`src/bridge.rs`):

- the desktop plays through `NativeBridge` (ripple-native in process): the audio interface
  (`--device NAME`, `--buffer FRAMES`; ASIO with the `asio` feature, as the Windows CI builds
  it); off Windows, where none opens, the simulated interface; else the null engine;
- the browser plays through `WebBridge` on today's AudioWorklet engine (`src/web.rs` makes the
  node at the first click or key, as `app/web/lite/engine.js` does; it loads
  `../engine-worklet.js` and `../ripple_wasm.wasm`, so run `scripts/build-web.sh` too);
- `NullBridge` (tests that need no sound, the frame-time bench) plays nothing.

Every edit goes to the bridge as the op log with its command's renumberings
(`SongChange::note_answer`); undo and redo as their ops. The bridge is polled every frame;
the master meter (dB scale, peak hold) and the playhead follow it (the arrangement draws the
playhead at its own zoom and scroll; AccessKit reads it as the status "Playhead"). The
audio setup panel (the palette's "Audio output and MIDI…", or the engine's name in the status
line) chooses the driver and buffer and shows the first-run flow's "In use" line.

- `src/app.rs` the Workspace: the song (runs every command, keeps undo), its **mirror**
  (`src/mirror.rs`: a copy only the op log writes; the views read only it), the bridge, the
  views (transport bar, track list, command palette).
- `src/commands.rs` today's command list (`app/web/lite/fixtures/commands.json`: same ids,
  names, keys), its keys as chords, the keymap (a key runs the first command of an active place)
  and the palette's search (Ctrl+K).
- `src/tokens.rs` the design tokens (from `app/web/lite/lite.css`); widgets use nothing else.
- `src/bench.rs` the 500-track frame-time bench (scroll, track-height zoom, timeline zoom and
  play with Follow over the whole arrangement, as PR #135's script).
- `src/clips/` clip painting (N1): painters for audio and MIDI clips (waveforms at any zoom,
  gain, fades, crossfades, warp markers, reversed, frozen, unheard, dragging, take lanes; notes
  by pitch or by Drum Rack pad), the clips read from the mirror (`model.rs`), and recordings'
  overviews (`peaks.rs`: min/max per channel at seven resolutions, made off the UI thread and
  kept in the song's folder as `Peaks/<media>.peaks`). The API is documented at the top of
  `src/clips/mod.rs`; `tests/clips.rs` holds the snapshots (`tests/snapshots/clips_*.png`) and
  the 500 tracks × 24 clips gate.

Runs: play/stop, back to the start, the metronome (C), audio setup, undo, redo, the palette, track above/below, insert,
delete, group, ungroup, fold, mute, solo, new, open, save (desktop). The palette lists every
other command dimmed. Insert MIDI track, the MIDI clips and the tempo came with N7a (below).

## The arrangement (N1, `src/arrange/`)

The central view: track heads beside their lanes under a ruler, as the page draws them
(`app/web/lite/timeline.js`, `view.js`; its colours are tokens).

- `layout.rs` time to points (`TimeView`: zoom 4 to 2000 points a second round a point, fit,
  show a range, follow) and the rows (`Rows`: each track its own height, a folded group's
  tracks none; binary search, so only the rows on screen are drawn: 500 tracks cost a screenful).
- `grid.rs` bars and beats from ripple-song's `TempoMap` (tempo changes, ramps, time
  signatures with their note value: a 7/8 bar's eighths), the grid at a zoom (view.js
  gridUnit/gridLines), snapping, the position readout (`3.2.1`), the arrows' beat and bar steps.
- `select.rs` the track selection (click, Shift: a run, Ctrl: one more or fewer; Shift+Up/Down)
  and the time selection (a drag over the lanes); both follow ripple-song's `relanes` answers.
- `clips.rs` the clip index (rebuilt only when an op touched `room.midi`, `room.tempo` or the
  items; per lane in time order) and the `ClipPainter` hook (below).
- `canvas.rs` drawing and the pointer: the ruler (loop strip: drag a brace, its body, an end;
  click it on or off · bar numbers: click to move the playhead, drag down to zoom, sideways to
  scroll · sections: click to go there, drag to move, double-click to name, double-click the
  strip to add, right-click to rename or delete), the lanes (click: playhead and track; drag:
  time selection; Shift-click extends it), the heads (colour strip: the colour menu; name:
  double-click to rename; group arrow; Mute, Solo, Arm; the foot drags the height,
  double-click resets it), Follow, the scroll bars.

Zoom and scroll: Ctrl+wheel or a pinch zooms round the pointer, the wheel scrolls down,
Shift+wheel or a trackpad sideways; `=` and `-` zoom round the playhead, `0` fits the song, Z
zooms to the time selection and X goes back (Live's keys; the page has no Z, so they are this
build's own commands). Arrows move the playhead a beat (Shift: a bar), End to the song's end,
Ctrl+L loop on or off, Ctrl+Shift+L loop the selection (or four bars), Escape lets the time
selection go, A arms. Group and Delete track act on every selected track.

### Editing clips (`edit.rs`, `menus.rs`)

As the page (app.js startDrag, view.js grab and boxed): a press on a clip grabs its fade handles
(the squares at its top corners), its edges (trim) or its body; Shift (or Ctrl) a click adds it
or takes it out; a drag over empty space is a box that selects the clips it touches and makes the
time selection across its tracks; a click on empty space, a head, Escape or Delete let the
selection go. A body dragged moves the selected clips along the grid (Alt: off it) and across
tracks; Alt+Shift (or Ctrl) drags copies; an edge trims (`resizeClip`); a fade handle fades
(`fadeClip`), or where two audio clips meet drags their crossfade (`setCrossfade`). While a
drag is under way the song doesn't change: the canvas draws the clips where they'd land
(`ClipView` carries the shown `at`, `len`, `offset`, fades and `selected`). Keys (today's
commands): Delete/Backspace, Ctrl+A, Ctrl+E split at the playhead, Ctrl+D duplicate, Ctrl+X/C/V
(paste at the playhead on the focused track), the arrows nudge selected clips a beat (Shift: a
bar) and move them a track up or down, Ctrl+J consolidates MIDI clips (`consolidateMidi`),
Ctrl+1/Ctrl+2 narrow and widen the grid, Ctrl+4 snap. Several clips are one `batch`: one undo
step.

Ripple's own right-click menus (`menus.rs`, the rules ported from barmenus.js and tested): the
loop bar and bar numbers (Start/End loop here or at the playhead, Loop the selection, Loop
on/off, Punch-In, Punch-Out), the sections strip (Add section here or at the playhead, Rename,
Delete, Loop this section) and a clip (Rename, Cut, Copy, Paste, Duplicate, Split, Delete, Loop
this clip, Consolidate). The loop brace is hidden and unclickable when the loop and both punch
locators are off (a click there moves the playhead; a drag still sets a loop). The transport's
Loop button has a ▾ whose popover holds Loop, Punch-In and Punch-Out as toggles.
`tests/clipedit.rs` drives each, and drags 500 clips at once within the frame budget.

Clips moved by a drag take the automation under them along (Lock Envelopes off, as Live
starts; `automation/shapes.rs` moved_automation, a port of core/arrange.js movedAutomation, in
the move's one step); Lock Envelopes on leaves it where it is.

Consolidate (Ctrl+J) takes audio clips too (N7d, `freeze/consolidate.rs`): each track's audio
clips over the range are rendered as they play but dry (no devices, fader or pan, as Live) into
a new recording that takes their place (`placeConsolidated`), MIDI clips merge, one step. An
audio file of 30 s or more added with a clear beat gets a warp marker on every bar
(`autowarp::markers`, song.js autoWarp).

Not yet: clip colours (the song format has none: clips take their track's). A double-click on a clip opens its editor (below).

Every edit is a ripple-song command, one undo step: `setLoop`, `addSection`, `moveSection`,
`renameSection` (an empty name deletes), `setTrack` (mute, solo, folded, name, color),
`groupTracks`, `deleteTracks`. Zoom, scroll, the selection, track heights, Follow and arming
are the view's, not saved. Arming goes to the engine as `Action::Arm`: ripple-bridge's
`arm(lane, input)` with the interface's input 1, mono (the page's `listenToInput`); a frozen
track isn't armed.

### Track heads, return tracks, automation (N1 round 2)

A head's rows (`arrange/head.rs`, the page's fillHead): colour, name (double-click: rename),
fold, Mute, Solo, Arm; then the volume and pan value boxes (N7e: "-6.0 dB" and "L20" as the
page's `.knob` chips, `knob::field`; `src/knob.rs`: drag up or down, sideways for pan, Shift
finer, double-click resets; the engine hears a turn live through `live`, the command at the let-go),
Live's monitor switch (In, Auto, Off: `setTrack monitor`) and the interface input the track
records, by name ("Focusrite In 1+2", from ripple-native's `recording::input_choices`; picked
from a menu: `setTrack input`, heard at once if armed or monitoring In); the foot drags the
height. Arm records the track's own input.

The return tracks and the master sit at the arrangement's foot (`arrange/returns.rs`), laid out
as the page's `.ret-row` (N7f): the name (cut with an ellipsis only when it can't fit), mute and
solo on the first line, the volume and pan value boxes under them (`setReturn`, `setMaster`);
out of automation mode each lane names its chain ("Reverb", "EQ › Compressor › Limiter", "No
devices"; a plug-in by its name). `tests/n7f.rs` checks the names read whole at 1280, 1600 and
1920 px. Hide or show them with
Ctrl+Alt+Shift+H (`returns-shown`: `setReturnsHidden`, saved with the song); hidden, a foot
says so and shows them again.

Automation (`src/automation/`, the page's automation mode): Shift+A shows each lane's envelope
over its clips (they step back), for the parameter its head's picker chose: the mixer's
(volume, pan, sends), each device's (names, ranges and scales generated from core/lite.js into
`automation/params.rs` by `scripts/gen-ui-params.mjs`; `app/web/lite/uiparams.test.mjs` fails
when stale), removed devices' and plug-in parameters that are automated. A click adds a point
(on the grid; Alt off it), a drag moves a point (Shift: only its value) or the line between two,
Alt-drag bends the line into a curve, a double-click deletes a point: each one `setAutomation`
step. In automation mode the envelope has the lane: a press below a clip's header band (or on
the envelope's points and lines inside it) edits the envelope, and a clip is moved, trimmed or
right-clicked by its header band, as on the page. Returns and the master have lanes in their
rows; a click on their heads, like a track's, lets the selected clips and time go. The
transport bar has the Automation Arm (red while on) and Re-enable Automation (only usable
with an envelope overridden); Play lights white while playing, not the accent. The knobs follow their envelopes as the
song plays and the lane reads out the value at the playhead; turning an automated knob
overrides its envelope (greyed; ripple-bridge `override_automation`) until Re-enable
Automation (Alt+Shift+A). With the Automation Arm on (Alt+A) and the song recording, a knob's
moves are written as automation (Live's touch mode, thinned as lite.js writeAutomation).
`tests/automation.rs` drives each action; `tests/automation_bench.rs` is the frame gate with
all 500 tracks' lanes open.

Round 2 (N7b, `automation/shapes.rs` and `automation/keys.rs`, ports of automation.js and
autokeys.js): Insert Shape (ramp up and down, sine, triangle, square, sawtooth, ADSR) over the
time selection on its tracks' shown parameters, the repeating ones a beat (or four grid steps)
a cycle; Draw Mode (B: a drag across a lane paints steps, one a grid cell, a click one step);
Lock Envelopes; Simplify (the shown envelope thinned) and Clear All (every envelope of the
selected track, a return's or the master's); and Live 12.2's keyboard editing: a lane clicked in
automation mode has the keys (Alt+click on a point selects it), with an insert marker (a dashed
line) and at most one selected breakpoint (ringed): Left/Right along the grid (Shift a bar),
Alt+Left/Right to the previous or next breakpoint, Enter selects the one at the marker or makes
one on the line, and commits; Tab/Shift+Tab; Up/Down its value (Shift finer) or the lane
above/below; Alt+Up/Down the track's next automated parameter (Shift+Alt any); a typed value in
the readout's units (dB, 25L, per cent, 1.2k); Delete/Backspace; Escape cancels, then leaves;
Ctrl+Z right after selects it again. The edit shows as it goes and is one `setAutomation` when
committed. `tests/automation2.rs` drives each. Not yet: a lane's height of its own.

N7c (`automation/rec.rs`, `automation/work.rs`, a port of autorec.js): every control that
records automation (the heads' knobs, the mixer's strips, the devices' knobs, plug-in
parameters) goes through one set of rules. The transport has the write mode beside the
Automation Arm (Touch or Latch; in the ⋯ menu when the bar is narrow): Touch writes while the
control is held, then the envelope goes back to its line; Latch keeps writing a let-go
control's last value (still heard) until playback or recording stops, the Arm goes off, the
loop comes round or the mode goes back to Touch; each pass is one "Record automation" step.
Plug-in parameters: a knob on the Plug-ins card shows its envelope where the song plays (ringed
when automated, greyed when overridden), its right-click is Show automation (`nameParam` keeps
its name with the song, then its lane in automation mode), and its turns are written while
recording or override its envelope; a plug-in's own window is heard through ripple-bridge
`take_plugin_edits` (beginEdit, performEdit, endEdit; a move with no gesture is let go after a
pause), written or overriding as a knob is. ripple-bridge plays plug-in envelopes on the native
engine (`SongSync`'s `pluginauto`, the track's and its MIDI clips' envelopes, taken off while
overridden or written over).

A MIDI clip's envelopes (`editors/clipenv.rs`, the page's clipenv.js): Alt+E on a selected
MIDI clip, or the piano roll's Env button, opens them in the roll's place: the envelope shown
(the track's device parameters, its plug-ins' named parameters, the track's volume and pan;
`•` marks those with points), Linked or Unlinked (its own length in beats, typed; its loop
ends and repeats drawn greyed, points clicked past it go into it), Clear, Close; click to add a
point, drag one, double-click one to delete it, Delete clears, Esc closes. Each edit is
`setClipEnvelope` or `setClipEnvLoop`, one step. `tests/n7c_automation.rs` drives each.
A Session slot's envelopes open in the same editor (N7f; clip ids `slot:<lane>:<scene>`): a MIDI
slot's (Alt+E with the slot focused, or its properties' Envelopes) list the track's devices,
volume, pan and sends; an audio slot's (its properties' Envelopes, or a double-click: the
audio slot's own editor) the clip's volume and pan and the track's devices over a faint
waveform, in the recording's seconds; a return's envelope clip its devices and the return's
volume and pan. Each edit is `setSlotEnvelope`, Unlinked `updateSlot` with `envLoop`;
`tests/n7f_session.rs` drives them. Not yet: the x axis is the clip's beats (the page's is its
seconds, the same unless the tempo changes inside the clip).

## The device panel (N2, `src/devices/`)

The bottom panel, as the page's (`app/web/lite/devices.js`): the selected track's chain, its
MIDI effects, its instrument, then its audio effects, each device a card.

- `devices/spec.rs` what a card shows, kind by kind: the device's Rust manifest
  (ripple-device-sdk `Manifest`/`Field` through `ripple_engine::manifests`, the data
  `core/devices/generated` is made from): each saved field a knob (linear, log), a slider
  (whole numbers), a switch or a menu, with its name, range, default and unit; the kinds with no
  manifest yet (Synth, Sampler, Wavetable, Drift, FM, Drum Sampler) from the page registry's
  layout and defaults with automation's ranges (`automation/params.rs`). Readouts as the page's
  cards write them (`1.20 kHz`, `+3.0 dB`, `1.50 s`, `50%`); factory presets.
  The browser build has no engine linked in (its Pure Data kinds import libpd from the
  page's worklet), so there every card comes from the registry and has no factory presets.
- `devices/add.rs` the "+" popover's rules (addmenu.js): what fits (audio effects and the
  Audio Effect Rack; on an instrument track the MIDI effects and the MIDI Effect Rack), Live's
  categories, the recent ones first, typing filters, arrows, Enter, Escape.
- `devices/mod.rs` the panel: the cards (on/off, the title dragged along the chain:
  `placeDevice`; right-click: Duplicate, Fold, Delete; Presets ▾; a page chip when a device has
  more controls than eight columns hold; fold ‹ ›, the view's; × `deleteDevice`, not the
  track's own instrument), the "+" (`insertDevice`). A rack's or a plug-in entry's card body
  is `devices::card_body` (below); a device inside a rack's chain is the panel's own card too,
  laid out by its chain (`devices::Slot`) and drawn by the panel, so it has a head, pages,
  presets, a drag handle and knobs at any depth. The Plug-ins card sits before the audio
  effects (not on the master).
- A card's title dragged onto a rack's chain moves it there (`placeDevice` with `into`; the
  chain under the pointer, the innermost, is outlined); one inside a chain dragged to the
  chain's gaps moves it out. A chain clicked (its name, or Key zones' chain button) is where
  "+" adds while its rack is the device picked ("Adding to Rack › Chain 2", `insertDevice`
  with `into`; a MIDI Effect Rack's chain lists MIDI effects); a chain's own "+" opens the same
  list for it. A press on the panel's empty space lets the device picked go.
- A return's or the master's head clicked (`Arrange::row`) shows its chain in the panel; a
  press on the tracks shows the track's again.
- `src/widgets.rs` the reusable widget set (knob in a cell and laid out, slider, switch, menu
  chip, head buttons, text chips and toggles, a laid-out card frame, the zone bar, a vertical
  rule), tokens only; menus are `arrange::menus` (Ripple's own) everywhere. `src/knob.rs` knobs take the arrows once clicked (a hundredth of their
  travel, Shift a thousandth); the Workspace leaves the arrows to a focused knob.
- `src/prefs.rs` what this computer remembers: the panel's height (drag its top edge,
  double-click resets to 190, the arrows once clicked; the window above keeps 140), whether it
  shows (Shift+Tab, `devices`), the devices added lately. A JSON file in the settings folder
  (`%APPDATA%\Ripple Workspace\native-ui.json`), localStorage in the browser.

Every edit is a ripple-song command, one undo step (`setDevice` with the top-level key the
field is in, whole; `insertDevice`, `deleteDevice`, `duplicateDevice`, `placeDevice`,
`setMacro`). A knob is heard while it turns (ripple-bridge `live`, `LiveTarget::Device`, dotted
fields too) and is one step when let go. Right-click a knob: Show automation (the track's lane
shows that parameter, in automation mode). Automated knobs follow their envelope, are
overridden by hand and written with the Automation Arm on while recording, as the heads'. The
device last clicked is picked: Ctrl+D duplicates it, Delete removes it (`device-duplicate`,
`device-delete`); a press elsewhere lets it go. `tests/devices.rs` drives each,
`tests/panel_racks.rs` the racks, plug-ins, chains and returns in the panel;
`tests/devices_bench.rs` is the frame gate with a 12-device chain open on the 500-track song.

### Device faces, presets and the instrument picker (N7b)

- `devices/faces/` each card's drawing beside its knobs, as the page's `core/devices/*.js`
  cards draw them: EQ Eight's curve over the output's spectrum with a dot per band (drag:
  frequency and gain, heard live, one `setDevice` when let go) and band tabs (click: show its
  knobs, again: switch it off); EQ Three's curve; Compressor, Gate, Glue and Limiter a transfer
  curve and a gain-reduction meter; Spectrum its own probe's spectrum; Utility level and width;
  Saturator its curve; Auto Filter its response and LFO; Echo/Delay the taps; Hybrid/Reverb
  the tail; Wavetable both tables (drag: position); Drift's oscillator, FM's algorithm,
  Synth's envelope and filter; Sampler and Drum Sampler the sample with start, end and loop
  markers (drag; kept inside their partners). `faces/curves.rs` is the arithmetic, tested.
  The face is an AccessKit image named "{title}: {what}" whose value is its meter's reading
  (reduction dB, Utility's level dBFS). Meters come from ripple-bridge `meters()` (fed once a
  frame, `Faces::feed`; falling back as the page's), spectra from `spectrum()` and
  `device_spectrum(id)` (NativeBridge: the master scope through the engine's analyser, a
  Spectrum device's probe ring), read only while the song sounds.
- `devices/presets.rs` Save on a card's head writes a user preset in the page's export format
  (`{format: 'ripple-preset', v: 1, kind, name, settings, samples}`, its samples inline) to
  the settings folder's `Presets` (`%APPDATA%\Ripple Workspace\Presets`); the browser lists
  them under the kind's folder and loads one as one step (`applyPreset`, or `insertDevice`
  `into` a chain; its samples written with `setFile` first).
- `devices/picker.rs` the track's box lists what it plays (Audio, the instruments, Instrument
  Rack, VST3 plug-in, the one playing checked): a pick is `setInstrument` (a VST3 instrument
  removed first), VST3 opens the instrument slot's plug-in list.
- An Instrument or Drum Rack's chain with no instrument offers the instruments first in its
  "+" list. A switch or menu inside a rack maps to a macro as a knob does (right-click, or Map
  then a click). A macro's right-click renames it; while Map is on each mapping shows Min and
  Max knobs (`setMacroMap`).

- `devices/ir.rs` (N7e) "IR" on a Hybrid Reverb's head (devices4.js withUserIr; lit while it
  plays one, its hover names it) loads an impulse response of the person's own (Windows' Open
  window; any audio file, converted to the project's WAV): `setFile` and `setDevice { space:
  "user", ir, irName }` as one step. ripple-bridge plays it (`deviceir`).
- `src/ara.rs` (N7e, desktop) an ARA plug-in's edits with the project: opening hands the
  bridge each archive the song names from the project's `ARA` folder (`load_ara`, before the
  song's plug-ins load; one that isn't there is named in the status line); saving writes each
  document's archive there and names them in the song (`setAraArchives`, quiet). A plug-in row
  of an ARA plug-in that plays its track's clips says so ("ARA: plays this track's clips").

N7e: the Tuner's face (devices4.js tuner): a needle for how many cents off (green within 3),
and "A3 +4c · 441.0 Hz" under it, from its probe (`EngineBridge::device_pitch`).
`tests/faces.rs` drives each; `tests/devices_bench.rs`'s chain is twelve devices with faces
whose meters and spectra move every frame.

N7f: a click on a device's title browses for what fits it in its place (Contextual Browsing,
`browser/contextual.rs`); the "+" right-clicked or Alt-clicked, or a double-click on the panel
after the chain, browses into the chain's end. A Sampler without zones and a Drum Sampler with a
sample have ‹ › on their heads: Swap to similar (`browser/swap.rs`, browser.js swapSimilar), the
sounds most like the one loaded, nearest first, in one undo step each (‹ goes back to where it
began). An empty Drum Rack offers its kits (`devices/kits.rs`: the Ripple Kit, the Drum Synth
Kit, one step each). A preset of your own (and your MIDI and audio clips) is renamed (F2,
Ctrl+R or its menu) and deleted (Delete, after a question) from the browser (`browser/mine.rs`).
`tests/n7f_rest.rs` drives each.

Not yet: a plug-in's parameters (its window: desktop), Swap to similar on a legacy Drums
device's pads, a user wavetable's drawing (flat), the
gain reduction of a return's devices or a track's limiter (the engine reports neither), the
browser build's spectra (WebBridge reports none).

### Racks and plug-ins (N2, `src/devices/`)

The bodies the device panel draws under its head for racks and VST3 plug-ins, as the page's
racks-ui.js, macros-ui.js and devices.js (rackCard, pluginsDevice): `devices::card_body(ui, cx,
d)` for an Audio Effect, Instrument, MIDI Effect or Drum Rack, or a plug-in's entry
(`devices::handles(kind)`), `plugin::plugins_card(ui, cx)` for the Plug-ins card.
`Workspace::device_card(ui, lane, id)` draws one device's whole card outside the panel, as the
panel does (`devices::standalone`), and `Workspace::plugins_card(ui, lane)` the Plug-ins card,
of the owner on `lane` (a track, `RETURN_LANE + r`, `MASTER_LANE`). The owners are read from the mirror with ripple-song's
`devices::song_owners` (once per mirror version).

- `rack.rs`: chains (name, Mute lit while heard, Solo, volume, pan, ×, "+ Chain"); an Audio
  Effect Rack shows every chain with its devices, an Instrument or MIDI Effect Rack its chain
  list with Key, Vel and Chain zone bars (drag inside, near an end, Shift: its fade), Round
  Robin, Chain Select and the selected chain's devices. A chain's devices are slots the panel
  draws its cards in, then the chain's "+"; the row takes a dragged card.
- `macros.rs`: up to 32 macros (− and +), each knob heard as it turns, Map, Rand, Store and the
  variations. A knob inside the rack is mapped by its right-click menu ("Map to Macro N": the
  one that maps it is checked, picking it unmaps, another moves the mapping) or by Map then a
  click (again: unmap). `macros::knob_hooks(cx, response, device, field)` gives the panel's own
  knobs the same.
- `drum.rs`: 16 pads (the lowest bottom left, Up and Down by 16), a pad pressed is heard and
  shows its chain (name, Mute, Solo, volume, pan, choke group, sends), "+ Pad chain", a pad's
  menu (Drum Sampler, Drum Synth, Clear pad; Load sample… on Windows), a WAV dropped on a pad
  (`setFile` and `setDrumPad`, one step; dropped audio is not opened as a song), the rack's
  returns.
- `plugin.rs`: a row per slot (the instrument's on an instrument track, then four effects): "+"
  opens the list of plug-ins found (ripple-bridge `plugin_list`, read once), the fitting ones
  picked with `setPlugin`; a loaded one says how it runs (`plugin_status`: sandboxed or in the
  app, its latency in ms, late blocks, crashed, or why it didn't load), Edit opens its own
  window (`open_plugin_window` in the app's window, whose HWND the App reads on Windows), In app
  runs it in the app or sandboxed (its settings kept), ×. Its name shows its parameters as
  knobs, heard as they turn (`LiveTarget::Plugin`). Saving puts every plug-in's settings into
  the song first (`setPluginState`, not an undo step).

Knobs are heard live (`LiveTarget::Device` with a path into the rack: `macros.2.value`,
`chains.0.volume`, `chains.1.key.lo`, `returns.0.pan`) and committed when let go
(`setMacro`, `setRackChain`, `setDrumReturn`, `setDevice`). `tests/racks.rs` drives each card;
the plug-in cards run on the null engine's simulated plug-ins (`NullBridge::plugins`:
`SimPlugins`, which counts the windows opened). A chain's VST3 instrument, a crashed plug-in's
Restart and plug-in parameter automation from the card came in N7c. N7f: each mapping has a
Curve knob (-1..1, drawn beside it) and its shape (a power curve or an S-curve:
`setMacroMap` `curve`, `shape`); a macro is dragged by its grip onto another (`moveMacro`: its
mappings and Map follow it). Not yet: a macro mapped onto another macro by clicking its knob
while Map is on.

### The piano roll (N3, `src/editors/midi/`)

The MIDI clip editor, as the page's (pianoroll.js, notes.js, drumpads.js). A double-click on a
MIDI clip (or Ctrl+Shift+E on the selected one) opens it in the bottom panel in place of the
device panel (the arrangement answers `Action::OpenClip(id)`; `Workspace::open_clip`);
Shift+Tab switches between the two while a clip is open, Escape closes it. Its own keys
(`roll-*` in the command list, `Place::PianoRoll`) come first while it has the keyboard (a
press in it; a press elsewhere takes the keyboard back).

- `notes.rs` the note maths (notes.js: quantise with amount, start and end; moves as a block;
  transpose in or out of the scale; lengths, velocity, duplicate, legato, reverse, invert,
  split, join, delete, the box; the scales; the rows: all, folded to the notes, to the scale, or
  to a Drum Rack's pads). A note's other fields (chance, velocity range, its own expression,
  unknown ones) are kept as they are.
- `geo.rs` the grid (the arrangement's rule at the roll's zoom, so Ctrl+1, Ctrl+2 and Snap,
  Ctrl+4, are shared), the clip on the song's beats (through the tempo map), the controller
  lanes (laneInfo).
- `mod.rs` the panel: the tool bar (Draw, the grid and Snap, Scale with its root and mode from
  Ripple's own menus, Fold, Fold to scale, Quantise and its settings, Legato, Reverse, Invert,
  the controller lane and Clear, the selection's velocity), the keys (named at each C, 60 is
  C3; every row when folded; a Drum Rack's pads by name, the lowest at the bottom), the notes
  (one mesh: 5,000 notes cost a few draw calls), the ruler (bar numbers, the clip's start and
  end markers to drag, a click moves the playhead, a double-click fits the clip), the
  velocity lane and the controller lane. Notes show chance, velocity range and their own bend,
  slide and pressure.

Pointer: drag empty space for a box (Shift adds), double-click to add a note, Draw mode (B): a
click draws, a drag its length, a click on a note takes it away; a note clicked (Shift or Ctrl:
add or take away), dragged (Alt: off the grid), its right edge resized, Alt-dragged for
velocity, double-clicked to delete. A note or key pressed is heard through ripple-bridge's
`note` (armed or not), and heard again at each pitch a move reaches. The wheel scrolls the
rows, Shift+wheel or a trackpad the beats, Ctrl+wheel or a pinch zooms round the pointer; while
playing with Follow on, the view pages with the playhead. Keys: arrows transpose (a scale degree
in scale mode; Shift: an octave) and move by the grid, Shift+Left/Right lengths, Alt+Up/Down
velocity, Ctrl+D duplicate (the lanes under the notes too), Ctrl+L legato, Ctrl+E split,
Ctrl+J join, Alt+R reverse, Alt+I invert, Ctrl+U quantise (Ctrl+Shift+U its settings), Alt+F
fold, Alt+Shift+F fold to scale, Alt+K scale, Ctrl+A, Delete.

Every edit is one `updateMidi` (the notes and lanes; `scale`; `offset` and `len` for the
markers): one undo step, committed when a drag lets go. `tests/pianoroll.rs` drives each action;
`tests/pianoroll_bench.rs` is the frame gate with a 5,000-note clip open on the 500-track song.

The MIDI tools (N7b, `tools.rs`, `notegen.rs` a port of notegen.js with its seeded generator,
`groove.rs`, `steps.rs` a port of core/steps.js, `stepview.rs`): the bar as rollbar.js lays it
out (groups give way into a "..." menu in the page's order when it is narrow): Steps, Draw, the
roll's own grid menu (1 bar to 1/64 and the triplets 1/8T, 1/16T, 1/32T; Ctrl+1/Ctrl+2), Scale,
Quantise, the groove (the pool's grooves and the built-in bases; its settings, Extract, Import
and Export, Rename and Remove under ▾; Commit), Legato, Reverse, Invert, Generate... (Rhythm,
Euclidean, Seed, Shape, Stacks) and Transform... (strum, flam, arpeggiate, connect, recombine,
span, time warp, velocity shaper, chop, glissando, LFOs, ornaments: 29), the expression to draw
(Alt+X: a drag over a note draws its bend, slide or pressure), the controller lane (the common
ones, then all 128 CCs; long menus scroll), and the selection's Vel (Alt+V), Chance (Alt+C) and
Vel ± fields (Enter sets them). Several MIDI clips selected open together (their notes on the
song's beats in their tracks' colours, each clip's span on the ruler; an edit is one batch step).
Alt+S shows the step sequencer (drum lanes or one melodic lane; mode, steps, rate, what the bars
under the grid set; each lane's note, length, rate, direction, swing, turn, clear or remove; a
click toggles a step, a drag paints; Convert, To notes). The roll's height, lane and quantise
settings are kept between visits. `tests/miditools.rs` drives each.

## The browser (N5, `src/browser/`)

The sidebar on the left, as the page's (browser.js, browser-index.js, contextual.js, tags.js,
kit.js). Ctrl+Alt+B shows or hides it (`browser`), Ctrl+F shows it with the keyboard in its
search (`browser-search`); the transport bar, the arrangement and the bottom panel move over.
Its right edge drags its width (240 to 900, the window beside it keeps 560; double-click: 344),
remembered with whether it shows (`Prefs`: `browser.*`).

- `index.rs` the rules: the tree (20,000 entries fill in linear time), the rows that show
  (open folders, depth first), the arrow keys (Ableton's: → opens a folder or steps in, ← closes
  or steps out), search (every word in the name, its tags or its folders; a name that starts
  with the query, then a word of it that does, then the query anywhere in the name, then a
  folder's; shorter names, then by name: the page's `score`), accents folded, the virtual
  list's window. A longer query scans only the last one's hits.
- `content.rs` what it holds, in the page's order and ids (so collections and tags carry over):
  Instruments (every registry instrument, the Sampler, the Drum Rack, the Instrument Rack,
  VST3 Instruments), Audio Effects (every audio kind and the Audio Effect Rack, each with its
  factory presets), MIDI Effects (and the MIDI Effect Rack), Plug-ins (desktop: ripple-bridge
  `plugin_list`; the browser build says where they play), Clips (This Song: the song's clips),
  Samples (the factory drum hits and the Ripple Beat, `kit.rs`); Places: folders of this computer
  (desktop: + Add Folder… on Windows, right-click or Delete takes one away; read when opened, all
  of them up to 20,000 entries for search), Recordings (the song's recordings not on the time
  scale), Dropped Files (audio dropped on the browser); Collections. The Contextual Browsing
  rules (what fits a device's place, its own kind first, ← → by kind).
- `load.rs` what a row does where, as one ripple-song command (a `batch`: one undo step): a
  device or preset `insertDevice` (a preset's settings over the kind's defaults; into a rack's
  chain with `into`), a MIDI effect `addMidiFx` (an audio track made an instrument track first),
  an instrument `setInstrument`, a plug-in `setPlugin` (the first free of four slots; an
  instrument in slot -1), a sample `setFile` (the project's WAV; a factory sound under its fixed
  `m-ripple-<key>` id, kept once) and `addClip` at the time it was dropped at (Enter: the
  playhead), on an instrument track into its Drum Rack's selected pad (`setDrumPad`) or its
  Sampler (`setInstrument` + `setTrackInstrument`), a Recording placed (`moveClip`), a song's
  clip `copyClip`, a sample into a Session slot `setSlot`, a song's clip into one `clipToSlot`
  (a copy, if the track takes it); the empty space under the tracks makes the track
  in the same step (`insertTrack`). Hot-swap: the same kind `setDevice` (a preset's settings,
  its on/off kept), another kind `deleteDevice` + `insertDevice` at its index. What doesn't fit
  says why (a group, a return's instrument or audio clip, a MIDI clip on an audio track, the
  slots full, VST3 in the browser build).
- `tags.rs` Collections (keys 1 to 7 on the selected row, 0 out of all) and tags (T, `#tag` in
  the search, the tag bar), remembered on this computer.
- `view.rs` the panel: search, the tag bar, the hot-swap bar, the categories' column, the list
  (only the rows on screen are drawn; a row's collections and first tag at its right, a hit's
  folders as its hint), the foot (Preview, its volume, what plays). The list has the keyboard
  after a press in it (a press elsewhere takes it back): ↑ ↓ ← → Home End, Enter loads (or
  opens), Esc ends hot-swap or lets the keyboard go, 1 to 7 and 0, T, Delete. A row's
  right-click menu: the collections, Add Tag…, Remove #tag, Remove from Places.
- `work.rs` (a child of `app`) where a load goes: Enter or a double-click loads onto the
  selected track at the playhead, a device, preset or plug-in into the chain the panel shows,
  the hot-swapped place while hot-swapping, a sample or a song's clip into the Session View's
  selected slot while the grid shows; a row dragged out and let go on a track's head or
  lane (on the beat), on the empty space under the tracks, on a Session View slot (the one
  under the pointer lights up: `Session::slot_at`, the grid full or split), on the device panel (a rack's chain
  under the pointer, a Drum Rack's pad: `DeviceUi::pad_zones`). The preview: a sample or an
  audio clip selected is heard through ripple-bridge's `preview` (the native engine's cue bus,
  `Command::SetCue`, after the master; the null engine counts them).

A device card's ⇄ (`devices::HotSwap`) opens the browser on what fits its place, the device's own
kind first; Enter puts the row in its place (the next ⇄ press or Esc ends it). `tests/browser.rs`
drives each action; `tests/browser_bench.rs` is the frame gate: 20,000 samples listed and
scrolled, then searched as someone types, on the 500-track song.

N7d: **Show Similar** (`show-similar`, and a row's menu): the browser hears its sounds
(`browser/similar.rs`, a port of similar.js: MFCC, centroid, flatness, onsets, length, loudness,
bands, attack, voicing) and lists the row's nearest by cosine over the standardised features
(a MIDI clip by its notes); the **sound filters** (kick, snare, hat, perc, drums, bass, pad, lead,
vocal; loop, one-shot) list the sounds the analysis tags so. **Sync** in the footer (kept on this
computer): a loop previews at the song's tempo, stretched with its pitch kept, and starts on the
next beat while the song plays (`browser/sync.rs`). **User Library**: `save-preset` (the selected
track's instrument, as a card's Save) and `save-clip` (the selected clip into Clips › User Clips:
a MIDI clip's notes as a small JSON file, an audio clip's part of its recording as a float WAV, in
the settings folder's Clips folder; `browser/userclips.rs`).

Not yet: the analysis kept between sessions (it is heard again each session,
up to 400 sounds at a time), Show Similar on presets, Packs and user folders in the User Library, Grooves and Templates (the page's browser has neither), Places and drops
in the browser build (no folders there; dropped audio is listed on the desktop only). N7f:
Contextual Browsing from a track's header (right-click: its instrument, or its chain's end) and
the mixer's Device Slots. (AIFF, FLAC, MP3 and the other
formats decode since N7d; the browser has its own window, Ctrl+Alt+Shift+B, since N7e.)

## The mixer (N4, `src/mixer/`)

Every track, group, return and the master as a channel strip, as the page's mixer (mixer.js,
mixview.js, fader.js). Q, Alt+M or Ctrl+Alt+M (`mixer`) puts it in the arrangement's place
(between the transport and the bottom panel, which still shows the devices); again, back.
Ctrl+Alt+Shift+M (`window-mixer`) puts it in a window of its own (egui's immediate viewport: a
second native window on the desktop, whose keys work there too; a floating window inside the page
in the browser and in the tests) with "Back into the main window"; closing it closes the mixer.

- `model.rs` the strips, read from the mirror through ripple-song (track_field: normTrackFields;
  `lite::Lanes`: groups, what a folded group hides; `devices::song_returns`; the master), once per
  mirror version; the route menus' choices with the changes each makes, filtered by
  `Lanes::fits` (routeReach: no menu offers a loop).
- `fader.rs` the fader's law (fader.js: 0 dB about 84% up, the bottom silence) and the fader
  with its meter; the meters' ballistics (the peak rises at once and falls 24 dB/s, its tick holds
  1.5 s; under it the average power over 300 ms, drawn as Live draws RMS); the value boxes (the
  page's text knobs); Performance Impact's five bars (cpumeter.js).
- `view.rs` this computer's look (Prefs: Configure Mixer's hidden sections, sends as dials or
  sliders, the strips' width, Track Delay in ms or samples), Track Delay typed in (parseDelay),
  Unsolo all (one `batch`).
- `strip.rs` a strip, top to bottom: its name (click: its devices show below: a track is
  focused, a return's or the master's chain shows; the colour of the group it plays into along
  its top), Performance Impact (ripple-bridge `cpu`: the engine's per-lane loads), In/Out (Audio
  From: the interface's inputs by name, the tracks that fit, the returns, Resampling, Link Audio
  on the desktop; its tap, Pre FX, Post FX, Post Mixer; MIDI From and MIDI To on an instrument
  track; Audio To: the master, the groups that fit, the interface's other pairs; Live's monitor
  switch; Track Delay: typed, Enter or leaving sets it, Escape puts it back, Up/Down step it),
  the sends (a row per return so they line up; dials, or sliders across their width; P: before
  the fader), pan, the fader and its meter (the master's stereo), the volume, the track
  activator (its number, lit while it plays), Solo and Arm (the master's Unsolo, lit while
  anything is soloed), the crossfader's A and B (the master's crossfader).
- `mod.rs` the strips side by side (only those on screen are drawn: 500 tracks cost a
  screenful), the returns after a rule (hidden with the song, `setReturnsHidden`: a button that
  shows them again; "+" adds one, `addReturn`), the master pinned at the right; the wheel or a
  trackpad and the scroll bar scroll them; the edge right of the first strip drags every strip's
  width (double-click: 88); a right-click opens Configure Mixer (Hide Section on a section, the
  sends' look on a send; Show All), as does the palette's `configure-mixer`;
  `mixer-sends-sliders` and `unsolo-all` run from the palette.

Every edit is a ripple-song command, one undo step: `setTrack` (gain, pan, mute, solo, sends,
sendsPre, output and extOut, input with its tap, midiFrom, midiTo, monitor, xfade), `setReturn`,
`setMaster` (gain, crossfader), `setTrackDelay`, `addReturn`, `batch` (Unsolo all). A fader, the
volume, pan, a send and the crossfader are heard while they move (ripple-bridge `live`: `Gain`,
`Pan`, `Send`, `MasterGain`, `Crossfader`) and are one step when let go; automated ones follow
their envelope as the song plays, moving one overrides it, and with the Automation Arm on while
recording it is written (the heads' rules). A route or monitor change has the track listen to
its input again. `tests/mixer.rs` drives each action; `tests/mixer_bench.rs` is the frame gate:
200 strips, every meter moving each frame, scrolled end to end while playing.

N7f: **Device Slots** (`mixer/slots.rs`, mixslots.js; a section of Configure Mixer): each
strip's chain, a row a device (click: shown in the device panel; double-click a plug-in: its
window; right-click or Alt-click: browse for it; drag: move it, `placeDevice`), "No devices"
browsing into the chain, at most six rows then "+N more". **Cue Out** on the master (with an
interface of more than two outputs): where previews and the metronome play, this computer's
setting (`mixer.cueOut`), sent to the engine (`EngineBridge::set_cue_out`). A **true RMS**:
the native engine sums the squares of every sample it writes for each track, return and the
master (`Status::take_track_power`, fixed point, lock-free), and the meters' bodies show it
(`Meters::power`); the browser build's engine reports peaks, whose power stands in.

Not yet: a plug-in's other outputs in the tap menu, resizing the strips' height, renaming from
a strip, a slot list longer than six rows scrolled in the strip.

## Settings, first run, help, files and export (N5)

The parts around the song, as the page has them (settings.js, firstrun.js, manual.js, info.js,
report.js, files.js, export.js). Each runs from the palette by the page's command id, with the
page's keys; `src/settings/shell.rs` (`Shell`) holds them and wires them into the Workspace.

- `src/settings/` Settings opens from the logo at the transport bar's left (and `settings`):
  Audio and MIDI setup, Keyboard shortcuts (every command with its keys, searchable), the
  buffer, the latency measured, the interface's size (90-125%, kept on this computer; the theme
  stays the one in `tokens.rs`), and where sync lives.
- `src/audio_setup.rs` Audio and MIDI setup: the drivers with Refresh, the buffer, the sentence
  saying where the sound goes and why a driver failed (ripple-native `audio_devices::explain`),
  the WASAPI fallback named as Windows audio, Restart audio (Ctrl+Alt+Shift+R) and Stop all
  sound (Ctrl+.).
- `src/firstrun/` the first run (choose the audio, then Empty or a template: Beat, Song, Live),
  New from template, the six-step tour and What's new (CHANGELOG.md). The template songs are the
  page's own, built by `node scripts/gen-ui-templates.mjs` into `src/firstrun/templates/`
  (`app/web/lite/uitemplates.test.mjs` fails when they are stale).
- `src/help/` F1: the manual (docs/manual, its pages, links between them and a search), opened
  on the device picked or the view in front; the Info View (hover text of what is under the
  mouse, from the AccessKit tree); Report a problem writes the page's zip (README, about, the
  logs, audio and MIDI, plug-ins, settings, the song) into the song's `Problem reports` folder.
- `src/export/` Save (Ctrl+S), Save As, Open and New on ripple-native's project folders
  (`project.rs`), native file dialogs (rfd), the title's unsaved dot, and the close-with-unsaved
  question (Save / Don't save / Cancel); Export audio (Ctrl+Shift+R): WAV 16/24/32f, FLAC, MP3,
  the master or every track or one track (stems named by a pattern), the song, the loop or the
  selection, a LUFS target (a limiter after the master, true peak at or under -1 dBTP, as the
  page's targetSearch) or peak normalising, and "Make it the song's draft" (one undo step).
  Rendered offline by the same engine through ripple-bridge `render`/`encode`.

`tests/settings.rs` drives each action through the AccessKit tree.

N7d: the **render matrix** (ranges × tracks in one go: the song, the loop, the selection and each
section, by the master, all tracks, each track and return; kept with the song as
`room.renderMatrix`, `setRenderMatrix`, no undo step), **stems without the returns** by default
(every stem tapped after its fader in one offline pass, ripple-bridge `render_stems`; "Include
return and master effects" solos each through them as before), and Normalize per file.

A MIDI input is switched off from the setup (`record/midi_setup.rs`). Not yet: the tempo `.mid`
export, Export, Report a problem and Save As in the
browser build, sync itself (a note says where it lives), and a session template's first scene
playing on Play.

### Drawing clips: `ClipPainter`

```rust
pub trait ClipPainter {
    fn begin(&mut self, _ctx: &egui::Context, _song: &Song, _version: u64) {} // once a frame
    fn paint(&mut self, painter: &egui::Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>);
}
```

The Workspace draws with ui-clips' `clips::ClipPainter` (`src/clips/hook.rs`): waveforms from
the recordings' overviews, MIDI notes, fades, crossfades, frozen, a folded group's clips
see-through. It makes one for each song it opens (`ClipPainter::for_song`): recordings come from
the song's own files (the demo, a dropped song) and, on the desktop, its folder (overviews kept
in its `Peaks`). `Workspace::set_clip_painter(Box<dyn ClipPainter>)` swaps in another until the
next song opens (`PlainClips`: a block in the track's colour, a header band with the name;
`paint_block` for others to draw on). The canvas calls it only for clips that overlap
the lanes on screen, once a frame, after the lanes and grid and before the selection and
playhead. `frame.rect` is the whole clip (it may reach past the canvas), the painter's clip
rect is `frame.clip`, and `x = frame.rect.left() + (t - clip.at) * frame.pps`. `ClipView` has
the id, kind (audio or MIDI), lane, `at`, `len`, `offset` (audio: seconds into the rendered
recording, ripple-song `clip_of`; MIDI: beats into its notes), name, track colour, muted, frozen, and
`folded` (drawn on a folded group's row); `source` is the clip as saved (the item, or the
`room.midi` entry) and `frame.song` the mirror, both read only.

## The audio clip view (N3, `src/editors/audio/`)

A double-click on an audio clip in the arrangement opens it in the bottom panel, in the device
panel's place (as the page's piano roll and envelope editor take it); Shift+Tab switches
between it and the devices, Esc or its × closes it. It is the page's audio clip editing in one
view (devices.js clipDevice: the Clip card; clipenv.js: clip envelopes; app.js: warp markers),
laid out as Live's Clip View.

- `controls.rs` the column: Warp, the warp mode (Beats, Tones, Complex, Re-Pitch, Complex Pro,
  Texture: Ripple's menu) and its own knobs (Beats' transient envelope, Texture's grain and
  flux, Complex Pro's formants), Seg. BPM, Detect and Auto-warp (desktop:
  `ripple_engine::stretch::detect_tempo`, `autowarp::markers`, off the UI thread), Song tempo,
  Transpose and Detune (whole semitones and cents of the warp's `transpose`, kept to the
  hundredth; the modes that shift pitch), Gain (the item's `gain`), Fade in and out, Reverse (a
  reversed copy of the recording kept with the song: `setFile` + `reverseAudio`, off the UI
  thread; Ctrl+Alt+R from the arrangement), Clear markers, the envelopes (Volume, Pan; Linked
  or Unlinked with its length in beats; Clear) and the recording's length, rate, channels,
  takes and media.
- `wave.rs` the waveform: the whole recording (its rendered audio, through the warp map) on
  the song's bars and beats, painted by the clip painters (`ClipPainter::paint_wave`, its mesh
  cached); the Start and End markers on the ruler drag the clip's trim (`resizeClip`, the audio
  staying where it is in the song); warp markers in the strip (a double-click on the waveform
  adds one, `addWarpMarker`; a handle drags, the audio round it stretching as it goes, snapped
  to the grid, Alt free, `moveWarpMarker`; a click selects it, a double-click or Delete deletes
  it, the arrows move it a grid step, Shift a bar, Alt+Left/Right pick the one before or after,
  Alt+I adds one at the playhead); the fades; the envelope shown (a click adds a point, a point
  drags, a double-click deletes it, Delete the one selected: `setClipEnvelope`); the playhead
  (a click moves it). Ctrl+wheel or a pinch zooms round the pointer, the wheel scrolls.
- `model.rs` the clip as the view reads it (ripple-song `clip_of`, `warp_of`), and its
  arithmetic: rendered and recording seconds, a marker's beat limits and the map while one is
  dragged, Transpose and Detune, the envelopes' scales and readouts (tested).
- `jobs.rs` Reverse, Detect and Auto-warp, on a thread (the browser: at once; no Detect or
  Auto-warp there, as the browser build links no engine).

Every edit is one ripple-song command, one undo step; knobs commit when let go, as the page's
card does. Ctrl+Alt+W (`warp`), `warp-mode`, Alt+I, Alt+E (the clip view on the selected
clip's envelopes) and Ctrl+Alt+R work from the arrangement. `tests/clipview.rs` drives each;
`tests/clipview_bench.rs` is the frame gate with a 10-minute recording warped by 200 markers
open on the 500-track song. Not yet: Live's clip loop (the song format has no loop on an
arrangement audio clip), a transposition envelope (the page's clips have volume and pan),
transients in the browser build (it links no engine: no ticks, and Commit places markers on
the groove's grid only). N7f: the recording's transients (`ripple_engine::stretch::transients`,
found once per recording off the UI thread) show as ticks in the marker strip from 120 points
a second, where a double-click (strip or waveform) puts a warp marker on the nearest within
6 points; the Groove row picks a groove from the pool (`setClipGroove`) and Commit writes it
into warp markers at the transients (`commitGroove`). Warped clips play in the native app as on the page (ripple-bridge hands the engine
each clip's warp, `msg.rs`).

## The Session View (N4, `src/session/`)

The clip grid, as the page's (session.js, sessionview.js after #181). Tab switches between the
Arrangement and the Session View (the grid takes the arrangement's place); Ctrl+Shift+F shows
both, the grid above (remembered on this computer, `session-split`). A column's name or a slot
clicked selects its track and the device panel shows its devices.

- `model.rs` the grid's model of the mirror (columns: tracks and returns in the list's order,
  group columns; scenes; slots with launch mode, quantisation, legato, follow actions), made
  again only when the mirror moved on.
- `clock.rs` the arithmetic (quantisation lines, launch frames on the tempo map, a clip's phase,
  Repeat's grid, scene follow actions, bar.beat.sixteenth fields), with unit tests.
- `state.rs` what plays (each track's clip, its next launch or stop), kept from the UI's own
  launches and reconciled with the engine's (`EngineBridge::slot_state`) once the engine has
  taken every launch; recording the session into the arrangement (`Arranger`).
- `grid.rs` the grid, drawn only where it shows (64 x 64 and more): the top bar (Stop all clips,
  Back to Arrangement lit while any track is out of it, Record to Arrangement, the global
  quantisation, + Scene), sticky track heads, the slots (a launch button, a progress ring and
  bar while playing, blinking while queued, a stopped track's clips dimmed), the scene column
  (launch, name), the stop buttons under each track and Stop all. Slots drag to move (Ctrl or
  Alt: copy), an arrangement clip drags in (split view: `clipToSlot`), a double-click edits a
  clip's name or makes a new MIDI clip and opens it in the piano roll; right-click menus are
  Ripple's own (launch, stop, rename, edit, duplicate, copy, paste, new MIDI clip, delete; a
  scene's launch, rename, insert, duplicate, delete).
- `props.rs` the properties under the grid: a clip's name, launch mode (Trigger, Gate, Toggle,
  Repeat), quantisation, Legato, velocity, loop length, gain, follow action (A/B with chances,
  after so many loops, linked, jump targets); a scene's tempo and meter (applied when it
  launches, on the quantisation while playing) and follow action.

With the editors and the mixer: the grid and the bottom panel's editors are open together; a
slot's MIDI clip edited (double-click, its menu's Edit clip) opens in the piano roll, closing
the clip view (one editor at a time), and the roll takes the keys from the grid (the page's
openRoll); Shift+Tab switches that editor and the devices; Tab opening the grid takes the keys
from the roll. Q (the mixer) stands in the grid's place, as in the arrangement's, and the
grid's keys rest until it closes.

Keys while the grid has the keyboard: arrows move the selection, Enter launches (Shift+Enter
the scene), 0 stops the track, Delete clears, Ctrl+D duplicates, Ctrl+I inserts a scene, F2 or
Ctrl+R renames, Ctrl+C/V copy and paste, Escape closes a menu. Commands: `session`,
`session-full`, `stop-all`, `back-to-arrangement`, `launch-scene`, `insert-scene`,
`record-session` (Shift+F9: the session played is written into the arrangement as one undo
step, `slotToArrangement` each).

Every edit is one ripple-song session command (`newSlot`, `copySlot`, `moveSlot`,
`updateSlot`, `clearSlot`, `addScene`, `renameScene`, `duplicateScene`, `deleteScene`,
`setSceneTempo`, `setSceneFollow`, `setSessionQuant`, `clipToSlot`, `slotToArrangement`);
what plays goes to the engine through `launch_slot`, `launch_slot_from`, `stop_slot`,
`repeat_slot` and `back_to_arrangement`. `tests/session.rs` drives each action (and plays on
the simulated interface); `tests/session_bench.rs` is the frame gate: 64 tracks by 64 scenes, a
clip in three slots of four, 20 playing (`session::bench`).
N7f: the top bar's Record length chip (Free or 1-16 bars, the page's Fixed Length; Prefs
`session-rec-bars`) and Record takes (`session-rec-takes`): a fixed-length slot recording ends
itself after its bars, or with Takes on keeps looping and lands each pass as a take (MIDI
`recordSlot` with `passes`, audio a take per pass with the newest comped). A slot with takes
shows the Takes panel under its properties (session/takes.rs, takes.js): a lane per take
(drag across one to comp it, `setSlotComp`, audio rendered equal-power as the page does;
click to comp from there to the end), the Comp row, Audition (the take launched as a clip of
its own, `launch_slot_as`), Consolidate comp (`consolidateComp`) and Comp to Arrangement
(`compToArrangement`). Launches are velocity-sensitive: a controller's note or pad launches at
the slot's velocity amount (`launch_gain`, Live's), MIDI notes and audio gain scaled as the
clip goes to the engine (`launch_slot_as`). The page passes no velocity (its launches are
mouse clicks), so this follows Live. `tests/n7f_session.rs` drives each.
Not yet: a recording slot's own glow, a slot's groove menu, clip colours (the format has none: a
slot takes its track's colour), a scene's tempo landing to the
sample (the UI applies it on the frame it reaches the launch), a queued launch requantised on a
seek, a session mixer under the grid (Live's; the page has none: its mixer, Q, covers the grid
as it covers the arrangement, and so does this one). Grid controllers and MIDI mapping: see N6.

## MIDI map, control surfaces and Link (N6, `src/midimap/`, `src/surfaces/`, `src/link/`)

**MIDI map mode** (`midi-map`, Ctrl+Alt+K as the page has it, or the transport bar's MIDI button)
lights every control a controller can move: track heads (volume, pan, sends, mute, solo, arm),
return tracks, the mixer's strips and crossfader, device knobs that automate, the transport
(play, stop, loop, punch, metronome) and the Session View's slots and scenes. Views mark their
controls with `midimap::mark` while the mode is on (nothing is drawn or kept otherwise); an
overlay above everything takes the click and picks the smallest mark under it without pressing
it (a screen reader's click on a marked control picks it too). Then a CC, a note or the pitch
bend learns it (`addMapping`; the device is kept). Delete takes the picked control's mappings
away (`unmapTarget`), Esc or the button leaves. The mapping table (a panel at the right) lists
each mapping with its current value, its range (Min, Max in %, `updateMapping`), its takeover
(pickup, value scaling, none) and encoder mode (absolute or one of the relative ones), and
removes it. Out of map mode a mapped message moves its control: continuous ones glide (20 ms)
and a gesture is one undo step (it ends half a second after the controller rests); buttons
press on a CC passing half way or on a note; a note flips a continuous control between its
ends. `rules.rs` holds the arithmetic (takeover, encoders, ranges, names) with tests.

**Control surfaces** (`control-surface`, `grid-controller`, `boxup/down/left/right`): a
Launchpad-class grid is found from its first message (or picked in the panel) and put in
programmer mode. Session mode plays the box of 8 × 8 slots and its scenes and lights them from
the slots' states; Note mode plays the selected instrument in key (Push's 4ths) or chromatic;
Drum mode four 4 × 4 blocks from note 36; Custom plays a Custom Layout. Custom Layouts are
kept in the song (`addSurfaceLayout`, `updateSurfaceLayout`, `removeSurfaceLayout`) and edited
in the Control Surface panel: new, new from the pads, rename, delete, and each pad's note
(typed, or ↑ ↓ with Shift an octave, Delete to empty). `grid.rs` is the pure port of grid.js and
launchpad.js.

**Link** (the desktop's clean-room Link in ripple-native): the transport bar's Link button shows
the peers; Settings' Sync has Ableton Link, its quantum, Start Stop Sync, Arrangement Sync,
Follow Only and Send MIDI clock (with its delay and the outputs). Settings are kept in the
prefs (`sync`, as the page's `ripple.sync`). The session's tempo is followed quietly and ends in
one `endFollow` step; Follow Only holds the song's own Play. In the browser there is no sync
side: the button is hidden and the commands say so.

`tests/surfaces.rs` drives each action on the null bridge's simulated controllers, outputs and
Link session (`link::SimSync`); `tests/surfaces_sim.rs` plays a controller through the desktop's
own MIDI input on the simulated interface (`NativeBridge::feed_midi`): a mapped knob moves its
fader, a Launchpad's pad launches its slot on the engine, and neither (nor a mapped note) is
written down as a note while a keyboard's note is. Not yet: Push 2/3 (User mode, encoders, the display, touch strip,
Repeat), Steps mode, RGB lights (the palette's nearest colours are used), the session box
outline on the Session View, Link Audio, the Tempo Follower, a clip's own scale in
Note mode, recording into an empty slot from a pad and a computer-key map mode (the page has
none).

## Recording (N6, `src/record/`)

Recording as the page's (app.js `record`/`endRecording`, takes.js, session.js, capture.js,
midi-input.js, autocap.js), every song change a ripple-song command:

- Record (the transport's red dot, R or F9) arms the selected track when nothing is armed (and
  Automation Arm is off), counts in when Count-in is on (`set_count_in`), punches in and out at
  the loop's popover range, and on stop lands each take: an audio pass is kept as a 32-bit float
  WAV (`setFile`, painted at once through `ClipPainter::add_recording`, sent with `add_media`)
  and placed as a clip (`addClip`); several loop passes become a take group (`addTakeGroup`,
  the track's `takeLanes` on, Ctrl+Alt+U toggles them). A take the engine missed is said in the
  status (`take_note`). One undo step per recording.
- An armed instrument track plays live notes (`arm_notes`) from the MIDI inputs (ripple-bridge
  `midi_in`: ripple-native's `MidiInputs`, class-compliant ports, polled every 3 s) or the
  computer keyboard (Ctrl+Shift+K; A..L white keys, W E T Y U O P black, Z/X octave, C/V
  velocity) and records them (`recordMidi`, CC lanes too; MIDI Arrangement Overdub merges,
  Record quantisation snaps).
- Capture MIDI (Ctrl+Shift+C) keeps what was played without recording: playing, as a clip
  (`recordMidi`) or, in Session, slots (`captureSlots`); stopped, the tempo detected and the
  loop set (`captureLoop`, `setTempo`).
- Capture Automation (Ctrl+Alt+A) writes the last passes of mixer and device moves
  (`setAutomation` per lane, one undo step); Automation Arm records them while recording.
- An empty slot on an armed track records into the slot (audio: `setSlot` with the cut take;
  MIDI: `recordSlot`), launched at the session quantisation and played from where it ended.
- Audio and MIDI setup lists the MIDI inputs and outputs (`midi_ports`).

`tests/record.rs` drives each action on the null engine; `tests/record_sim.rs` records on the
simulated interface (two takes in a row, a seek after recording, a MIDI take, a slot).
The tempo is locked while audio records (N7f, `record/tempolock.rs`, app.js
`song.tempoLocked`): with an armed audio track recording, or Session slots recording, a command
or an undo that would move the beats (`setTempo`, the tempo lane's edits, a scene's tempo) is
taken back and the status says why; a tempo from Link or MIDI clock in is held and lands once
recording stops. Recording MIDI alone the tempo may change. `tests/n7f.rs` drives it.

## Freeze, bounce and comping (N7b, `src/freeze/`, `src/arrange/takes.rs`)

- **Freeze** (`freeze`, Ctrl+Alt+Shift+F; again: Unfreeze): the track rendered offline at unity
  through ripple-bridge's `render_track` (with a tail rendered again while it rings, up to 32 s),
  kept with the song as a 48 kHz float WAV with its hits and the tempo it was made at
  (ripple-song `frozen::freeze_hits`, `frozen_warp`), one `setFrozen` step. A group freezes its
  bus. The head shows a ❄ tag (a click unfreezes); its clips, instrument and devices can't be
  edited: `Workspace::apply` takes such an edit back (`apply_guarded`: `frozen_sources` before
  and after) and the status says why. A track with Session clips freezes its
  slots too (N7d: each one that fits rendered looping, the second time round kept as
  `frozen.slots[scene]`); one with only Session clips freezes its slots alone.
- **Flatten** (`flatten`): frozen first, then `flattenTrack` (two steps, as the page).
- **Bounce Track in Place** (`bounce-in-place`), **Bounce to New Track** (`bounce-new`,
  Ctrl+B: the selected clips or the time selection), **Paste Bounced Audio** (`paste-bounced`,
  Ctrl+Alt+Shift+V: at the playhead, or as a new take of the selected take range's lane), as
  bounce.js: `layoutBounce`, `bounceToNewTrack`, `placeBounce`, `addBounceTake`.
- **Deactivate** (`deactivate`, Ctrl+Alt+0): the selected tracks switched off or on; a ⏻ tag on
  the head switches one on. Resting tracks (off, or in a group off or frozen) have muted names.
- **Take lanes** (Ctrl+Alt+U shows them): each take of the track's loop recordings in a lane
  under the track (`Rows::rebuild_with_takes`, view.js TAKE_H), drawn by the clip painter
  (`ClipPainter::paint_takes`: the take dim, the comp's parts bright). A head per take lane
  (a click selects the whole take); a drag on a take lane selects a range of it, a click the
  comp's stretch under it. Enter (`take-promote`) puts the range in the comp, Up and Down
  (`take-up`, `take-down`) let the take above or below play it, also on a comp segment
  selected in the main lane. Every change is ripple-song's `compRange`; the groups are
  `ripple_song::takes::take_groups_of`.

`tests/freeze.rs` drives each on the offline engine (`NativeBridge::manual_with`).
Not yet: auditioning a take and a "flatten comp" of its own (the page has neither in the
arrangement; Flatten renders a comped track to one recording).

## The transport bar, tempo and making MIDI parts (N7a)

The daily-driver blockers the N6 referee ranked first (`src/transport.rs`, `src/arrange/tempo.rs`,
`src/make.rs`, `src/audio_prefs.rs`; `tests/transport.rs`):

- **The transport bar** as the page's top bar: the logo opens Settings; the position as
  bars.beats.sixteenths (`3.2.1`, the meter's beats: eighths in 7/8) with the time beside it;
  the **tempo field** (drag up or down, a bpm every two points, Shift a hundredth; click to
  type, Enter keeps it, Escape lets it go, Up and Down step it by 1, Shift 0.1); **Tap**
  (tap tempo: the average of the last taps, a two-second pause starts again); the **time
  signature** in force at the playhead (click to type `7/8`; it changes from the bar where that
  signature starts; emptied after bar 1 it goes); Browser, Session and Mixer (lit while they
  show); Open, Save, Export and Help as the page's icons; the **CPU meter** (cpumeter.js: the
  share of each block's time the engine takes, amber past half, red past 85%); Ctrl+K. The
  song's title is cut short where the bar has no room. Each edit is `setTempo` or `setTimeSig`,
  one undo step (a drag at its let-go).
- **The tempo lane** (Alt+T, or the Tempo button in the heads' corner) under the ruler, as
  app.js and timeline.js drawTempo: the tempo curve (steps, ramps as slopes, straight in beats),
  each change's bpm, the time signatures on its foot row. A press on a change selects it and a
  drag moves it (its tempo up and down, Shift finer; along the grid, between its neighbours); a
  click elsewhere moves the playhead; a double-click on a change ramps it to the next (or steps
  again), on the foot row types a time signature for that bar, elsewhere adds a change there.
  With a change selected: Up/Down its tempo (Shift 0.1), Left/Right a beat, Delete, Alt+R ramp;
  Alt+Shift+T adds a change at the playhead and "Time signature from the playhead's bar…" types
  one. Commands: `addTempoPoint`, `moveTempoPoint`, `removeTempoPoint`, `setTempoRamp`,
  `setTimeSig`, `removeTimeSig`.
- **MIDI parts by hand** (app.js newMidiClip, tracks-ui.js insert): Ctrl+Shift+M a one-bar MIDI
  clip at the playhead on the selected track (made an instrument track with the synth if it
  wasn't), selected and opened in the piano roll; a double-click on an empty spot of an
  instrument lane makes one there; Insert audio track (Ctrl+T) and MIDI track (Ctrl+Shift+T,
  the synth) after the selected track and a group's tracks (a folded group takes nothing in);
  the instrument/audio toggle (Ctrl+Alt+I); Sampler and Drum Rack on the selected track.
- **Remembered between launches** in `native-ui.json` under the WebView2 app's keys: the audio
  device and buffer (`device`, `buffer`), the MIDI inputs switched off (`midiOff`: Audio and
  MIDI setup now has a switch per input), and where projects were saved last (`projectsAt`:
  Open and Save start there); the browser's places were already kept. At start the device
  comes from `--device`, else native-ui.json, else the WebView2 app's `settings.json` (the
  driver chosen there), else the default; a remembered device that doesn't open gives way to
  the default driver, and the status line says so.
- Drum Rack pads are as tall as the panel lets four rows be (never clipped) and wide enough for
  a name on two lines ("Tom High"); the Plug-ins card's slots take a second column when the
  panel is short.

## Keeping work safe and arranging (N7a, `src/safety/`, `src/arrange/arranging.rs`, `src/import.rs`)

- **Plug-in sandboxes** (Settings, Plug-ins): Sandboxes on (the default) runs every VST3 in a
  process of its own (`--plughost`): one that crashes is bypassed and the song plays on; off,
  all run in the app. "Stable ones in the app" runs the plug-ins marked Stable on their card in
  the app and the rest sandboxed (ripple-bridge `set_plugin_sandbox`, `set_stable_plugins`;
  the song's plug-ins are loaded again where the setting moves them, their states kept first).
  A crashed plug-in's card shows **Restart** (`reload_plugins` for that slot). "Isolate
  patches" runs each Pd patch in a process of its own (`--pdhost`, `set_patch_isolation`).
  Commands: `plugin-sandbox`, `plugin-stable-in-app`, `pd-isolate`; kept in the prefs.
- **Isolation self-test** (N7f, `src/selftest.rs`): `ripple-workspace-native --selftest-isolation
  <plug-in folder> [--out report.json]` plays the plug-in found there through a sandbox (this exe
  with `--plughost`) and the engine's gain patch isolated (this exe with `--pdhost`), headless,
  each within 30 s, and fails unless both sound as in the app. CI's Windows Native UI job runs it
  with `ripple-testplug` under a `timeout`.
- **Autosave** (`safety/store.rs`): the song is kept every 30 s (Settings: 10 s to 5 min) after
  a change not saved yet, by a writer thread (the UI thread only hands it the text; recordings
  are written once). Layout: `<settings>/Autosave/<session>/` with `lock` (held while the app
  runs), `record.json` (`title`, `source`, `crashed`, `savedAt`) and the song as a project
  (`Song.ripple`, `Media/`). Saving the song, or Don't save, takes the copy away.
- **Recovery**: at the next start a copy whose session is gone (its lock free: closed by a crash
  or killed) is opened at once when the app starts empty, unsaved and belonging to its project,
  or offered (Recover, Discard, Later) when a song was opened. The web app keeps its autosave in
  WebView2's IndexedDB, which the native app can't read, so each app recovers its own.
- **Panics**: the window's frame runs inside `safety::catch`; a panic writes the song as a
  recovery copy on the UI thread (`crashed: true`), says so and closes. A panic hook keeps
  `crash-<ms>.txt` (the message and a backtrace) beside the autosaves.
- **Versions** (`safety/versions.rs`, commands `save-version`, `versions`): the desktop page's
  format, so both apps list each other's: `<song folder>/Versions/<YYYY-MM-DD HH-MM-SS> <name>
  <tag>.version.json` and each recording once as `<media>.media`. The Versions window saves,
  lists, restores (`restoreVersion`, one undo step) and deletes (asked first). Times are UTC.
- **Arranging**: tracks move with Ctrl+Alt+Up/Down and by dragging their heads (`moveTracks`,
  the focus moves with them); a return track's head menu deletes it (`remove-return`); the five
  time operations over the time selection: Insert Time (Ctrl+I with a range), Delete Time
  (Ctrl+Shift+Delete), Duplicate Time (Ctrl+Shift+D), Cut Time and Paste Time (Ctrl+Shift+X/V);
  Crop (Ctrl+Shift+J, also on the clip menu: audio becomes a new take of just what shows, MIDI
  keeps its notes inside); Crossfade (Ctrl+Alt+F, on the clip menu: 10 ms where selected audio
  clips meet).
- **Add audio** (Ctrl+I without a range; drops): WAV at any rate and depth, AIFF/AIFF-C, FLAC
  (`claxon`), MP3 (`nanomp3`), Ogg Vorbis (`lewton`, N7c) and (N7d) Ogg Opus, WebM (Opus,
  Vorbis), M4A/MP4 (AAC with `rusty_aac`, Opus with `opus-pure`) and ADTS AAC are converted to
  the project's 48 kHz 32-bit float WAV on the way in and kept in the song (Media/ when saved);
  the browser and the Drum Rack read them too. The decoders are ripple-bridge's `decode`.
- **Opening a song whose audio isn't WAV** (N7d, `import::convert_song`): the page keeps
  imports as they came and Flowstate's voice memos are WebM/Opus or MP4/AAC, so as a song opens
  each such file becomes the project's WAV under the same media id (no song field changes; not
  an undo step; the song isn't marked changed). Opened from a project folder, the WAV is kept in
  `Media/<id>.wav` at once and used again next time; the next save points the song file at it.
  The status line says what was converted, and names any recording that can't be read and why.

`tests/arranging.rs` and `tests/safety.rs` drive each one (the recovery test autosaves, drops
the session as a kill would, and starts again). Long imports get auto-warp markers
(`arrange/arranging.rs`). Not yet: the Add audio dialog off Windows (a status says to drop the files). (Pd patches
play on the desktop since N7c: the bridge sends them as the page does.)

## Stems, Convert to MIDI, shortcuts and lessons (N7c, `src/tools/`, `src/settings/keys.rs`, `src/help/lessons.rs`)

- **Separate to Stems** (an audio clip's menu, Ctrl+K): the page's dialog (vocals, drums, bass,
  other; Merge to Single Track; Fast or Best, both remembered as the page keeps them), a progress
  box with Cancel, then the stems as new tracks below the original, which is muted (or, for
  **Separate Stems for Time Selection**, its part silenced): one undo step (`separateStems`).
  The desktop runs Demucs through `ripple-plugin-stems` (`Jobs`: ONNX Runtime, the model
  downloaded once, as the desktop app's Stems); the stems are written to the song folder's
  `Stems/`. The browser build says it needs the desktop app.
- **Convert Harmony / Melody / Drums to New MIDI Track**: Basic Pitch for harmony (its ONNX model
  run through ORT, `ripple-plugin-stems::basicpitch`, a port of basicpitch.js), the page's pitch
  tracker for melody and its onset finder for drums (`tomidi`, ports of tomidi.js whose tests
  match the page's numbers). The new MIDI track plays Keys, Lead or the Ripple Kit on a Drum
  Rack (`convertToMidi` and `applyPreset` in one undo step).
- **Keyboard shortcuts** (`keys`, Settings → Shortcuts): every command with its keys, grouped as
  the shortcut sheet, a search and Find by key, Changed only; add a key (pressed), take one off,
  reset one or all; a key already on a command of the same place asks Give it to this command
  only / Keep both / Cancel. Kept as the page keeps them (`ripple-lite:keys`, only what differs
  from the defaults), read at start and used by the Workspace's own key handling; Export… and
  Import… use the page's `ripple-keys/1` file.
- **Lessons** (Help → Lessons, `lessons`, `lesson-<id>`): the page's six lessons, their words
  from `docs/manual/lessons/*.md`. A lesson opens its template (asking first when the song has
  unsaved changes) and shows a card at the top right with a ring round the place the step is
  about (the views name their places only while a lesson runs, `lessons::spot`); it watches the
  song and the window and moves on when the step is done (a tick first). Skip, Show me (the
  step's command, or its own action), End; the lessons finished are kept (`ripple-lite:lessons`)
  and marked in the tab; Next lesson at the end. Help's search finds the lessons' words.

`tests/tools.rs`, `tests/keys.rs` and `tests/lessons.rs` drive each one (the stems and Basic
Pitch on the page's stand-in networks). The Ripple Kit button on an empty Drum Rack's card came
in N7f. Not yet: the stems and conversions in the browser build,
the real Demucs and Basic Pitch run in CI (they need the ONNX Runtime library).

## MIDI files, the Bin, track toggles and the bar's fold (N7d, `src/midifile/`, `src/recbin.rs`, `src/trackfx.rs`, `src/brand.rs`)

- **MIDI files.** `src/midifile/smf.rs` is smf.js in Rust (read: type 0/1, running status,
  SMPTE, RMID, cp1252 names; write: PPQ 960, tempo and meter map, controllers). `import-midi`
  asks for a file (Windows dialog) or takes a `.mid` dropped on a track: one undo step of
  `importMidi` plus a synth on lanes without an instrument. `export-midi-clip`, `-track` and
  `-song` write to the exports folder (not on the web build). `tests/n7d_smf.rs` checks the
  bytes against `tests/fixtures/smf_oracle.json`, generated from smf.js by `smf_oracle.mjs`.
  Ctrl+Alt+Shift+M stays the mixer window's key (the list has it twice); the song's MIDI export
  runs from the palette.
- **The Bin** (`show-bin`, pref `bin`): lite.js binOf, recordings Flowstate handed over that are
  not on the timeline; shown when the song came from Flowstate or there is something in it, unless
  hidden. A row drags onto a track (`moveClip`, one undo step).
- **Track toggles and returns.** `eq` and `comp` (`setTrackPart`), `add-return`,
  `add-return-delay` (at most 8), the arrangement's "+ Return track" row, `master` (Ctrl+M) selects
  the master track.
- **The bar folds** like layout.js: controls give way in `transport::GIVE_WAY` order (the logo
  becomes the mark first) into the "More controls" (⋯) menu; the title, the views, the files,
  Help and Commands never fold. The Ripple logo opens Settings. `tests/n7d.rs` checks 1536 px
  (1080p at 125 %) and widths 1280 to 1920.

## MPE input, MIDI clock in, panels in windows of their own (N7e, `src/record/mpe.rs`, `src/link/clockin.rs`, `src/windows.rs`)

- **MPE input** (`mpe-input`, kept on this computer as Prefs `mpe`, the page's
  `ripple-lite:mpe`): the desktop's MIDI inputs play each member channel's bend, slide (CC 74)
  and pressure as that note's own (ripple-native `mpe.rs`, through `EngineBridge::set_mpe`; a
  controller that sends its MPE Configuration Message is MPE anyway, `EngineBridge::mpe`).
  Recording writes each note's own expression into it (mpe.js attachExpression and thin:
  `recordMidi` and `recordSlot` notes with `x`); a note keeps its channel plus one from
  note-on to note-off, so two fingers on one pitch are two notes with their own bends. Audio
  and MIDI setup says whether MPE is on.
- **MIDI clock in** (`midi-clock-in`): midiclock.js in Rust. The clock coming in on the desktop's
  MIDI inputs (`EngineBridge::take_midi_clock`, each message stamped where it was played with
  the beat the engine was heard on then) sets the tempo quietly (one `endFollow` step when
  following ends, as Link's), Start, Continue and Stop run the transport, the Song Position
  Pointer moves the stopped playhead, and the phase lock nudges the transport onto the clock's
  beat (`EngineBridge::nudge_phase`, the engine's NudgePhase) when the error is over the
  deadband it measures from the noise. Not kept between launches, as the page's.
- **Windows of their own** (`window-devices` Ctrl+Alt+Shift+D, `window-browser`
  Ctrl+Alt+Shift+B; the mixer's `window-mixer` is `mixer/mod.rs`'s): the panel moves into a
  second native window (egui's immediate viewport; inside the main window in the browser and the
  tests) with a "Back into the main window" button, its keys working there too; closing it
  brings the panel back. Shift+Tab and Ctrl+Alt+B bring the window to the front while it is out.
  Where each window was is kept (Prefs `windows`). Not yet: dragging from the browser's window
  onto the main window's tracks (drags don't cross windows; Load and the row's menu do).

`tests/n7e.rs` drives each: MPE recorded from a simulated Seaboard on the simulated interface,
clock from a simulated drum machine (tempo, Start, Stop), each window opened and brought back.

## Run, test, bench

```sh
cd engine/crates/ripple-ui
cargo run --release --bin ripple-workspace-native -- [song.ripple | song folder]
cargo test                                         # egui_kittest on the AccessKit tree (tests/engine.rs: the demo on the simulated interface)
cargo test --release --test frame_bench -- --nocapture   # the CI gate (llvmpipe on Linux)
cargo run --example screenshot -- shots            # PNGs of the demo and the 500-track song
cargo run --example clip_shots -- shots            # the clip painters' board at three zooms
../../target/release/ripple-workspace-native --bench --out bench.json   # in a window, vsync off
scripts/build-native-web.sh   # then serve the repo root and open app/web/native/
```

Every control has an AccessKit name; the kittest harness fails a frame where one doesn't.
The crate is its own cargo workspace (sharing `engine/target`), so the engine's jobs never
build the UI toolkit; CI's `native-ui` and `native-ui-windows` jobs build and test it.
