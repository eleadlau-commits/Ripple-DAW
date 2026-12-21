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
the master meter (dB scale, peak hold) and the playhead across the lanes follow it. The
audio setup panel (the palette's "Audio output and MIDI…", or the engine's name in the status
line) chooses the driver and buffer and shows the first-run flow's "In use" line.

- `src/app.rs` the Workspace: the song (runs every command, keeps undo), its **mirror**
  (`src/mirror.rs`: a copy only the op log writes; the views read only it), the bridge, the
  views (transport bar, track list, command palette).
- `src/commands.rs` today's command list (`app/web/lite/fixtures/commands.json`: same ids,
  names, keys), its keys as chords, the keymap (a key runs the first command of an active place)
  and the palette's search (Ctrl+K).
- `src/tokens.rs` the design tokens (from `app/web/lite/lite.css`); widgets use nothing else.
- `src/bench.rs` the 500-track frame-time bench (scroll and zoom script, as PR #135's).

Runs: play/stop, back to the start, the metronome (C), audio setup, undo, redo, the palette, track above/below, insert,
delete, group, ungroup, fold, mute, solo, new, open, save (desktop). The palette lists every
other command dimmed. Insert MIDI track waits for a native device registry (N2).

## Run, test, bench

```sh
cd engine/crates/ripple-ui
cargo run --release --bin ripple-workspace-native -- [song.ripple | song folder]
cargo test                                         # egui_kittest on the AccessKit tree (tests/engine.rs: the demo on the simulated interface)
cargo test --release --test frame_bench -- --nocapture   # the CI gate (llvmpipe on Linux)
cargo run --example screenshot -- shots            # PNGs of the demo and the 500-track song
../../target/release/ripple-workspace-native --bench --out bench.json   # in a window, vsync off
scripts/build-native-web.sh   # then serve the repo root and open app/web/native/
```

Every control has an AccessKit name; the kittest harness fails a frame where one doesn't.
The crate is its own cargo workspace (sharing `engine/target`), so the engine's jobs never
build the UI toolkit; CI's `native-ui` and `native-ui-windows` jobs build and test it.
