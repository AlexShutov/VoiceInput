# Протокол 03 — WebSocket JSON-сообщения

Все JSON-сообщения имеют общий конверт:

```json
{
  "v": 1,
  "type": "message_type",
  "request_id": "опционально uuid строки-коррелятора",
  "ts_ms": 1767225600123,
  "payload": { }
}
```

Правила:
- `v` — обязательное целое = 1; `type` — обязательная строка; `ts_ms` — время отправителя (Unix epoch UTC ms; сервер всегда заполняет); `payload` — объект, специфичный для типа. Для удобства примеров в документации поля payload могут показываться «плоско», но на проводе они лежат внутри `payload`. **Контракт: payload всегда вложенный объект** (это упрощает валидацию и добавление полей). Исключение — бинарные кадры (не JSON).
- Если сообщение является ответом на запрос с `request_id`, ответ содержит тот же `request_id`. Сервер может слать события без `request_id`.
- Неизвестные `type` игнорируются; неизвестные поля внутри `payload` игнорируются. Отсутствие обязательного поля → `error` (`bad_message`).
- Все строковые перечисления — в нижнем регистре. Время — целое число миллисекунд epoch UTC везде, где суффикс `_ms`; длительности в мс — целые.

Общие типы payload:

```jsonc
// TargetRef — текущая цель (используется в hello_ok, target, state)
{
  "mode": "auto" | "pinned",
  "client_id": "uuid | null",
  "name": "MacBook Alex | null",
  "zone": "mac" | "win | null",
  "source_kind": "puck" | "mac_mic" | "win_mic | null",
  "source_id": "puck-01 | client uuid | null",
  "reason": "manual_self | manual_puck_zone | auto_activity | fallback_default | target_offline"
}

// SourceInfo
{ "kind": "puck" | "mac_mic" | "win_mic", "id": "puck-01 | uuid", "online": true, "zone": "mac" | "win" }
```

Состояние хаба (единое для всех):
- `idle` — никто не слушает и не пишет;
- `listening` — активен непрерывный захват для голосовых команд на выбранном источнике;
- `recording` — идёт запись промпта (команда «начало промпта», кнопка или хоткей);
- `processing` — запись завершена, идёт второй проход/сохранение.

---

## 1. Клиент → Сервер (`/ws/client`)

### 1.1 `hello` (обязательно первым, ≤ 2 с после подключения)

```json
{
  "v": 1, "type": "hello", "ts_ms": 1767225600000,
  "payload": {
    "client_id": "7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10",
    "name": "MacBook Pro Alex",
    "os": "macos",                    // "macos" | "windows"
    "zone": "mac",                    // "mac" | "win"
    "app_version": "0.1.0",
    "boot_id": "0b6f0c34-…",          // новый uuid на каждый запуск процесса
    "language": "ru",                 // предпочитаемый язык клиента (сервер может переопределить)
    "preferences": {
      "voice_commands": false         // опционально: хочет ли клиент непрерывные голосовые команды на своём микрофоне
    },
    "capabilities": {
      "audio_capture": true,          // умеет захватывать микрофон и слать PCM
      "archive_upload": true,         // умеет загружать FLAC исходного качества
      "injection": true,              // умеет вставлять текст
      "hotkey_ptt": true
    }
  }
}
```

Сервер валидирует `client_id` (UUID), `os`, `zone`, версию. Отвечает `hello_ok` или `error`+close. Если `client_id` уже подключён — старое соединение закрывается 4403.

### 1.2 `activity` (каждые 1000 мс, пока клиент в сети)

```json
{
  "v": 1, "type": "activity", "ts_ms": 1767225600123,
  "payload": {
    "idle_ms": 420,                   // сколько мс прошло с последнего ввода пользователя (клавиатура/мышь/тачпад)
    "last_input": "keyboard",         // "keyboard"|"mouse"|"trackpad"|"touch"|"other"|"none"
    "screen_locked": false,           // опционально, если ОС позволяет
    "on_ac_power": true               // опционально
  }
}
```
Содержимое нажатий не передаётся. Сервер вычисляет `last_active_at = now - idle_ms` и применяет авто-выбор цели (см. `server/04-routing-clients.md`).

### 1.3 `select_target` (ручной выбор цели)

