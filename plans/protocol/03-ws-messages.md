# Протокол 03 — WebSocket JSON-сообщения

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы "Store archive on puck" — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.


> **Редакция 2027-01-01 (выбор приёмника с шайбы):** сервер отдаёт шайбе список известных приёмников (`hello_ok.devices` и broadcast `devices.list` с полями `client_id,name,os,zone,online,selected`) и принимает от шайбы `select_target {mode:"explicit",target_client_id,source:"puck_touch"}`; новый `TargetRef.reason` — `manual_puck_receiver`; шайба хранит `selected_client_id` в NVS. `zone.set` остаётся legacy-совместимым (UI шайбы перешёл на кольцо приёмников). Подробно — §1.3, §3.2, §4.1, §4.5.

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
  "reason": "manual_self | manual_explicit | manual_puck_zone | manual_puck_receiver | auto_activity | fallback_default | target_offline"
}

// SourceInfo
{ "kind": "puck" | "mac_mic" | "win_mic", "id": "puck-01 | uuid", "online": true, "zone": "mac" | "win" }
```

Состояние хаба (единое для всех):
- `idle` — никто не слушает и не пишет;
- `listening` — активен непрерывный захват для голосовых команд на выбранном источнике;
- `recording` — идёт запись промпта (команда "start prompt", кнопка или хоткей);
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
    "language": "en",                 // предпочитаемый язык клиента; в MVP голос всегда en (D21), раскладка клавиатуры не влияет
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

Сервер валидирует `client_id` (UUID), `os`, `zone`, версию. Отвечает `hello_ok` или `error`+close. Если `client_id` уже подключён — старое соединение закрывается 4403. `preferences.voice_commands` — желание клиента включить непрерывные голосовые команды на своём микрофоне; явное значение приоритетнее серверного дефолта `listen_when_no_puck_commands_enabled`; меняется в рантайме через `preferences.set` (§1.1a).

### 1.1a `preferences.set` — изменение настроек клиента в рантайме

```json
{ "v": 1, "type": "preferences.set", "request_id": "req-0",
  "payload": { "voice_commands": true } }
```
Применяется сразу (без реконнекта): если клиент — выбранный источник и `voice_commands=true` → сервер шлёт `capture.start (commands)`; при `false` → `capture.stop {reason:"commands_disabled"}` (не во время активной записи — §2.8). Опционально `language` (действует как `set_language`). Ответ — broadcast `state`, при ошибке `error`. То же сообщение шлёт и шайба (разрешение/запрет режима ожидания голосовых команд (opt-in) по её политике питания, §3.8).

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
- `self`: закрепить таргет ввода на этом клиенте (`mode:"pinned"` — техническое имя поля, `target = этот client_id`).
- `auto`: снять закрепление таргета ввода, вернуть авто-выбор по активности. Закрепление также **автосбрасывается сервером при офлайне закреплённого клиента** (сервер возвращается к авто-выбору); TTL нет.
- `explicit`: `{"mode":"explicit","target_client_id":"uuid"}` — выбрать другой клиент (для UI/отладки). С шайбы (`/ws/puck`) разрешён только `mode:"explicit"` (`target_client_id` обязателен; рекомендуется `source:"puck_touch"`); сервер валидирует известный `client_id` (ошибка `unknown_client`/`bad_message`), ставит закреплённый таргет с причиной `manual_puck_receiver`, сохраняет `pucks.selected_client_id` в реестре/БД, обновляет `puck.zone` по зоне выбранного клиента и рассылает `target`, `devices.list` (selected/online) и совместимый `zone.updated`. Если выбранный клиент офлайн — принимается (известный клиент), `target` с офлайн-статусом/предупреждением; при возврате клиента сервер восстанавливает закрепление на выбранный приёмник (см. server/04). `mode:"self"/"auto"` с шайбы → `error bad_message`.
Ответ сервера — `target` (broadcast всем клиентам/шайбам и в `hello_ok` новым), при необходимости `capture.start`/`capture.stop` источникам.

### 1.4 `set_language`

```json
{ "v": 1, "type": "set_language", "request_id": "req-2",
  "payload": { "language": "en" } }   // "en" (пакет en-ru-uk)
