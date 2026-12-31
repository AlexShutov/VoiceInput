# Пул MLX-слотов VoiceInput: план реализации и актуальное состояние для анализа GLM 5.4

Дата: 2027-01-01. База: `main`, последний коммит `0b159c9` (persistent `/v1/realtime`). Документ описывает (1) всё уже реализованное и проверенное состояние проекта, (2) отклонения от первоначального плана, (3) предлагаемый план реализации пула MLX-слотов. Предназначен для независимого анализа облачной GLM 5.4: нужно проверить план на ошибки/упрощения и оценить риски.

**Важно:** прежний `план работы/АНАЛИЗ_ДЛЯ_GLM.md` писался до перехода на persistent `/v1/realtime`; его раздел 2 частично устарел (там ещё указан старый `/v1/audio/transcriptions/realtime` и partial-патч). Актуальная картина — в этом документе и в разделе 10 старого файла.

---

## 1. Краткое резюме текущего состояния

- MVP реализован полностью для протокола, сервера и macOS-клиента; шайба `device_s3` и Windows-клиент — следующие этапы.
- Сервер работает на MacBook Pro 14″ M1 Pro (16 ГБ RAM) под LaunchAgent `com.alex.voiceinput.server`; порт протокола 8720; ASR — локальный `mlx_audio.server` на `127.0.0.1:8731` под супервизором сервера, модель TinyASR (`TelegramMessenger/TinyASR`, пак `en-ru-uk`), язык голоса `ru`.
- Live-текст переведён на постоянную `StreamingSession` TinyASR через `/v1/realtime` с языком `ru` и дельты по мере речи; старые периодические partial-передекодирования больше не используются live.
- Пользовательский архив — `~/Documents/voice/input/<YYYY-MM-DD>/` (аудио + дневной `transcriptions.txt`), служебная БД/логи — в `~/Library/Application Support/VoiceInputServer/`.
- Тесты: protocol 21 passed (15 unit + 6 proptest), server 74 passed (по HANDOFF после финальных правок команд/архива), mac-client 90 passed; `cargo fmt --check` и `cargo clippy --all-targets -- -D warnings` зелёные во всех Rust-компонентах.
- Главная оставшаяся техническая идея — **пул из N процессов `mlx-audio.server`**: один процесс MLX сериализует инференс, и при одновременном непрерывном commands-потоке шайбы, финальном проходе и втором источнике возможны очереди. План пула — раздел 5+.

---

## 2. Что уже сделано (полная сводка)

### 2.1. Протокол `protocol/rust/voiceinput-protocol`

- Rust crate, edition 2024, serde/serde_json/uuid, dev proptest.
- Константы: `PROTOCOL_VERSION=1`, magic аудио `0x31414956`, 16 кГц, кадр 20 мс = 320 сэмплов, заголовок 20 байт LE, лимиты кадров/JSON.
- `audio`: encode/decode заголовка, флаги FIRST/DISCONTINUITY/PRE_ROLL/LAST, валидация, s16le↔f32, stereo→mono, `encode_frame/decode_frame`.
- `msg`: конверт `{v,type,request_id?,ts_ms?,payload}` с вложенным payload; типизированные сообщения client↔server, puck↔server: `hello/hello_ok`, `activity`, `select_target`, `preferences.set`, `capture.start/stop`, `audio.begin/end`, `button`, `text/text.ack`, `state/target/language/recording.started/recording.finalized/preview/error`, `set_language`, `cancel`, `zone.set/zone.updated`, `mute.set`, `battery`, `config`, `ping/pong`. Неизвестные поля игнорируются, неизвестный type → ошибка. Добавлен типизированный `ClientToServer::Error`.
- `http`: DTO `StatusDto`/`HealthResponse`/`PromptDto`/`PromptPage`/`PromptDetailResponse`/`AssetDto`/`TranscriptDto`/`SearchResponse`/`ClientStatus`/`PuckStatus`/`ConfigPublic`, запросы курсоров/цели/языка/загрузки архива.
- `ids` (UUID v7), `error` (реестр `ErrorCode` и HTTP-маппинг), trait `Validate`.
- Тесты: 15 unit + 6 property.

### 2.2. Сервер `server/` (Rust / axum 0.8 / tokio / rusqlite FTS5)