```json
{
  "v": 1, "type": "select_target", "request_id": "req-1",
  "payload": { "mode": "self" }       // "self" | "auto" | "explicit"
}
```
- `self`: закрепить цель на этом клиенте (`pinned`, `target = этот client_id`).
- `auto`: снять pin, вернуть авто-выбор по активности.
- `explicit`: `{"mode":"explicit","target_client_id":"uuid"}` — выбрать другой клиент (для UI/отладки).
Ответ сервера — `target` (broadcast всем клиентам и в `hello_ok` новым) и, при необходимости, `capture.start`/`capture.stop` источникам.

### 1.4 `set_language`

```json
{ "v": 1, "type": "set_language", "request_id": "req-2",
  "payload": { "language": "en" } }   // "ru" | "en" (пакет en-ru-uk)
```
Сервер меняет язык новых сессий; активная запись продолжается на прежнем языке. Ответ — broadcast `language` и `error`, если язык не поддерживается установленной моделью.

### 1.5 `ptt.start` / `ptt.stop` — локальный хоткей на клиенте

Клиент ловит хоткей (правый Option на Mac / правый Ctrl на Windows, настраивается). При старте шлёт `audio.begin` (см. §1.6) с `activation:"hotkey"` и **сразу начинает слать кадры из локального pre-roll буфера**, не ожидая ответа сервера. Дополнительное сообщение `ptt.start` не нужно — `audio.begin` сам является триггером. При отпускании/повторном нажатии шлёт `audio.end`.

Для отмены (Esc во время записи; если `prompt_id` отсутствует/null — отменяется текущий активный промпт хаба, независимо от источника):

```json
{ "v": 1, "type": "cancel", "payload": { "prompt_id": "0195c1a0-… или null" } }
```

### 1.6 `audio.begin` / `audio.end`

```json
{
  "v": 1, "type": "audio.begin", "ts_ms": 1767225601000,
  "payload": {
    "stream_id": "a1b2c3d4-…",
    "activation": "commands",        // "commands" | "button" | "hotkey"
    "started_reason": "server_request", // "server_request"|"hotkey"|"button"|"motion_wake"|"manual_wake"|"resume"
    "channels": 1,                   // клиент всегда 1 (моно); шайба 2
    "sample_rate": 16000,
    "frame_ms": 20,
    "pre_roll_ms": 250,              // сколько первых мс кадров помечены PRE_ROLL (информативно)
    "resume_of_stream_id": null,     // при докачке буфера после обрыва
    "language_hint": "ru"            // опционально
  }
}
```
После `audio.begin` источник шлёт бинарные кадры (`02-audio-frames.md`). Для `activation:"commands"` поток непрерывный, пока сервер не пришлёт `capture.stop` или источник не уйдёт в сон/офлайн. Для `activation:"hotkey"` сервер сразу создаёт промпт (recording) и шлёт `recording.started`.

```json
{ "v": 1, "type": "audio.end", "payload": { "stream_id": "a1b2c3d4-…", "reason": "hotkey_released" } }
```
Причины `reason`: `hotkey_released|cancelled|sleep|target_changed|error|server_request`.

### 1.6a `button` от клиента (локальный хоткей в режиме активного commands-потока)

Если сервер уже попросил клиента держать непрерывный поток (`activation:"commands"`, см. `capture.start` §2.8), клиент не открывает второй поток по хоткею, а посылает в тот же WS события локального триггера — тот же тип `button`, что и у шайбы (сервер обрабатывает их как button override в активном потоке; команды в этот момент не парсятся):

```json
{ "v": 1, "type": "button", "payload": { "action": "down", "press_id": 3 } }
{ "v": 1, "type": "button", "payload": { "action": "up", "press_id": 3, "hold_ms": 900 } }
```

Если активного commands-потока нет, клиент по хоткею шлёт свежий поток `audio.begin (activation:"hotkey")` (§1.6) и кадры из локального pre-roll.

### 1.7 Подтверждение вставки текста

```json
{
  "v": 1, "type": "text.ack", "request_id": null,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "ok": true,                      // удалось ли вставить
    "method": "clipboard_paste",     // "clipboard_paste"|"unicode_typing"|"clipboard_fallback"
    "error": null                    // строковый код/описание при ok=false
  }
}
```
При `ok=false` сервер помечает промпт `delivery_status="failed"` (текст остаётся в архиве и доступен клиенту через историю/клиенту разрешено оставить текст в буфере обмена).

