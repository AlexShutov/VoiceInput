#!/bin/bash
# Install VoiceInput server LaunchAgent (non-interactive).
# Builds release binary, renders plist from server/launchd, backs up existing plist,
# bootstraps launchd agent. Data/config are kept in $VOICEINPUT_DATA_DIR or default path.
set -euo pipefail
export HOMEBREW_NO_AUTO_UPDATE=1 GIT_TERMINAL_PROMPT=0
REPO_DIR="$(cd "$(dirname "$0")/.." && pwd)"
DATA="${VOICEINPUT_DATA_DIR:-$HOME/Library/Application Support/VoiceInputServer}"
PLIST_SRC="$REPO_DIR/launchd/com.alex.voiceinput.server.plist"
LA_DIR="$HOME/Library/LaunchAgents"
PLIST_DST="$LA_DIR/com.alex.voiceinput.server.plist"
BIN="$REPO_DIR/target/release/voice-input-server"

mkdir -p "$DATA/logs" "$DATA/run" "$DATA/models" "$DATA/audio" "$DATA/mlx-cache"
if command -v cargo >/dev/null 2>&1; then
  (cd "$REPO_DIR" && cargo build --release --quiet)
fi
if [ ! -x "$BIN" ]; then
  echo "error: release binary not found: $BIN (run cargo build --release)" >&2
  exit 1
fi
mkdir -p "$DATA/bin" "$LA_DIR"
INSTALLED_BIN="$DATA/bin/voice-input-server"
cp "$BIN" "$INSTALLED_BIN"
chmod 0755 "$INSTALLED_BIN"
if [ -f "$PLIST_DST" ]; then
  cp "$PLIST_DST" "$PLIST_DST.bak.$(date +%Y%m%d%H%M%S)"
fi
python3 - "$PLIST_SRC" "$PLIST_DST" "$HOME" "$INSTALLED_BIN" "$DATA" <<'PY'
import sys
from pathlib import Path
src, dst, home, installed_bin, data = sys.argv[1:6]
text = open(src, encoding="utf-8").read()
text = text.replace("/Users/alex/Documents/projects/VoiceInput/server/target/release/voice-input-server", installed_bin)
text = text.replace("/Users/alex/Documents/projects/VoiceInput/server", data)
text = text.replace("/Users/alex/Library/Application Support/VoiceInputServer", data)
text = text.replace("<string>/Users/alex</string>", f"<string>{home}</string>")
Path(dst).write_text(text, encoding="utf-8")
PY
launchctl bootout "gui/$(id -u)/com.alex.voiceinput.server" >/dev/null 2>&1 || true
bootstrapped=0
for _ in 1 2 3 4 5; do
  if launchctl bootstrap "gui/$(id -u)" "$PLIST_DST" >/dev/null 2>&1; then
    bootstrapped=1
    break
  fi
  sleep 1
done
if [ "$bootstrapped" -ne 1 ]; then
  echo "error: launchctl bootstrap failed for $PLIST_DST" >&2
  exit 1
fi
launchctl enable "gui/$(id -u)/com.alex.voiceinput.server" >/dev/null 2>&1 || true
echo "installed LaunchAgent com.alex.voiceinput.server"
echo "binary: $INSTALLED_BIN"
echo "log: $DATA/logs/server.log.YYYY-MM-DD"