**Конфиг и запуск**
- `$DATA/config.toml` (режим 0600; токены ролей `client_token`, `puck_token`, `hermes_token` генерируются при первом запуске и не логируются), валидация, пути, atomic write, sha256, ct_eq.
- CLI `voice-input-server serve|models|doctor|tokens|db|version`; `models fetch/list` (скачивание пака HF потоком, проверка SHA-256, `$DATA/models/manifest.json`), `doctor --json` без токенов, single-instance flock, graceful SIGINT/SIGTERM, дневные логи.
- LaunchAgent plist и скрипты `install.sh`/`uninstall.sh`/`fetch-models.sh`; LaunchAgent установлен и работает.

**WS и движок**
- `/ws/client` и `/ws/puck`: Bearer/query-токены по ролям, `hello_ok` строго первым сообщением, реестр клиентов/шайб, дубликат соединения закрывает старое (4403), таймауты/закрытия, ping, валидация кадров (3 плохих кадра → error `bad_frame` без закрытия соединения). Есть отдельный типизированный `client_error` на сервере.
- Аудио-таймлайн: `shift += g − min(g, 2000 мс)`, позиция = `first_sample − base − shift`; перекрытия/DISCONTINUITY/`gaps[]`; кольца pre-roll/буфера, `RecordingBuffer.max_samples=(max_prompt_ms+2000)*16000`; BF stereo→mono (`select_mic1` по умолчанию, также delay_and_sum/select_best).
- Команды «начало промпта…» / «конец промпта…» на русском: нормализация, Левенштейн ≤1 для токенов ≥4 и fuzzy для первого слова («Кондец промпта»), склеенные слова на границе (`промптатест`), подтверждение двумя partial или Commit; обрезка по span/таймстемпам.
- Запись: старт по фразе (capture-поток шайбы), автостоп по тишине 30 с, лимит 5 мин, кнопка/хоткей toggle, свежий старт с pre-roll; USB-шайба кнопкой запись не начинает, долгое нажатие запись не отменяет; один активный промпт + ≤2 фоновых финализаций; cancel; `source_lost` grace (puck 90 с / client 10 с) и resume с продолжением таймлайна.
- Роутинг целей ввода: auto по `idle_ms` с гистерезисом, pinned self/explicit/zone, автосброс закреплённого таргета при офлайне клиента, one-shot триггеры без смены режима, приоритет шайбы в совпадающей зоне, выбор источника puck → локальный микрофон.
- Доставка `text → text.ack`: статусы delivered/failed/unknown, таймаут 5 с → unknown, идемпотентные повторные ack, дедуп в памяти, **повторной доставки после реконнекта нет (D20)**.
- Live-preview: сервер шлёт растущий очищенный текст, финальный текст заменяет preview.
- Финализация: обрезка команд, второй проход MLX final (default beam=4), очистка финального текста от полных/частичных/склеенных фраз-команд (в commands-режиме, в любом месте текста, с осторожностью к легитимному слову «промпт»), fallback на live-текст при пустом финале, до 3 попыток финала с задержками.

**Архив и БД**
- FLAC lossless (stereo 16 кГц от шайбы, mono от клиентов, fallback mono), WAV-парсер/писатель streaming, `asr_mono.wav` при `keep_asr_audio=true`, атомарная запись tmp+rename+fsync, sha256.
- PUT `/archive-audio`: потоковая запись тела, проверка заголовков/длительности, идемпотентность по SHA-256, замена, mismatch >20%, лимит размера; WAV-upload сохраняется как `archive.wav` без перекодирования, FLAC — как `archive.flac`.
- Пользовательский архив `~/Documents/voice/input/<дата>/`: плоские `<HHMMSS>_<prompt_id>.flac|.wav`, `_asr.wav`, дневной `transcriptions.txt`; миграция старых файлов; ручное удаление файлов безопасно (API отдаёт 404).
- SQLite WAL, миграции: `prompts`, `transcripts`, `clients`, `pucks`, `settings`, FTS5 `prompts_fts` (`unicode61 remove_diacritics 2`, без trigram), глобальный `updated_seq`, восстановление статусов при старте (`recording/processing→failed server_restart`, `pending→unknown`), курсоры `since_seq`/`since_updated_seq` (Hermes только ready; пустая страница сохраняет курсор), retention по путям.

**HTTP API/Hermes**
- `/health`, `/api/v1/status` (ASR-статус: ready, model_loaded, mlx_pid, restarts, last_error, rss_bytes, managed, warmup_in_progress, last_health_ms; storage/limits/clients/pucks/target/pinned), `/api/v1/prompts` (курсоры/фильтры), detail + assets, `/audio` и `/asr-audio` (Range 206/416, ETag), PUT `/archive-audio`, `/api/v1/search` (FTS5 unicode61 + префикс для ≥3 символов, экранирование, snippet `<mark>`, bm25, 429 + Retry-After), `/api/v1/export.jsonl` (`X-Next-Since-Seq`), `/api/v1/clients`, `/api/v1/pucks`, `/api/v1/target`, `/api/v1/language`, `/api/v1/config/public`.

