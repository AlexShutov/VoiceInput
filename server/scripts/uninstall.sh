#!/bin/bash
# Uninstall VoiceInput server LaunchAgent. Keeps data/config by default; pass --purge to remove $DATA.
set -euo pipefail
DATA="${VOICEINPUT_DATA_DIR:-$HOME/Library/Application Support/VoiceInputServer}"
PLIST_DST="$HOME/Library/LaunchAgents/com.alex.voiceinput.server.plist"
mkdir -p "$DATA/logs"
launchctl bootout "gui/$(id -u)/com.alex.voiceinput.server" >/dev/null 2>&1 || true
if [ -f "$PLIST_DST" ]; then
  cp "$PLIST_DST" "$DATA/logs/uninstalled.plist.$(date +%Y%m%d%H%M%S).bak"
  rm -f "$PLIST_DST"
fi
if [ "${1:-}" = "--purge" ]; then
  rm -rf "$DATA"
  echo "uninstalled LaunchAgent and purged data dir: $DATA"
else
  echo "uninstalled LaunchAgent (data kept at $DATA)"
fi
