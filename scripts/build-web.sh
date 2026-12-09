#!/usr/bin/env bash
# Builds the engine for the browser and puts it next to the page.
set -euo pipefail
cd "$(dirname "$0")/../engine"
cargo build --release -p ripple-wasm --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/ripple_wasm.wasm ../app/web/ripple_wasm.wasm
echo "Built app/web/ripple_wasm.wasm ($(wc -c < ../app/web/ripple_wasm.wasm) bytes)"