**ASR и супервизор**
- Трейты `AsrEngine`/`AsrStream`/`AsrService`; реализации `MockAsrEngine` и `MlxAsrEngine`.
- `MlxAsrEngine`:
  - final: `POST /v1/audio/transcriptions` (language=ru, verbose_json, word_timestamps; TinyASR default beam=4 — параметр beam эндпоинт не принимает).
  - live: постоянная `StreamingSession` TinyASR через WS `/v1/realtime?model=...&language=ru`; аудио шлётся PCM16 чанками (60 мс под WebRTC VAD 30 мс); token-дельты → `Partial{preview_only:true}`, авторитетные снимки каждые ~260 мс → `Partial{preview_only:false}` (детекция команд/preview), `finish()` шлёт commit → `Commit`; таймстемпы слов компенсируют ~0.6 с streaming-задержки.
  - Для языка `ru` в venv применён воспроизводимый патч `server/scripts/patch_mlx_realtime_language.py` (без него TinyASR открывает сессию с языком по умолчанию `en`). Старый `patch_mlx_partials.py` для live больше не используется.
- `MlxSupervisor`: один процесс на `mlx_base_url` (по умолчанию `127.0.0.1:8731`); adopt уже запущенного внешнего сервера по `lsof` PID или spawn `python -m mlx_audio.server` из `$DATA/mlx-venv`; лог `$DATA/logs/mlx-audio.log`, pid `$DATA/run/mlx-audio.pid`; прогрев через `POST /v1/models?model_name=...`; health-check `/v1/models`; экспоненциальный backoff 1→30 с; защита от циклов (10 рестартов/10 мин); статус в `/api/v1/status`; корректная остановка по SIGTERM.

**Асинхронный ASR-feed**
- `engine/feed.rs`: bounded очередь аудио-кадров (при переполнении drop-oldest + перезапуск сессии), токио-воркер на поток открывает `open_stream` и шлёт кадры; при ошибке push/poll/open сессия закрывается и переоткрывается (retry 500 мс, новый `session_base` по позиции кадра). Это существующий механизм восстановления live-сессии — пул должен его сохранить.

**Тесты сервера**
- 47+ unit, `tests/mock_flows.rs` (10 сценариев), `tests/http_limits.rs` (rate limit/upload streaming с контролем RSS), `tests/real_mlx.rs` (финал/стриминг на фикстурах, e2e команд через сервер, bench), `tests/supervisor.rs` (adopt внешнего MLX, readiness, не убивает внешний сервер). Итого по HANDOFF 74 passed после доработок.

### 2.3. macOS-клиент `mac-client/` (Tauri 2, Rust + TS)

- Приложение `/Applications/VoiceInput.app` (14.74 MiB), подпись постоянным self-signed сертификатом `VoiceInput Self-Signed` (стабильный designated requirement); сборочный скрипт `scripts/build_app.sh`; `npm run build` успешен.
- Конфиг `~/Library/Application Support/com.alex.voiceinput.mac/config.json` (0600; реальный токен подставлен; `voice_commands_on_builtin_mic=true`, `mic_warm_policy=ac_only`).
- Dock + menu bar, клик по Dock возвращает фокус прежнему приложению и не крадёт фокус, HUD/статус.
- Захват встроенного микрофона CoreAudio (cpal 48 кГц mono f32), ресемпл rubato 48→16 кГц, кадры 320 сэмплов через крейт; pre-roll 250 мс; стратегия `ac_only` (на AC поток тёплый постоянно, на батарее холодный); архивный ринг нативного 48 кГц на 330 с с картой сэмплов и PUT 48 кГц FLAC после `ready`.
- Хоткей правый Option `both`: удержание ≥200 мс → PTT, двойной тап ≤350 мс → toggle, одиночный тап ничего не делает, Esc cancel, отмена при комбинации ⌥+клавиша, восстановление event tap; активность через `CGEventSourceSecondsSinceLastEventType` (HIDSystemState) раз в 1 с.
- WS-клиент `/ws/client`: hello/hello_ok, reconnect backoff, audio.begin/end, button, capture.start/stop, preferences.set, state/target, text→вставка→text.ack; дедуп prompt_id в памяти; переотправки нет.
- Вставка clipboard+Cmd+V с восстановлением pasteboard и fallback при Secure Input; live-preview печатает черновик в фокусном поле (допечатывание суффикса, замена бэкспейсами при изменении, очистка при failed/cancelled), финал заменяет preview.
- Тесты: 90 unit.

