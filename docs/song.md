# The song in Rust: `ripple-song`

The song model, its commands and undo, moving out of the page into Rust (M27, the design doc's
"Song format changes" and step (2) of the agreed plan). One implementation of the ripple/2
format that Workspace, Flowstate (as WebAssembly) and Livestage can all use, instead of copies
of `core/model.js` in each repo.

- `engine/crates/ripple-song`: the format, the commands, exact undo. No I/O, no dependencies
  (its own small JSON, written exactly as `JSON.stringify` writes it).
- `engine/crates/ripple-song-wasm`: the same as a WebAssembly module of its own
  (`app/web/ripple_song.wasm`, built by `scripts/build-web.sh`), apart from the audio engine's.
- `core/song-wasm.js`: loads that module and wraps it (`loadSong`).
- Tests: `cargo test -p ripple-song` (round trips, exact undo, the speed gate) and
  `core/tests/song-rs.test.js` (Rust against the JS it stands in for).

**Phase 1 (M27)** built and tested it beside the JS. **Phase 2 (M28) switched the page onto
it:** the page's song is Rust's (steps 1-3 below, and step 5 for clips); what is left is listed
under "Phase 2: what is left".

## What it reads and writes

A `Song` is one room of the ripple/2 format (one `.ripple` file): the room, its items, links,
comments and files, as `core/bundle.js` packs them.

- `Song::open(text, now, seed)` reads a file as `Song.open` does today: `bundle.js unpack`
  (ripple/2, briktion/2 and briktion/1), `tidy.js tidyBundle`, `model.js mend` (format 1 brought
  up to date), then Workspace's MIDI clips normalised once (`lite.js` normMidi: every MIDI edit
  then only normalises the clip it changes). Files that aren't songs are refused with the same
  words ("This isn't a Ripple room file.").
- `Song::save(saved)` writes `{ format: "ripple/2", saved, room, items, links, comments, files }`
  as `pack` does, byte for byte.
- `Song::snapshot()` is `{ room, items, links, comments }` as JSON.

### Keep what you don't understand

Every field is carried through load, edit and save, at every level, including fields no app
knows yet. Where a JS normaliser rebuilds an object from the fields it knows, the Rust one does
the same and then appends the fields it doesn't know (in their order), so the known fields come
out exactly as the JS writes them. Today's JS loses some (`core/tests/song-rs.test.js` names
them on every run):

| Where | Today's JS | Rust |
|---|---|---|
| Top-level fields of the file (beside `room`, `items`...) | dropped by `bundle.js unpack` | kept, written after `files` |
| A ruler's other fields | dropped by `model.js normRuler` (open, and `updateRoom`) | kept |
| An anchor's other fields, **including `level`** (which `setAnchor` writes) | dropped by `model.js mend` on every open | kept |
| A MIDI clip's, a note's, a scale's other fields | dropped by `lite.js normMidi` on any MIDI edit (it rebuilds every clip), and when read | kept |
| A warp's other fields | dropped by `lite.js warpOf` on any warp edit | kept |
| Everything else (room, items, takes, versions, links, comments, markers, tags, layers, finished, tracks, files) | kept | kept |

The `level` loss is a bug in Flowstate's `mend` (a box hung level loses that setting when the
song is reopened); the fix belongs in the DAW repo.

### Namespaces for app-only data

New data that only one app uses goes under `apps.<app>` on the room or an item, where `<app>` is
`flowstate`, `workspace` or `livestage`; other apps carry it through untouched and never write
into another's. Fields that already exist (Workspace's `room.tracks`, `room.tempo`, `room.midi`,
`item.warp`...) stay where they are: a saved field is never renamed.

```json
{ "cmd": "setApp", "app": "workspace", "target": "room", "key": "view", "value": { "zoom": 2 } }
{ "cmd": "unsetApp", "app": "flowstate", "target": { "item": "i-1" }, "key": "mood" }
```

Workspace's own (`apps.workspace`):

- `returnsHidden: true`: the return tracks hidden from the arrangement, the mixer and the Session
  View (they still play). Set by `setReturnsHidden {hidden}` (`src/cmd/view.rs`, one undo step,
  answers the new state; shown again, the key goes); read by `cmd::view::returns_hidden(room)` and
  `core/lite.js returnsHidden(room)`.

## Commands

`Song::apply(&Value)` (or `apply_json`, or `song.apply({...})` in JS) runs one command as one undo
step and returns what the JS function returns, as JSON. A command that fails changes nothing.
Every command may also carry `now` (ms; otherwise the song's clock) and `label` (the undo step's
name).

From `core/model.js` (one room; arguments named as the JS takes them):

`updateRoom {changes, unset?}` · `addTag {name, color?}` · `removeTag {tag}` ·
`makeItem {fields}` · `updateItem {id, changes, unset?}` · `removeItem {id, places?}` ·
`addTake {item, media, mime, seconds, name}` · `chooseTake {item, take}` ·
`removeTake {item, take}` · `setVersionText {item, version, text}` · `addVersion {item, text?}` ·
`chooseVersion {item, version}` · `removeVersion {item, version}` · `setAnchor {item, anchor}` ·
`shiftAfter {from, by, anchors?, markers?, recordings?}` · `snapToSections {ids?, reach?}` ·
`link {from, to, kind?}` · `grow {from, fields}` · `addMarker {t, name}` ·
`updateMarker {id, changes}` · `removeMarker {id}` · `addLayer {name?}` ·
`setActiveLayer {layer}` · `renameLayer {layer, name}` · `removeLayer {layer}` ·
`addComment {target, at?, text, by?, x?, y?}` · `updateComment {id, changes}` ·
`removeComment {id}`

(`unset` lists fields to delete: JSON has no `undefined`.)

