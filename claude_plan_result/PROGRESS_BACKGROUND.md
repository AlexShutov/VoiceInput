# PROGRESS — фоновая реализация VoiceInput (ветка `agent/2027-01-02-background-implementation`)

Дата старта: 2027-01-02. Источник истины: `claude_plan_result/BACKGROUND_WORK_PLAN_RU.md` (раздел 0 — решения владельца).
Файл обновляется после каждого блока работы; служит передачей контекста.

## Текущий статус

- Ветка создана от `main` (`fd8acd5`).
- Текущая волна: **W0** (контракты, решения в плане, protocol crate + фикстуры, миграции БД, mock-puck контракт).
- Базовые тесты до изменений: protocol/props/fixtures зелёные; server тесты зелёные (см. прогоны ниже по ходу).

## Принятые решения/допущения (сверх реестра, консервативно)

- (заполняется по ходу)

## Выполненные ID и коммиты

- (заполняется по ходу)

## Тесты

- (заполняется по ходу)

## Открытые проблемы / ручные проверки

- Ручные проверки (железо/Windows/TCC) перечисляются по мере закрытия волн; фоновые агенты не блокируются на них.

## Следующий шаг

- W0: protocol crate расширения + фикстуры; миграции v2; план-синхронизация; затем W1.

## W0 выполнен (2027-01-02)

- Протокол: `protocol/rust/voiceinput-protocol` расширен по W0: unknown-enum фолбэки (HUB-10), `ErrorCode::Unknown`/`UnknownClient`/`EnrollFailed`/`PuckOffline`, `manual_explicit`/`manual_puck_receiver`, `SelectTarget.source`+`receiver_select`, `DeviceEntry`/`DevicesListPayload`, `hello_ok.devices/selected_client_id/revision`, `PuckHello` revisions/muted/hardware `HardwareKind`/optional battery/archive_storage, `battery.power_source`, `ButtonPayload.gesture`, `preview.revision/stable_chars/stable_words`, `prompt.segment`, `audio.begin.input_device/session_id`, все enroll/biometric/archive сообщения, формат языка только в крейте (HUB-55). Фикстуры перегенерированы (101 файл, en + один UTF-8), тест покрытия каждого варианта четырёх направлений. `cargo test` protocol: 17 unit + 6 proptest + 6 fixtures — зелёные.
- БД: миграция 002 (per-puck selection/revisions, lock_registry, voiceprints, biometric_thresholds, archive_cards, archive_deliveries, prompts gaps/processing/archive_location, layout_migrated); упорядоченный раннер с транзакциями, бэкапом `*.bak.vN`, отказом на более новой версии. `server/tests/migrations.rs`: 3 теста зелёные; существующий db test обновлён на LATEST_VERSION.
- План: решения владельца внесены в `plans/protocol/PLAN.md`, `plans/server/PLAN.md`, `plans/mac-client/{03,04}`, `plans/device_s3/PLAN.md`, `plans/windows-client/PLAN.md`, `plans/biometric/{README,02}` (включая контракт mock-puck CLI); исправлены противоречия MAC-51/E70/E71/E74 и §3.5 MAC-02; создан `plans/biometric/` (канонические копии) и скрипт `scripts/plan_sync.py` (+ тест `scripts/test_plan_sync.py`); копии синхронизированы.
- Тесты после W0: protocol зелёный; server `cargo test` — 73 lib + 2 http_limits + 3 migrations + 17 mock_flows + 2 real_mlx (один real_mlx тест при параллельном запуске может быть чувствителен к железу; отдельный прогон зелёный).
- Следующий шаг: W1 — сервер (HUB-1..8 и др., ENG-01..), Mac (MAC-01/02, MAC-E1..), UI Mac.

## W1 (сервер) — первый блок выполнен