### 1.8 `ping` / `pong` (JSON-вариант; можно использовать control ping WS)

```json
{ "v": 1, "type": "ping", "payload": { "nonce": 12345 } }
```
Ответ сервера — `pong` с тем же `nonce` и `server_time_ms`.

---

## 2. Сервер → Клиент (`/ws/client`)

### 2.1 `hello_ok`

```json
{
  "v": 1, "type": "hello_ok",
  "payload": {
    "session_id": "srv-ws-…",
    "server_time_ms": 1767225600005,
    "heartbeat_interval_ms": 15000,
    "idle_timeout_ms": 10000,
    "max_frame_bytes": 4096,
    "client_id": "7c0a1f52-…",
    "protocol_version": 1,
    "state": "idle",
    "language": "ru",
    "allowed_languages": ["ru", "en"],
    "target": { /* TargetRef */ },
    "source": { /* SourceInfo | null */ },
    "active_prompt_id": null,
    "server_caps": { "stereo_mics": true, "archive_flac": true, "fts_search": true }
  }
}
```

### 2.2 `target` (broadcast при любом изменении цели/источника)

```json
{ "v": 1, "type": "target", "ts_ms": 1767225600200,
  "payload": { "target": { /* TargetRef */ }, "changed_reason": "auto_activity" } }
```
Все клиенты показывают у себя статус (выбрана ли эта машина, какой источник, pin/auto).

### 2.3 `state` (broadcast всем клиентам и шайбе при смене состояния)

```json
{
  "v": 1, "type": "state", "ts_ms": 1767225601005,
  "payload": {
    "state": "recording",            // "idle"|"listening"|"recording"|"processing"
    "prompt_id": "0195c1a0-…",       // null в idle/listening
    "target_client_id": "7c0a1f52-…",
    "source_kind": "mac_mic",        // или "puck"/"win_mic"
    "source_id": "7c0a1f52-…",
    "zone": "mac",
    "language": "ru",
    "activation": "commands"         // "commands"|"button"|"hotkey"
  }
}
```

### 2.4 `recording.started`

```json
{
  "v": 1, "type": "recording.started", "ts_ms": 1767225601100,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "stream_id": "a1b2c3d4-…",
    "target_client_id": "7c0a1f52-…",
    "target_zone": "mac",
    "source_kind": "puck",
    "source_id": "puck-01",
    "language": "ru",
    "activation": "button",          // "commands"|"button"|"hotkey"
    "started_at_ms": 1767225601098,
    "max_duration_ms": 300000,
    "archive_upload_requested": true // клиенту следует загрузить исходное аудио после финализации
  }
}
```
Клиент запоминает `prompt_id` и (если захватывал локальный микрофон в это время) сохраняет временный файл исходного качества для загрузки.

### 2.5 `recording.finalized`

```json
{
  "v": 1, "type": "recording.finalized", "ts_ms": 1767225605200,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "status": "ready",               // "ready"|"failed"|"cancelled"|"truncated"
    "transcript_id": "0195c1b1-…",
    "text": "… финальный текст …",   // дублирует text для удобства (может быть null)
    "language": "ru",
    "duration_ms": 4120,
    "stream_id": "a1b2c3d4-…",
    "record_start_sample": 800,      // опционально: границы промпта в таймлайне потока (для среза локального архива клиента)
    "record_end_sample": 66720,
    "usage": { "recording_ms": 4120, "asr_audio_ms": 4120 },
    "archived": true,                // архивный аудио-ассет уже создан сервером из потока
    "archive_upload_expected": true, // ждём/приняли ли upload от клиента
    "error": null
  }
}
```
Затем отдельным сообщением приходит `text` для вставки (если статус ready).

### 2.6 `text` (финальный текст для вставки)

```json
{
  "v": 1, "type": "text", "ts_ms": 1767225605210,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "transcript_id": "0195c1b1-…",
    "text": "Открой …",
    "language": "ru",
    "final": true,
    "inject": true,                  // вставить в активное приложение (иначе только показать/скопировать)
    "mode": "paste",                 // предпочтительный способ: "paste"|"type"
    "created_at_ms": 1767225605200
  }
}
```
Клиент обязан ответить `text.ack`. Сервер считает доставку завершённой по ack; при отсутствии ack через 5 с — предупреждение в лог, статус `delivery_status="unknown"` (не повторять вслепую).

