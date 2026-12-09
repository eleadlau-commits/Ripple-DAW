#!/usr/bin/env bash
# Builds the engine for the browser and puts it next to the page.
set -euo pipefail
cd "$(dirname "$0")/../engine"
cargo build --release -p ripple-wasm -p ripple-mp3 --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ripple_wasm.wasm ../app/web/ripple_wasm.wasm
cp target/wasm32-unknown-unknown/release/ripple_mp3.wasm ../app/web/ripple_mp3.wasm
echo "Built app/web/ripple_wasm.wasm ($(wc -c < ../app/web/ripple_wasm.wasm) bytes) and ripple_mp3.wasm ($(wc -c < ../app/web/ripple_mp3.wasm) bytes)"
