#!/usr/bin/env bash
# Builds the engine for the browser and puts it next to the page.
set -euo pipefail
cd "$(dirname "$0")/../engine"
# The page's device modules from the registry's manifests (core/devices/generated, docs/device-sdk.md).
cargo run -q -p ripple-engine --example manifests
cargo build --release -p ripple-wasm -p ripple-mp3 --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ripple_wasm.wasm ../app/web/ripple_wasm.wasm
cp target/wasm32-unknown-unknown/release/ripple_mp3.wasm ../app/web/ripple_mp3.wasm
echo "Built app/web/ripple_wasm.wasm ($(wc -c < ../app/web/ripple_wasm.wasm) bytes) and ripple_mp3.wasm ($(wc -c < ../app/web/ripple_mp3.wasm) bytes)"
# The song (ripple-song: format, commands, undo) as its own small module (docs/song.md).
cargo build --release -p ripple-song-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ripple_song_wasm.wasm ../app/web/ripple_song.wasm
echo "Built app/web/ripple_song.wasm ($(wc -c < ../app/web/ripple_song.wasm) bytes)"
# libpd for the browser's patch devices, as a module of its own (loaded when a song needs it).
# Without its toolchain (wasi-libc) the rest still works: patches then pass their sound through.
../scripts/build-pd-wasm.sh || [ $? -eq 2 ]
# The threads build (M23): the same engine on shared memory, its workers as Web Workers. The page
# loads it when it is cross-origin isolated (app/web/lite/threads.js), the plain one otherwise.
if ! rustup target list --installed 2>/dev/null | grep -q '^wasm32-wasip1-threads$'; then
  rustup target add wasm32-wasip1-threads
fi
cargo build --release -p ripple-wasm --target wasm32-wasip1-threads
cp target/wasm32-wasip1-threads/release/ripple_wasm.wasm ../app/web/ripple_wasm_threads.wasm
echo "Built app/web/ripple_wasm_threads.wasm ($(wc -c < ../app/web/ripple_wasm_threads.wasm) bytes)"