### 2.7 `preview` (необязательный live-текст для UI/экрана шайбы)

```json
{ "v": 1, "type": "preview", "ts_ms": 1767225602100,
  "payload": { "prompt_id": "0195c1a0-…", "text": "Открой …", "language": "ru" } }
```
Частота ≤ 5 Гц на получателя (сервер троттлит). Клиент показывает в HUD/меню; в документ не вставляет (если пользователь не включил «живую печать» отдельно — вне MVP).

### 2.8 `capture.start` / `capture.stop` (сервер управляет захватом микрофона клиента)

```json
{
  "v": 1, "type": "capture.start", "ts_ms": 1767225600500,
  "payload": {
    "stream_id": "b2c3d4e5-…",       // сервер генерирует для серверно-инициированного потока
    "activation": "commands",        // клиент должен непрерывно слать PCM, пока не придёт capture.stop
    "channels": 1, "sample_rate": 16000, "frame_ms": 20,
    "language": "ru",
    "pre_roll_ms": 250
  }
}
```
Клиент включает захват микрофона и шлёт `audio.begin` с этим `stream_id` (эхо) и кадры. Если микрофон недоступен/нет разрешения — шлёт `error` (`mic_unavailable`) и не шлёт кадры; сервер выбирает фолбэк-источник или остаётся в idle.

```json
{ "v": 1, "type": "capture.stop", "ts_ms": 1767225609000,
  "payload": { "stream_id": "b2c3d4e5-…", "reason": "target_changed" } }
```
Причины: `target_changed`, `puck_priority`, `commands_disabled`, `server_shutdown`, `error`. После `capture.stop` клиент шлёт `audio.end` (если ещё шёл поток) и выключает микрофон.

### 2.9 `language`

```json
{ "v": 1, "type": "language", "payload": { "language": "ru", "allowed": ["ru","en"] } }
```

### 2.10 `error`

```json
{ "v": 1, "type": "error", "request_id": "req-1",
  "payload": { "code": "no_target", "message": "No online target client", "details": {} } }
```
Коды — см. `05-errors-conventions.md`.

### 2.11 `pong`

```json
{ "v": 1, "type": "pong", "request_id": null,
  "payload": { "nonce": 12345, "server_time_ms": 1767225600150 } }
```

---

## 3. Шайба → Сервер (`/ws/puck`)

Шайба шлёт те же конверты `{v,type,payload}`, плюс бинарные аудио-кадры. После глубокого сна шайба открывает **новое** WS-соединение и снова шлёт `hello`.

### 3.1 `hello`

```json
{
  "v": 1, "type": "hello", "ts_ms": 1767225600000,
  "payload": {
    "device_id": "puck-01",
    "name": "Puck Desk",
    "hardware": "waveshare_esp32s3_lcd185b",
    "fw_version": "0.1.0",
    "boot_id": "77aa…",
    "awake_reason": "motion",        // "cold_boot"|"button"|"touch"|"motion"|"charging"|"manual"|"wifi_reconnect"
    "zone": "mac",                   // "mac"|"win"
    "power_state": "pre_armed",      // "awake"|"pre_armed"
    "battery": { "percent": 87, "charging": true, "voltage_mv": 4020 },
    "capabilities": { "stereo": true, "mic_channels": 2, "screen": true, "touch": true, "imu_wake": true, "ble": true },
    "activation_caps": ["commands", "button"]
  }
}
```

### 3.2 `zone.set` (тап по сектору на экране шайбы)

```json
{ "v": 1, "type": "zone.set", "payload": { "zone": "win", "source": "touch_sector" } }
```
Сервер обновляет привязку шайбы к зоне и (по правилам роутинга) ставит цель/источник на клиент этой зоны (pin), шлёт `zone.updated` шайбе и `target` клиентам. Если клиент зоны офлайн — `zone.updated` с `target_online=false`, шайба показывает предупреждение.

### 3.3 `button` (кнопка)

```json
{ "v": 1, "type": "button", "payload": { "action": "down", "press_id": 12 } }
{ "v": 1, "type": "button", "payload": { "action": "up", "press_id": 12, "hold_ms": 1320 } }
```
Семантика зависит от активного потока:
- поток не открыт (шайба проснулась кнопкой): шайба сразу открывает WS, шлёт `hello`, затем `button.down`, затем `audio.begin` с `activation:"button"` и шлёт кадры из pre-roll; на отпускание — `audio.end` + `button.up`.
- поток `activation:"commands"` уже активен (непрерывное прослушивание): `button.down` заставляет сервер начать запись промпта с текущего сэмпла потока (кнопочный override, фразы не парсятся), `button.up` — закончить запись и продолжить listening.
- долгое нажатие (≥ 2 с) может использоваться для локальных действий шайбы (mute/сон/меню) — сервер получает `button` с `hold_ms`; прошивка решает по конфигу.

