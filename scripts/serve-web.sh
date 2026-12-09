#!/usr/bin/env bash
# Builds the engine and serves Ripple Workspace at http://localhost:8000/app/web/
# (add ?demo to open the sample song). The repo root is served so the page can load core/.
set -euo pipefail
"$(dirname "$0")/build-web.sh"
cd "$(dirname "$0")/.."
echo "Ripple Workspace: http://localhost:8000/app/web/?demo"
python3 -m http.server 8000