### 2.4. Модель, замеры, живые проверки

- TinyASR `TelegramMessenger/TinyASR`, HF revision `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`, пак `en-ru-uk.tzf.gz` size 33 400 935 Б, SHA-256 `5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53`, checkpoint SHA `e5c47d158af0c31fe0dde7471876b967f6b0cadb99964caa9e2e3108dc72f461`; манифест `$DATA/models/manifest.json`.
- `mlx-audio 0.6.13`, upstream git commit `264110a753ae37f31c6813e23ee1ed5ea90e5326` (PyPI 0.6.13 без TinyASR — venv из upstream main).
- M1 Pro замеры: final `ru_short` (834 мс) 64 мс / RTFx 12.99×; final `ru_prompt` (2413 мс) 121 мс / RTFx 19.88×; streaming `ru_prompt` 297 мс / RTFx 8.12×; RSS MLX после прогрева ~200–225 МБ, Rust-сервер в простое ~15 МБ.
- Живой e2e (MLX + сервер + mac-клиент + эмулятор шайбы) прошёл: текст «Открой файл настроек.», FLAC-архив stereo + `asr_mono.wav`, HTTP API/search/Range/export проверены, клиент получил text и отправил text.ack.
- Replay реального длинного промпта после persistent streaming: PASS, 170 обновлений preview мелкими порциями (~0.25 с), стоп-фраза ~1.56 с, финал совпал с историей, обрывов нет.
- Инструменты тестирования: `server/scripts/replay_history.py` (изолированный сервер :8721 на каждый промпт, реальные `_asr.wav` из `~/Documents/voice/input` + тексты БД, проверки команд/preview/stop latency), навык `voiceinput-testing`; правило — прогонять историю до/после правок голосовой логики.

### 2.5. Что не реализовано / осталось

- Шайба `device_s3` (ESP-IDF, C++/GoF, строгий gate через Espressif-IDE/MCP) и Windows-клиент — вне текущей итерации.
- Заделы сервера: mDNS-анонс (`mdns_enabled` пока не влияет), CPU TinyASR fallback за трейтом `AsrEngine`, отдельная таблица `assets` (метаданные в `prompts`), часть полей конфига влияет слабо, retention-планировщик в engine tick, `max_live_sessions` объявлен в конфиге (фактически используется для будущего пула/лимита).
- Ручные шаги пользователя: доверить сертификат в Keychain (опционально), проверить вставку/хоткей на живом GUI в разных приложениях, вставить Microphone/Accessibility/Input Monitoring при необходимости (ранее Microphone и Accessibility выданы; Input Monitoring не требуется для хоткея через Accessibility).

---

## 3. Отклонения от первоначального плана и пост-MVP правки

Первоначальный план (`план работы/PLAN.md` и планы компонентов) писался до практических замеров; по результатам реализации/эксплуатации он редактировался:

1. **MLX-пакет**: PyPI `mlx-audio 0.6.13` не содержал TinyASR → venv обновлён на upstream commit `264110a`. Это зафиксировано в манифесте и BENCH/RUNBOOK.
2. **Live-эндпоинт**: план предполагал `/v1/audio/transcriptions/realtime` (или `/v1/realtime`), фактически сначала использовался первый с периодическим передекодированием и патчем `patch_mlx_partials.py`, затем после замера блокировки переведён на постоянную `StreamingSession` `/v1/realtime?language=ru`; язык патчится скриптом `patch_mlx_realtime_language.py`. Старый partial-патч для live больше не нужен.
3. **Final beam**: эндпоинт `/v1/audio/transcriptions` не принимает `beam_size`; используется дефолт TinyASR beam=4.
4. **Архив WAV-upload**: сохраняется как `archive.wav` без перекодирования (lossless исходного качества, streaming-RSS), FLAC — как `archive.flac`; серверный архив потока всегда FLAC stereo/mono по правилам.
5. **Схема БД**: отдельной таблицы `assets` нет — метаданные ассетов в колонках `prompts`; API detail собирает assets из них.
6. **Курсоры export**: `export.jsonl` при пустой странице возвращает прежний `since_seq`, а не 0.
7. **zone.set на офлайн-клиента**: сохраняет pin по зоне (`pinned_client_id=null`, подхват при hello); автосброс pin при офлайне закреплённого клиента реализован.
8. **text.ack**: таймаут 5 с → `unknown`/`delivery_ack_timeout`.
9. **Пост-MVP требования пользователя**, которых не было в первоначальном плане:
   - варианты «начала промпта…», fuzzy-команды («Кондец промпта»), склеенные команды, очистка финального текста от команд в любом месте и осторожность с последним словом «промпт»;
   - live-preview в фокусном поле клиента и очистка preview от команд;
   - пользовательский архив в `~/Documents/voice/input/<дата>/` с дневным `transcriptions.txt` и миграцией старых файлов;
   - `replay_history.py` и регрессии на реальной истории как обязательный шаг;
   - типизированный `client_error` в протоколе и обработка на сервере/клиенте;
   - persistent `/v1/realtime` вместо периодического partial для устранения зависаний live-текста.