### 3.4 `mute.set`

```json
{ "v": 1, "type": "mute.set", "payload": { "muted": true } }
```

### 3.5 `battery` (периодически раз в 60 с и при изменении)

```json
{ "v": 1, "type": "battery", "payload": { "percent": 86, "charging": false, "voltage_mv": 3980 } }
```

### 3.6 `audio.begin` / `audio.end`

То же, что у клиента (§1.6), но `channels` = 2 (stereo MIC1/MIC2), `pre_roll_ms` до 2000, `activation` = `"commands"` или `"button"`:
```json
{
  "v": 1, "type": "audio.begin", "payload": {
    "stream_id": "c3d4e5f6-…",
    "activation": "button",
    "started_reason": "button",
    "channels": 2, "sample_rate": 16000, "frame_ms": 20,
    "pre_roll_ms": 1000
  }
}
```
При докачке буфера после реконнекта: `audio.begin` с тем же/новым `resume_of_stream_id` и `started_reason:"resume"`; кадры продолжают таймлайн с флагом `DISCONTINUITY` при пропуске.

### 3.7 `ping` / `pong` (JSON-вариант)

Аналогично клиенту; шайба может использовать control ping esp_websocket_client.

---

## 4. Сервер → Шайба (`/ws/puck`)

### 4.1 `hello_ok`

Общие поля как у клиента (§2.1) плюс puck-специфика:
```json
{
  "v": 1, "type": "hello_ok",
  "payload": {
    "session_id": "srv-ws-puck-…",
    "server_time_ms": 1767225600010,
    "heartbeat_interval_ms": 15000,
    "idle_timeout_ms": 60000,
    "max_frame_bytes": 4096,
    "device_id": "puck-01",
    "state": "idle",
    "language": "ru",
    "allowed_languages": ["ru", "en"],
    "zone": "mac",
    "target": { /* TargetRef */ },
    "muted": false,
    "activation_config": {
      "commands_enabled": true,       // шайбе разрешено непрерывное прослушивание команд, когда она активный источник
      "button_enabled": true,
      "screen_timeout_s": 15,
      "voice_listen_requires_usb": true // в батарейном режиме прошивка сама решает по политике питания
    },
    "server_caps": { "stereo_mics": true }
  }
}
```

### 4.2 `capture.start` / `capture.stop`

Сервер решает, что шайба становится активным источником для голосовых команд (только когда: шайба онлайн, её зона совпадает с зоной цели, цель онлайн и это выбранный источник). Шайба начинает поток `audio.begin activation=commands`:
```json
{ "v": 1, "type": "capture.start", "payload": {
  "stream_id": "d4e5f6a7-…", "activation": "commands",
  "channels": 2, "sample_rate": 16000, "frame_ms": 20,
  "language": "ru", "pre_roll_ms": 1000 } }
```
Если шайба спит (батарея, WoM), сервер не может её разбудить по Wi-Fi (см. `device_s3/03`); будит пользователь движением/кнопкой. На USB шайба может держать соединение и принимать `capture.start`.

`capture.stop {stream_id, reason}` — шайба заканчивает поток (`audio.end`) и может уснуть по своей политике.

### 4.3 `zone.updated`

```json
{ "v": 1, "type": "zone.updated", "payload": {
  "zone": "win", "target_client_id": "uuid-win", "target_online": true, "pinned": true } }
```

### 4.4 `state`, `preview`, `text`, `config`, `error`, `pong`

- `state` — как §2.3 (для LED/экрана шайбы).
- `preview` — как §2.7 (экран может показывать частичный текст; троттлинг ≤ 2 Гц для шайбы).
- `text` — финальный текст для показа на экране (опционально, обрезать до ~120 символов на устройстве): `{prompt_id, text, final:true}`.
- `config` — динамическое обновление настроек экрана/подсветки/таймаута (например, `screen_timeout_s`, `brightness`); шайба применяет и сохраняет в NVS.
- `error`, `pong` — как у клиента.

