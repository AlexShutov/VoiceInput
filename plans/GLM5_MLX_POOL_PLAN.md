# Пул MLX-слотов VoiceInput: план реализации и актуальное состояние для анализа GLM 5.4

Дата: 2027-01-01. База: `main`, последний коммит `0b159c9` (persistent `/v1/realtime`). Документ описывает (1) всё уже реализованное и проверенное состояние проекта, (2) отклонения от первоначального плана, (3) предлагаемый план реализации пула MLX-слотов. Предназначен для независимого анализа облачной GLM 5.4: нужно проверить план на ошибки/упрощения и оценить риски.

**Ревизия после отчёта ГЛМ 5.4 (`plans/GLM5_MLX_POOL_REPORT.md`):** план принят с правками и **не является следующим обязательным шагом** — сначала обязателен этап 0 (замер очереди финала за live на одном процессе); пул реализуется только если замер покажет деградацию ≥100 мс (или появятся жалобы). Ключевые правки внесены ниже: фактическая модель блокировок `mlx-audio.server`, обобщение существующего `MlxSupervisor` без нового типа, политика pack-first/неявные роли вместо least-loaded, отказ от очереди финалов и `final_prefers_idle`, circuit-breaker/таймауты connect, проверка команды процесса при adopt, единый владелец прогрева, `doctor` и агрегат `slots[]` — в этапе 1. Полный список правок — в разделе 8.

**Важно:** прежний `plans/GLM_ANALYSIS.md` писался до перехода на persistent `/v1/realtime`; его раздел 2 частично устарел (там ещё указан старый `/v1/audio/transcriptions/realtime` и partial-патч). Актуальная картина — в этом документе и в разделе 10 старого файла.

---

## 1. Краткое резюме текущего состояния

- MVP реализован полностью для протокола, сервера и macOS-клиента; шайба `device_s3` и Windows-клиент — следующие этапы.
- Сервер работает на MacBook Pro 14″ M1 Pro (16 ГБ RAM) под LaunchAgent `com.alex.voiceinput.server`; порт протокола 8720; ASR — локальный `mlx_audio.server` на `127.0.0.1:8731` под супервизором сервера, модель TinyASR (`TelegramMessenger/TinyASR`, пак `en-ru-uk`), язык голоса `en`.
- Live-текст переведён на постоянную `StreamingSession` TinyASR через `/v1/realtime` с языком `en` и дельты по мере речи; старые периодические partial-передекодирования больше не используются live.
- Пользовательский архив — `~/Documents/voice/input/<YYYY-MM-DD>/` (аудио + дневной `transcriptions.txt`), служебная БД/логи — в `~/Library/Application Support/VoiceInputServer/`.
- Тесты (на 2027-01-01 после правок ГЛМ5): protocol 26 passed (17 unit + 6 proptest + 3 golden-фикстуры), server 93 passed (70 unit + 2 http_limits + 17 mock_flows + 3 real_mlx + 1 supervisor, 1 ignored bench), mac-client 101 passed; `cargo fmt --check` и `cargo clippy --all-targets -- -D warnings` зелёные во всех Rust-компонентах.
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
- Тесты: 17 unit + 6 property + 3 golden-фикстуры (`tests/fixtures.rs`).

### 2.2. Сервер `server/` (Rust / axum 0.8 / tokio / rusqlite FTS5)

**Конфиг и запуск**
- `$DATA/config.toml` (режим 0600; токены ролей `client_token`, `puck_token`, `hermes_token` генерируются при первом запуске и не логируются), валидация, пути, atomic write, sha256, ct_eq.
- CLI `voice-input-server serve|models|doctor|tokens|db|version`; `models fetch/list` (скачивание пака HF потоком, проверка SHA-256, `$DATA/models/manifest.json`), `doctor --json` без токенов, single-instance flock, graceful SIGINT/SIGTERM, дневные логи.
- LaunchAgent plist и скрипты `install.sh`/`uninstall.sh`/`fetch-models.sh`; LaunchAgent установлен и работает.