From `core/lite.js` (Workspace's clips):

`addClip {lane, at, media, mime, seconds, takeName, text, warp?}` (song.js Add audio: never onto
a group track) · `moveClip {id, at?, lane?}` · `trimClip {id, start, end}` ·
`fadeClip {id, fadeIn, fadeOut}` · `setWarp {id, changes}` · `removeClip {id}` ·
`addMidiClip {lane, at, len?, name?, notes?, offset?}` (no `len`: a bar) · `updateMidi {id, changes}`

Track families (`src/cmd/<family>.rs`, M29): `setTrackDelay {lane, ms}` (Track Delay: the
track's `trackDelay`, ms within ±1000, later or earlier; not stored at 0; only that field of the
track's entry is touched; checked against lite.js setTrack in `core/tests/trackdelay-rs.test.js`).

From `core/lite.js` (Workspace's tracks, M29: `ripple-song/src/tracks.rs`):

`setTrack {lane, changes}` (the mixer and routing fields only: name, color, gain, pan, mute, solo,
active, sends, sendsPre, folded, output, extOut, input, midiFrom, midiTo, xfade, monitor,
takeLanes; any other field is refused and still goes through lite.js's setTrack) ·
`insertTrack {lane?, midi?, name?, group?}` · `insertTracks {lane, count}` ·
`deleteTracks {lanes}` · `moveTracks {lanes, to}` · `groupTracks {lanes, name?}` · `ungroup {lane}`

A track command that renumbers lanes answers `{ value, relanes }`: what the JS function returns,
and the renumberings it made (`[{ n, map }]`, as lite.js noteRelane), which the page hands to
relaneNow (song.js `trackAnswer`). A saved track is written as setTrack writes it: `lane`, the
normalised mixer fields that differ from a new track's, in setTrack's order; the fields Rust
doesn't normalise yet (devices, instruments, automation...) as saved; fields no app knows kept
after them. Renumbering keeps the MIDI mappings and Session slots as saved (lite.js rewrote them
normalised). It writes only what changes, field by field, in place: each track's `lane` (and
routes that name a moved lane), the name and colour keepLooks writes down, each MIDI clip's
`lane`; so Insert or Group in a 500-track song logs about 1,200 ops of a number or a short string
each (90 kB of JSON), not every track and clip again (M29 referee: 750 ops of whole tracks,
310 kB, about 17 ms in the wasm and on the page). Where the tracks change order (a move, a
deletion) the list is rebuilt as before. Where Rust and lite.js write a track differently: a track whose devices come back to
a new track's (a sidechain let go) keeps them in Rust (it doesn't know the devices' defaults yet:
the devices family's); lite.js leaves them out. The song reads the same either way
(`core/tests/lanes.test.js` compares those songs as tracksOf reads them, the rest byte for byte).

Returns, the master, Freeze and Flatten (M30 songreturns: `src/cmd/returns.rs`,
`src/cmd/freeze.rs`; differential test `core/tests/song-returns.test.js`, random sequences of all
of them with undo and redo, byte-identical to lite.js; `SONG_RS_RUNS=15` ran 135 sequences of 150
steps clean):

- `setReturn {index, changes}`: a return's mixer fields (name, color, gain, pan, mute, solo,
  sends, sendsPre, xfade, extOut, trackDelay, automation; anything else is refused: its devices
  are the device commands'). Every return is written again from its normal form, as lite.js
  writeReturns does (the device commands' `returns`/`ret_of`/`write_returns`, one writer), field
  by field. Fields of a saved return that no app here knows are kept (lite.js drops them).
- `addReturn {kind?}` (`'reverb'`, `'delay'`; returns its index, or null at eight) ·
  `removeReturn {index}`: the tracks' and later returns' sends to it go and those to later
  returns move up a letter, with their send automation; a track's Audio From it is let go and
  from a later return moves up (new in M30, in lite.js too); its envelope slots go and later
  returns' move up a lane. The tracks are written through tracks.rs setTrack.
- `setMaster {changes}`: gain, crossfader, automation (its devices: the device commands);
  every other field of the master kept, its devices list written again when it has one.
- `setAutomation` and `setTrackDelay` take a return's lane and the master's (Track Delay on a
  return is new in M30: `trackDelay` on its entry in `room.returns`, not stored at 0, shown in
  the return's mixer strip, played by the engine and by renders).
- `setFrozen {lane, frozen, members?}` (frozenOf: recording, warp, hits, slots; a group's tracks
  in `members` frozen with it for their sends; null unfreezes) · `flattenTrack {lane, seconds?}`
  (its clips to the bin or away, its frozen slots its slots, the recording its clip, its
  instrument, MIDI effects, devices and plug-ins dropped; a frozen group's tracks deleted
  through tracks.rs deleteTracks, answering `{value, relanes}`). `bypass: true` (Bounce in
  Place, M30 integration) keeps its audio effects, switched off, with their plug-in slots, as
  bounce.js bypassedChain picked them (not the instrument, MIDI effects, MIDI Effect Racks or a
  VST3 instrument). Where it differs from lite.js on purpose: the MIDI effects' own old fields
  (`midiArp`...) go with the instrument (lite.js left them saved, and they came back switched on
  when the track was given an instrument again). Frozen slot keys are lite.js
  frozenSlotKey's hash, to the bit.

The page calls `song.setReturn`, `setMaster`, `addReturn`, `removeReturn`, `setFrozen`,
`flattenTrack` (and `song.rust` inside Bounce in Place's change: `setFrozen`, `flattenTrack
{bypass}`, `layoutBounce`); `song.setTrack` sends a
return's or the master's mixer fields to these too. A MIDI controller's glide on the master's
fader or the crossfader is `setMaster` in a live step (M31, below).

### Lanes, groups and routing: one place (`lite.rs` `Lanes`)

Every lane, group and routing rule lives in `ripple-song/src/lite.rs` (`Lanes`, `Route`): the
routing fix (`fix`: a track sending into what isn't a group or round in a loop goes to the
master; sidechains, Audio From and MIDI From/To from itself or a missing track let go; a loop
the engine would refuse broken by putting each back in turn), `loops`, `reach`/`fits` (the route
menus), `groups_of`, `hidden`, `with_members`, `group_members`, `frozen_group_above`,
`group_above`, `clip_lane`, `track_count`. The commands ask them of the saved tracks
(`Lanes::of_song`); the page's views of the tracks they show, through `core/lanes.js` and
`ripple_song.wasm`'s `lanes_*` exports: lite.js hands the tracks over as a table of i32
(`routeTable`, kept per tracks list, loaded once while the same tracks are asked about) and
tracksOf's routing fix, routesLoop, routeReach, groupsOf, hiddenLanes, withMembers,
groupMembers, frozenGroupAbove and clipLane answer from Rust. `core/song-lib.js` loads the module
once for the page, its workers and Node. The JavaScript they replaced is kept only as the oracle
of the differential tests (`core/tests/lanes-oracle.js`).

Clip and time edits (M29, `src/cmd/clips.rs` and `src/cmd/time.rs`, from `core/lite.js` and
`core/arrange.js`; differential test `core/tests/song-clips.test.js`):

`copyClip {id, at?, lane?}` · `splitClip {id, t}` (returns the right part) ·
`resizeClip {id, edge: "start" | "end", t}` · `setCrossfade {id, seconds}` ·
`addWarpMarker {id, s, b?}` (returns its index; `b`: moved there at once) ·
`moveWarpMarker {id, i, b}` · `removeWarpMarker {id, i}` ·
`setClipEnvelope {id, key, points}` (null: removed) · `setClipEnvLoop {id, beats}` ·
`cropMidi {id}` · `cropAudio {id, media, mime?, seconds}` · `reverseAudio {id, media, mime?, seconds}` ·
`consolidateMidi {ids, a, b}` · `placeConsolidated {ids, lane, at, media, mime?, seconds, name?}` ·
`addTakeGroup {lane, at, takes, text?, bpm?}` · `compRange {group, take, from, to}` ·
`editTime {kind: "insert" | "delete" | "duplicate", a, b}` (returns the clips made) ·
`cutTime {a, b}` (returns what was cut) · `pasteTime {at, snap}` (`snap`: what cutTime returned).

Where a clip may land on a group track, `lite.rs` says where it goes (`clip_lane`, `is_group`).
Differences from the JS on purpose: `cropMidi` normalises the clip it crops (the JS left that
to the clip's next edit), and unknown fields on a clip, its notes and its warp are kept.

From `core/lite.js` (M29: the song's time, Session View and automation; `ripple-song/src/time.rs`,
`session.rs`, `automation.rs`; differential tests in `core/tests/song-rs-time.test.js`):

- Tempo and time signatures (`tempo.rs`'s map; a change that moves the beats keeps warped
  recordings, MIDI clips, lyrics on the time scale, sections, the tracks' automation and the
  loop on their bars, as lite.js keepBeats): `setTempo {changes}` · `addTempoPoint {b, bpm, ramp?}`
  · `moveTempoPoint {i, b?, bpm?}` · `removeTempoPoint {i}` · `setTempoRamp {i, ramp}` ·
  `setTimeSig {bar, beats, unit?}` · `removeTimeSig {bar}`. Ramps go through `fdlibm.rs`
  (`Math.log1p`/`Math.expm1` as JavaScript engines compute them), so beats land on the page's
  numbers to the last bit.
- Sections (Live's locators) and the loop brace: `addSection {t, name?}` ·
  `moveSection {id, t}` · `renameSection {id, name}` (empty: removed) · `setLoop {changes}`
  (`start`, `end`, `on`, `punchIn`, `punchOut`; both ends on the beat grid).
- Session View: `addScene {index?, name?}` · `renameScene {id, name}` · `deleteScene {id}` ·
  `duplicateScene {id}` · `setSceneTempo {id, changes: {bpm?, beats?, unit?}}` (null takes one
  off) · `setSceneFollow {id, changes}` · `setSessionQuant {quant}` ·
  `setSlot {lane, scene, slot}` · `newSlot {lane, scene, kind: "midi" | "env"}` (a bar long) ·
  `clearSlot {lane, scene}` · `copySlot {from, to, move?}` · `moveSlot {from, to}` ·
  `updateSlot {lane, scene, changes}` (notes, name, loop, gain, cc, groove, envelopes, envLoop,
  seq, launch, follow) · `setSlotComp {lane, scene, changes: {comp, media?, seconds?, notes?}}` ·
  `consolidateComp {lane, scene}`. Each writes the session made valid (lite.js sessionOf), by
  the fewest edits (only the slot or scene that changed is put).
- Automation: `setAutomation {lane, key, points}` on a track (no points: none), points made valid
  in the parameter's range (`autoparams.rs`, generated from lite.js by
  `node scripts/gen-song-params.mjs`; a test fails when it is out of date). Only the track's
  `automation` is written, in place: a track saved in setTrack's normal form (any the page has
  written) comes out byte for byte as lite.js writes it; one saved otherwise keeps its other
  fields as saved (the same track to tracksOf; tested). A return's (`RETURN_LANE + r`) and the
  master's (`MASTER_LANE`) are written as setReturn and setMaster write them (M30, below).

Placing what the page made elsewhere (M30 songimport, `src/cmd/place.rs` and `src/cmd/steps.rs`;
the page renders, separates, transcribes and parses, Rust decides where it all lands; differential
test `core/tests/song-place.test.js`, the JS kept there as its oracle):

- `separateStems {rows, range?, parts: [{id, stems: [{media, mime?, seconds}]}]}` (Separate to
  Stems, convert.js): from the bottom track up, `rows.length` new tracks below each clip's track
  ("<track> <row>"), a stem's clip on each playing the part the original plays (stemrange.js's
  rules: its place, trim, fades, warp markers and envelopes moved onto the part's recording); the
  original track muted, or with `range` ({start, end}) only its part split off and silenced.
  Returns `{ value: [stem ids], relanes }`.
- `bounceToNewTrack {sources: [{lane, media, mime?, seconds, rendered?, start, segments: [{at,
  end, name}]}]}` (bounce.js): a new track below each source (below a group's tracks) with its
  name "(Bounce)", colour, fader, pan, sends, routing and their automation, the bounce's clips
  warped to the tempo map (`spanWarp`), the source switched off. `{ value: [lanes], relanes }`.
- `placeBounce {lane, media, mime?, seconds, rendered?, start, segments, shift?}` (Paste Bounced
  Audio onto a track) · `addBounceTake {group, media, mime?, seconds}` (onto a take lane: a take on
  each of its segments) · `layoutBounce {id, from, seconds, segments}` (Bounce in Place: the clip
  the flatten made cut to the layout, after `setFrozen` and `flattenTrack {bypass}`). Pasting
  onto an empty MIDI track first makes it an audio track (`setTrackInstrument {instrument:
  null}`), one step.
- `importMidi {lane, tempo?, parts: [{name, first, last, notes, cc}]}` (a MIDI file, smf.js read
  it): its tempo map and meters (`setTempo`), each part on the next free track from `lane` (no
  clips, not a group) named after it, a clip over its bars (smf.js partClip) with its controllers.
  `{ value: {placed, lanes}, relanes: [] }`; the page gives each lane the synth if it has no
  instrument (`setTrackInstrument`, presets.js `synthCommands`), in the same step
  (`song.commandThen`: a command, then those made from its answer).
- `convertToMidi {id, kind, notes}` (Convert Harmony / Melody / Drums): notes heard at seconds of
  the clip's recording, put on the song's beats through its warp and the tempo map (noteInClip),
  in a MIDI clip over the same span on a new track below ("<clip> <kind>"). `{ value: clip,
  relanes }`; the page loads the kind's instrument preset in the same step (`applyPreset`,
  through `song.commandThen`).
- `stepPress {lane, open?, t, pitch, step, v}` (Push's step sequencer: the clip open in the piano
  roll if it is that track's, else the one under the playhead `t`, else a new one-bar "Steps"
  clip; surface-steps.js pressStep, steps.js applySeq) · `quantizeNotes {id | lane + scene, grid?,
  amount?, start?, end?}` (Push's Quantize with the piano roll's settings; null when already on
  the grid). Push's Duplicate is `copyClip`, `copySlot` and `duplicateScene`.

Queries (`Song::read({ ask, ... })`, `song.ask(q)` on the page; no undo step, nothing changed):
`stemParts {ids, range?: {start, end, lanes?}}` (the parts a separation takes: {id, lane, media,
name, at, end, from, to}, frames of the recording) · `warpDrag {id, s? | i?}` (a warp-marker drag
starting: the item with a new marker on the recording's second `s` or marker `i`, its index, beat
and the beats it may move between) · `warpMove {item, i, b}` (the item as letting go at beat `b`
makes it: the drag's preview, without running lite.js on a scratch copy).

Where it differs from the JS: insertTracks writes the saved tracks only where an entry is on a
new lane (it rewrote the whole list for each new track).

The groove pool (M29, `src/cmd/groove.rs`; the arithmetic in `src/groove.rs`; the page reads it
through `core/groove.js`):

`setGroovePool {amount?, groove?, changes?}` (Global Amount 0..1.3; a groove's `base` (beats:
1, 1/2, 1/3, 1/4, 1/6, 1/8), `quantize`, `timing`, `random` 0..1, `velocity` -1..1) ·
`addGroove {name, len, hits: [[beat, velocity]], base?, ...}` · `importGroove {text, name?}` ·
`extractGroove {id, hits?, levels?}` (a MIDI clip's notes, or an audio clip's transients: seconds
of its recording and their levels 0..1) · `renameGroove {groove, name}` ·
`removeGroove {groove}` (its clips and slots play straight) · `setClipGroove {id, groove}` (a
MIDI or audio clip; `''` none) · `commitGroove {id, hits?}` (MIDI: the notes move; audio: warp
markers at the transients).

Recording and capture (M30 songrec, `src/cmd/rec.rs`; the JavaScript it replaced is the oracle of
`core/tests/song-rs-rec.test.js`, kept in `core/tests/rec-oracle.js`). The page keeps what
belongs to the live input (the note events as played, loop passes, punch, MPE expression:
`capture.js`; Capture's tempo found from the playing; which tracks are armed); what becomes of
them in the song is Rust's, one undo step a take, a pass or a capture:

`recordMidi {lanes, from, to, notes, grid?, merge?, name?, cc?}` (Record MIDI, loop record
MIDI and Capture MIDI while playing: notes in song seconds into a clip per instrument track, or,
with `merge` (overdub, loop passes), into the clip under them, which grows; answers each lane's
clip) · `captureLoop {lanes, at, bars, notes, bpm?}` (Capture while stopped: the tempo found,
the clips from the bar the playhead is in, a loop over them) · `captureSlots {lanes, notes,
beats | at, to, grid, from?}` (Capture in Session View: into each lane's first empty slot from
scene `from`, a new scene when there is none) · `recordSlot {lane, scene, at, end, rate, notes,
name?, passes?, pass?, take?}` (a MIDI Session Record landing: frames as the engine counts;
loop recording's passes as takes) · `clipToSlot {id, lane, scene}` (Copy clip to slot) ·
`slotToArrangement {lane, slot, at, base?, end, mime?}` (Record Session into Arrangement, one
per stretch, the list one step) · `compToArrangement {lane, scene, at}` ·
`setSlotEnvelope {lane, scene, key, points}` (a slot's clip envelope from the clip editor,
Session Record's automation and Capture Automation) · `endFollow {bpm}` (following an outside
tempo ended: each followed tempo is a quiet `setTempo`; this makes one step from the song at
`bpm` to the song as it is, every edit made meanwhile kept).

A recorded automation pass written while a controller's glide has a live step open joins that
step (`song.settle(cmds)`, `song.commandLive`): still one undo step. Giving a track without an
instrument the synth before a recording or capture is `setTrackInstrument` in the same step
(app.js withInstruments; New MIDI clip and the browser's Add MIDI clip likewise, with
`addMidiClip` / `copyClip`). Where Rust and the JS differ: Comp to
Arrangement's take lanes are set by Rust's setTrack (only `takeLanes` written; lite.js wrote the
whole track in its normal form: the same track to tracksOf), and a note's unknown fields are
kept.

Saved: `room.groove {amount, grooves: {[id]: {timing, random, velocity, base?, quantize?}},
custom?: [{id, name, len, hits, base}]}` and a clip's `groove` (MIDI clips, MIDI slots, and memo
items). The pool's questions need no song: `song_groove` (`lib.groove({q})` in
`core/song-wasm.js`): `list`, `notes` (a clip's notes under its groove), `points` (a warped
clip's engine warp points with its transients moved), `file`, `bases`. The groove file (`.agr`)
is Ripple's own JSON (`{"format": "ripple-groove/1", ...}`): Live's `.agr` format isn't
published, so Live's own files are refused with a message saying so.

Clip starts, loops and MIDI lengths land on the beat grid as `lite.js gridTime`/`gridSpan` put
them (a millionth of a beat, through the room's tempo map: `ripple-song/src/tempo.rs`), not on
the millisecond.

Generic, exact edits (any field, so every edit the page makes can be a command before its own
command is ported):

- `set {target, path, value}` / `unset {target, path}`: `target` is `"room"`, `"files"` or
  `{ item | link | comment: id }`; `path` keys and indices (`["tracks", 3, "gain"]`).
- `insert {target, path, index, value}` / `remove {target, path, index}`: into or out of a list.
- `setFile {media, file}`: a file of the song (`file` absent: removed).
- `replace {room?, items?, links?, comments?}`: makes them what is given, in as few edits as it
  takes (unchanged entries untouched). The bridge for an edit made in JS.
- `batch {cmds}`: several commands as one step.

Reading: `Song::read({ target, path })` (also `"items"`, `"links"`, `"comments"` as targets).

### Devices (M29)

From `core/lite.js` (device chains; `engine/crates/ripple-song/src/devices/`). Every command takes
`lane` (a track, `RETURN_LANE + r` a return, `MASTER_LANE` the master) and returns `{lane, id?}`
(the device it made or moved), or null when it changes nothing (as the JS returned null or threw):

`insertDevice {lane, kind, index?, into?: {rack, chain}, settings?, want?}` (`addDevice` the
same) · `deleteDevice {lane, id}` · `removeDevice {lane, id}` (an id or a kind) ·
`setDevice {lane, id, changes}` · `duplicateDevice {lane, id}` ·
`placeDevice {lane, id, index, into?}` · `moveDevice {lane, id, index}` ·
`groupDevices {lane, ids}` · `addRackChain {lane, rack, chain?}` ·
`setRackChain {lane, rack, index, changes}` · `removeRackChain {lane, rack, index}` ·
`setRackSplit {lane, rack, split}` · `setDrumPad {lane, rack, note, changes}` ·
`addDrumReturn` / `setDrumReturn {.., index, changes}` / `removeDrumReturn {.., index}` ·
`setChainPlugin {lane, rack, index, plugin}` · `setChainPluginState {lane, rack, index, state}` ·
`setMacro {lane, rack, macro, changes}` · `mapMacro {lane, rack, macro, device, field, range?}` ·
`unmapMacro` / `setMacroMap {.., changes}` · `setMacroCount {lane, rack, count}` ·
`moveMacro {lane, rack, from, to}` · `storeVariation {lane, rack, name?}` ·
`recallVariation` / `deleteVariation {.., index}` ·
`randomizeMacros {lane, rack, random: [numbers 0..1]}` (the page's `Math.random()`s: a command
is the same on every replay) · `setInstrumentDevice {lane, id, changes}` ·
`setPlugin {lane, slot, plugin}` · `setPluginState {lane, slot, state}` ·
`nameParam {lane, slot, param, name, value?}`

**Who decides what.** Rust makes every decision lite.js made: where a device goes and its id, the
uids, what a deletion takes with it (macro mappings, automation, a plug-in's slot), racks and
chains made whole, the track's older fields written from its devices (`eq`, `comp`, ...,
`chain`, `midiChain`, the instrument's field and `instrumentKind`, `drums`), sidechains and
`syncSidechains`, the stored key order. What each *kind* holds is the device registry's: the
embedder hands it in once (`devices::set_registry`). The page's (`core/song-devices.js`) is
`deviceSchema()` (each kind's role, keyed or not, parameters with their ranges, the instruments
and their fields, setTrack's key order: from the registry, whose manifest devices are the
engine's generated data) and `deviceHook(q)` (a kind's settings made valid, an instrument's, a
pad's, a split's), which Rust calls through the wasm import `env.song_device_ask`. Rust's tests
and bench use `devices::simple::Simple`, a dozen kinds.

**Trust.** Devices as saved are read as lite.js last wrote them: their leaf settings are not made
valid again on every command (only racks are, and what the command changed), so a command costs
the track it edits, not every device of the song.

**Checked** by `core/tests/song-devices.test.js`: random sequences of every device command on
four songs (an empty one; plain, instrument, Instrument Rack, Drum Rack and grouped tracks with
macros, sidechains, plug-ins and automation; the same with returns' and the master's devices; a
fuzzed rich song), with undo and redo, against the lite.js functions (kept as its oracle):
byte-identical after every step (`SONG_RS_RUNS=40` ran 480 sequences of 150 steps clean).
`engine/crates/ripple-song/tests/devices.rs` checks exact undo in Rust.

**Where it differs from lite.js, on purpose or not yet:**

- A sidechain that would make a routing loop is not let go (lite.js `fixRoutes` does on every
  read): routing is `lite.rs`'s (songtracks); the page offers only routes that fit
  (`routeReach`), and the differential test makes only those. A sidechain on itself or on a lane
  that doesn't exist is let go, as in lite.js.
- A device saved in a shape lite.js no longer writes (an older song's) is not made valid until a
  command changes it; fields of a track no app here knows are kept.
- `moveMacro` renumbers the session's and the MIDI map's macro keys without normalising the rest
  of them (lite.js rewrote both whole).
- Plug-in commands on the master return null (the master has no plug-in slots).
- A track's own instrument, its pads, presets, MIDI effects and modulators' targets: M30, below.

### Instruments (M30)

From `core/lite.js` and `app/web/lite/presets.js` (`engine/crates/ripple-song/src/devices/inst.rs`,
through the device registry as every device command). Each returns `{lane}`, or null when it
changes nothing or can't (as the JS returned null):

`setInstrument {lane, kind}` (an instrument the track plays: `synth`, `sampler`, `drums`, each
registered one; `instrumentRack`, `drumRack`; null: an audio track; its other instruments'
settings are kept) · `setTrackInstrument {lane, changes}` (setTrack of the instrument fields:
`instrument`, `instrumentKind`, each instrument's field, `drums`; the instrument card of a
track's own instrument, Instrument track / audio track) · `setPad {lane, pad, changes}` (one of
the 16 pads, `amp` merged; the Drum Rack's chain follows) · `slicesToDrumRack {lane}` ·
`addMidiFx {lane, key, index?}` · `applyPreset {lane, preset: {kind, settings}}` (an instrument
preset or a kit becomes what the track plays, a VST3 instrument there making way; an Instrument
or Drum Rack too, a MIDI Effect Rack with the MIDI effects; a device preset at the end of the
chain) · `addModMap {lane, id}` (modulator `id` moves the first parameter it doesn't move yet,
over its whole range) · `setModMap {lane, id, index, device, field}` (another parameter, its
whole range) or `{lane, id, index, min?, max?}` · `removeModMap {lane, id, index}`.
`insertTrack {midi: true}` makes the track and its synth in one command. Pd patch reloads and
renames are `setDevice` commands (one step for all).

The view's question: `songLib.deviceQuery({what: 'modTargets', devices, id})` → `[{device, field,
min, max}]`, what a modulator can move (the Map list draws them; `song_device_query` in the wasm).
The registry's schema says which kinds are modulators (`modulator`) and which instruments play
a sample of their own (`media`: a preset without one keeps the one playing).

**Checked** by `core/tests/song-inst.test.js`: random sequences of every command above (and
Insert MIDI track) on three songs (one of each instrument, pads, slices, a VST3 instrument and
modulators; the same with a group, a Drum Rack device and a return's modulator; a fuzzed rich
song), with undo and redo, against lite.js's `setInstrument`, `setTrack`, `setPad`,
`slicesToDrumRack`, `addMidiFx`, `insertTrack`, presets.js's `applyPreset` and the Map list's
edits (kept as the oracle, off the page's path): byte-identical after every step
(`SONG_RS_RUNS=8` ran 48 sequences of 120 steps clean). `tests/inst.rs` checks exact undo in
Rust; `scripts/check-lite-songinst.cjs` the page.

**Where it differs from lite.js:** an instrument command on a return or the master returns null
(lite.js wrote a track's instrument fields through setReturn or setMaster).

A saved track's mixer fields are now written as setTrack writes them by every device command too
(a name or colour that is the lane's own left out), where M29 kept them as saved.

### The last of it (M31 songlast)

`src/cmd/mapping.rs` and `src/cmd/room.rs`; differential test `core/tests/song-last.test.js`
(random sequences with controller glides as live steps, undo and redo, byte-identical to
lite.js, which stays only as its oracle); exact undo in `tests/last.rs`.

- `addMapping {mapping}` (a MIDI mapping: type, channel, number, target, min, max, device?,
  takeover?, encoder?; one per message and one per continuous target, as lite.js addMapping) ·
  `updateMapping {index, changes}` (null changes removes it) · `unmapTarget {target}`. Fields of a
  saved mapping no app here knows are kept after its own.
- `setStaticValue {lane, key, value}` (a mapped parameter's value when it has no envelope: `gain`
  and `pan` are setTrack/setReturn/setMaster, `sendA`..`sendH` the sends, `dev:<id>:<field>` a
  device's field (setDevice, or setMacro on a rack), a fixed device's field (`eqLow`,
  `compThreshold`...: autoparams.rs AUTOMATABLE) the first device of that kind on the track;
  `plug:` keys are the plug-in's own). Null when there is nothing to set.
- `setTrackPart {lane, changes: {[part]: {...}}}` (a track's old fixed devices switched by their
  own fields: `eq`, `comp`, `saturator`, `gate`, `utility`, the effects and MIDI effects: the
  device panel's card and the command palette's toggle). It is setDevice on the first top-level
  device of that kind, so it writes the device's `uid` where lite.js setTrack did not (tracksOf
  reads both alike); with no device of that kind (or on the master) it is null and makes no step,
  where lite.js wrote a field nothing read.
- `setDraft {media, mime?, seconds?, name?}` (Make the draft: the room's `finished`) ·
  `setRenderMatrix {matrix}` and `setAraArchives {list}` (saved settings, sent quietly) ·
  `restoreVersion {room, items?, links?, comments?}` (a saved version of this room put back as
  one step; another room's is null) · `addSurfaceLayout {name?, pads?}` ·
  `updateSurfaceLayout {id, changes: {name?, pads?, pad?, note?}}` ·
  `removeSurfaceLayout {id}` (the control surface's Custom Layouts; a layout's unknown fields
  kept). The song's title is `updateRoom {changes: {title}}`.
- Live steps: `Song::step_mark()` (ops in the open step so far) and `rollback_step(mark)` (takes
  back what came after the mark and leaves the step open): a controller glide whose next value
  lands on a frozen track is refused without ending the gesture.

`replace` (Restore version) now leaves an entry it would write unchanged alone, so restoring a
version logs only what differs.

## Undo

Each command changes the song only through primitive edits (set or delete a field, set, insert
or delete a list entry, replace an entry), and each keeps the edit that takes it back. Undo
applies those in reverse and keeps what takes *them* back as the redo, so undo and redo are exact
(down to key order) and cost what the edit cost. The JS takes a JSON snapshot of the whole room
before and after every change, which is why a big song gets slow; and the page's snapshot holds
only the room and items, so undoing a deleted item doesn't bring back its comments or lineage
(Rust's does).

- 200 steps kept (`UNDO_LIMIT`, as song.js); `Song::undo_limit` changes it.
- `begin_step(label)` ... `end_step()`: what is applied between is one step (song.js `live` and
  `settle`: a knob turned, a drag). `undo`/`redo` end an open step first.
- A command that changes nothing makes no step.

## Speed

Adding 12,000 audio clips one at a time, each its own undo step (measured on the shared 4-core
dev machine):

| | 12,000 clips | per clip |
|---|---|---|
| Rust, native (`--example bench`) | 72 ms | 6 µs |
| Rust, native, through JSON commands (`tests/speed.rs`, the CI gate: under 1 s) | 173 ms | 14 µs |
| Rust as wasm in Node, JSON in and out (`song-rs.test.js`) | 190 ms | 16 µs |
| Today's JS model + snapshot undo, no engine sync | ~150 s (2.4 s for 1,500, growing with the square) | |
| Today's app (model, undo and engine sync) | ~9 minutes | |

Clip and time edits in that song (12,000 audio and 2,000 MIDI clips, `--example bench`, the
shared machine under load): a split 30-60 µs, a copy or a resize about 25 µs, a warp marker 13 µs,
a MIDI split about 100 µs; Insert, Duplicate or Delete Time across all 16,000 clips 130-260 ms
(in the wasm from Node, 2,000 splits 60 ms and Insert Time 127 ms: `song-clips.test.js`).

Instrument edits (`--example bench`, the small registry, 64 instrument tracks): Insert MIDI
track 60 µs, switching what a track plays 170-190 µs, a pad 420-450 µs (its Drum Rack's chains
follow), an instrument preset 620-670 µs, a modulator mapping 130 µs. M30 also made every
device command's write cheaper (only the track it changes is copied): a device set 55 → 26-30
µs, a move 56 → 28-31 µs.

M31's families (`--example bench`, a 500-track song with an EQ and a compressor on every track):
a MIDI-mapped fader 10 µs, a mapping added 64-68 µs, a Custom Layout pad 47-57 µs, a
1,000-value crossfader glide as one live step 7 ms (undone and redone in 0.1 ms); a mapped EQ
gain or a compressor field 440-620 µs, which is setDevice's own cost in a song that long (it
reads the track's devices and the song's uids; 25-30 µs with 64 tracks).

Undo of 200 steps takes under 0.1 ms. Opening and saving the 12,000-clip song (4 MB) take about
80 and 45 ms.

## How it is checked

- `core/tests/song-rs.test.js` runs the wasm against the JS, with Date.now and Math.random in step
  so ids come out the same:
  - every fixture and template song (`core/samples/demo.briktion`, the Beat, Song and Live
    templates, six random rich songs from `random-song.js`, a Flowstate song with lyrics, versions,
    anchors, takes, comments in layers, a briktion/1 file), and 300 damaged ones, open to
    byte-identical JSON (Rust's kept unknown fields added to the JS side's result);
  - random sequences of 400 commands, undos and redos on five songs leave both identical after
    every step, and in their histories' lengths; then everything undone and redone;
  - unknown fields at every level survive Rust's open, edits and save; the JS that drops some is
    listed;
  - the 12,000-clip timing in both.
  `SONG_RS_RUNS=<n>` runs n times as many.
- `cargo test -p ripple-song`: round trips (`tests/roundtrip.rs`), exact undo of random commands
  of every kind back through every earlier state and forward again, atomic failure, live steps
  (`tests/undo.rs`), and the speed gate (`tests/speed.rs`, release in CI).

## Not in phase 1

- Workspace's other edits in `core/lite.js` (tracks, devices, racks, automation, tempo and its map,
  session, scenes, takes groups, routing...) are not ported as their own commands yet. Until they
  are, the page makes them in JS and hands the result over with `replace` (or a `set`), which is
  exact and undoable. `addMidiClip` needs `len` (the JS takes a bar of the tempo map).
- Placing a clip reads group tracks from the saved tracks (`lite.js` tracksOf's `group` and
  `output`, with fixRoutes' rules), and the session's lanes from its saved slots, without
  normalising every track.
- `Song.open`'s `readable` check (it runs lite.js's views to refuse a song they can't read) stays in
  JS for now.
- A newer format (`ripple/3`) is refused, as the JS does; the design doc's "opens read-only" is
  for when there is one.
- Flowstate's many-room world (`removeRoom`, `moveToRoom`) is one `Song` per room.
- A string cut in the middle of a surrogate pair by a length limit (`tidy`, `slice`) loses that
  half, where JavaScript keeps a lone surrogate.

## Phase 2: the page on Rust (M28)

`Song` (`app/web/lite/song.js`) holds the song in Rust through `SongStore`
(`app/web/lite/songstore.js`); `song.world` is the page's copy of it, which everything in the page
reads, as before.

- **Open and save.** `Song.open` is Rust's `open` (then the page's `readable` check); `newSong` is
  Rust's `new_song`; `save` is Rust's, with the files the page keeps (`take_files` on open,
  `save_with_files` on save: the audio stays in the page, not twice in memory). Every field is
  kept, at every level, those no app here knows too (`app/web/lite/songswitch.test.mjs` opens,
  edits and saves a song carrying a newer app's fields).
- **The copy follows Rust.** With logging on (`set_logging`), Rust notes every primitive op it
  applies; `take_log` hands them to the page (`Op::to_value`), which replays them on its copy
  (`SongStore.pull`): a command, an undo or a redo costs the page what the edit cost. The log is
  written as JSON straight from the ops (`song::ops_json`, no value tree built), an entry the
  log has seen twice is sent as written last (`coalesce`), and within one pull an object under
  the tracks, returns, master and MIDI clips is copied once however many ops change it, and a
  room list's entry is written out as JSON for the compare once, at the end.
- **Every edit is a Rust command (M31).** The page's copy is a read-only mirror: only the op
  log writes it. M28-M30 let JS edit the copy and found what changed by comparing it with Rust
  (`SongStore.push`); M31 removed that path. In Node tests (unless `RIPPLE_SONG_STRICT=0`), in
  check-lite (the same switch) and in the page with `?strict`, the mirror is frozen and the
  world and room objects throw on a write, so an edit that is not a command fails where it is
  made. Tests that build a song in JS hand it over whole (`songsetup.mjs` `setUp`: `adopt`) or as
  one exact `replace` (`testedit.js` `jsEdit`, `ripple.testEdit` in the browser checks).
- **Rust commands from the page.** `addClip` (Add audio, imports, recordings: `song.addClip`,
  `song.addClips`) and the piano roll's note edits (`updateMidi`: the song's other MIDI clips are
  no longer rebuilt, and keep what this page doesn't know).
  M29: the device panel's, racks', macros', the browser's, the mixer's slots' and the command
  palette's device edits are the device commands (`song.command(label, {cmd: 'setDevice', ...})`;
  a knob drag stays engine-only until it ends, then one command), and the plug-in settings read
  before saving are quiet ones (`SongStore.applyQuiet`). Under the tracks, the returns and the
  master, the copy is changed copy-on-write as it follows Rust (`SongStore.replay`), as lite.js's
  own edits do: lite.js keeps its track readings by object.
- **Undo is Rust's.** `undo`/`redo` are Rust's exact undo; `song.undos`/`song.redos` keep, step for
  step with Rust's history, each step's label and its track renumbering (`relane`). Undoing a
  deleted item brings back its comments and links (the page's snapshot held only the room and
  items).
- **Steps.** Each change is `begin_step` ... `end_step` (whether it made a step) in Rust. A change
  the page refuses (a frozen track's edit, the beats moved while recording) is `abort_step`:
  taken back whole, what could be redone kept. A live change (`song.live(label, cmd)`: a
  controller's glide) opens a Rust step, applies each value as a command (a value refused on a
  frozen track is rolled back to `step_mark` and the gesture goes on) and `settle` ends it: one
  undo step a gesture. What is saved but not an edit (a plug-in's settings read back, a tempo
  followed from MIDI clock or Link, the render matrix, ARA archives) is a quiet command
  (`song.quiet(cmd)`: `apply_quiet`, no step); if one moved entries of a list, the history no
  longer applies where it did and is dropped (Rust's `undo` refuses a step that doesn't apply
  rather than panicking, and clears the history).
- **The engine's sync follows what changed (step 5, for clips).** A step hands the sync what it
  touched (`SongStore.takeTouched`: whether the room changed, but for `updated`, and which items);
  when only items did, only those clips (all of a track's, if it has a crossfade) are compared
  (`Song.syncClips`: the items looked for from the end, where new clips go; the tracks with a
  crossfade kept from one sync to the next), not the whole song. Syncs waiting their turn share one. `crossfadeNeighbours`
  is n log n (it was n² per track, on every sync).
- **Redraws.** In a burst of changes in one turn of the page, once redraws have taken 50 ms the
  rest wait for one when the turn ends (`Song.emit`).

Adding 12,000 audio clips one at a time, each its own undo step, in the real page (Chromium,
the demo song, engine sync included: `scripts/check-lite-songswitch.cjs`, part of check-lite;
`songswitch.test.mjs` times it without the engine):

| | 12,000 clips |
|---|---|
| Before (JS model, snapshot undo, whole-song sync and redraw per clip) | 1,000 in 5.9 s, growing with the square: about 11 minutes |
| Now | 1.3 s (0.19 ms a clip in the first quarter, 0.08 ms in the last; 200 undos 0.14 s) |

### Phase 2: what is left

1. Done in M31: every edit is a command (the last families above), and the page's copy is a
   read-only mirror of Rust's (no generic diff).
2. The engine sync reads the primitive edits for everything (tracks, devices, automation, MIDI
   clips), not only audio clips; the page's redraw likewise.
3. Flowstate loads the same `ripple_song.wasm` (one module per pinned version) in place of its
   copies of model.js and bundle.js; the package gets a version and a changelog, and fixture songs
   from each app join its tests.

## The API a native client uses (M31)

The coming native UI (egui) talks only to `ripple-song`. Everything the page does goes through
the same calls, through `ripple-song-wasm`'s C exports (`core/song-wasm.js` `RustSong`); a Rust
client calls `Song` directly.

**Open, save, files.** `Song::new_song(title, now, seed)` / `Song::open(text, now, seed)` (a
`.ripple` song; older formats brought across) · `save(now)` / `save_with_files(files, now)` ·
`take_files()` (the audio files, which the client keeps rather than twice in memory) ·
`set_clock` / `seed_ids` (tests: ids and times in step with another implementation).

**Commands.** `apply(&cmd)` runs one command (`{cmd, ...args, label?, now?}`, the lists above)
as one undo step and answers what it made (JSON); a command that fails changes nothing; one that
changes nothing makes no step. A track command that renumbers lanes answers `{value, relanes}`.
`batch {cmds}` runs several as one step. `apply_quiet(&cmd)`: saved but not an undo step.

**Steps.** `begin_step(label)` ... `end_step()` (what is applied between is one step: a gesture)
· `abort_step()` (taken back whole) · `step_mark()` / `rollback_step(mark)` (the end of an open
step taken back, the step left open) · `undo()` / `redo()` (exact; answer the label) ·
`undo_labels()` / `redo_labels()` / `clear_history()`.

**Queries** (nothing changes, no step): `read({target, path})` (any part of the song: the room,
an item, link or comment by id, the files, the head) · `read({ask, ...})` (questions a family
answers: `stemParts`, `warpDrag`, `warpMove`) · the device questions (`song_device_query`), the
groove pool's (`song_groove`), the lanes' (`lanes_*`: groups, hidden lanes, members, clip
lanes) · `snapshot()` (the whole song as JSON: tests).

**Following the song.** `set_logging(true)`, then after each call `take_log()`: the primitive
ops it applied, undo and redo included (`Op::to_value`: `{op, r, i?, path?, key?, idx?, pos?,
list?, value?}` with `op` one of `put`, `del`, `putAt`, `arrSet`, `arrIns`, `arrDel`, `listIns`,
`listDel`, `setRoot`; `r` the root `room`, `items`, `links`, `comments`, `files` or `head`).
Replaying them in order on a copy keeps it identical to the song (`SongStore.replay` is the
reference); a view redraws what the ops touched.

**What a native client must not do:**

- Edit its copy of the song. It is a mirror: only the op log writes it. Every change is a
  command (or a quiet command, for what is saved but not an edit).
- Keep references into the copy across ops and expect them to change: the page's copy is
  changed copy-on-write (a changed object is a new one), and its readings are cached by object.
- Make an undo step of its own, or undo in its own copy: steps are Rust's (`begin_step` for a
  gesture), and undo and redo come back as ops like any edit.
- Leave a step open across user actions, or open one inside another.
- Drop or rename fields it does not know, or write the song file itself: `save` writes it, with
  every unknown field kept.
- Run the JS in `core/lite.js` or `core/model.js` to edit: those stay as the oracles of the
  differential tests.