10. **Пул MLX-слотов** не был частью первоначального MVP-плана; он появился как гипотеза при жалобе на «зависающий» live-текст, затем был отложен, т.к. persistent streaming устранил основную причину. Сейчас остаётся заделом для финального прохода/параллельных сессий (см. раздел 5).

---

## 4. Проблема, которую решает пул (контекст замера)

Наблюдение на реальном 8-секундном аудио до persistent streaming:
- в `mlx_audio.server` один uvicorn-worker и синхронный вызов `generate()` в цикле приёма WS-аудио;
- пока считается partial (0.3–0.6 с на буфер до ~5 с), сервер не читает следующие аудио-чанки → TCP backpressure → очередь растёт; отправка 8 с записи заняла 13.2 с вместо ~8.9 с (отставание ~4.3 с); при этом partial приходил с задержкой, отсюда «зависание» текста и обрыв длинных промптов автостопом.

Persistent `StreamingSession` устранила повторное декодирование растущего буфера: один поток получает инкрементальные дельты без блокировки приёма. **Но один процесс MLX всё равно сериализует все одновременные сессии и финальные запросы.** С шайбой это проявляется так:
- USB-шайба держит непрерывный commands-поток 24/7 — одна постоянная realtime-сессия занимает единственный процесс;
- финальный проход после «конец промпта» идёт через тот же процесс и может встать за live-декодированием;
- при втором источнике (mac-микрофон) появляется ещё одна live-сессия; лимит `max_live_sessions=2` и до 2 фоновых финализаций могут дать очередь и просадку задержки/таймстемпов команд;
- сервер уже имеет механизм переоткрытия live-сессии при ошибке (`feed.rs`) и retry финала (3 попытки в `finalize.rs`), что упрощает интеграцию пула.

---

## 5. Предлагаемый план реализации пула MLX-слотов

### 5.1. Терминология и цель

**Слот (slot)** — независимый процесс `python -m mlx_audio.server` на отдельном локальном порту (например, 8731, 8732), с собственным worker и загруженной копией TinyASR в памяти; HF-кэш весов общий на диске. Пул — набор из `mlx_pool_size` слотов под одним супервизором/роутером.

Цель: убрать head-of-line blocking между live-сессиями и финальными проходами при минимальных изменениях существующих контрактов и протокола; протокол шайбы/клиента не меняется, пул полностью server-side.

### 5.2. Конфигурация (обратно совместимая)

В `[asr]` (`server/src/config.rs`):
- `mlx_pool_size: u32 = 1` по умолчанию (сегодняшнее поведение; включается в `2` для эксперимента/эксплуатации).
- Базовый адрес остаётся `mlx_base_url = "http://127.0.0.1:8731"`; порты слотов вычисляются как `port + index` (slot 0 = базовый порт). Альтернатива — явный список `mlx_slot_urls`; для простоты и предсказуемости рекомендовать производные порты + валидацию свободности/диапазона.
- Лимиты: `mlx_slot_max_live_sessions` (сколько persistent StreamingSession допускается на слот; по умолчанию 1 или 2 после замера), `mlx_slot_final_timeout_ms` (таймаут ожидания свободного слота в очереди финала), приоритет финала (`final_prefers_idle`).
- Пути: PID-файлы `$DATA/run/mlx-audio-<index>.pid`, логи `$DATA/logs/mlx-audio-<index>.log` (или один лог с префиксом `slot=N`); статус `asr.slots[]` в `/api/v1/status`.
- Обратная совместимость API: старые поля `asr.mlx_pid/restarts/last_error/rss_bytes` оставить как агрегированные (например, суммарный RSS, максимум/последняя ошибка, pid ведущего/первого слота) либо пометить deprecated; новый массив `slots` — детальный источник истины.
- `doctor` проверяет все порты пула и состояние каждого слота; `models fetch` не меняется.