**WS и движок**
- `/ws/client` и `/ws/puck`: Bearer/query-токены по ролям, `hello_ok` строго первым сообщением, реестр клиентов/шайб, дубликат соединения закрывает старое (4403), таймауты/закрытия, ping, валидация кадров (3 плохих кадра → error `bad_frame` без закрытия соединения). Есть отдельный типизированный `client_error` на сервере.
- Аудио-таймлайн: `shift += g − min(g, 2000 мс)`, позиция = `first_sample − base − shift`; перекрытия/DISCONTINUITY/`gaps[]`; кольца pre-roll/буфера, `RecordingBuffer.max_samples=(max_prompt_ms+2000)*16000`; BF stereo→mono (`select_mic1` по умолчанию, также delay_and_sum/select_best).
- Команды «start prompt…» / «end prompt…» на английском: нормализация, Левенштейн ≤1 для токенов ≥4 и fuzzy для первого слова («Кондец промпта»), склеенные слова на границе (`промптатест`), подтверждение двумя partial или Commit; обрезка по span/таймстемпам.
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
  - final: `POST /v1/audio/transcriptions` (language=en, verbose_json, word_timestamps; TinyASR default beam=4 — параметр beam эндпоинт не принимает).
  - live: постоянная `StreamingSession` TinyASR через WS `/v1/realtime?model=...&language=en`; аудио шлётся PCM16 чанками (60 мс под WebRTC VAD 30 мс); token-дельты → `Partial{preview_only:true}`, авторитетные снимки каждые ~260 мс → `Partial{preview_only:false}` (детекция команд/preview), `finish()` шлёт commit → `Commit`; таймстемпы слов компенсируют ~0.6 с streaming-задержки.
  - Для языка `en` в venv применён воспроизводимый патч `server/scripts/patch_mlx_realtime_language.py` (без него TinyASR открывает сессию с языком по умолчанию `en`). Старый `patch_mlx_partials.py` для live больше не используется.
- `MlxSupervisor`: один процесс на `mlx_base_url` (по умолчанию `127.0.0.1:8731`); adopt уже запущенного внешнего сервера по `lsof` PID или spawn `python -m mlx_audio.server` из `$DATA/mlx-venv`; лог `$DATA/logs/mlx-audio.log`, pid `$DATA/run/mlx-audio.pid`; прогрев через `POST /v1/models?model_name=...`; health-check `/v1/models`; экспоненциальный backoff 1→30 с; защита от циклов (10 рестартов/10 мин); статус в `/api/v1/status`; корректная остановка по SIGTERM.

**Асинхронный ASR-feed**
- `engine/feed.rs`: bounded очередь аудио-кадров (при переполнении drop-oldest + перезапуск сессии), токио-воркер на поток открывает `open_stream` и шлёт кадры; при ошибке push/poll/open сессия закрывается и переоткрывается (retry 500 мс, новый `session_base` по позиции кадра). Это существующий механизм восстановления live-сессии — пул должен его сохранить.

**Тесты сервера**
- 47+ unit, `tests/mock_flows.rs` (13 сценариев), `tests/http_limits.rs` (rate limit/upload streaming с контролем RSS), `tests/real_mlx.rs` (финал/стриминг на фикстурах, e2e команд через сервер, bench), `tests/supervisor.rs` (adopt внешнего MLX, readiness, не убивает внешний сервер). Итого 91 passed (70 unit + 2 http_limits + 17 mock_flows + 3 real_mlx + 1 supervisor; 1 ignored bench) на 2027-01-01.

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
- M1 Pro замеры: final `en_short` (834 мс) 64 мс / RTFx 12.99×; final `en_prompt` (2413 мс) 121 мс / RTFx 19.88×; streaming `en_prompt` 297 мс / RTFx 8.12×; RSS MLX после прогрева ~200–225 МБ, Rust-сервер в простое ~15 МБ.
- Живой e2e (MLX + сервер + mac-клиент + эмулятор шайбы) прошёл: текст «Открой файл настроек.», FLAC-архив stereo + `asr_mono.wav`, HTTP API/search/Range/export проверены, клиент получил text и отправил text.ack.
- Replay реального длинного промпта после persistent streaming: PASS, 170 обновлений preview мелкими порциями (~0.25 с), стоп-фраза ~1.56 с, финал совпал с историей, обрывов нет.
- Инструменты тестирования: `server/scripts/replay_history.py` (изолированный сервер :8721 на каждый промпт, реальные `_asr.wav` из `~/Documents/voice/input` + тексты БД, проверки команд/preview/stop latency), навык `voiceinput-testing`; правило — прогонять историю до/после правок голосовой логики.

### 2.5. Что не реализовано / осталось

- Шайба `device_s3` (ESP-IDF, C++/GoF, строгий gate через Espressif-IDE/MCP) и Windows-клиент — вне текущей итерации.
- Future hookы сервера: mDNS-анонс (`mdns_enabled` пока не влияет), CPU TinyASR fallback за трейтом `AsrEngine`, отдельная таблица `assets` (метаданные в `prompts`), часть полей конфига влияет слабо, retention-планировщик в engine tick, `max_live_sessions` объявлен в конфиге, но фактически нигде не применяется (число live-сессий = число audio.begin-потоков с live, `engine/mod.rs:2113–2147`).
- Ручные шаги пользователя: доверить сертификат в Keychain (опционально), проверить вставку/хоткей на живом GUI в разных приложениях, вставить Microphone/Accessibility/Input Monitoring при необходимости (ранее Microphone и Accessibility выданы; Input Monitoring не требуется для хоткея через Accessibility).

