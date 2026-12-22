#!/usr/bin/env bash
# Builds RippleWorkspaceSetup.exe (installer/ripple-workspace.nsi, NSIS) from the desktop app's
# folder (ripple-workspace.exe, ripple-stems.exe, ONNX Runtime and web/, as the release's zip;
# ripple-workspace-native.exe, the native UI's preview, gets its own Start menu shortcut when there).
# Runs on Linux (apt install nsis) or Windows (makensis on PATH).
#
#   scripts/build-installer.sh <app folder> <build number> <out .exe>
#
# Microsoft's WebView2 bootstrapper (redistributable, ~2 MB) is fetched into the installer,
# which runs it only on a computer without WebView2; WEBVIEW2=<path> uses a copy already here.
set -euo pipefail
app=$(cd "$1" && pwd)
version=${2:-0}
out=$(realpath -m "${3:-RippleWorkspaceSetup.exe}")
mkdir -p "$(dirname "$out")"
here=$(cd "$(dirname "$0")/.." && pwd)
test -f "$app/ripple-workspace.exe" || { echo "no ripple-workspace.exe in $app" >&2; exit 1; }
test -f "$app/web/app/web/index.html" || { echo "no web/app/web/index.html in $app" >&2; exit 1; }
wv2=${WEBVIEW2:-}
if [ -z "$wv2" ]; then
  wv2=$(mktemp -d)/MicrosoftEdgeWebview2Setup.exe
  curl -fsSL -o "$wv2" https://go.microsoft.com/fwlink/p/?LinkId=2124703
fi
makensis -V2 -WX -DAPP_DIR="$app" -DVERSION="$version" -DWEBVIEW2="$wv2" -DOUT="$out" \
  "$here/installer/ripple-workspace.nsi"
ls -l "$out"
