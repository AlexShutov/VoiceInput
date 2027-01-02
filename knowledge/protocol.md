# Протокол VoiceInput

План: `plans/protocol/PLAN.md`, `plans/protocol/01-transport-auth.md`, `plans/protocol/02-audio-frames.md`, `plans/protocol/03-ws-messages.md`, `plans/protocol/04-http-api.md`, `plans/protocol/05-errors-conventions.md`.

## Инварианты

- Общий крейт `voiceinput-protocol` (Rust) + спека; версия протокола 1.
- Порт по умолчанию **8720**; аутентификация — Bearer-токены по ролям (`puck`, `client`, `hermes`); без TLS в MVP (домашняя сеть), расширение под TLS предусмотрено.
- Токены не печатать в логах и не класть в URL (по возможности — заголовок Authorization); отдельные токены по ролям; redaction в логах.
- Транспорт: WebSocket `/ws/client` и `/ws/puck`, HTTP API (`/health`, `/status`, промпты, поиск, архив, Hermes).
- Аудио-кадры — сырой PCM16 без lossy-кодека; шайба шлёт stereo 16 кГц; клиенты Mac — 48 кГц (ресемпл на сервере/клиенте по контракту), архив получает исходное качество.
- Время и ID — единые конвенции из `plans/protocol/05-errors-conventions.md`: таймстампы UTC, стабильные ID, идемпотентность операций, коды ошибок.
- Discovery/время/переподключение — по `plans/protocol/01-transport-auth.md`.

## Что читать при изменениях

- Меняешь сообщение/поле — обнови `plans/protocol/03-ws-messages.md` и крейт одновременно; проверь обратную совместимость и версионирование из `plans/protocol/PLAN.md`.
- Меняешь кадры/форматы — `plans/protocol/02-audio-frames.md`.
- Меняешь HTTP/архив/Hermes — `plans/protocol/04-http-api.md` и `plans/server/05-archive-db-hermes.md`.
- Ошибки и конвенции — `plans/protocol/05-errors-conventions.md`.
- Voice Lock/dual archive (план, реализация контрактов — B1): `Biometric log/02_plan.md` §8 и `04_puck_variants_and_archive_strategy.md`; добавляются optional поля/сообщения `archive_storage` capability, `archive.storage.status/set/changed`, `archive.pending/ack/cleared`, `biometric.key/read/key.delete/lock/state/result/disabled/updated`, `enroll.*`, `biometric.test.begin/ready/result`, `button` gesture; трансфер `biometric.transfer.*` удалён.
- **Список приёмников/выбор с шайбы (2027-01-01, контракты B1):** сервер ведёт реестр клиентов-приёмников и шлёт шайбе `hello_ok.devices` + broadcast `devices.list` (`client_id,name,os,zone,online,selected`, `selected_client_id`, `revision`; throttle ≤2 Гц при register/unregister/rename/zone/selection); шайба выбирает конкретный приёмник `select_target {mode:"explicit",target_client_id,source:"puck_touch"}` (с шайбы разрешён только `explicit`; `self/auto` → `bad_message`), новый `TargetRef.reason=manual_puck_receiver`, ошибка `unknown_client`; `zone.set` остаётся legacy (выбор клиента зоны). `GET /api/v1/devices` — алиас `/clients` для диагностики. Подробно — `protocol/03-ws-messages.md` §1.3/§4.1/§4.5, `protocol/05-errors-conventions.md`.


## Реализация крейта (2026-12-31)