---

## 3. Отклонения от первоначального плана и пост-MVP правки

Первоначальный план (`plans/PLAN.md` и планы компонентов) писался до практических замеров; по результатам реализации/эксплуатации он редактировался:

1. **MLX-пакет**: PyPI `mlx-audio 0.6.13` не содержал TinyASR → venv обновлён на upstream commit `264110a`. Это зафиксировано в манифесте и BENCH/RUNBOOK.
2. **Live-эндпоинт**: план предполагал `/v1/audio/transcriptions/realtime` (или `/v1/realtime`), фактически сначала использовался первый с периодическим передекодированием и патчем `patch_mlx_partials.py`, затем после замера блокировки переведён на постоянную `StreamingSession` `/v1/realtime?language=en`; язык патчится скриптом `patch_mlx_realtime_language.py`. Старый partial-патч для live больше не нужен.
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
10. **Пул MLX-слотов** не был частью первоначального MVP-плана; он появился как гипотеза при жалобе на «зависающий» live-текст, затем был отложен, т.к. persistent streaming устранил основную причину. Сейчас остаётся future hook для финального прохода/параллельных сессий (см. раздел 5).

---

## 4. Проблема, которую решает пул (контекст замера)

Наблюдение на реальном 8-секундном аудио до persistent streaming:
- в `mlx_audio.server` один uvicorn-worker и синхронный вызов `generate()` в цикле приёма WS-аудио;
- пока считается partial (0.3–0.6 с на буфер до ~5 с), сервер не читает следующие аудио-чанки → TCP backpressure → очередь растёт; отправка 8 с записи заняла 13.2 с вместо ~8.9 с (отставание ~4.3 с); при этом partial приходил с задержкой, отсюда «зависание» текста и обрыв длинных промптов автостопом.

Persistent `StreamingSession` устранила повторное декодирование растущего буфера: один поток получает инкрементальные дельты без блокировки приёма. **Но один процесс MLX всё равно сериализует все одновременные сессии и финальные запросы.** Уточнения ГЛМ по коду `mlx_audio` (venv):
- один uvicorn-worker (`server.py:2394`); все `/v1/realtime`-сессии процесса декодируют на event-loop-потоке под одним глобальным `REALTIME_INFERENCE_LOCK` (`server.py:2034–2274`), шаг ~16/с на непрерывный поток (чанки 60 мс, `turn_detection=null` — шаг даже на тишине);
- финалы `/v1/audio/transcriptions` исполняет единственный broker-поток (`server_inference.py:151`, `STTExecutionAdapter.run_serial`) — финалы сериализованы между собой, но идут параллельно event-loop;
- GPU у процессов общий: пул снимает только CPU-side head-of-line blocking, не GPU-конкуренцию; по BENCH (streaming RTFx 8×, final RTFx 20×) две непрерывные live-сессии занимают ~25 % GPU, финал ждёт не больше одного live-шага (десятки мс).

С шайбой это проявляется так:
- USB-шайба держит commands-поток ожидания команд (запись по "start prompt") 24/7 — одна постоянная realtime-сессия занимает единственный процесс;
- финальный проход после "end prompt" идёт через тот же процесс и может встать за live-декодированием;
- при втором источнике (mac-микрофон) появляется ещё одна live-сессия; фактически `max_live_sessions=2` не применяется, а до 2 фоновых финализаций могут дать очередь и просадку задержки/таймстемпов команд;
- сервер уже имеет механизм переоткрытия live-сессии при ошибке (`feed.rs:130–152, 165–203`) и retry финала (3 попытки в `finalize.rs:134–163`), что упрощает интеграцию пула.
- Ответ по sticky/рестарту: таймстемпы не ломаются — `feed.rs:133–134` ставит `session_base` = позиция кадра, слова маппятся через `map_word(session_base)` (`engine/mod.rs:3660–3665`); committed-слова живут в `LiveState.live_words`, теряется только незакоммиченный partial. Реальный риск — команда в окне переоткрытия (~0.5–2 с) и `finish()` старого стрима до 6 с (`mlx.rs:728`) на зависшем слоте.

---

## 5. Предлагаемый план реализации пула MLX-слотов

### 5.1. Терминология и цель

