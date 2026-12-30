# Протокол 04 — HTTP API сервера

Базовый URL: `http://<host>:8720`. Аутентификация: `Authorization: Bearer <token>` (роль токена указана в таблице). Формат ошибок — единый (см. `05-errors-conventions.md`):

```json
{ "v": 1, "error": { "code": "not_found", "message": "Prompt not found", "details": {} } }
```

Успешные ответы — JSON с `Content-Type: application/json; charset=utf-8`; аудио — бинарный поток с соответствующим `Content-Type`.

## 1. Сводная таблица эндпоинтов

| Метод | Путь | Роль токена | Назначение |
|---|---|---|---|
| GET | `/health` | любой/без токена (локально) | liveness: `{"ok":true,"version":"…"}`; не раскрывает деталей |
| GET | `/api/v1/status` | client / hermes / puck (для диагностики) | полное состояние хаба: цель, источники, шайба, состояние, язык, версия, очередь |
| POST | `/api/v1/target` | client | ручной выбор цели (альтернатива WS `select_target`; для отладки/UI) |
| POST | `/api/v1/language` | client | смена языка (`{"language":"ru"|"en"}`) |
| GET | `/api/v1/prompts` | client / hermes | список промптов (инкрементально по `since_seq`) — **основной API для Hermes** |
| GET | `/api/v1/prompts/{prompt_id}` | client / hermes | детали промпта: метаданные, транскрипт, слова, аудио-ассеты |
| GET | `/api/v1/prompts/{prompt_id}/audio` | client / hermes | канонический архивный аудио-файл (FLAC/WAV) |
| GET | `/api/v1/prompts/{prompt_id}/asr-audio` | hermes/client | 16 кГц моно аудио, ушедшее в ASR (WAV/FLAC) — опционально |
| PUT | `/api/v1/prompts/{prompt_id}/archive-audio` | client | загрузка исходного аудио хорошего качества (FLAC/WAV, lossless) |
| GET | `/api/v1/search` | client / hermes | полнотекстовый поиск по транскриптам (FTS5) |
| GET | `/api/v1/export.jsonl` | hermes | экспорт промптов+транскриптов построчно JSONL (инкрементально по `since_seq`) |
| GET | `/api/v1/clients` | client / hermes | список известных клиентов и их статус |
| GET | `/api/v1/pucks` | client / hermes | список шайб (зона, заряд, последний контакт) |
| GET | `/api/v1/config/public` | client | публичная часть конфига (лимиты, разрешённые языки, версия протокола) |

В MVP нет эндпоинтов создания/удаления промптов, настроек сервера через HTTP, OTA и т.п.

## 2. GET /health

Без токена (только для локального мониторинга; можно отключить в конфиге). Ответ:
```json
{ "ok": true, "service": "voice-input-server", "version": "0.1.0", "uptime_s": 12345 }
```
Не содержит путей, токенов, имён пользователей. HTTP 200 даже если модель ещё грузится; готовность — в `/api/v1/status` (`asr_ready`).

## 3. GET /api/v1/status

Ответ (сокращённо; полная схема в коде `voiceinput-protocol::http::StatusDto`):
```json
{
  "v": 1,
  "server_time_ms": 1767225600000,
  "version": "0.1.0",
  "protocol_version": 1,
  "asr": {
    "ready": true, "engine": "tinyasr", "model": "en-ru-uk",
    "model_revision": "pinned-sha256:…", "threads": 2,
    "languages": ["ru", "uk", "en"], "active_sessions": 1,
    "jobs_queued": 0
  },
  "state": "listening",
  "language": "ru",
  "allowed_languages": ["ru", "en"],
  "target": { /* TargetRef из protocol/03 */ },
  "pinned": false,
  "clients": [
    { "client_id": "…", "name": "MacBook Pro Alex", "os": "macos", "zone": "mac",
      "online": true, "idle_ms": 420, "last_seen_at_ms": 1767225599900,
      "capturing": false, "app_version": "0.1.0" }
  ],
  "pucks": [
    { "device_id": "puck-01", "name": "Puck Desk", "zone": "mac", "online": true,
      "battery_percent": 87, "charging": true, "power_state": "awake",
      "fw_version": "0.1.0", "last_seen_at_ms": 1767225599500, "muted": false }
  ],
  "active_source": { "kind": "puck", "id": "puck-01" },
  "active_prompt_id": null,
  "storage": { "db_path": "…", "audio_dir": "…", "archive_bytes": 123456789, "prompts": 42 },
  "limits": { "max_prompt_ms": 300000, "max_frame_bytes": 4096, "max_archive_bytes": 536870912 }
}
```
(В `status` допустимо показывать пути только для роли `client`, не для `hermes`; токены никогда.)