---

## 5. Полный жизненный цикл записи (пример)

**Кнопочный режим на шайбе (сон → пробуждение → запись → текст):**
1. Шайба спит (WoM вооружён). Пользователь берёт со стола → WoM INT → MCU просыпается, экран загорается, Wi-Fi поднимается; шайба открывает WS, шлёт `hello (awake_reason:"motion")`.
2. Сервер: `hello_ok` (state=idle/listening, target=mac, zone=mac).
3. Пользователь жмёт кнопку: шайба шлёт `button.down`, затем `audio.begin (activation:"button", channels:2, pre_roll_ms:1000)` и бинарные кадры (первый с `PRE_ROLL`, `first_sample=0`).
4. Сервер создаёт промпт `prompt_id`, шлёт `state(recording)` всем, `recording.started` клиентам (для архива), шайбе — `state`.
5. Шайба шлёт `preview` от сервера на экран (опционально). Пользователь жмёт кнопку ещё раз: `audio.end`, `button.up`.
6. Сервер фиксирует конец записи, шлёт `state(processing)`, запускает второй проход TinyASR по обрезанному моно (после BF); сохраняет FLAC stereo + транскрипт в БД; шлёт `recording.finalized`, затем `text` mac-клиенту (цель зафиксирована на старте).
7. Mac-клиент вставляет текст и шлёт `text.ack`. Сервер шлёт `state(idle)`.
8. Шайба кладёт на стол → нет движения/активности → экран гаснет, WS закрывается, глубокий сон с WoM.

**Команды с непрерывным прослушиванием на шайбе (USB):**
1. Шайба онлайн, сервер шлёт `capture.start (activation:"commands")`; шайба шлёт `audio.begin (activation:"commands")` и непрерывные кадры.
2. Сервер держит live-сессию TinyASR на моно-потоке (BF), детектит «начало промпта» в partial/commit → `state(recording)`, `recording.started` (создаётся prompt).
3. «…промпт…», «конец промпта» → обрезка аудио по word timestamps, `audio.end` не нужен (поток продолжается), сервер шлёт `state(processing)` и после второго прохода `text` + `state(listening)`.
4. При смене цели (например, пользователь сел за Windows и выбрал сектор `win` или авто по активности) сервер шлёт шайбе `capture.stop`/новый `capture.start` по необходимости; шайба остаётся источником только если её зона совпадает с зоной цели.

---

## 6. Валидация и обязательные поля (сводка)

| Сообщение | Обязательные поля payload | Отправитель |
|---|---|---|
| `hello` (client) | `client_id`, `name`, `os`, `zone`, `boot_id` | клиент |
| `hello` (puck) | `device_id`, `fw_version`, `boot_id`, `zone`, `battery.percent` | шайба |
| `activity` | `idle_ms` | клиент |
| `select_target` | `mode` (`self`/`auto`/`explicit`; для explicit — `target_client_id`) | клиент |
| `set_language` | `language` | клиент |
| `audio.begin` | `stream_id`, `activation`, `channels`, `sample_rate`, `frame_ms` | клиент/шайба |
| `audio.end` | `stream_id`, `reason` | клиент/шайба |
| `zone.set` | `zone` | шайба |
| `button` | `action` | шайба (или клиент в активном commands-потоке) |
| `text.ack` | `prompt_id`, `ok` | клиент |
| `cancel` | `prompt_id` (опц.; по умолчанию — активный) | клиент/шайба(экран) |

Невалидное сообщение: сервер шлёт `error` (`bad_message`, с `details.field`), соединение не закрывает (кроме повторных нарушений > 10 подряд → close 1008).

## 7. Резерв на будущее (не реализуется в MVP)

- `type:"prompt.kind"` в `recording.started`: `"dictation"|"ambient"`; для ambient `target_client_id=null`, `zone="room"`.
- `activation:"ambient"` для комнатных узлов.
- `hello.capabilities.ambient=true`, `audio.begin.activation:"ambient"` (непрерывный поток моно 16 кГц для Pi 5 хаба).
- `type:"sync.cursor"` для синхронизации архивов MacBook ↔ Pi 5.
- Поля TLS/шифрования не меняют JSON-сообщения (только транспорт `wss://`).

Эти имена зарезервированы, чтобы будущий ambient-хаб не ломал протокол v1.