**Слот (slot)** — независимый процесс `python -m mlx_audio.server` на отдельном локальном порту (например, 8731, 8732), с собственным worker и загруженной копией TinyASR в памяти; HF-кэш весов общий на диске. Пул — набор из `mlx_pool_size` слотов под одним супервизором/роутером.

Цель: убрать head-of-line blocking между live-сессиями и финальными проходами при минимальных изменениях существующих контрактов и протокола; протокол шайбы/клиента не меняется, пул полностью server-side.

### 5.2. Конфигурация (обратно совместимая)

В `[asr]` (`server/src/config.rs`):
- `mlx_pool_size: u32 = 1` по умолчанию (сегодняшнее поведение; включается в `2` для эксперимента/эксплуатации), валидация `1..=4`.
- Базовый адрес остаётся `mlx_base_url = "http://127.0.0.1:8731"`; порты слотов вычисляются как `port + index` (slot 0 = базовый порт). Явный список `mlx_slot_urls` не нужен — производные порты проще и предсказуемы.
- `mlx_slot_max_live_sessions` (сколько persistent StreamingSession допускается на слот): политика переполнения — **перелив на следующий слот**, не отказ live (отказ сломал бы непрерывные команды шайбы).
- **Убрать из плана** `mlx_slot_final_timeout_ms` и `final_prefers_idle`: очередь финалов не нужна — движок уже ограничивает 1 активный промпт + ≤2 фоновых финализации, выбор слота мгновенный.
- `max_live_sessions` в текущем конфиге мёртвое поле: решить его судьбу — применить как реальный лимит (глобальный или на слот) или удалить из конфига/плана, чтобы не вводить в заблуждение.
- Пути: PID-файлы `$DATA/run/mlx-audio-<index>.pid`, логи `$DATA/logs/mlx-audio-<index>.log`; для каждого слота свой `--log-dir` или префикс в логе, чтобы собственные логи `mlx-audio` не смешивались. Статус `asr.slots[]` в `/api/v1/status`.
- Обратная совместимость API: старые поля `asr.mlx_pid/restarts/last_error/rss_bytes` оставить агрегированными (`ready/model_loaded/warmup` = any по слотам, `restarts` = сумма, `rss` = сумма, `pid/last_error` = слот 0 или последняя ошибка); детальный источник истины — новый массив `slots`.
- `doctor` проверяет все порты пула и состояние каждого слота **уже в этапе 1** (не в 5.6); `models fetch` не меняется.

### 5.3. Супервизор пула (`server/src/asr/supervisor.rs`)

Обобщить существующий `MlxSupervisor` **на месте**, сохранив `snapshot()`/`stop()`; новый тип `MlxPoolSupervisor` не нужен (меньше правок в `state.rs:53`, `app.rs:72`, `main.rs:265–273`, `asr/mod.rs:123`, `tests/supervisor.rs`):
- внутри `Vec<SlotState>`; каждый слот — отдельный tokio-task `run_slot(index, host, port, pid_file, log_file)` со своим состоянием: `ready`, `model_loaded`, `pid`, `restarts`, `last_error`, `rss_bytes`, `managed`, `warmup_in_progress`, `last_health_ms`, `port`, `active_streams`, `active_finals`.
- на старте слоты поднимаются последовательно: probe `/v1/models`; если сервер уже здоров — adopt PID через `lsof`, иначе spawn из `$DATA/mlx-venv`. **Обязательная проверка команды процесса** (`ps -o command=` содержит `mlx_audio.server`) перед adopt: `discover_external_pid` сейчас берёт первый LISTEN-pid без проверки, на производных портах можно усыновить чужой сервис. Усыновлённые процессы при shutdown не убивать (как текущий тест `supervisor.rs`), но учитывать риск phantom-процесса после краша сервера.
- `spawn_mlx_process` сейчас читает `cfg.asr.mlx_base_url` напрямую и открывает общий лог (`supervisor.rs:164, 174`): передавать параметры `(host, port, index)` и per-slot pid/log.
- прогрев модели в каждом слоте через `POST /v1/models?model_name=...`; **единственный владелец прогрева — супервизор**: убрать дублирующий прогрев из `MlxAsrEngine::load` (`mlx.rs:119–134`), оставив там только проверку/ожидание готовности.
- готовность слота считается только при наличии модели в `/v1/models`. Агрегат `ready/model_loaded/warmup` считается **в супервизоре**, потому что `/api/v1/status` берёт `asr.ready` из его снимка (`http_api.rs:66–72`); `AsrService.ready()` используется только без супервизора.
- health-check каждого слота независимо, свой backoff 1→30 с и свой лимит рестартов за 10 мин; рестарт одного слота не трогает остальные; при остановке сервера SIGTERM всем owned-процессам, pid-файлы удаляются.
- рестарт-циклы считать по слоту, чтобы один сломанный порт не валил пул.

