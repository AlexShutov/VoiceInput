#!/usr/bin/env bash
# Подписывает VoiceInput.app постоянной identity (Apple Development, если есть, иначе self-signed).
set -euo pipefail

APP="${1:-$(cd "$(dirname "$0")/.." && pwd)/src-tauri/target/release/bundle/macos/VoiceInput.app}"
IDENTITY="${VOICEINPUT_SIGNING_IDENTITY:-}"
SELF_CN="${VOICEINPUT_SIGNING_CN:-VoiceInput Self-Signed}"
WORK_DIR="${HOME}/Library/Application Support/com.alex.voiceinput.mac/signing"
KCHAIN="$WORK_DIR/voiceinput-signing.keychain-db"

if [ -z "$IDENTITY" ]; then
  if security find-identity -v -p codesigning 2>/dev/null | grep -q '"Apple Development:'; then
    IDENTITY="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Apple Development:[^"]*\)".*/\1/p' | head -n1)"
  else
    "$(dirname "$0")/make_signing_cert.sh" >/dev/null
    IDENTITY="$SELF_CN"
    security unlock-keychain -p voiceinput "$KCHAIN" >/dev/null 2>&1 || true
  fi
fi

if [ ! -d "$APP" ]; then
  echo "Приложение не найдено: $APP" >&2
  exit 1
fi

echo "Подписываем $APP identity: $IDENTITY"
find "$APP" -name "*.cstemp*" -delete 2>/dev/null || true
codesign --force --deep --sign "$IDENTITY" --identifier com.alex.voiceinput.mac --timestamp=none "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"

echo "Подпись и designated requirement:"
codesign -dv --verbose=4 "$APP" 2>&1 | grep -E "Identifier=|Authority=|CodeDirectory|Signature=" || true
codesign -d -r- "$APP" 2>&1 || true