### 5.3. Супервизор пула (`server/src/asr/supervisor.rs`)

Обобщить `MlxSupervisor` до пула слотов:
- структура `MlxPoolSupervisor` хранит `Vec<SlotHandle>`; каждый слот — отдельный tokio-task со своим состоянием: `ready`, `model_loaded`, `pid`, `restarts`, `last_error`, `rss_bytes`, `managed`, `warmup_in_progress`, `last_health_ms`, `port`.
- на старте для каждого порта: probe `/v1/models`; если сервер уже здоров — adopt PID через `lsof` (как сейчас для одного), иначе spawn из `$DATA/mlx-venv`. Для slot 0 сохранить прежнее поведение adopt внешнего сервера; для дополнительных портов adopt допустим, но нужно исключить захват чужих процессов (проверять, что port в диапазоне пула и процесс mlx-audio).
- прогрев модели в каждом слоте через `POST /v1/models?model_name=...`; готовность слота считается только при наличии модели в `/v1/models`.
- health-check каждого слота независимо, свой backoff 1→30 с и свой лимит рестартов за 10 мин; рестарт одного слота не трогает остальные; при остановке сервера SIGTERM всем owned-процессам, pid-файлы удаляются.
- логирование с индексом слота; без токенов; поддержка внешних/adopted процессов не убивать при shutdown (как текущий тест `supervisor.rs`).
- защита от гонок: если процесс внешний и упал — можно adopt/спавнить заново по политике; рестарт-циклы считать по слоту, чтобы один сломанный порт не валил пул.

### 5.4. Роутер/движок пула (`server/src/asr/`)

Ввести обёртку `PoolAsrEngine` (реализует `AsrEngine`) над `Vec<MlxAsrEngine>` либо расширить `MlxAsrEngine` пулом; предпочтительно отдельный тип для тестируемости:
- `load()` — прогрев/готовность всех слотов, вычисление `ModelInfo` (общий).
- `check_ready()` — политика: пул готов для приёма, если есть хотя бы один здоровый/ready слот; в статусе отражать `ready_slots/total`. Для strict-режима можно требовать все слоты (конфиг), но для устойчивости рекомендовать «хотя бы один» с деградацией и метрикой.
- `open_stream(opts)` — **липкое назначение слота**: выбрать по least-loaded политике и вернуть обёртку `PooledStream { inner: MlxAsrStream, slot_index, load guard }`; стрим живёт на выбранном слоте весь срок; при ошибке `push/poll/finish` ошибка возвращается в `feed.rs`, тот переоткрывает сессию и получает новый слот. Подсчёт активных стримов на слоте вести через RAII-гард (как `CountingStream` в `AsrService`).
- `transcribe_file(pcm, opts)` (финал) — выбрать слот, предпочтительно без активных live-сессий и с наименьшим числом активных финалов; ограниченное ожидание свободного слота (`mlx_slot_final_timeout_ms`, по истечении — least-loaded/retry); при ошибке транспорта/таймауте повтор на другом слоте (сохраняет текущие 3 retry в `finalize.rs` или переносит их в пул). Не отправлять финал на слот, где уже >1 финала, если есть альтернатива.
- учёт нагрузки: `active_streams`, `active_finals`, `queued_finals`, последнее время ответа/ошибок; политика выбора — взвешенный least-loaded, чтобы непрерывный puck-stream на слоте 0 не забирал финалы, когда слот 1 свободен.
- сохранить существующие лимиты движка: один активный промпт + ≤2 фоновых финализаций; `max_live_sessions` можно начать реально применять как глобальный/на слот лимит после замера.
- логика команд/таймстемпов не меняется: пул прозрачен для `MlxAsrStream`, `engine/feed.rs`, `finalize.rs`, `AsrService`.

### 5.5. Маршрутизация и приоритеты (рекомендуемая политика)

1. Слоты делятся по здоровью: только `healthy && ready` участвуют в выборе; иначе fallback на любой healthy (с ошибкой/деградацией в статусе).
2. Live-сессия: sticky на всё время жизни; выбор — минимальный вес `W_live*active_streams + W_final*active_finals` (например, live=1.0, final=0.5), при равенстве — меньший индекс. Не мигрировать существующую сессию между слотами (StreamingSession привязана к процессу).
3. Финал: сначала слоты с `active_streams==0`, среди них минимальный `active_finals`; если все заняты live — минимальный вес; при отсутствии свободных слотов ждать до таймаута, затем отправить на least-loaded. Это даёт шайбе на USB естественное разделение: непрерывный commands-stream на слоте A, финал — на слоте B.
4. При падении слота: новые сессии идут на здоровые; существующий live-stream получает ошибку и переоткрывается в `feed.rs`; финал ретраится на другом слоте. Текущие данные в памяти сессии теряются на границе переоткрытия (как сегодня при рестарте MLX) — задокументировать.
5. Опциональный режим «роли»: слот 0 — live/commands, слот 1 — final; можно реализовать как частный случай весов/резервирования, но не делать обязательным — least-loaded проще и устойчивее к офлайну одного слота.