### 5.4. Роутер/движок пула (`server/src/asr/pool.rs`)

Ввести `PoolAsrEngine` (реализует `AsrEngine`) над слотами; при `pool_size == 1` `build_asr_service` возвращает прежний `MlxAsrEngine` без изменений (поведение байт-в-байт прежнее):
- слоты строить конструктором с полями из `cfg` (не через `MlxAsrEngine::from_base_url`: он жёстко задаёт `request_timeout_ms=120_000` и `revision="unpinned"`, `mlx.rs:45–54`).
- структура слота: `Slot { engine: MlxAsrEngine, live: AtomicU32, finals: AtomicU32, suspect_until }`; RAII-гарды `live/final` внутри пула (`CountingStream` в `AsrService` остаётся).
- circuit-breaker на transport-ошибку (`suspect_until ≈ now + 10 с`) вместо связки с супервизором; слот исключается из выбора на время suspect, затем проверяется снова.
- `load()` — прогрев/готовность через супервизор без дублирования; вычисление общего `ModelInfo`.
- `check_ready()` — пул готов при хотя бы одном healthy/ready слоте; `ready_slots/total` в статусе; деградация отражается в агрегате супервизора. Strict-режим не обязателен.
- `open_stream(opts)` — **липкое назначение слота** по политике 5.5 и обёртка `PooledStream { inner, slot_index, guard }`; стрим живёт на выбранном слоте весь срок. При ошибке `push/poll/finish` ошибка возвращается в `feed.rs`, тот переоткрывает сессию и получает новый слот. Не мигрировать существующую сессию.
- Добавить таймаут на `connect_async` (`mlx.rs:156` сейчас без таймаута, ready-wait ограничен 120 с): зависший слот не должен надолго блокировать переоткрытие live в `feed.rs`; после таймаута слот помечается suspect.
- `transcribe_file(pcm, opts)` (финал): выбрать слот мгновенно по политике 5.5; при transport-ошибке/connect-ошибке/5xx/circuit-open — **одна повторная попытка на другом слоте внутри `transcribe_file`**. Не ждать полный decode-таймаут текущего цикла `finalize.rs:134–163` (там попытка может ждать `mlx_request_timeout_ms + duration ≥ 125 с`): ввести короткий connect/first-byte таймаут для финала и failover по нему, а не по таймауту декода. Цикл retry в `finalize.rs` не менять.
- Очередь финалов и `queued_finals` не нужны: выбор слота мгновенный, движок уже ограничивает 1 активный промпт + ≤2 фоновых финализаций. `mlx_slot_max_live_sessions` применять с переливом live на следующий слот.
- логика команд/таймстемпов не меняется: пул прозрачен для `MlxAsrStream`, `engine/feed.rs`, `finalize.rs`, `AsrService`.

### 5.5. Маршрутизация и приоритеты (принятая политика: pack-first + неявные роли)

Принята политика из отчёта ГЛМ (N=2, неявные роли; least-loaded не нужен):
1. Слоты делятся по здоровью: только `healthy && ready && !suspect` участвуют в выборе; иначе fallback на любой healthy (деградация в статусе).
2. Live-сессия: **pack-first** — выбрать healthy-слот с наименьшим индексом, где `live < mlx_slot_max_live_sessions`; иначе перелив на следующий. Sticky на всё время жизни; при падении слота сессия переоткрывается в `feed.rs` и получает новый слот.
3. Финал: первый healthy-слот с `live == 0`, иначе минимальный вес `live*1.0 + finals`. Одна повторная попытка на следующем слоте при transport-ошибке.
4. Почему так: при двух непрерывных источниках (USB-шайба commands + mac-микрофон commands, он уже включён) least-loaded дал бы обоим слотам по одному live — ветка «слоты с `live==0`» не сработала бы никогда, финал не изолирован. Pack-first держит обе непрерывные live-сессии на слоте 0 (взаимное ожидание ≤ одного шага), а финал всегда уходит на свободный слот 1; при падении слота 1 финалы идут на слот 0 (как сегодня), при падении слота 0 live уходят на слот 1.
5. Пригодность для шайбы: USB continuous commands — sticky live на слоте 0, финал на слоте 1, после "end prompt" commands-поток продолжается без миграции; батарея/button toggle — короткий live + финал, конфликтов нет; mac-микрофон — вторая live на слоте 0, влияние только на латентность стоп-фразы (замерять, цель — не хуже +100 мс к текущим ~1.56 с).
6. N=3 только если замер покажет, что две live на одном слоте заметно мешают друг другу. GPU у процессов общий: пул снимает только CPU-side head-of-line blocking, не GPU-конкуренцию.

