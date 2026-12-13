#!/usr/bin/env bash
# Builds the native UI (engine/crates/ripple-ui: egui on wgpu, WebGPU or WebGL2) for the browser
# and puts it beside its page, app/web/native/ (served from the repo root like the rest:
# http://localhost:8765/app/web/native/). Needs the wasm32 target and wasm-bindgen's CLI at the
# version the crate's Cargo.lock pins (installed here when missing).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root/engine/crates/ripple-ui"
rustup target list --installed 2>/dev/null | grep -q '^wasm32-unknown-unknown$' || rustup target add wasm32-unknown-unknown
want=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/version = |"/, ""); print; exit }' Cargo.lock)
have=$(wasm-bindgen --version 2>/dev/null | awk '{print $2}' || true)
if [ "$have" != "$want" ]; then
  cargo install wasm-bindgen-cli --version "$want" --locked
fi
cargo build --release --lib --target wasm32-unknown-unknown
target="${CARGO_TARGET_DIR:-$root/engine/target}"
out="$root/app/web/native/pkg"
rm -rf "$out"
wasm-bindgen --target web --no-typescript --out-dir "$out" "$target/wasm32-unknown-unknown/release/ripple_ui.wasm"
echo "Built app/web/native/pkg/ripple_ui_bg.wasm ($(wc -c < "$out/ripple_ui_bg.wasm") bytes)"
