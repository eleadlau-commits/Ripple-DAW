# Ripple Workspace (Ripple-DAW; formerly Ripple Lite)

A DAW whose benchmark is Ableton: as efficient in workflow and performance, more polished than
any other DAW. Work continues milestone by milestone until it meets Ableton in almost every
respect. Plan: the "Ripple Lite: build plan" doc in the project.

## The standard setup (don't add generality)

One supported setup; anything easily converted is converted on the way in.
Windows 11 64-bit (Mac later) · ASIO preferred, WASAPI (shared, playback) as the no-driver
fallback · 48 kHz fixed · 32-bit float inside · project audio is WAV 48 kHz 32-bit float
(imports converted, the converted file is kept) · VST3 only · USB class-compliant MIDI 1.0 · one
folder per project, no outside references · 1080p+ and a DX12 GPU · export WAV, FLAC, MP3.

## Layout

- `engine/` Rust workspace. `ripple-engine` is the engine (no I/O). `ripple-wasm` exposes it to
  the browser as plain C exports. `ripple-host` plays it through the audio interface. `ripple-vst3` hosts VST3
  plug-ins as engine plug-ins (`Command::SetPlugin`); `ripple-testplug` is the plug-in its tests load.
  `ripple-ara` is the ARA 2 API (bindings from Celemony's Apache-2.0 headers) that `ripple-vst3`
  hosts (`src/ara.rs`); `ripple-testara` is the ARA plug-in its tests load.
  `ripple-native` is the desktop app's engine side (the page's engine messages, plug-ins, the audio
  interface, shared with ripple-host); `ripple-physmod` prototypes physically modelled instruments
  (a bowed string first) outside the engine until devices sit behind one interface;
  `ripple-desktop` is the Windows app (`ripple-workspace.exe`: the
  page in WebView2 on the native engine; `app/web/lite/native.js` is its side in the page).
  `ripple-bridge` drives the engine from a `ripple-song` song for a native UI (`EngineBridge`:
  `NativeBridge` on ripple-native, `WebBridge` on the worklet; the page's sync in Rust; `docs/bridge.md`).
- `app/web/` the Workspace app (`index.html`, `lite/`: song state, WebGL2 timeline, commands) and the
  engine's AudioWorklet. Served from the repo root so it can import `core/`.
- `core/` the song format shared with Flowstate (the `DAW` repo). Never rename a field.
- Devices: one engine file (`src/kinds/<name>.rs`) and one page module (`core/devices/<name>.js`),
  each registered by one line (`src/kinds.rs`, `core/devices/index.js`). See `docs/devices.md`.

## Rules

0. The app is called **Ripple Workspace** (logos in `app/web/brand/`). Internal names that say
   `lite` (folders, `core/lite.js`, the `ripple-lite:` hand-off messages, `?from=flowstate`) stay:
   renaming them would break saved songs and Flowstate's Open in Lite.

1. **The audio thread never allocates, frees, locks or blocks.** Everything is sized in `Config`
   up front; changes arrive as `Command`s through the lock-free queue; audio the engine lets go
   of goes back to the controller to be freed. `tests/realtime_safety.rs` counts allocator calls
   inside `process` and must stay at zero. Any new command or state gets added to that test.
2. **Speed is measured.** `tests/benchmark.rs` gates CI (release). Run
   `cargo run --release -p ripple-engine --example bench` before and after engine changes and put
   the numbers in the PR.
3. Pure arithmetic goes in small functions with tests (`dsp.rs`); the engine wires them up.
4. `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test
   --workspace` pass before handing over. For the browser: `scripts/build-web.sh`, then
   `node app/web/worklet.test.mjs`, `node --test core/tests/*.test.js app/web/lite/*.test.mjs`
   and `node scripts/check-lite.cjs` (serve the repo root on :8765 first).
5. Branches are `claude/<what>`; never push straight to `main`.
6. `core/model.js` and `core/bundle.js` are Flowstate's own files, copied verbatim: change them in
   the `DAW` repo and copy them over. Lite's own song fields and helpers live in `core/lite.js`.