## 4. Управление целью и языком по HTTP (опционально, дублирует WS)

- `POST /api/v1/target` тело `{"mode":"self"|"auto"|"explicit","client_id":"…","caller_client_id":"…"}`; роль `client`; для `mode":"self"` обязателен `caller_client_id` (клиент передаёт свой id). Ответ — `TargetRef`. Сервер рассылает WS `target`.
- `POST /api/v1/language` тело `{"language":"ru"|"en"}`; ответ `{"language":"ru","allowed":["ru","en"]}`; сервер рассылает WS `language`.

Эти эндпоинты нужны для отладки и возможной веб-панели; основные клиенты используют WS. Оба требуют роль `client`.

## 5. Промпты: GET /api/v1/prompts (Hermes и история)

Query-параметры:
| Параметр | Тип | По умолчанию | Смысл |
|---|---|---|---|
| `since_seq` | int ≥ 0 | 0 | вернуть промпты с `seq > since_seq` (курсор Hermes) |
| `until_seq` | int ≥ 0 | нет | верхняя граница (исключительно) |
| `limit` | int 1..200 | 50 | размер страницы |
| `status` | string | `ready` | `ready|failed|cancelled|recording|processing|all` |
| `kind` | string | `dictation` | `dictation|ambient|all` (ambient зарезервирован) |
| `source_kind` | string | нет | `puck|mac_mic|win_mic` |
| `zone` | string | нет | `mac|win|room` |
| `language` | string | нет | `ru|en|uk` |
| `from_ms`, `to_ms` | int epoch ms | нет | фильтр по `created_at_ms` |
| `include` | string CSV | `transcript` | `transcript,words,audio` — что включить в элементы |

Сортировка всегда по `seq ASC` (стабильный курсор). Ответ:
```json
{
  "v": 1,
  "items": [
    {
      "seq": 42,
      "id": "0195c1a0-…",
      "kind": "dictation",
      "status": "ready",
      "created_at_ms": 1767225601098,
      "started_at_ms": 1767225601098,
      "ended_at_ms": 1767225605218,
      "duration_ms": 4120,
      "language": "ru",
      "source_kind": "puck",
      "source_id": "puck-01",
      "target_client_id": "7c0a1f52-…",
      "target_zone": "mac",
      "activation": "button",
      "delivery_status": "delivered",       // "delivered"|"failed"|"unknown"|"not_required"
      "archive": {
        "available": true,
        "source": "server_stream",           // "server_stream"|"client_upload"
        "codec": "flac",
        "sample_rate": 16000,
        "channels": 2,
        "bits": 16,
        "duration_ms": 4120,
        "size_bytes": 412345,
        "sha256": "…",
        "audio_url": "/api/v1/prompts/0195c1a0-…/audio"
      },
      "transcript": {
        "transcript_id": "0195c1b1-…",
        "text": "Открой …",
        "language": "ru",
        "model": "tinyasr",
        "updated_at_ms": 1767225605205
        // при include=words: "words":[{"text":"Открой","start_ms":120,"end_ms":400},...]
      },
      "error": null
    }
  ],
  "page": { "count": 1, "next_since_seq": 42, "has_more": false }
}
```
Семантика курсора: Hermes сохраняет `next_since_seq` (максимальный `seq` в items или прежний курсор при пустой странице) и в следующий раз запрашивает `since_seq=<cursor>`. Если промпт позже изменился (например, транскрипт обновлён после второго прохода), он уже был `ready` только после финализации; в MVP промпт попадает в выдачу `status=ready` один раз и далее не меняет `seq`; для обновлений предусмотрен `updated_at_ms` (Hermes может использовать `include=...` или повторно запрашивать по `id`). Промпты в статусах `recording`/`processing` не отдаются при `status=ready`; если Hermes запросил `status=all` — они видны с текущим статусом.

