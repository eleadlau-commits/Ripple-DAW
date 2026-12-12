#!/usr/bin/env bash
# Builds Ripple's plug-ins (release) and lays each out as a VST3 bundle and a CLAP file in
# dist/plugins/: `Ripple Spectral.vst3/Contents/<arch>/Ripple Spectral.<ext>` and
# `Ripple Spectral.clap` (the same library). Ripple Stems is VST3 (ARA 2) only, with ONNX
# Runtime's library beside its binary in the bundle (scripts/onnxruntime.sh). Linux and Windows
# (Git Bash); see docs/plugin.md.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
target="${CARGO_TARGET_DIR:-$root/engine/target}"
out="$root/dist/plugins"
mkdir -p "$out"
# crate, the plug-in's name, its formats
plugins=("ripple-plugin-spectral:Ripple Spectral:vst3,clap" "ripple-plugin-stems:Ripple Stems:vst3,onnx")
for entry in "${plugins[@]}"; do
  crate="${entry%%:*}"
  rest="${entry#*:}"
  name="${rest%%:*}"
  formats="${rest#*:}"
  (cd engine && cargo build --release -q -p "$crate" --lib)
  lib="${crate//-/_}"
  case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) built="$target/release/$lib.dll"; arch=x86_64-win; ext=vst3 ;;
    Darwin) built="$target/release/lib$lib.dylib"; arch=MacOS; ext= ;;
    *) built="$target/release/lib$lib.so"; arch=x86_64-linux; ext=so ;;
  esac
  rm -rf "$out/$name.vst3" "$out/$name.clap"
  mkdir -p "$out/$name.vst3/Contents/$arch"
  if [ -n "$ext" ]; then
    cp "$built" "$out/$name.vst3/Contents/$arch/$name.$ext"
  else
    cp "$built" "$out/$name.vst3/Contents/$arch/$name"
  fi
  echo "$out/$name.vst3"
  if [[ "$formats" == *onnx* ]]; then
    scripts/onnxruntime.sh "$out/$name.vst3/Contents/$arch" >/dev/null
  fi
  if [[ "$formats" == *clap* ]]; then
    cp "$built" "$out/$name.clap"
    echo "$out/$name.clap"
  fi
done