- HUB-1/2/3/66/repair: `replace_file`, миграция legacy один раз по `layout_migrated`, upload по сохранённому `archive_path`, восстановление удалённого файла, repair-проход при старте; тесты `archive_upload` (3) + `migrations` (3). HUB-54: маркер `[not recognized: code]`.
- HUB-4/6/7: `mark_prompt_processing` до ASR, переочередь processing с путями после рестарта, дамп PCM в `audio/tmp/<id>` при ошибке архива и продолжение ASR.
- HUB-5/ENG-04: shutdown ждёт фоновые финализации до 2 с, остаток завершает live-fallback; ENG-03/15 partial_words в fallback и при смене live-сессии; ENG-05/06 retry/wait MLX, таймаут max(10с, duration/5) с немедленным fallback.
- ENG-01/02/13: partial-leak с overlap span ±300 мс и без после полной фразы; команды без span не режутся; first-token exact, stop требует паузы/конца фразы, запрет пересечения .?!; тесты добавлены. ENG-07/08/09/10/11/12: FSM→Idle на FinalizeStarted, deadline владельца, silence/max при source_lost, слово-таймеры держат запись, frame watchdog, cursor двигается на finalize.
- PUCK-01/Q-02: USB кнопка активна; toggle `down → up{toggle}(no-op) → down`; тест обновлён. HUB-22 power_source в battery; HUB-28/29 дефолты en/английские фразы/`allowed_languages:["en"]`; HUB-39 manual_explicit; HUB-41 стабильные tie-break с last_seen_ms/id; HUB-55 формат языка в крейте + значение в хабе. Тесты хаба принудительно используют русский словарь в common для старых сценариев.
- Сервер после блока: 76 lib + 3 migrations + 17 mock_flows + остальные зелёные.

## W1 (Mac) — блокеры закрыты

- MAC-01/02: `LivePreviewState` переписан на слоты по `prompt_id` (active + held), B-превью удерживается до финала A, новый промпт стартует с пустого inserted, сбросы (disconnect/wake/focus loss/terminal) без Backspace, хранятся focus_pid/время; интеграция в handle_preview/handle_text/clear_live_preview/disconnect/wake; 4 новых теста (MAC-01 два сценария, MAC-02 reset/disconnect). План 03§3.5 уже исправлен.
- MAC-E1: `RawChunk.open_generation`, генерация в CaptureEngine/callback, discard старых чанков, `stream.pause()` в close_raw и test_microphone, cpal обновлён 0.15→0.16.0 (Cargo.lock).
- mac-client: 107 Rust тестов зелёные; `npm run build` (tsc+vite) зелёный.
- Не сделано из Mac W1 (важно, для последующих волн/ручных проверок): MAC-E2/E3/E5 логика среза архива по потокам (частично существовала), MAC-03..09/12..18/24/43..45 детальные доработки хоткея/инъекции, UI Voice Lock/Archive панели, MAC-50 muted/язык из hello_ok, MAC-E21..E63 minor-список, тесты UI новых панелей. Остаются в списке открытых для W2/W5.

## W1 (сервер, роутинг получателей)

- Devices API: `GET /api/v1/devices` (DevicesResponse в protocol/http), `DELETE /api/v1/clients/{id}` (204/404 unknown_client); EngineCmd::DeleteClient, удаление чистит выбор шайб; DB `delete_client`.
- Обработка шайбы: `select_target` только explicit (self/auto → bad_message, неизвестный клиент → unknown_client), сохранение selected_client_id в pucks/БД, hello_ok шайбы содержит devices/selected_client_id/revision, devices.list broadcast при регистрации/выборе/удалении; hello_client также получает devices/revision.
- Маршрутизация записи учитывает выбор шайбы (HUB-18: выбранный онлайн → онлайн в зоне шайбы → выбранный офлайн с пометкой), для командного/override потоков шайбы.
- Тест `server/tests/receiver_selection.rs` зелёный; все server тесты зелёные. Замечание: `apply_puck_selection` остался неиспользованным (предупреждение), маршрут применён в recording_route_for_source; глобальный pin шайбой не меняется (Q-04).
- Не сделано из сервера W1/W2: Voice Lock B2-B4 (enrollment/biometric pipeline/пороги/карта архива/эндпоинты), mock-puck CLI, Hermes cursor/retention/detail minor (HUB-8/9 и прочие important/minor), install.sh/doctor/mDNS/config migration (HUB-28..32). Зафиксировано как открытые пункты W2/W5.