### 5.6. Наблюдаемость и эксплуатация

- `/api/v1/status`: `asr.slots: [{ index, port, ready, model_loaded, pid, restarts, last_error, rss_bytes, managed, warmup_in_progress, last_health_ms, active_streams, active_finals, suspect }]`, агрегаты для совместимости (`ready/model_loaded/warmup` any, restarts/rss сумма, pid/last_error слот 0 или последняя ошибка).
- `/health`: `ok`, если сервер жив; в `/api/v1/status` и логах — degraded при части пула; HTTP-код degraded не менять без согласования с планом.
- Метрики для этапа 0: `asr.final_wait_ms` (ожидание финала за live/очередью слота) и `asr.final_ms` в статусе/логе.
- Логи: переходы слотов (spawn/adopt/ready/error/restart), выбор слота для сессий/финалов (debug), suspect/circuit-open; без токенов; per-slot файлы/префикс.
- `doctor --json`: проверка всех портов пула, PID, manifest, готовности каждого слота — часть этапа 1.
- LaunchAgent не меняется: один серверный процесс управляет всеми слотами; внешние MLX-процессы на портах пула adopt по проверке команды процесса; документировать в RUNBOOK.
- Устаревшие строки (исправлены 2027-01-01, кроме привязки тестов к 8731): `HANDOFF.md`/`server/AGENTS.md` синхронизированы (91 passed); `tests/real_mlx.rs` и `tests/supervisor.rs` всё ещё жёстко привязаны к 8731 — параметризовать порты для тестов пула.

### 5.7. Тестирование и приёмка

Этап 0 (до реализации пула):
- метрики `final_wait_ms`/`final_ms`; A/B на живом сервере: финал при параллельной непрерывной `/v1/realtime`-сессии (тишина + фикстура) против финала без неё; записать в BENCH. Критерий перехода к пулу — деградация ≥100 мс или жалобы.

Юнит-тесты:
- выбор слота: pack-first на слот с наименьшим индексом, перелив при `live ≥ cap`, финал к `live==0`, fallback при unhealthy/suspect, circuit-breaker, учёт active_streams/finals;
- конфиг: `mlx_pool_size=1` совместим с текущим поведением; производные порты; валидация 1..=4;
- агрегированный статус и обратная совместимость полей.

Интеграционные (mock):
- пул из 2 слотов с моками (`/v1/realtime` + transcriptions): 2 live-сессии (обе на слоте 0 при cap≥2), live+final (финал на слоте 1), 2 финала; распределение и лимиты;
- падение одного слота: live переоткрывается на другом, финал ретраится на другом слоте; супервизор рестартит только упавший слот, второй не затронут;
- супервизор: временный DATA/порты — падение одного слота не трогает второй, усыновлённый процесс не убивается, чужой процесс на порту не усыновляется.

Реальные MLX/M1 Pro:
- запуск 2 процессов из одного venv на 8731/8732 (патч языка действует на оба), прогрев обоих, RSS/memory, своп 0;
- замер: baseline single (streaming 297 мс/RTFx 8.12×, final 121 мс/RTFx 19.88×) vs 2 параллельных финала/стрима и A/B латентности финала;
- сценарий шайбы: непрерывный поток команд + финал после "end prompt" — стоп-латентность и качество финала не хуже single-slot; длинный промпт ≥60 с при непрерывном потоке;
- `replay_history.py --limit 5 --verbose` (и `--all-mic` по возможности): без регрессий, команды не протекают, preview растёт;
- e2e через сервер/клиент/эмулятор шайбы; проверка `text.ack`, архива, статуса.

Критерии включения `mlx_pool_size=2` по умолчанию (одновременно):
1. Замер показывает сокращение латентности финала ≥30 % или ≥200 мс p95 при 2 непрерывных live; иначе оставить 1 и пересматривать после появления шайбы.
2. Латентность стоп-фразы и cadence preview не хуже single (±100 мс), replay истории и длинный промпт без регрессий.
3. Суммарный RSS ≤500 МБ, своп 0.
4. Падение одного слота не роняет сервер: второй принимает live и финалы, супервизор восстанавливает упавший.
5. Числа зафиксированы в `server/BENCH.md` и HANDOFF.

Приёмка:
- при `mlx_pool_size=1` все текущие тесты и поведение идентичны;
- при `=2` нет регрессий по командам/live/final/архиву, статус показывает оба слота и агрегаты, падение одного восстанавливается супервизором.

### 5.8. Этапы внедрения (минимальные коммиты, порядок после ревью ГЛМ)