`delivery_status`: `delivered` — получен `text.ack ok=true`; `failed` — ack ok=false или таймаут; `unknown` — нет ack 5 с; `not_required` — цель не клиент (будущий ambient).

## 6. GET /api/v1/prompts/{prompt_id}

Ответ — один объект промпта (формат как элемент списка) с полными полями:
```json
{
  "v": 1,
  "prompt": { /* как в items, но всегда include=transcript,words,audio */ },
  "assets": [
    { "role": "archive", "codec": "flac", "sample_rate": 16000, "channels": 2, "bits": 16,
      "size_bytes": 412345, "sha256": "…", "path_rel": "audio/prompts/0195c1a0-…/archive.flac" },
    { "role": "asr_mono", "codec": "wav", "sample_rate": 16000, "channels": 1, "bits": 16,
      "size_bytes": 131884, "sha256": "…" }
  ]
}
```
`path_rel` показывать только роли `client`/`hermes` (не критично, но не раскрывать абсолютные пути ОС).

## 7. Аудио-файлы

### GET /api/v1/prompts/{prompt_id}/audio
Отдаёт канонический архивный файл (если клиент загрузил оригинал — его; иначе серверный FLAC из потока). Заголовки: `Content-Type: audio/flac` или `audio/wav` (или `application/octet-stream` с параметром), `Content-Length`, `ETag: "<sha256>"`, `Accept-Ranges: bytes`. Поддержать `Range` (один диапазон) для переслушивания/скачивания частями; без Range — 200 целиком. Роль: `client` или `hermes`. 404 `not_found` если промпт есть, но аудио отсутствует (например, cancelled без аудио); 409/404 с кодом `audio_not_ready` если промпт ещё processing? Для `hermes` возвращать только ready (404 `not_found` для прочих, чтобы не путать курсор).

### GET /api/v1/prompts/{prompt_id}/asr-audio
16 кГц моно PCM (WAV) — то, что реально ушло в TinyASR (после обрезки команд/лучеформирования). Цель: отладка качества/повторное распознавание. Роль: `client`/`hermes`. Может отсутствовать, если не сохраняли (конфиг `storage.keep_asr_audio=true` по умолчанию для промптов; для ambient можно отключать).

## 8. PUT /api/v1/prompts/{prompt_id}/archive-audio

Загрузка оригинального аудио от клиента (Mac/Windows), роль `client`.
Заголовки:
```
Authorization: Bearer <client_token>
Content-Type: audio/flac   (или audio/wav)
Content-Length: <bytes>
X-Audio-Sha256: <hex>       (опционально; сервер сверяет после приёма)
X-Client-Id: <uuid>         (опционально; для аудита)
```
Тело — один файл FLAC/WAV без дополнительной обёртки. Требования:
- Формат: FLAC (lossless) или WAV PCM (16/24 бит, mono/stereo, 8–96 кГц); lossy (MP3/Opus/AAC) в этом эндпоинте не принимается (`415 unsupported_media_type` / `validation_failed`).
- Размер ≤ `storage.max_archive_bytes` (по умолчанию 512 МиБ), длительность ≤ 60 мин.
- Сервер парсит заголовок (без декодирования всего файла в память; потоково на диск), проверяет `X-Audio-Sha256` (если дан), сверяет длительность с потоковой записью промпта: расхождение > 20% → сохраняет, но `archive_mismatch=true` (warning в ответе).
- Поведение: если промпт не найден → 404 `not_found`; если промпт не в статусе ready/processing (например, cancelled) → 409 `conflict`; повторная загрузка с тем же sha256 → 200 идемпотентно; другая sha256 → заменяет архив (старый файл удаляется после успешной записи нового, atomic tmp+rename) и обновляет метаданные.
- Ответ 200:
```json
{ "v": 1, "prompt_id": "0195c1a0-…", "archive": { "source": "client_upload", "codec": "flac", "sample_rate": 48000, "channels": 1, "bits": 16, "duration_ms": 4128, "size_bytes": 234567, "sha256": "…" }, "archive_mismatch": false }
```
Ошибки: 401/403 (роль), 404, 409, 413 `payload_too_large`, 415, 400 `bad_audio` (не удалось разобрать заголовок FLAC/WAV), 507 `storage_error`.