## W2/W3 — частичная реализация (фоном)

- mock-puck CLI (`server/src/bin/mock-puck.rs`): подключение `/ws/puck`, hello с virtual card, archive.storage.status/set, приём archive.pending → скачивание по HTTP (Authorization: Puck token; сервер расширен на роль Puck в get_audio_inner) → temp+fsync+rename+read-back SHA → archive.ack, локальный ledger JSONL, clear по epoch/доставкам → archive.cleared (добавлен в PuckToServer + фикстура), stdin/script управления картой; 2 unit-теста зелёные. Ручная проверка end-to-end с хабом остаётся (нужен запущенный хаб + прибитый prompt).
- Прошивка шайбы: создан host-testable C++17 `device_s3/firmware/components/ui_common` (ThemeProfile WCAG Q-21, TeleprompterModel VL-7/Q-24, RevisionFlag/LockCache/PendingKeyStore/ArchiveCard VL-5/VL-6/Q-20/PUCK-32/33) + `tests/ui_host` (CMake + g++/clang++ тесты зелёные), минимальный ESP-IDF скелет (`firmware/CMakeLists.txt`, `main/*`, `idf_component.yml`). Полная прошивка P0–P8 (драйверы ES7210/LCD/AMOLED/QMI8658A, LVGL экраны, Wi-Fi/BLE, NVS, сборка IDF) НЕ реализована — требует железа/тулчейна и отдельной работы; зафиксировано как ручной/открытый список.

## W4 (Windows) — частичная реализация

- Создан `windows-client/src-tauri` (Rust lib, компилируется/тестируется на хосте): `preview.rs` — порт MAC-01/02 + WIN-02/Q-26 (слоты по prompt_id, удержание B до финала A, дельта-хвост только изменённого хвоста, сбросы без Backspace); `hotkey.rs` — WIN-01 (hold правого Ctrl: черновик в HUD, поле только на отпускании; tap/toggle — живой превью), press_id/hold_ms/via_hold, ack `preview_submitted` (WIN-03). 6 тестов зелёные.
- НЕ реализовано: Tauri 2 UI/трей/настройки, WASAPI/WASAPI COM event-driven, Win32 инъекция/UIPI/буфер с ExcludeClipboardContentFromMonitorProcessing, activity/focus snapshot/HUD, диаграмма W0–W7, Voice Lock UI/teleprompter reducer Windows, сборка Windows CI (нет Windows-машины). Ручной список в итоговом отчёте.

## Финальные ворота этой сессии

- Прогоны: protocol cargo test (17+6+6), server cargo test (76 lib + migrations/archive_upload/mock_flows/receiver_selection/http_limits/real_mlx отдельным прогоном зелёный), mac-client cargo test (107) + npm run build, windows cargo test (6), ui_host CMake test, scripts/test_plan_sync.py + plan_sync check.
- Открытые крупные пункты плана (не закрыты полностью): серверный Voice Lock B2–B4 (enrollment-конвейер/биометрические окна/пороги/калибровка G-Mac/эндпоинты/хранилище voiceprints кроме схемы), архив карты на сервере (очередь доставок/эндпоинты), Hermes cursor/retention/minor HUB, install/doctor/mDNS/config migration, Mac UI Voice Lock/Archive и minor-список, полная прошивка ESP-IDF, полный Windows-клиент W0–W7, интеграционная приёмка на железе (G-Mac/G-Puck/G-Win).