0. **Этап 0 (сначала):** метрики `asr.final_wait_ms/final_ms` в лог/статус + A/B-замер финала при параллельной непрерывной `/v1/realtime`-сессии; запись в BENCH. Решить по результату: делать пул или оставить `mlx_pool_size` как future hook. Дополнительно оценить альтернативы без новых процессов: чанки 120 мс для continuous-потоков (вдвое меньше шагов GPU, но +латентность live), server_vad в mlx-audio (feed только на речи, тянет Silero-VAD из HF и меняет тайминги команд — не для MVP).
1. **Независимые фиксы (полезны и без пула):** таймаут `connect_async`; проверка команды процесса в `discover_external_pid`; единый владелец прогрева; чистка устаревших строк HANDOFF/AGENTS; параметризация портов в real_mlx/supervisor тестах; судьба мёртвого `max_live_sessions`.
2. **Config + статус + doctor:** поля пула, производные порты, `slots[]`, агрегаты; `doctor` по всем портам; тесты валидации конфига/агрегата; поведение при `pool_size=1` прежнее.
3. **Супервизор N слотов:** обобщение `MlxSupervisor` на месте (`run_slot`, per-slot pid/log, последовательный старт); тесты на временных DATA/портах.
4. **`PoolAsrEngine` + политика pack-first + circuit-breaker:** юнит-тесты политики, интеграция на двух моках, переоткрытие в `feed.rs`.
5. **Реальные тесты/замеры:** 2 процесса, RSS/своп, A/B финала и стоп-фразы, длинный промпт, replay, e2e; документация и критерии включения.
6. Включать `mlx_pool_size=2` на рабочем MacBook только при выполнении критериев 5.7; при проблемах вернуть 1 флагом конфига.

### 5.9. Риски и оставшиеся решения после ревью ГЛМ

Принятые ответы:
- **Реальный прирост**: по коду `mlx_audio` финал идёт в отдельном broker-потоке параллельно event-loop и ждёт не более одного live-шага (десятки мс); пул снимает лишь CPU-side head-of-line blocking, не GPU-конкуренцию. Поэтому сначала этап 0; пул может оказаться ненужным сейчас.
- **Sticky-сессии и рестарт**: таймстемпы не ломаются (`feed.rs:133–134` + `map_word`), теряется только незакоммиченный partial; реальный риск — команда в окне переоткрытия (~0.5–2 с) и до 6 с `finish()` на зависшем слоте; пул это не усугубляет.
- **Упрощение супервизора**: не вводить новый тип, обобщить существующий; готовность считать в супервизоре.
- **Политика**: pack-first с неявными ролями вместо least-loaded; без очереди финалов/`final_prefers_idle`; `mlx_slot_max_live_sessions` с переливом.
- **Adopt**: проверять команду процесса (`ps -o command=`), иначе производные порты могут усыновить чужой сервис; помнить про phantom/adopted и политику shutdown.

Оставшиеся риски/вопросы:
- **Ресурсы M1 Pro**: два процесса TinyASR ≈200–225 МБ RSS каждый (2 слота ≈450 МБ, 3 ≈675 МБ) + Metal time-slicing: суммарная пропускная способность GPU не растёт, шаги live могут чуть замедлиться; лишний процесс с непрерывным потоком — энергия/тепло; старт/прогрев +3–5 с на слот. Следить за свопом.
- **Судьба `max_live_sessions` и `mlx_slot_max_live_sessions`**: применить/удалить мёртвое поле; выбрать значение cap по умолчанию (1 или 2) по замеру.
- **Очередь и failover**: если все слоты suspect/нездоровы, как быстро отдавать `asr_not_ready`/ошибку; нужен ли короткий connect/first-byte таймаут отдельно для `/v1/realtime` и финала; не ломает ли failover идемпотентность доставки/архива (финал только читает PCM).
- **Backward compatibility**: старые поля статуса (агрегаты) сохранять; проверить скрипты replay/доктор/клиенты на новые поля.
- **N=3 / роли**: нужен ли третий слот при двух непрерывных live и двух фоновых финализациях; достаточно ли N=2 с pack-first.
- **Шайба ещё не реализована**: реальный commands-поток ожидания команд (запись по "start prompt") и его шаг ~16/с появятся позже; критерии включения пересмотреть после интеграции шайбы.

### 5.10. Итог анализа ГЛМ 5.4

Отчёт: `plans/GLM5_MLX_POOL_REPORT.md`. Вердикт — «годен с правками, но не как следующий шаг»: этап 0 обязателен, затем независимые фиксы, затем пул только при подтверждённой деградации. Правки внесены в разделы выше; раздел 8 — сводная таблица принятых изменений.