```
Сервер меняет язык новых сессий; активная запись продолжается на прежнем языке. Ответ — broadcast `language` и `error`, если язык не поддерживается установленной моделью.

### 1.5 Локальный хоткей на клиенте (PTT)

Клиент ловит хоткей (правый Option на Mac / правый Ctrl на Windows, настраивается; режимы hold / двойной тап toggle / both). Отдельных сообщений `ptt.*` нет: при старте клиент шлёт `audio.begin` (см. §1.6) с `activation:"hotkey"` и **сразу начинает слать кадры из локального pre-roll буфера**, не ожидая ответа сервера, — `audio.begin` сам является триггером; при остановке шлёт `audio.end`. Цель такой записи — сам клиент (one-shot, инвариант 5), даже если текущая цель/источник — другие.

Для отмены (Esc во время записи; если `prompt_id` отсутствует/null — отменяется текущий активный промпт хаба, независимо от источника; клиент, у которого был свой fresh-поток, дополнительно шлёт `audio.end {reason:"cancelled"}`):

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
    "language_hint": "en"            // опционально
  }
}
```
После `audio.begin` источник шлёт бинарные кадры (`02-audio-frames.md`). Для `activation:"commands"` поток непрерывный, пока сервер не пришлёт `capture.stop` или источник не уйдёт в сон/офлайн. Для `activation:"hotkey"`/`"button"` сервер сразу создаёт промпт (recording) и шлёт `recording.started`; цель промпта — триггер (one-shot, §1.6a).

```json
{ "v": 1, "type": "audio.end", "payload": { "stream_id": "a1b2c3d4-…", "reason": "hotkey_released" } }
```
Причины `reason`: `hotkey_released|button_released|cancelled|sleep|muted|target_changed|error|server_request`.

### 1.6a `button` — локальный триггер (кнопка шайбы, хоткей клиента в активном commands-потоке)

Если сервер уже попросил источник держать непрерывный поток (`activation:"commands"`, см. `capture.start` §2.8), источник не открывает второй поток, а посылает в тот же WS события локального триггера `button`; сервер обрабатывает их как button override в активном потоке (запись вырезается из кольца потока; команды в этот момент не парсятся). Единая семантика для шайбы и клиентов:

| `action` | Когда отправляется | Действие сервера |
|---|---|---|
| `tap` | один завершённый жест toggle: у клиента в режиме `both` — **двойной тап** (одиночный тап ничего не делает); в режиме toggle — одиночное нажатие; у шайбы — legacy-эквивалент toggle | переключает запись: нет записи → начать; запись, начатая этим источником кнопкой/хоткеем → закончить |
| `down` | в момент нажатия (шайба: press-down шайбы, дебаунс 20–50 мс; клиенты hold) | начать запись сразу; если шайба в toggle-latched — остановить запись (следующее нажатие) |
| `up` | отпускание (с `hold_ms` и опциональным `gesture:"toggle"|"push_to_talk"`) | у шайбы: `gesture:"push_to_talk"` — закончить запись (PTT), `gesture:"toggle"` — оставить запись (toggle latch); у клиентов hold — закончить запись, начатую этим `press_id` |

```json
{ "v": 1, "type": "button", "payload": { "action": "down", "press_id": 4 } }
{ "v": 1, "type": "button", "payload": { "action": "up", "press_id": 4, "hold_ms": 140, "gesture": "toggle" } }
{ "v": 1, "type": "button", "payload": { "action": "up", "press_id": 5, "hold_ms": 1250, "gesture": "push_to_talk" } }
```

- Режим `toggle|hold` — настройка источника (прошивка/клиент); сервер реагирует на `action` и (для шайбы) на `gesture`/`hold_ms`. Шайба: press-down сразу стартует запись и будит экран; порог `button_ptt_threshold_ms` (~600 мс) определяет жест: короткое нажатие = toggle (запись продолжается после отпускания до следующего нажатия), долгое удержание = push-to-talk (стоп на отпускании). При активном toggle следующее нажатие (`down`) сразу останавливает промпт.
- Старое правило «долгое нажатие ≥ `button_long_press_ms` = 2000 мс — только локальное действие (экран/сон/mute), не отменяет запись» **убрано**: долгое удержание в кнопочной записи = PTT. `cancel` используется только явной отменой (Esc на клиенте/команда отмены). На USB фразы работают в ambient; кнопочные жесты на USB работают при `button_talk_on_usb=true` (подтверждено 2027-01-01) с приоритетом кнопки: промпт, начатый кнопкой (`activation:"button"`), отключает фразовые команды ("start prompt"/"end prompt" — обычный текст владельца, стоп кнопкой), нажатие кнопки во время фоновый промпта сразу его останавливает, после кнопочного промпта фразы снова активны.
- Если активного commands-потока нет, источник по первому `tap`/`down` открывает свежий поток `audio.begin (activation:"button"|"hotkey")` и шлёт кадры из pre-roll; второй `tap`/`up` закрывает поток `audio.end {reason:"button_released"|"hotkey_released"}`.
- Для fresh-потока цель промпта — триггер (one-shot): зона шайбы / сам клиент.