### 5.6. Наблюдаемость и эксплуатация

- `/api/v1/status`: `asr.slots: [{ index, base_url, ready, model_loaded, pid, restarts, last_error, rss_bytes, managed, warmup_in_progress, last_health_ms, active_streams, active_finals }]`, агрегаты для совместимости.
- `/health`: `ok`, если сервер жив; в `/api/v1/status` и логах — degraded при части пула; решение о HTTP-коде degraded согласовать с планом (не ломать клиентов).
- Логи: переходы слотов (spawn/adopt/ready/error/restart), выбор слота для сессий/финалов (debug), таймауты очереди; без токенов.
- `doctor --json`: проверка портов, PID, manifest, готовности каждого слота.
- LaunchAgent не меняется по контракту: один серверный процесс управляет всеми слотами; внешние MLX-процессы на портах пула должны корректно adopt/останавливаться по политике (документировать в RUNBOOK).

### 5.7. Тестирование и приёмка

Юнит-тесты:
- выбор слота: sticky, least-loaded, приоритет финала на idle, fallback при unhealthy, таймаут очереди, учёт active_streams/finals;
- конфиг: `mlx_pool_size=1` совместим с текущим поведением; производные порты; валидация диапазона;
- агрегированный статус и обратная совместимость полей.

Интеграционные (mock):
- пул из 2 слотов с моками: 2 live-сессии параллельно, live+final, 2 финала; проверка распределения и лимитов;
- падение одного слота: сессия переоткрывается на другом, финал ретраится; супервизор рестартит только упавший слот, второй не затронут.

Реальные MLX/M1 Pro:
- запуск 2 процессов на 8731/8732, прогрев обоих, RSS/память, отсутствие свопа;
- замер: baseline single (уже есть: streaming 297 мс/RTFx 8.12×, final 121 мс/RTFx 19.88×) vs 2 параллельных финала/стрима; проверить, что параллельный финал не блокирует continuous live-сессию;
- сценарий шайбы: непрерывный поток команд + финал после «конец промпта» — стоп-латентность и качество финала не хуже single-slot;
- `replay_history.py --limit 5 --verbose` и длинный реальный промпт: без регрессий, команды не протекают, preview растёт;
- e2e через сервер/клиент/эмулятор шайбы; проверка `text.ack`, архива, статуса.

Приёмка:
- при `mlx_pool_size=1` все текущие тесты и поведение идентичны;
- при `=2` нет регрессий по командам/live/final/архиву, статус показывает оба слота, падение одного не роняет сервер и восстанавливается супервизором;
- замеры фиксируются в `server/BENCH.md` и HANDOFF.

### 5.8. Этапы внедрения (минимальные коммиты)

1. Config + статус/доктор: поля пула, производные порты, статус `slots`, `doctor`; без изменения поведения при `pool_size=1`.
2. Супервизор пула: обобщение на N слотов, adopt/spawn/health/backoff/стоп, тесты супервизора.
3. Роутер `PoolAsrEngine` + обёртка липкого стрима + выбор слота для финала, юнит-тесты политики; интеграция в `build_asr_service`.
4. Интеграционные и реальные тесты/замеры, документация (RUNBOOK, BENCH, знания/сервер, HANDOFF, ПАМЯТЬ).
5. Только после зелёных тестов включать `mlx_pool_size=2` на рабочем MacBook; при проблемах вернуть 1 (флаг конфига).

### 5.9. Риски и открытые вопросы для GLM 5.4

