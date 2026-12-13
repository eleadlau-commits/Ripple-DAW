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

**Phase 1 (this): built and tested beside the JS; the page does not use it yet.** Phase 2 switches
the page over (below).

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

## Phase 2: the page switches over

1. `Song` (app/web/lite/song.js) holds a `RustSong` from `core/song-wasm.js` beside its world.
   `open`, `newSong` and `save` go through it; `this.world` becomes a read-only mirror refreshed
   from `snapshot()` (or, better, from `read` of what changed).
2. `change(label, fn)`: the edits that have a command become `song.apply(cmd)`; the rest keep
   running `fn` on a copy and hand the result over with `replace` in one step, so every edit is
   undoable in Rust from day one. `undo`/`redo` call the wasm; the snapshot stacks go.
3. `live`/`settle` become `begin`/`end`. The frozen-track refusal and the tempo lock stay in the
   page, checked before a command is sent.
4. Port lite.js's edits to commands, most used first (tracks, devices, automation, tempo,
   session), each with its differential test in `song-rs.test.js`, until `replace` is unused.
5. The engine sync reads what a command changed (the primitive edits) instead of comparing the
   whole song with what it sent.
6. Flowstate loads the same `ripple_song.wasm` (one module per pinned version) in place of its
   copies of model.js and bundle.js; the package gets a version and a changelog, and fixture songs
   from each app join its tests.
