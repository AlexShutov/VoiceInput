#!/usr/bin/env bash
# Неинтерактивная сборка VoiceInput.app (Tauri 2) с последующей стабильной подписью.
set -euo pipefail

cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
export GIT_TERMINAL_PROMPT=0
export CI=true
export HOMEBREW_NO_AUTO_UPDATE=1

if [ ! -f src-tauri/icons/icon.icns ]; then
  python3 scripts/gen_icons.py
fi
if [ ! -d node_modules ]; then
  npm install --yes --no-audit --no-fund
fi
npm run build

npx --yes tauri build --bundles app "$@"

./scripts/sign_app.sh
echo "Готово: src-tauri/target/release/bundle/macos/VoiceInput.app"