- Код: `protocol/rust/voiceinput-protocol` (package `voiceinput-protocol`, edition 2024, serde/serde_json/uuid, dev proptest). Используется сервером и mac-клиентом как path-dependency; прошивка реализует ту же спеку на **C++17** вручную (C-интерфейс только на границе BSP/ESP-IDF/LVGL).
- Модули: `lib.rs` (константы `PROTOCOL_VERSION=1`, `AUDIO_MAGIC=0x31414956`, `SAMPLE_RATE_HZ=16000`, `FRAME_MS=20`, `SAMPLES_PER_FRAME=320`, `AUDIO_HEADER_LEN=20`, `MAX_FRAME_BYTES=4096`, `Validate`, `validate_envelope`), `audio.rs` (20-байтовый LE заголовок, флаги FIRST/DISCONTINUITY/PRE_ROLL/LAST, `AudioFrameHeader::encode/decode`, `encode_frame/decode_frame`, валидация magic/version/channels/длины, `s16le_to_f32`/`f32_to_s16le`/`stereo_to_mono_f32`), `msg.rs` (вложенный payload-конверт `WsEnvelope`, `parse_envelope_str`/`make_envelope`, типизированные payload и enum-обёртки `ClientToServer`, `ServerToClient`, `PuckToServer`, `ServerToPuck` со всеми сообщениями 03; неизвестные поля игнорируются, неизвестный type → `ErrorCode::UnknownType`; ручная конвертация `select_target` wire-значений `self/auto/explicit`), `http.rs` (DTO `PromptDto`/`PromptPage`/`PageInfo` с курсорами и `use_updated_mode`, `PromptDetailResponse`, `AssetDto`, `TranscriptDto/WordDto`, `SearchResponse`, `StatusDto`/`AsrStatus` с `mlx_pid/restarts/last_error/rss`, `ClientStatus`/`PuckStatus`, `HealthResponse`, `TargetRequest`, `LanguageRequest/Response`, `ConfigPublic`, `UploadArchiveResponse`, query-структуры), `ids.rs` (`NewId` UUID v7, валидаторы UUID/device_id/zone/languages), `error.rs` (`ErrorCode` — полный реестр кодов 05 + HTTP-маппинг, `ProtocolError`).
- Добавлены `ClientToServer::Error("error", ErrorPayload)` (клиент шлёт `mic_unavailable`; сервер сразу берёт фолбэк) и `PuckToServer::Error("error", ErrorPayload)` (шайба шлёт `audio_unavailable`/`muted`; сервер при `audio_unavailable`/`muted` сразу снимает pending `capture.start` и берёт локальный микрофон цели без таймаута 800 мс); серверные `error` остаются в `ServerToClient`/`ServerToPuck`. Шайба получает финал промпта в `recording.finalized.text` (`recording.started`/`recording.finalized`/`target`/`language` покрыты тестами и golden-фикстурами); отдельное `text` шлётся только целевому клиенту. `recording.finalized` при graceful shutdown: `status=ready, truncated=true, error.code=server_shutdown`, затем close 4413. В `TextPayload` добавлено опциональное поле `auto_enter` (по умолчанию false, в JSON опускается при false; фикстура `server_to_client_text_auto_enter.json`): сервер ставит `true` при команде "end prompt and enter"; целевой клиент нажимает Enter после вставки финала. Шайба получает финал без этого поля.
- Тесты: 17 unit + 6 property (`tests/props.rs`) + 3 golden-фикстуры (`tests/fixtures.rs`) = **26 passed**, `cargo fmt --check` и `cargo clippy --workspace --all-targets -- -D warnings` чистые. Golden-фикстуры `protocol/fixtures/v1/*.json` генерируются крейтом (`examples/gen_fixtures.rs`) и служат эталоном для C++-кодека шайбы: `server_to_puck_{hello_ok,target,state,recording_started,recording_finalized,preview,capture_start,capture_stop,zone_updated,language,config,error,pong}`, `server_to_client_text`, `puck_to_server_{error,audio_begin}`.
- Контрактные нюансы реализации: payload на проводе всегда вложенный; `RecordingFinalizedPayload` не содержит `source_kind/source_id` — клиент запоминает метаданные из `recording.started`; HTTP-загрузка WAV сохраняется как `archive.wav` (lossless как есть), FLAC — как `archive.flac`.

## Решения 2027-01-02 (фоновая реализация)

- Крейт расширен: unknown-enum фолбэки, новые сообщения devices.list/prompt.segment/enroll.*/biometric.*/archive.*, HardwareKind, ButtonGesture, preview revision/stable_chars/stable_words, audio.begin input_device/session_id, SelectTarget.source/receiver_select; фикстуры покрывают все варианты 4 направлений. Язык валидируется крейтом только по формату (значение — хабом).
- mock-puck CLI (`server/src/bin/mock-puck.rs`) реализует архивную карту с temp→fsync→rename→read-back и archive.ack.