- **Ресурсы M1 Pro**: два процесса TinyASR ~400–450 МБ RSS + Metal-конкуренция; проверить реальные замеры и своп. Достаточно ли 2 слотов или нужен 3-й под финалы при `max_live_sessions=2` + 2 фоновых финализациях?
- **Sticky-сессии и рестарт**: правильно ли, что при падении слота текущая StreamingSession теряется и `feed.rs` переоткрывает её с новым `session_base`? Не ломает ли это таймстемпы команд/обрезку и не теряет ли команды во время рестарта?
- **Политика ready**: пул готов при хотя бы одном ready-слоте или требовать все? Что показывать в `/health`/`/api/v1/status` и клиенту при деградации?
- **Очередь финалов**: ограниченное ожидание + least-loaded или жёсткое резервирование слота под финал? Нужно ли ставить финал в очередь, если все слоты заняты live, или сразу отправлять на least-loaded (риск задержки)?
- **Adopt внешних процессов**: для пула из 2 портов как отличить свой/чужой процесс на порту, чтобы не убить сторонний `mlx-audio.server` при shutdown и корректно переиспользовать при старте?
- **Backward compatibility API**: оставлять ли старые поля `mlx_pid/restarts/...` или клиенты/скрипты (replay/доктор) должны перейти на `slots`? Как не сломать существующие проверки статуса?
- **Реальный ли прирост**: измерить, сколько времени финал ждёт за continuous live-сессией на одном процессе; если очередь коротка (сотни мс) и жалоб нет — возможно, пул не нужен сейчас и достаточно оставить конфиг/план как задел.
- **Планирование реализации**: не усложняет ли пул текущий небольшой сервер (`engine/mod.rs` 4078 строк, supervisor 520 строк); можно ли ограничиться 2 слотами с фиксированной ролью (slot 0 live, slot 1 final) как более простой MVP пула?

### 5.10. Что нужно от анализа GLM 5.4

1. Проверить соответствие плана текущему коду (`server/src/asr/{mlx,supervisor,mod}.rs`, `config.rs`, `engine/{feed,finalize,mod}.rs`) и указать ошибки/пропущенные места.
2. Оценить выбранную политику маршрутизации и пригодность для шайбы (USB continuous commands + финал; батарея button toggle; mac-микрофон как второй источник).
3. Предложить упрощения/альтернативы (например, 2 слота с фиксированными ролями, пул только для финалов, изменение `max_live_sessions`, или доказательство, что пул не нужен после persistent streaming).
4. Дать приоритетный список шагов реализации и тестов, риски по памяти/GPU/таймстемпам, критерии включения по умолчанию.
5. Отдельно проверить, не устарели ли какие-то утверждения раздела 2 этого документа относительно текущего `main` (`git log`, тесты, конфиг).

---

## 6. Быстрые ссылки для анализа

- Код ASR: `server/src/asr/mod.rs` (трейты/сервис), `server/src/asr/mlx.rs` (final/live, `/v1/realtime`), `server/src/asr/supervisor.rs` (одиночный супервизор), `server/src/asr/mock.rs`.
- Движок: `server/src/engine/mod.rs` (актор/команды), `server/src/engine/feed.rs` (очередь/переоткрытие live-сессии), `server/src/engine/finalize.rs` (финал, очистка, retry), `server/src/audio/commands.rs`.
- Конфиг/статус: `server/src/config.rs`, `server/src/state.rs`, `server/src/http_api.rs`, `server/src/ws.rs`.
- Планы: `план работы/PLAN.md`, `план работы/server/*`, `план работы/АНАЛИЗ_ДЛЯ_GLM.md` (раздел 10 — обновление после persistent streaming).
- Документы состояния: `HANDOFF.md`, `ПАМЯТЬ_СЕССИИ.md`, `знания/сервер.md`, `знания/протокол.md`, `знания/mac-клиент.md`, `знания/тестирование.md`, `server/BENCH.md`, `server/docs/RUNBOOK.md`.
- Тесты и скрипты: `server/tests/*`, `server/scripts/replay_history.py`, `server/scripts/patch_mlx_realtime_language.py`, `server/scripts/patch_mlx_partials.py` (исторический), `server/tests/fixtures/*`.

---

## 7. Команды проверки (для воспроизведения перед анализом)

```bash
# Rust
cd protocol/rust/voiceinput-protocol && source "$HOME/.cargo/env" && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cd mac-client/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib

# История (python из mlx-venv; не засоряет живую историю)
PY="$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python"
"$PY" server/scripts/replay_history.py --limit 5 --verbose
"$PY" server/scripts/replay_history.py --all-mic

# Статус живого сервера (токен не печатать)
curl -s http://127.0.0.1:8720/health
# /api/v1/status с Authorization: Bearer <hermes_token из $DATA/config.toml>
```

Ограничения: Mac Studio не трогать; токены не печатать; пользовательские данные не удалять без бэкапа; для экспериментов с пулом использовать временные DATA/порты или бэкап `$DATA/backups/`.