---

## 6. Быстрые ссылки для анализа

- Код ASR: `server/src/asr/mod.rs` (трейты/сервис), `server/src/asr/mlx.rs` (final/live, `/v1/realtime`), `server/src/asr/supervisor.rs` (одиночный супервизор), `server/src/asr/mock.rs`.
- Движок: `server/src/engine/mod.rs` (актор/команды), `server/src/engine/feed.rs` (очередь/переоткрытие live-сессии), `server/src/engine/finalize.rs` (финал, очистка, retry), `server/src/audio/commands.rs`.
- Конфиг/статус: `server/src/config.rs`, `server/src/state.rs`, `server/src/http_api.rs`, `server/src/ws.rs`.
- Планы: `plans/PLAN.md`, `plans/server/*`, `plans/GLM_ANALYSIS.md` (раздел 10 — обновление после persistent streaming).
- Документы состояния: `HANDOFF.md`, `SESSION_MEMORY.md`, `knowledge/server.md`, `knowledge/protocol.md`, `knowledge/mac-client.md`, `knowledge/testing.md`, `server/BENCH.md`, `server/docs/RUNBOOK.md`.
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

---

## 8. Сводка правок по отчёту ГЛМ 5.4 (`GLM5_MLX_POOL_REPORT.md`)

| Пункт плана | Было | Принято после ревью | Где в плане |
|---|---|---|---|
| Очерёдность | Пул — следующий шаг | Сначала этап 0: метрики/ A/B финала за live; пул только при деградации ≥100 мс или жалобах | шапка, 5.7, 5.8 |
| Модель блокировок | «один процесс сериализует всё» | Уточнено: `/v1/realtime` под глобальным `REALTIME_INFERENCE_LOCK`, шаг ~16/с даже на тишине; финалы в отдельном broker-потоке параллельно event-loop; GPU общий | 4 |
| `max_live_sessions` | «может дать очередь» | Поле фактически не применяется; решить судьбу (применить/удалить); `mlx_slot_max_live_sessions` — с переливом, не отказом | 2.5, 5.2, 5.9 |
| Ready-политика | В `PoolAsrEngine.check_ready` | Агрегат готовности считать в супервизоре (`/api/v1/status` берёт снимок супервизора) | 5.3 |
| Супервизор | Новый `MlxPoolSupervisor` | Обобщить `MlxSupervisor` на месте, сохранив `snapshot()/stop()`; меньше правок в state/app/main/mod/tests | 5.3 |
| Пути слотов | Общий лог/pid | Per-slot pid/log, параметры `(host, port, index)` в `spawn_mlx_process`, отдельный `--log-dir`/префикс | 5.2, 5.3 |
| Конструктор слота | `MlxAsrEngine::from_base_url` | Не использовать (фиксирует 120 с/unpinned); конструктор из `cfg` | 5.4 |
| Adopt | Проверка порта/процесса «желательна» | Обязательная проверка `ps -o command=` на `mlx_audio.server`; помнить про phantom/adopted shutdown | 5.3, 5.9 |
| Политика N=2 | Least-loaded | Pack-first + неявные роли: live пакуются на слот 0 до cap, финал — на слот с `live==0`; least-loaded не нужен | 5.5 |
| Очередь финалов | `mlx_slot_final_timeout_ms`, `final_prefers_idle` | Убрать: выбор слота мгновенный, движок ограничивает 1 активный промпт + ≤2 финализации | 5.2, 5.4 |
| Failover финала | Retry по общему таймауту | Короткий connect/first-byte таймаут, одна повторная попытка на другом слоте по connect/5xx/circuit-open; цикл `finalize.rs` не менять | 5.4 |
| Live connect | Без таймаута | Таймаут `connect_async`, пометка слота suspect | 5.4, 5.8 |
| Прогрев | Двойной (супервизор + `MlxAsrEngine::load`) | Единственный владелец — супервизор | 5.3 |
| `doctor` | В разделе эксплуатации | В этап 1 вместе с конфигом/статусом | 5.2, 5.8 |
| Sticky/рестарт | Открытый вопрос | Таймстемпы не ломаются (`feed.rs` `session_base` + `map_word`), теряется только partial; риск — команда в окне переоткрытия и до 6 с `finish()` | 4, 5.9 |
| Устаревшие документы | Исправлено (2027-01-01) | Счётчики/строки синхронизированы; осталась привязка тестов к 8731 | 5.6, 5.8 |
| Критерии включения | Общие | Деградация финала ≥30 %/≥200 мс p95; стоп/preview ±100 мс; RSS ≤500 МБ, своп 0; failover; цифры в BENCH/HANDOFF | 5.7 |