### 1.7 Подтверждение вставки текста

```json
{
  "v": 1, "type": "text.ack", "request_id": null,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "ok": true,                      // удалось ли вставить
    "method": "clipboard_paste",     // "clipboard_paste"|"unicode_typing"|"clipboard_fallback"
    "duplicate": false,              // true, если этот prompt_id уже был вставлен (идемпотентность/повторный text; переотправка после реконнекта не делается, D20)
    "error": null                    // строковый код/описание при ok=false
  }
}
```
При `ok=false` сервер помечает промпт `delivery_status="failed"` (текст остаётся в архиве и доступен клиенту через историю/клиенту разрешено оставить текст в буфере обмена). При `ok=true` (в т.ч. `duplicate=true`) — `delivered`.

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
    "language": "en",
    "allowed_languages": ["en"],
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
    "language": "en",
    "activation": "commands",        // "commands"|"button"|"hotkey"
    "source_lost": false,            // опц.: запись ждёт возобновления потока источника (grace resume_grace_ms)
    "finalizing": 0                  // опц.: число промптов в фоновой финализации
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
    "language": "en",
    "activation": "button",          // "commands"|"button"|"hotkey"
    "target_reason": "trigger",      // "current"|"trigger" — цель от текущего маршрута или от триггера (one-shot)
    "started_at_ms": 1767225601098,
    "max_duration_ms": 300000,
    "archive_upload_requested": true // клиенту следует загрузить исходное аудио после финализации
  }
}
```
Клиент запоминает `prompt_id` и (если захватывал локальный микрофон в это время) сохраняет временный файл исходного качества для загрузки. Загрузка выполняется после `recording.finalized` со `status=ready`.

### 2.5 `recording.finalized`

```json
{
  "v": 1, "type": "recording.finalized", "ts_ms": 1767225605200,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "status": "ready",               // "ready"|"failed"|"cancelled"; усечение — отдельный флаг
    "truncated": false,              // true при source_lost / лимите длины
    "delivery_status": "pending",    // "pending"|"delivered"|"failed"|"unknown"|"no_target"|"not_required"
    "transcript_id": "0195c1b1-…",
    "text": "… финальный текст …",   // дублирует text для удобства (может быть null)
    "language": "en",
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
Затем отдельным сообщением приходит `text` для вставки **целевому клиенту** (если статус ready); шайбе отдельное `text` в MVP не отправляется — шайба показывает финальный текст из поля `text` сообщения `recording.finalized` (§4.4). `recording.finalized` шлётся **всегда** (клиентам и шайбе), в том числе для пустой/слишком короткой записи (`status:"cancelled"`, `error.code="empty_audio"`) и при `source_lost` после grace (`status:"ready", truncated:true`); при graceful shutdown сервера активная запись финализируется как `status:"ready", truncated:true, error.code:"server_shutdown"` перед close 4413.

### 2.6 `text` (финальный текст для вставки)

```json
{
  "v": 1, "type": "text", "ts_ms": 1767225605210,
  "payload": {
    "prompt_id": "0195c1a0-…",
    "transcript_id": "0195c1b1-…",
    "text": "Открой …",
    "language": "en",
    "final": true,
    "inject": true,                  // вставить в активное приложение (иначе только показать/скопировать)
    "mode": "paste",                 // предпочтительный способ: "paste"|"type"
    "created_at_ms": 1767225605200
  }
}
```
Поле `auto_enter` (опционально, по умолчанию `false`, в JSON опускается при false): сервер выставляет `true`, если промпт завершён голосовой командой "end prompt and enter" (варианты `end prompt/промта/промт/промпт и ввод` / `… ввод`); целевой клиент после успешной вставки финального текста нажимает Enter (клавиша Return без модификаторов). Для шайбы не используется: её финал приходит в `recording.finalized` (без поля), шайба Enter не нажимает. Если пользователь уже нажал Enter во время preview (текст отправлен из поля), клиент помечает preview отправленным и финальный `text` не вставляет повторно и Enter не нажимает дополнительно. Клиент обязан ответить `text.ack`. Статусы: `delivered` — ack `ok=true`; `failed` — ack `ok=false` или цель офлайн/очередь недоступна (`delivery_error` = `target_offline` или код из ack); `unknown` — нет ack 5 с (предупреждение в лог, вслепую не повторять); `no_target` — цели не было. **Повторная доставка после реконнекта не выполняется (решение D20):** при `hello_ok` сервер не пересылает старые `text` (ни `pending`, ни `unknown`); клиент может дедуплицировать по `prompt_id` в памяти (без диска) для идемпотентности повторного/дублирующего `text`, отвечая ack `ok:true, duplicate:true`.

### 2.7 `preview` (необязательный live-текст для UI/экрана шайбы)

```json
{ "v": 1, "type": "preview", "ts_ms": 1767225602100,
  "payload": { "prompt_id": "0195c1a0-…", "text": "Открой …", "language": "en" } }
```
Частота ≤ 5 Гц на получателя (сервер троттлит; для шайбы ≤ 2 Гц). Клиент **печатает `preview` в фокусном поле по мере диктовки** (live-typing включён в MVP mac-клиента; финальный `text` заменяет preview без дублей); без фокуса/при выключенном live-typing — показывает в HUD/меню, в документ не вставляет. Шайба показывает partial на экране.

### 2.8 `capture.start` / `capture.stop` (сервер управляет захватом микрофона клиента)

```json
{
  "v": 1, "type": "capture.start", "ts_ms": 1767225600500,
  "payload": {
    "stream_id": "b2c3d4e5-…",       // сервер генерирует для серверно-инициированного потока
    "activation": "commands",        // клиент должен непрерывно слать PCM, пока не придёт capture.stop
    "channels": 1, "sample_rate": 16000, "frame_ms": 20,
    "language": "en",
    "pre_roll_ms": 250
  }
}
```
Клиент включает захват микрофона и шлёт `audio.begin` с этим `stream_id` (эхо) и кадры. Если микрофон недоступен/нет разрешения — шлёт `error` (`mic_unavailable`) и не шлёт кадры; сервер выбирает фолбэк-источник или остаётся в idle.

```json
{ "v": 1, "type": "capture.stop", "ts_ms": 1767225609000,
  "payload": { "stream_id": "b2c3d4e5-…", "reason": "target_changed" } }
```
Причины: `target_changed`, `puck_priority`, `commands_disabled`, `muted`, `server_shutdown`, `error`. После `capture.stop` клиент шлёт `audio.end` (если ещё шёл поток) и выключает микрофон. Правило: сервер **не шлёт** `capture.stop` потоку, на котором идёт активная запись (цель зафиксирована), — остановка откладывается до `recording.finalized`; клиент, получивший `capture.stop` во время записи, продолжает кадры до `recording.finalized` (или 5 с), затем шлёт `audio.end`.

### 2.9 `language`

```json
{ "v": 1, "type": "language", "payload": { "language": "en", "allowed": ["en"] } }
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
    "language": "en",                // в MVP всегда en (D21); переключатель языка — опционально позже
    "power_state": "pre_armed",      // "awake"|"pre_armed"
    "power_source": "usb",           // "usb"|"battery" — влияет на разрешение commands-потока (§4.2)
    "preferences": { "voice_commands": true }, // разрешает ли шайба режим ожидания голосовых команд (opt-in) сейчас (политика питания)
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
Сервер обновляет привязку шайбы к зоне и (по правилам роутинга) ставит таргет ввода/источник на клиент этой зоны (закреплённый таргет ввода — снимается только `select_target auto` или автосбросом при офлайне клиента; кнопка шайбы закрепление не ставит, §1.6a), шлёт `zone.updated` шайбе и `target` клиентам. Если клиент зоны офлайн — `zone.updated` с `target_online=false`, шайба показывает предупреждение.
Legacy-путь: новый UI шайбы выбирает конкретный приёмник через `select_target explicit` (§1.3); сервер продолжает принимать `zone.set` от старых прошивок/CLI и трактует его как выбор онлайн-клиента этой зоны (приоритет последний активный), сохраняя прежнюю семантику pin `manual_puck_zone`.

### 3.3 `button` (кнопка шайбы)

Семантика `action` (`tap|down|up`) — общая, см. §1.6a. По умолчанию кнопка шайбы работает в режиме toggle: первое `tap` стартует запись, повторное `tap` останавливает; режим hold (`down`/`up`) включается настройкой.

```json
{ "v": 1, "type": "button", "payload": { "action": "tap", "press_id": 12, "hold_ms": 140 } }
{ "v": 1, "type": "button", "payload": { "action": "down", "press_id": 13 } }
{ "v": 1, "type": "button", "payload": { "action": "up", "press_id": 13, "hold_ms": 1320 } }
```
Семантика зависит от активного потока:
- поток не открыт (шайба проснулась кнопкой или в PRE_ARMED): по первому `tap`/`down` шайба сразу открывает WS (если не открыт), шлёт `hello`, затем `audio.begin` с `activation:"button"` и шлёт кадры из pre-roll (если WS ещё не готов — кадры копятся в буфере дозагрузки и досылаются после `hello_ok`); `tap`/`up` отправляются после `hello_ok`, до `audio.begin`; второе `tap`/`up` — `audio.end {reason:"button_released"}`.
- поток `activation:"commands"` уже активен: для **клиента** в этом потоке `tap`/`down` — кнопочный override (запись из кольца, фразы не парсятся), повторное `tap`/`up` — закончить и продолжить listening. Для шайбы на USB кнопочный override не используется (запись стартует/стопорится только фразами; кнопка запись не запускает); на батарее commands-потока нет и кнопка открывает свежий button-поток (toggle).
- долгое удержание кнопки шайбы (≥ `button_ptt_threshold_ms` ≈ 600 мс) = push-to-talk: запись идёт до отпускания и завершается на `up gesture:"push_to_talk"`; короткое нажатие = toggle до следующего нажатия; старое локальное действие по долгому нажатию ≥2000 мс убрано; на USB кнопка запускает запись при `button_talk_on_usb=true` (подтверждено 2027-01-01), иначе только будит экран; приоритет кнопки: кнопочный промпт отключает фразы, нажатие кнопки в фоновый промпте его останавливает.
- при `muted=true` кнопка запись не стартует (§3.4).

### 3.4 `mute.set`

```json
{ "v": 1, "type": "mute.set", "payload": { "muted": true } }
```
Семантика mute (единая для прошивки и сервера):
- `muted=true`: шайба не начинает и не продолжает аудио-потоки — активный commands-поток завершается `audio.end {reason:"muted"}`, кадры не шлются, `capture.start` игнорируется (ответ `error muted`), кнопка запись не стартует (локальная индикация «mute»). Сервер при получении `mute.set true` останавливает поток шайбы (`capture.stop {reason:"muted"}`), исключает шайбу из кандидатов-источников (фолбэк на локальный микрофон цели) и игнорирует фразы из её потоков; любой `audio.begin` от шайбы в mute → `error muted`.
- `muted=false`: шайба снова кандидат-источник; сервер при необходимости шлёт `capture.start` (правила §4.2).
- Состояние хранится в NVS шайбы и в БД сервера; в `hello_ok.muted` серверное значение — источник истины, шайба применяет его при подключении.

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
    "pre_roll_ms": 0
  }
}
```
`pre_roll_ms` — **фактическая** длина приложенного pre-roll: 1000–2000 после активного/light sleep/pre-armed, **0 после пробуждения из deep sleep** (PSRAM обесточен). При докачке буфера после реконнекта: `audio.begin` с **новым** `stream_id`, `resume_of_stream_id` = старый поток и `started_reason:"resume"`; кадры продолжают `seq`/`first_sample` старого потока, первый кадр — `FIRST|DISCONTINUITY`; сервер ждёт resume до `resume_grace_ms` (90 с). Если сервер не нашёл поток или он не suspended/resumable (grace истёк/сервер перезапущен), он отвечает `error` с `code:"unexpected_message"` (`resume_of_stream_id not found` / `stream is not suspended/resumable`); шайба логирует, показывает тост «промпт не сохранён» и сбрасывает буфер (не долбит resume). Для потока, ещё не анонсированного серверу (`audio.begin` не уходил до обрыва/первого `hello_ok`), шлётся свежий `audio.begin` без `resume_of_stream_id`.

### 3.7 `ping` / `pong` (JSON-вариант)

Аналогично клиенту; шайба может использовать control ping esp_websocket_client.

### 3.8 `set_language`, `cancel`, `preferences.set`

- `set_language {language}` — то же, что §1.4: опционально/позже (в MVP язык голоса всегда `en`, D21; кнопка/языковой бейдж не обязательны); активная запись продолжается на прежнем языке; ответ — broadcast `language`. Фразы-команды только на английском.
- `cancel {prompt_id|null}` — отменяет активный промпт (явная отмена, Esc на клиенте/команда отмены; долгое нажатие кнопки шайбы больше не отменяет); см. §1.5.
- `preferences.set {voice_commands}` — разрешение/запрет режима ожидания голосовых команд (opt-in) по политике питания шайбы (§1.1a).

### 3.9 `error` (шайба → сервер)

```json
{ "v": 1, "type": "error", "payload": {
  "code": "audio_unavailable",
  "message": "voice listen disabled on battery",
  "details": { "reason": "battery_policy" } } }
```
Шайба сообщает об отказе выполнить `capture.start`/`audio.begin`: `audio_unavailable` (режим ожидания голосовых команд (opt-in) запрещено политикой питания, `details.reason:"battery_policy"`, либо микрофон недоступен), `muted` (шайба в mute), а также ошибки локальной валидации. Сервер декодирует `PuckToServer::Error`; при `audio_unavailable`/`muted` от шайбы он **сразу** снимает ожидание `capture.start` и помечает источник недоступным на 5 с, затем немедленно выбирает резервный источник цели (локальный микрофон клиента, если у клиента включён `voice_commands`) — без ожидания таймаута `capture.start` 800 мс. Соединение при этом не закрывается. Молчаливый таймаут 800 мс остаётся только для неотвечающего источника.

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
    "language": "en",
    "allowed_languages": ["en"],
    "zone": "mac",
    "target": { /* TargetRef */ },
    "muted": false,
    "activation_config": {            // ИНФОРМАЦИОННЫЕ значения сервера (константы), не конфиг шайбы:
      "commands_enabled": true,       // шайбе разрешено режим ожидания голосовых команд (opt-in) команд, когда она активный источник
      "button_enabled": true,
      "screen_timeout_s": 15,
      "voice_listen_requires_usb": false // источник истины локальной политики — NVS шайбы; поля лишь подсказка
    },
    "server_caps": { "stereo_mics": true },
    "selected_client_id": "uuid-выбранного-приёмника | null", // сохранённый выбор шайбы (private для этого устройства)
    "devices": [                       // список известных приёмников (см. §4.5; в hello_ok — начальный снимок)
      { "client_id": "7c0a1f52-…", "name": "MacBook Pro Alex", "os": "macos", "zone": "mac", "online": true, "selected": true },
      { "client_id": "b0c1…", "name": "Windows-PC", "os": "windows", "zone": "win", "online": false, "selected": false }
    ]
  }
}
```

### 4.2 `capture.start` / `capture.stop`

Сервер решает, что шайба становится активным источником для голосовых команд (только когда: шайба онлайн, её зона совпадает с зоной цели, цель онлайн и это выбранный источник). Шайба начинает поток `audio.begin activation=commands`:
```json
{ "v": 1, "type": "capture.start", "payload": {
  "stream_id": "d4e5f6a7-…", "activation": "commands",
  "channels": 2, "sample_rate": 16000, "frame_ms": 20,
  "language": "en", "pre_roll_ms": 1000 } }
