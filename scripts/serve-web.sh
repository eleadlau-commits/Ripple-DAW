#!/usr/bin/env bash
# Builds the engine and serves the engine check page at http://localhost:8000
set -euo pipefail
"$(dirname "$0")/build-web.sh"
cd "$(dirname "$0")/../app/web"
python3 -m http.server 8000
