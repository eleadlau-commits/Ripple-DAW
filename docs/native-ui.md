# The native UI (`engine/crates/ripple-ui`, N0)

Workspace's UI rewritten in egui on wgpu: one UI for the desktop (`ripple-workspace-native`,
DX12 on Windows) and the browser (wasm32: WebGPU, or WebGL2). Today's web UI (`app/web/lite`)
stays the daily driver until N7.

It talks only to **ripple-song** (commands, queries, the op log: `docs/song.md`, "The API a
native client uses") and to the engine through **`EngineBridge`** (`src/bridge.rs`).

- `src/app.rs` the Workspace: the song (runs every command, keeps undo), its **mirror**
  (`src/mirror.rs`: a copy only the op log writes; the views read only it), the bridge, the
  views (transport bar, track list, command palette).
- `src/commands.rs` today's command list (`app/web/lite/fixtures/commands.json`: same ids,
  names, keys), its keys as chords, the keymap (a key runs the first command of an active place)
  and the palette's search (Ctrl+K).
- `src/tokens.rs` the design tokens (from `app/web/lite/lite.css`); widgets use nothing else.
- `src/bench.rs` the 500-track frame-time bench (scroll and zoom script, as PR #135's).
- `src/clips/` clip painting (N1): painters for audio and MIDI clips (waveforms at any zoom,
  gain, fades, crossfades, warp markers, reversed, frozen, unheard, dragging, take lanes; notes
  by pitch or by Drum Rack pad), the clips read from the mirror (`model.rs`), and recordings'
  overviews (`peaks.rs`: min/max per channel at seven resolutions, made off the UI thread and
  kept in the song's folder as `Peaks/<media>.peaks`). The API is documented at the top of
  `src/clips/mod.rs`; `tests/clips.rs` holds the snapshots (`tests/snapshots/clips_*.png`) and
  the 500 tracks × 24 clips gate.

N0 runs: play/stop, back to the start, undo, redo, the palette, track above/below, insert,
delete, group, ungroup, fold, mute, solo, new, open, save (desktop). The palette lists every
other command dimmed. Insert MIDI track waits for a native device registry (N2).

## Run, test, bench

```sh
cd engine/crates/ripple-ui
cargo run --release --bin ripple-workspace-native -- [song.ripple | song folder]
cargo test                                         # egui_kittest on the AccessKit tree
cargo test --release --test frame_bench -- --nocapture   # the CI gate (llvmpipe on Linux)
cargo run --example screenshot -- shots            # PNGs of the demo and the 500-track song
cargo run --example clip_shots -- shots            # the clip painters' board at three zooms
../../target/release/ripple-workspace-native --bench --out bench.json   # in a window, vsync off
scripts/build-native-web.sh   # then serve the repo root and open app/web/native/
```

Every control has an AccessKit name; the kittest harness fails a frame where one doesn't.
The crate is its own cargo workspace (sharing `engine/target`), so the engine's jobs never
build the UI toolkit; CI's `native-ui` and `native-ui-windows` jobs build and test it.
