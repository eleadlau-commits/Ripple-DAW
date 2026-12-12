#!/usr/bin/env bash
# Puts ONNX Runtime's library (Microsoft's release build, MIT licence) into a folder:
#   scripts/onnxruntime.sh <folder>
# onnxruntime.dll on Windows (Git Bash), libonnxruntime.so on Linux, with its licence and
# third-party notices. Ripple Stems loads it from beside itself (the .vst3 bundle's binary, or
# ripple-workspace.exe). The archive is downloaded once into the target folder and checked
# against its SHA-256. The same pins are in engine/crates/ripple-plugin-stems/tests/common/mod.rs.
set -euo pipefail
dest="${1:?usage: scripts/onnxruntime.sh <folder>}"
mkdir -p "$dest"
dest="$(cd "$dest" && pwd)"
cd "$(dirname "$0")/.."
root=$PWD
version=1.31.1
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*)
    name="onnxruntime-win-x64-$version"; file="$name.zip"
    sha=5869e26bb25314375f2d5ef1877e3ea06b1543d6c710e6e4a1ec2f7177ab4b2c; lib=onnxruntime.dll ;;
  Linux)
    name="onnxruntime-linux-x64-$version"; file="$name.tgz"
    sha=c849e36a1ef3e22d4ff217b9d1ce4a3cf5b9467b975610913ae959ad5b16bdc9; lib=libonnxruntime.so ;;
  *) echo "ONNX Runtime: no pinned build for $(uname -s)" >&2; exit 1 ;;
esac
cache="${CARGO_TARGET_DIR:-$root/engine/target}/onnxruntime"
mkdir -p "$cache" "$dest"
if [ "$(sha256sum "$cache/$file" 2>/dev/null | cut -d' ' -f1)" != "$sha" ]; then
  curl -fsSL --retry 3 -o "$cache/$file" "https://github.com/microsoft/onnxruntime/releases/download/v$version/$file"
  echo "$sha  $cache/$file" | sha256sum -c - >/dev/null
fi
if [ ! -f "$cache/$name/lib/$lib" ]; then
  case "$file" in
    *.zip) "${SYSTEMROOT:-C:/Windows}/System32/tar.exe" -xf "$cache/$file" -C "$cache" ;; # Windows' own tar reads zip
    *) tar -xf "$cache/$file" -C "$cache" ;;
  esac
fi
cp -L "$cache/$name/lib/$lib" "$dest/$lib"
cp "$cache/$name/LICENSE" "$dest/onnxruntime-LICENSE.txt"
cp "$cache/$name/ThirdPartyNotices.txt" "$dest/onnxruntime-ThirdPartyNotices.txt"
echo "$dest/$lib"