Клиент вызывает эндпоинт после получения `recording.started` с `archive_upload_requested=true` и окончания записи (имея `prompt_id` и локальный временный FLAC исходного качества). Таймаут клиента — 30 с + retry ×3 с backoff; сервер к этому моменту уже может отдать fallback-архив из потока; поздний upload имеет приоритет (`archive_source=client_upload`).

## 9. GET /api/v1/search

Query: `q` (обязательный, строка ≥ 2 символов; sanitize для FTS5 MATCH — экранировать кавычки/операторы), `limit` 1..100 (по умолчанию 20), `offset` ≥ 0, `language`, `zone`, `source_kind`, `from_ms`, `to_ms`, `order` (`relevance|time_desc`, по умолчанию `relevance`).

Ответ:
```json
{
  "v": 1,
  "query": "промпт",
  "total": 3,
  "items": [
    { "prompt_id": "…", "seq": 42, "created_at_ms": 1767225601098, "language": "ru",
      "source_kind": "puck", "zone": "mac", "snippet": "…<mark>промпт</mark>…",
      "audio_url": "/api/v1/prompts/…/audio" }
  ]
}
```
Роль: `client`/`hermes`. Использовать SQLite FTS5 `snippet()`/`highlight()` (без HTML-экранирования? snippet возвращать с маркерами `<mark>` только для UI; Hermes использует текст из prompt detail). Поиск — только по `status=ready`.

## 10. GET /api/v1/export.jsonl

Query: `since_seq`, `limit` (1..1000, по умолчанию 200), `include=transcript,words` (по умолчанию transcript). Ответ: `Content-Type: application/x-ndjson; charset=utf-8`, каждая строка — JSON-объект промпта в формате элемента `GET /api/v1/prompts` (без обёртки `v/items`), в порядке `seq ASC`. Заголовок `X-Next-Since-Seq: <max seq>` (или `0`, если пусто) — удобно для курсора. Роль: `hermes` (и `client`). При обрыве клиент просто повторяет запрос с последним подтверждённым seq (идемпотентно).

## 11. GET /api/v1/clients и /api/v1/pucks

Возвращают списки известных клиентов/шайб с текущим онлайн-статусом и метаданными (см. `/status`). Роль: `client`/`hermes`. Полезно Hermes для контекста (какая комната/машина), и для отладки. Токены/приватные поля не отдаются.

## 12. Коды статусов и лимиты HTTP

- 200/201 — успех; 204 не используется (всегда JSON-ответ).
- 400 `bad_request`/`validation_failed`, 401 `auth_failed`, 403 `forbidden`, 404 `not_found`, 409 `conflict`, 413 `payload_too_large`, 415 `unsupported_media_type`, 429 `rate_limited` (для поиска/экспорта при перегрузке), 500 `internal_error`, 503 `asr_unavailable`/`storage_error`.
- Лимиты запроса: заголовки ≤ 8 KiB, JSON-тело ≤ 1 MiB (кроме upload аудио — потоково), query string ≤ 2 KiB. Таймаут заголовков 5 с, idle чтения тела 30 с.
- По умолчанию сервер слушает LAN; `/health` доступен без токена только с loopback, если включено `http.health_public=false` в конфиге; полный `/api/v1/*` всегда требует токен.

## 13. Пример для Hermes (псевдокод опроса)

```python
cursor = state.get("hermes_cursor", 0)
while True:
    r = requests.get(f"{base}/api/v1/prompts",
                     params={"since_seq": cursor, "limit": 100, "status": "ready"},
                     headers={"Authorization": f"Bearer {hermes_token}"}, timeout=30)
    page = r.json()
    for p in page["items"]:
        process(p["id"], p["transcript"]["text"], p["archive"]["audio_url"], p["created_at_ms"])
    cursor = page["page"]["next_since_seq"] or cursor
    state["hermes_cursor"] = cursor
    if not page["page"]["has_more"]:
        break
```
При желании Hermes скачивает `audio_url` (с тем же токеном) или использует `/export.jsonl` для пакетной загрузки. API не толкает данные само (push/webhook — вне MVP).
