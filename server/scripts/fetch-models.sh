#!/bin/bash
# Download TinyASR en-ru-uk pack streaming to disk and write $DATA/models/manifest.json.
# Non-interactive. Requires built server binary (cargo build --release).
set -euo pipefail
export GIT_TERMINAL_PROMPT=0 PIP_NO_INPUT=1
REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
BIN="$REPO_DIR/target/release/voice-input-server"
if [ ! -x "$BIN" ]; then
  (cd "$REPO_DIR" && cargo build --release --quiet)
fi
exec "$BIN" models fetch "$@"