```
Если шайба спит (батарея, WoM), сервер не может её разбудить по Wi-Fi (см. `device_s3/03`); будит пользователь движением/кнопкой. На USB шайба может держать соединение и принимать `capture.start`. Правило политики питания: сервер шлёт `capture.start` шайбе только если `power_source=="usb"` или шайба сообщила `preferences.voice_commands=true` (hello/`preferences.set`); иначе шайба отвечает `error audio_unavailable {details.reason:"battery_policy"}` и сервер сразу использует локальный микрофон цели. При `muted=true` — `error muted`.

`capture.stop {stream_id, reason}` — шайба заканчивает поток (`audio.end`) и может уснуть по своей политике.

### 4.3 `zone.updated`

```json
{ "v": 1, "type": "zone.updated", "payload": {
  "zone": "win", "target_client_id": "uuid-win", "target_online": true, "pinned": true } }
```

### 4.4 `target`, `language`, `recording.started`, `recording.finalized`, `state`, `preview`, `text`, `config`, `error`, `pong`

Шайба получает те же broadcast-сообщения, что клиенты, с учётом её роли отображения/источника:
- `target` — как §2.2 (цель/зона в UI; предупреждение при офлайн-цели).
- `language` — как §2.9 (в MVP `en`).
- `state` — как §2.3 (состояние хаба, таймер записи, `source_lost`).
- `recording.started` — как §2.4 (создан промпт; шайба запоминает `prompt_id`, показывает запись/таймер).
- `recording.finalized` — как §2.5; **это финал промпта для шайбы**: поле `text` содержит финальный текст (если `status="ready"`), `status`/`error.code` — исход. Шайба показывает текст из этого сообщения 3–5 с (обрезка до ~120 символов на устройстве), при `failed`/`cancelled` — экран ошибки/тост «промпт не сохранён»; ожидание финала ограничено 20 с (дальше тост/ошибка). Отдельное `text` шайбе в MVP не шлётся.
- `preview` — как §2.7 (троттлинг ≤ 2 Гц для шайбы, частичный текст на экране).
- `text` — финальный текст для вставки **только целевому клиенту**; шайбе в MVP не шлётся (парсер шайбы может принять для совместимости/будущего: `{prompt_id, text, final:true}`).
- `config` — сервер в MVP **не отправляет** (поля `activation_config` в `hello_ok` информационные; локальная политика шайбы в NVS); если придёт `{screen_timeout_s?, brightness?, commands_enabled?}` — применить как опциональное дополнение.
- `error`, `pong` — как у клиента; при `error.code="unexpected_message"` в ответ на resume шайба сбрасывает буфер и показывает тост «промпт не сохранён».
- При graceful shutdown сервер финализирует активную запись (`recording.finalized` с `truncated:true, error.code:"server_shutdown"`), рассылает её и шлёт `capture.stop {reason:"server_shutdown"}`, затем закрывает WS с кодом **4413** `server_shutdown` (`01` §5); шайба переподключается с backoff (если бодрствует) или уходит в сон по политике.

### 4.5 `devices.list` — список приёмников ввода для шайбы (и клиентов опционально)

Сервер ведёт реестр подключённых/известных клиентов (приёмников ввода: MacBook, Windows ПК и др.) и присылает шайбе снимок списка при подключении (`hello_ok.devices`, §4.1) и при каждом изменении состава/имени/зоны/онлайна/выбора — broadcast `devices.list` (троттлинг ≤2 Гц, при burst — последний снимок):
```json
{
  "v": 1, "type": "devices.list", "ts_ms": 1767225600300,
  "payload": {
    "revision": 12,
    "selected_client_id": "7c0a1f52-…",   // сохранённый выбор этой шайбы (может быть null/offline)
    "devices": [
      { "client_id": "7c0a1f52-…", "name": "MacBook Pro Alex", "os": "macos", "zone": "mac", "online": true, "selected": true },
      { "client_id": "b0c1d2e3-…", "name": "Windows-PC", "os": "windows", "zone": "win", "online": false, "selected": false }
    ]
  }
}
```
- Список содержит известные клиенты-приёмники (из БД/реестра; онлайн-сначала или в порядке last_seen; offline тоже включаются для отображения статуса и выбора/ожидания), без токенов/приватных данных; `name` — из `hello.name`, при отсутствии — фолбэк `os`/короткий id; `selected` — true только у `selected_client_id` шайбы. Поля `os`: `macos|windows`; `zone`: `mac|win` (для справки/совместимости).
- Содержимое меняется при: регистрации/отключении клиента (online), смене имени/зоны (новый `hello`), изменении выбора шайбы (`select_target explicit`/`zone.set`), возврате клиента; при отключении клиента уходит `online:false`. Шайба обновляет кольцо приёмников в `MainScreen` и сохраняет `selected_client_id` для UI; при выборе приёмника шайба шлёт `select_target explicit` (§1.3) и до подтверждения показывает оптимистичный pending (откат при ошибке).
- Для клиентов `/ws/client` `devices.list` не обязателен (они получают `target` и статус); при отправке клиентам формат тот же (без `selected_client_id`/с `null`). `GET /api/v1/clients`/`/api/v1/devices` HTTP возвращает тот же список для панелей/диагностики.

---

## 5. Полный жизненный цикл записи (пример)

**Кнопочный режим на шайбе (сон → пробуждение → запись → текст):**
1. Шайба спит (WoM вооружён). Пользователь берёт со стола → WoM INT → MCU просыпается, экран загорается, Wi-Fi поднимается; шайба открывает WS, шлёт `hello (awake_reason:"motion")`.
2. Сервер: `hello_ok` (state=idle/listening, target=mac, zone=mac).
3. Пользователь жмёт кнопку: шайба шлёт `button {action:"tap"}`, затем `audio.begin (activation:"button", channels:2, pre_roll_ms:1000)` и бинарные кадры (первый с `PRE_ROLL`, `first_sample=0`).
4. Сервер создаёт промпт `prompt_id` (цель — клиент зоны шайбы, one-shot), шлёт `state(recording)` всем, `recording.started` клиентам и шайбе (для архива/таймера).
5. Сервер шлёт `preview` на экран (опционально). Пользователь жмёт кнопку ещё раз: `button {action:"tap"}`, `audio.end {reason:"button_released"}`.
6. Сервер фиксирует конец записи, шлёт `state(processing)`, запускает второй проход TinyASR по обрезанному моно (после BF); сохраняет FLAC stereo + транскрипт в БД; шлёт `recording.finalized` (с `text`) клиентам и шайбе, затем `text` mac-клиенту (цель зафиксирована на старте). Шайба показывает финал из `recording.finalized`.
7. Mac-клиент вставляет текст и шлёт `text.ack`. Сервер шлёт `state(idle)`.
8. Шайба кладёт на стол → нет движения/активности → экран гаснет, WS закрывается, глубокий сон с WoM.

**Команды с непрерывным ожидание голосовых команд (opt-in)м на шайбе (USB):**
1. Шайба онлайн, сервер шлёт `capture.start (activation:"commands")`; шайба шлёт `audio.begin (activation:"commands")` и непрерывные кадры.
2. Сервер держит live-сессию TinyASR на моно-потоке (BF), детектит "start prompt" в partial/commit → `state(recording)`, `recording.started` (создаётся prompt).
3. «…промпт…», "end prompt" (или "end prompt and enter" → `text.auto_enter=true`) → обрезка аудио по word timestamps, `audio.end` не нужен (поток продолжается), сервер шлёт `state(processing)` и после второго прохода `recording.finalized` (шайбе с `text`) + `text` клиенту + `state(listening)`. После "end prompt" сервер ждёт окно `auto_enter_grace_ms` (по умолчанию 800 мс) для возможного суффикса «и ввод»/«ввод»; если суффикс распознан до истечения окна — `auto_enter=true`, иначе финал без Enter. Повторная фраза "start prompt" во время уже идущей записи не перезапускает промпт (конечный автомат команд: Idle→Recording→Stopping→Finishing; старт допустим только в Idle), а сама фраза остаётся частью текста диктовки. `text` для клиента шлётся в момент готовности транскрипта (§2.4/2.5).
4. При смене цели (например, пользователь сел за Windows и выбрал сектор `win` или авто по активности) сервер шлёт шайбе `capture.stop`/новый `capture.start` по необходимости; шайба остаётся источником только если её зона совпадает с зоной цели.

---

## 6. Валидация и обязательные поля (сводка)

| Сообщение | Обязательные поля payload | Отправитель |
|---|---|---|
| `hello` (client) | `client_id`, `name`, `os`, `zone`, `boot_id` | клиент |
| `hello` (puck) | `device_id`, `fw_version`, `boot_id`, `zone` (legacy/производная), опц. `selected_client_id`, `power_source`, `battery.percent` | шайба |
| `activity` | `idle_ms` | клиент |
| `select_target` | `mode` (`self`/`auto`/`explicit`; для explicit — `target_client_id`) | клиент; шайба — только `explicit` (`target_client_id`, опц. `source:"puck_touch"`) |
| `devices.list` | `devices[]` (`client_id`, `name`, `os`, `zone`, `online`, `selected`), `selected_client_id`, `revision` | сервер → шайба (опц. клиенты) |
| `set_language` | `language` | клиент/шайба |
| `preferences.set` | `voice_commands` (или `language`) | клиент/шайба |
| `audio.begin` | `stream_id`, `activation`, `channels`, `sample_rate`, `frame_ms` | клиент/шайба |
| `audio.end` | `stream_id`, `reason` | клиент/шайба |
| `zone.set` | `zone` | шайба (legacy; новый UI использует `select_target explicit`) |
| `button` | `action` (`tap`/`down`/`up`; для `up` — `press_id`, `hold_ms`) | шайба (или клиент в активном commands-потоке) |
| `text.ack` | `prompt_id`, `ok` | клиент |
| `cancel` | `prompt_id` (опц.; по умолчанию — активный) | клиент (Esc/команда отмены); шайба — явная отмена (не долгое нажатие) |

Невалидное сообщение: сервер шлёт `error` (`bad_message`, с `details.field`), соединение не закрывает (кроме повторных нарушений > 10 подряд → close 1008).

## 7. Резерв на будущее (не реализуется в MVP)

- `type:"prompt.kind"` в `recording.started`: `"dictation"|"ambient"`; для ambient `target_client_id=null`, `zone="room"`.
- `activation:"ambient"` для комнатных узлов.
- `hello.capabilities.ambient=true`, `audio.begin.activation:"ambient"` (непрерывный поток моно 16 кГц для Pi 5 хаба).
- `type:"sync.cursor"` для синхронизации архивов MacBook ↔ Pi 5.
- Поля TLS/шифрования не меняют JSON-сообщения (только транспорт `wss://`).

Эти имена зарезервированы, чтобы будущий ambient-хаб не ломал протокол v1.
