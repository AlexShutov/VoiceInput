#!/usr/bin/env bash
# Создаёт постоянный self-signed сертификат подписи кода в отдельном keychain (один раз),
# чтобы designated requirement не менялся между пересборками и macOS TCC не сбрасывал разрешения.
# Всё неинтерактивно: отдельный keychain с известным паролем и partition list, без GUI-запросов.
set -euo pipefail

IDENTITY_NAME="${VOICEINPUT_SIGNING_CN:-VoiceInput Self-Signed}"
P12_PASSWORD="voiceinput"
WORK_DIR="${HOME}/Library/Application Support/com.alex.voiceinput.mac/signing"
KCHAIN="$WORK_DIR/voiceinput-signing.keychain-db"
KEY="$WORK_DIR/voiceinput-signing.key"
CRT="$WORK_DIR/voiceinput-signing.crt"
P12="$WORK_DIR/voiceinput-signing.p12"
LOGIN_KCHAIN="${HOME}/Library/Keychains/login.keychain-db"

mkdir -p "$WORK_DIR"

have_apple_dev() {
  security find-identity -v -p codesigning 2>/dev/null | grep -q '"Apple Development:'
}

have_self_in_custom() {
  [ -f "$KCHAIN" ] && security find-identity -p codesigning "$KCHAIN" 2>/dev/null | grep -qF "\"${IDENTITY_NAME}\""
}

ensure_search_list() {
  # Добавляет наш keychain в пользовательский список поиска, сохраняя остальные (для codesign без GUI-запроса).
  local current
  current="$(security list-keychains -d user 2>/dev/null | sed -e 's/^[[:space:]]*"//' -e 's/"[[:space:]]*$//')"
  if printf '%s\n' "$current" | grep -qF "$KCHAIN"; then
    return 0
  fi
  local args=("$KCHAIN")
  while IFS= read -r line; do
    [ -n "$line" ] && [ "$line" != "$KCHAIN" ] && args+=("$line")
  done <<< "$current"
  security list-keychains -d user -s "${args[@]}" >/dev/null 2>&1 || true
}

if have_apple_dev; then
  echo "Найден Apple Development сертификат:"
  security find-identity -v -p codesigning | grep '"Apple Development:' || true
  exit 0
fi

if [ ! -f "$CRT" ] || [ ! -f "$KEY" ]; then
  echo "Генерируем self-signed сертификат '$IDENTITY_NAME'…"
  openssl req -x509 -newkey rsa:2048 -keyout "$KEY" -out "$CRT" -days 3650 -nodes \
    -subj "/CN=${IDENTITY_NAME}" \
    -addext "keyUsage=digitalSignature" \
    -addext "extendedKeyUsage=codeSigning" \
    -addext "basicConstraints=critical,CA:FALSE" >/dev/null 2>&1
  chmod 600 "$KEY"
fi

# PKCS#12 для импорта: системный LibreSSL (/usr/bin/openssl) даёт совместимый с security import файл.
P12_OPENSSL="/usr/bin/openssl"
[ -x "$P12_OPENSSL" ] || P12_OPENSSL="openssl"
if ! "$P12_OPENSSL" pkcs12 -export -inkey "$KEY" -in "$CRT" -out "$P12" -name "$IDENTITY_NAME" -passout "pass:${P12_PASSWORD}" >/dev/null 2>&1; then
  openssl pkcs12 -export -legacy -inkey "$KEY" -in "$CRT" -out "$P12" -name "$IDENTITY_NAME" -passout "pass:${P12_PASSWORD}" >/dev/null 2>&1
fi

if ! have_self_in_custom; then
  echo "Создаём отдельный keychain и импортируем сертификат…"
  security delete-keychain "$KCHAIN" >/dev/null 2>&1 || true
  security create-keychain -p "$P12_PASSWORD" "$KCHAIN"
  security unlock-keychain -p "$P12_PASSWORD" "$KCHAIN"
  security import "$P12" -k "$KCHAIN" -P "$P12_PASSWORD" -T /usr/bin/codesign -T /usr/bin/security -A >/dev/null 2>&1 || \
    security import "$P12" -k "$KCHAIN" -P "$P12_PASSWORD" >/dev/null 2>&1 || true
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$P12_PASSWORD" "$KCHAIN" >/dev/null 2>&1 || true
fi

# Keychain должен быть разблокирован и в списке поиска (иначе codesign может ждать GUI-запрос).
security unlock-keychain -p "$P12_PASSWORD" "$KCHAIN" >/dev/null 2>&1 || true
ensure_search_list

if ! have_self_in_custom; then
  echo "ВНИМАНИЕ: сертификат не найден в $KCHAIN." >&2
  exit 1
fi
echo "Сертификат подписи готов:"
security find-identity -p codesigning "$KCHAIN" | grep -F "\"${IDENTITY_NAME}\"" 2>/dev/null || security find-identity -p codesigning "$KCHAIN" || true
