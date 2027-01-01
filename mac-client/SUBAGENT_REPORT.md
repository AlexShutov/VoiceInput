# Отчёт субагента B — macOS-клиент VoiceInput

Дата: 2026-12-31. Ветка: `agent/2026-12-31-mvp-implementation` (коммиты не делались, по указанию оркестратора). Изменения только в `mac-client/**`.

## Что реализовано

### Каркас и UI
- Tauri 2 (Rust backend + минимальный TS/HTML/CSS фронтенд настроек/статуса), `mac-client/`:
  - `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `hud.html`, `src/main.ts`, `src/hud.ts`, `src/styles.css`;
  - `src-tauri/`: `Cargo.toml`, `build.rs`, `tauri.conf.json`, `Info.plist` (NSMicrophoneUsageDescription, LSUIElement=false, NSAppleEventsUsageDescription), `capabilities/default.json`, иконки (сгенерированы `scripts/gen_icons.py`, включая .icns и цветные tray-иконки).
- Один экземпляр: `tauri-plugin-single-instance` (повторный запуск показывает окно настроек).
- Автозапуск: `tauri-plugin-autostart` (LaunchAgent), синхронизация с `ui.launch_at_login` при старте и сохранении настроек.
- Иконка в Dock + menu bar (tray): статус цели/состояния, чекбоксы «Этот компьютер» / «Авто», «Голосовые команды», «Настройки…», «Выйти» (Cmd+Q); цвет иконки по состоянию (idle/listening/recording/processing), tooltip.
- Клик по Dock (`RunEvent::Reopen`): шлёт `select_target {mode:"self"}` (или ставит в очередь до `hello_ok`), не показывает окно настроек и возвращает фокус прежнему приложению (фоновый трекер `NSWorkspace.frontmostApplication` каждые 200 мс + `activateWithOptions:` через 80 мс).
- Окно настроек скрывается по закрытию (не завершает приложение); при первом запуске/повреждённом конфиге показывается онбординг.
- Некей-HUD: отдельное окно Tauri `hud` (`focus:false`, alwaysOnTop, transparent, decorations:false, skipTaskbar) показывает тосты смены цели/ошибок/«Занято»; показ `show()` без активации приложения, автоскрытие 1.55 с. Ограничение: это NSWindow Tauri, а не NSPanel с `canBecomeKey=false`; кликов по HUD нет, фокус не запрашивается.
- Проверка frontmost перед вставкой (`NSWorkspace`), проверка Secure Input (`IsSecureEventInputEnabled`), Accessibility (`AXIsProcessTrusted`).
- Состояние UI (`ClientUiState`): подключение, версия сервера/протокола, цель/is_target, источник, hub state, активный промпт, язык/разрешённые языки, таймер записи (локальный, обновление 0.5 с), последний текст (delivery/error), capture, permissions, last_error, activity_unavailable, hotkey_label, voice_commands. События `client://state` с троттлингом ≤10 Гц; `client://config`, `client://toast`, `client://hud`, `client://mic_level`, `client://hotkey_captured`.

### Конфиг
- `config.rs`: путь `~/Library/Application Support/com.alex.voiceinput.mac/config.json`; атомарная запись (tmp + fsync + rename, режим 0600, каталог 0700); неизвестные поля игнорируются; отсутствующие поля добираются дефолтами; битый JSON переименовывается в `config.json.bak` (или `.bak.<timestamp>`) без удаления, создаётся новый конфиг; нормализация и валидация значений; `client_id` UUID v4 генерируется при первом создании; токен не печатается в лог (`redact_token`); `http_base` выводится из `ws_url`, если не задан.

### Аудио-захват (cpal/CoreAudio)
- `capture.rs`: отдельный поток-движок с cpal (встроенный микрофон, нативный формат устройства, обычно 48 кГц моно f32; поддержка f32/i16/u16/i32/f64), downmix в моно, `rubato` `SincFixedIn` 128 sinc, cutoff 0.95, oversampling 128, Cubic/BlackmanHarris, chunk ~20 мс.
- Кадры 320 сэмплов 20 мс через `voiceinput-protocol::audio::encode_frame` (`AudioFrameHeader`: version=1, channels=1, flags FIRST/DISCONTINUITY/PRE_ROLL/LAST, seq, first_sample); неполный хвост дополняется тишиной и помечается LAST; таймлайн сквозной (seq с 0, first_sample с 0).
- Pre-roll кольцо 250 мс (4000 сэмплов 16к), при старте свежего хоткея в тёплом режиме вставляются последние целые кадры (12 кадров = 240 мс, флаг PRE_ROLL), далее таймлайн продолжается.
- GoF Strategy `strategy.rs`: `MicWarmPolicy {AcOnly, Always, Never}`, трейт `MicWarmStrategy`, `WarmMicStrategy`/`ColdMicStrategy`, контекст `MicStrategyContext` с переключением по событию питания (`PowerSource::Ac/Battery`). По умолчанию `ac_only`: на AC поток открыт постоянно (идёт заполнение pre-roll кольца и архивного кольца), на батарее холодный (поток закрыт вне записи, pre_roll_ms=0 для свежего потока); переключение по опросу питания раз в 1.5 с (`activity::spawn_power_watcher` → `EngineCommand::PowerChange`), команды сервера держат поток открытым независимо от питания.
- Архивное кольцо нативного качества: `archive_ring.rs` — кольцо i16 interleaved (48к, оригинальные каналы), ёмкость 330 с = 15 840 000 моно-сэмплов ≈ 31.68 МБ, ленивое выделение (растёт по мере захвата, без upfront 32 МБ на старте); вытеснение старых кадров, карта `first_sample 16k ↔ native_frame` (интерполяция, обрезка/предупреждение `clipped`, очистка при разрыве/новом потоке, prune по base_native_frame); учёт задержки rubato (sinc_len/2 = 64 нативных сэмпла) при маппинге новых кадров и обратный маппинг pre-roll.
- Загрузка архива: `archive.rs` — FLAC lossless через `flacenc` (потоковый `Source` из i16 без копии всего потока в i32 — экономия памяти), SHA-256, кэш-файл `<prompt_id>.flac` в `~/Library/Caches/com.alex.voiceinput.mac/archive`, `PUT {http_base}/api/v1/prompts/{id}/archive-audio` с заголовками `Authorization: Bearer`, `Content-Type: audio/flac`, `X-Audio-Sha256`, `X-Client-Id`; ретраи: 409 до 3 раз с паузой 1 с, 408/429/5xx до 3 раз с backoff, транспортные ошибки; парсинг `archive_mismatch`; очистка кэша старше 1 ч / свыше 500 МБ при старте. Запускается после `recording.finalized` (status=ready, наш `mac_mic`, `archive_upload_requested`, `archive_upload_expected`, включённая настройка); при отсутствии границ — fallback по `duration_ms` от конца потока; при отсутствии среза по карте — fallback всего доступного остатка кольца с warning в лог.
- Тест микрофона (`test_microphone`): 3 с RMS с логарифмической шкалой в `client://mic_level`; список устройств (`list_capture_devices`).

### Хоткей и активность
- `hotkey_logic.rs` (чистая машина) + `hotkey.rs` (CGEventTap): правый Option (keycode 61, flagsChanged) по умолчанию; настраиваемый keycode/модификатор/обычная клавиша с модификаторами; режимы `hold`, `tap` (single tap toggle), `both` (по умолчанию): удержание ≥200 мс → PTT (`button down/up` с `press_id/hold_ms` в commands-потоке; свежий поток `audio.begin/end`), двойной тап ≤350 мс → toggle (один tap на старт/стоп; одиночный тап в both ничего не делает); комбинация ⌥+клавиша/другая клавиша/кнопка мыши до порога отменяет удержание; Esc (keycode 53) при активной записи → cancel и завершение локального захвата; без дублирования Start при уже активной записи.
- Event tap listen-only маска: keyDown/keyUp/flagsChanged, mouse down (left/right/other), mouseMoved, scrollWheel; listen-only, возвращает событие; восстановление после системного отключения: обработка `kCGEventTapDisabledByTimeout`/`kCGEventTapDisabledByUserInput` с повторным `CGEventTapEnable` и логом; при неудачном создании/отсутствии прав — повторные попытки запуска из housekeeping раз в 2 с; захват нового хоткея в настройках (`begin_hotkey_capture` → `client://hotkey_captured` + автосохранение конфига).
- Активность: `CGEventSourceSecondsSinceLastEventType(HIDSystemState, kCGAnyInputEventType)` каждые 1000 мс; ошибка/NAN/отрицательное значение → пропуск отправки activity и флаг `activity_unavailable` в статусе (не шлём idle_ms=0); насыщение u32::MAX; `last_input` классифицируется по событиям tap (keyboard/mouse/…) без содержимого клавиш; `screen_locked` через `CGSessionCopyCurrentDictionary`, `on_ac_power` по питанию.
- WS ping каждые 15 с (или `heartbeat_interval_ms` из hello_ok), pong-timeout 10 с → переподключение.

### WebSocket-клиент (`ws.rs`, координация в `app.rs`)
- `/ws/client` с `Authorization: Bearer`; `hello` первым сообщением (client_id, name, os=macos, zone, app_version=0.1.0, boot_id UUID на процесс, language, preferences.voice_commands, capabilities: audio_capture/archive_upload/injection/hotkey_ptt=true); обработка `hello_ok`.
- Reconnect backoff 250 мс → до 10 с с джиттером; `connecting`/`reconnecting{attempt}`/`disconnected`/`connected` в UI; при обрыве активные потоки останавливаются с `audio.end error`, hotkey-machine сбрасывается.
- Исходящие/входящие сообщения через типы `voiceinput-protocol::msg` (`encode_client_to_server`, `parse_envelope_str`, `ServerToClient::decode`), неизвестные типы игнорируются.
- Обработаны: `hello_ok`, `target`, `state`, `recording.started`, `recording.finalized`, `text`, `preview` (debug), `capture.start`, `capture.stop` (отложенная остановка commands-потока до `recording.finalized` или 5 с таймаута), `language`, `error` (conflict → «Занято», отмена свежего потока, сброс хоткея), `pong`.
- `audio.begin` (activation, started_reason, channels=1, sample_rate=16000, frame_ms=20, pre_roll_ms фактический, language_hint) перед первым бинарным кадром; бинарные кадры 320×2+20 байт через `voiceinput-protocol`; `audio.end` после LAST-кадра.
- `text` → дедуп `prompt_id` в памяти (`PromptDedup` на 16 последних, без диска): повтор → `text.ack {ok:true, duplicate:true}` без вставки и переотправки; новый → вставка (`clipboard_paste` или `unicode_typing` по настройкам; `inject=false` → без вставки) → `text.ack {ok, method, duplicate:false, error}`; вставки сериализованы через async-mutex, выполняются в `spawn_blocking`.
- Вставка (`injection.rs`): NSPasteboard snapshot всех items/types/data (лимит 8 МиБ, до 16 типов на item) → `write_text` → CGEvent Cmd+V (private source) → задержка restore_delay_ms (300 мс по умолчанию) → восстановление буфера только если `changeCount` не изменился внешне; restore_clipboard=false оставляет текст в буфере; без Accessibility/frontmost=self/Secure Input → текст остаётся в буфере, `text.ack ok=false, method=clipboard_fallback, error=accessibility_not_trusted|focus_lost|secure_input_enabled`; Unicode-печать через CGEventKeyboardSetUnicodeString (по символам, задержка настраиваемая) не трогает буфер; ошибка → тост/HUD «Текст скопирован в буфер — нажмите Cmd+V».
- Tauri-команды по плану: `get_ui_state`, `get_config`, `save_config`, `select_self`, `select_auto`, `set_language`, `set_voice_commands`, `check_server` (`GET /health` + WS upgrade handshake), `list_capture_devices`, `test_microphone`, `begin_hotkey_capture`, `get_permission_status`, `request_permission`, `open_permission_settings`, `get_recent_events`, `open_logs`, `quit_app`.
- Логи: `~/Library/Logs/VoiceInput/mac-client.log`, ротация по дням (`mac-client.YYYY-MM-DD.log`, хранится 7 файлов), кольцо последних 200 событий для UI; тексты промптов не пишутся, если `logging.log_transcripts=false`; токены редактируются.

### Подпись
- `scripts/make_signing_cert.sh`: создаёт постоянный self-signed сертификат `VoiceInput Self-Signed` (RSA-2048, 10 лет, EKU codeSigning) и отдельный keychain `~/Library/Application Support/com.alex.voiceinput.mac/signing/voiceinput-signing.keychain-db` с известным паролем, импортирует p12 системным LibreSSL, настраивает partition list и ставит keychain первым в пользовательском списке поиска (иначе codesign мог ждать GUI-запрос к login keychain). Если есть `Apple Development` — используется он.
- `scripts/sign_app.sh`: подписывает `VoiceInput.app` (`--identifier com.alex.voiceinput.mac`), чистит stale `.cstemp*`, проверяет `codesign --verify`. Designated requirement стабилен между пересборками: `identifier "com.alex.voiceinput.mac" and certificate leaf = H"bb238f5964f815fc7294680047458e73974a8952"` (TCC не сбрасывается при пересборке).
- `scripts/build_app.sh`: иконки → npm build → `tauri build --bundles app` → подпись. Неинтерактивно.
- Сертификат не добавлен в доверенные (команда `security add-trusted-cert` в этой сессии зависала на GUI-запросе пароля); сертификат имеет статус `CSSMERR_TP_NOT_TRUSTED`, подпись и запуск локально работают, для снятия предупреждения Gatekeeper нужно вручную «Always Trust» в Keychain Access.

## Проверки

- `npm run build` (tsc + vite): успешно, собраны `dist/index.html`, `dist/hud.html`, ассеты.
- `cargo fmt --check`: OK.
- `cargo clippy --all-targets -- -D warnings`: OK (0 предупреждений).
- `cargo test --lib`: **90 тестов, все прошли**. Покрытие чистой логики и FFI:
  - хоткей-машина (200 мс hold, двойной тап 350 мс, одиночный тап в both, комбинации, Esc, режимы hold/tap, press_id, отсутствие дубля Start);
  - ресемплер (1 кГц/4 кГц/7 кГц сохраняются по амплитуде/частоте, подавление алиаса 12 кГц, произвольные размеры чанков, downmix);
  - кольца/кадры (pre-roll кольцо, выравнивание по кадрам, заголовки/seq/first_sample/flags, LAST-паддинг, DISCONTINUITY, reset);
  - архивный ринг (вытеснение, хвост при переполнении входящего, точный срез по карте, интерполяция карты, clipped, out-of-range, missing mapping, stereo, fallback available_slice);
  - дедуп prompt_id (окно, вытеснение);
  - стратегия питания (ac_only переходы AC↔батарея, always/never, Strategy trait);
  - вставка (clipboard paste + restore, restore=false, внешнее изменение changeCount, нет Accessibility, focus_lost, secure input, unicode не трогает буфер, разбор method);
  - конфиг (дефолты, частичный/неизвестный JSON, производный http_base, битый JSON → .bak без удаления, атомарная запись 0600, нормализация/клэмпы, редакция токена);
  - активность (мс из секунд/насыщение/ошибки, классификация событий, fallback idle→last_input);
  - state (сериализация UI, меню-строки, таймер записи);
  - FLAC-кодирование (magic fLaC, StreamInfo sample rate 48000, пустой срез, SHA-256, классификация HTTP-статусов, санитизация имён);
  - FFI macOS read-only вызовы (питание, AVFoundation status, HID idle, Secure Input, AX, Input Monitoring, NSPasteboard, NSWorkspace, размер экрана) и roundtrip NSPasteboard write→snapshot→restore с проверкой содержимого (реальный буфер обмена восстановлен).
- `cargo build --release` и `npx tauri build --bundles app`: успешно; приложение `mac-client/src-tauri/target/release/bundle/macos/VoiceInput.app` (14.74 MiB), подписано self-signed, `codesign --verify --deep --strict` проходит.
- Smoke-запуск release-бинарника с временным `HOME=/tmp/vi-smoke-home` (конфиг с `mic_warm_policy=never`, hotkey disabled, чтобы не поднимать TCC-диалоги): процесс живёт, Tauri setup/tray/окна без ошибок, лог пишется, backoff WS к не запущенному серверу логируется; временный каталог удалён. Реальный конфиг пользователя не создавался (будет создан при первом запуске).

## Что не проверено вживую (пользователь спит)
- Реальный сервер на 8720 не запускался/не проверялся end-to-end: WS-интеграция и загрузка архива проверены типами протокола и юнит-тестами, без живого сервера/токена.
- Реальная вставка в TextEdit/Notes/Word/Kilo Code, восстановление буфера при внешнем приложении, работа Cmd+V из подписанного бандла.
- Реальный захват микрофона и TCC-диалоги (запросы прав), запрос микрофона через AVFoundation block literal не вызывался вживую (статус AVFoundation проверен).
- Event tap вживую (создание требует Input Monitoring/Accessibility).
- Проверка питания на реальном переключении зарядки (чтение источника проверено, вывод в smoke-логе `power.source source=ac` корректен).
- Загрузка архива на сервер (кодирование FLAC и HTTP-ретраи проверены логикой; живой PUT нет).

## Ручные шаги для пользователя (TCC, подпись, запуск, вставка)
1. Запустить приложение: `open "/Users/alex/Documents/projects/VoiceInput/mac-client/src-tauri/target/release/bundle/macos/VoiceInput.app"` (или пересобрать `mac-client/scripts/build_app.sh`). При первом запуске откроется окно настроек.
2. Заполнить в разделе «Сервер» токен клиента (из конфига сервера), проверить `ws://127.0.0.1:8720/ws/client` и `http://127.0.0.1:8720`, нажать «Проверить подключение»; при необходимости выбрать язык и сохранить.
3. Выдать разрешения в System Settings → Privacy & Security:
   - **Microphone** — запросится при проверке микрофона/открытии тёплого потока на AC (кнопка «Запросить» в разделе «Права» тоже вызывает `AVCaptureDevice.requestAccess`); после выдачи при необходимости перезапустить приложение;
   - **Accessibility** — для Cmd+V/Unicode-вставки и event tap; нажать «Запросить» или добавить `VoiceInput.app` вручную;
   - **Input Monitoring** — для прослушивания правого Option / event tap; нажать «Запросить» или включить вручную.
   После выдачи Accessibility/Input Monitoring приложение поднимает event tap автоматически (повторная попытка каждые 2 с), либо перезапустить приложение.
4. Проверить микрофон кнопкой «Проверить микрофон» (3 с уровня); при необходимости выбрать устройство.
5. Хоткей: правый Option по умолчанию (в both: удержание ≥200 мс или двойной тап ≤350 мс; Esc — отмена). Кнопка «Изменить хоткей» перехватит следующее нажатие и сохранит.
6. Проверка вставки: открыть текстовое поле (TextEdit/Notes/Word/Kilo Code), сфокусировать его, надиктовать хоткеем до получения текста; проверить вставку и восстановление прежнего содержимого буфера обмена; проверить ошибку при фокусе на самом VoiceInput (должен остаться текст в буфере и тост). Для незнакомого разработчика Gatekeeper: при желании открыть сертификат `VoiceInput Self-Signed` в Keychain Access → Always Trust (или выполнить `security add-trusted-cert -d -r trustRoot -p codeSign -k ~/Library/Keychains/login.keychain-db "$HOME/Library/Application Support/com.alex.voiceinput.mac/signing/voiceinput-signing.crt"` в GUI-сессии с вводом пароля).
7. Проверить клик по Dock: не должен показывать окно настроек и должен возвращать фокус прежнему приложению; клик по иконке в строке меню открывает настройки.
8. Архив: при включённой загрузке после готового промпта проверить появление FLAC в архиве сервера; кэш в `~/Library/Caches/com.alex.voiceinput.mac/archive`.

## Расхождения с протоколом/планом и адаптации
- В `voiceinput-protocol` (`ClientToServer`) нет варианта `error` для клиентских ошибок (`mic_unavailable`), хотя протокол 03/04 требует отправлять error от клиента. Клиент шлёт сырой конверт `{"v":1,"type":"error","ts_ms":...,"payload":{"code":"mic_unavailable","message":"...","details":{"stream_id":"..."}}}`; крейт не редактировался.
- В `RecordingFinalizedPayload` нет полей `source_kind/source_id` (план говорит проверять их у finalized): клиент запоминает метаданные промпта из `recording.started` (prompt_id → source_kind/source_id/archive_upload_requested) и использует их при finalized.
- `select_target` в крейте сериализуется вручную через `encode_client_to_server` (wire `"self"`/`"auto"`); клиент использует эту функцию.
- `reqwest` подключён без TLS-фич (только локальный http для `/health` и PUT архива); `wss://`/`https://` в MVP не поддержаны (протокол локальный ws/http).
- `flacenc` кодирует через собственный потоковый `Source` из i16, чтобы не держать в памяти копии всего аудио в i32 (экономия ~60–100 МБ при 330 с).
- `check_server` делает WS upgrade без отправки `hello` (чтобы не создавать фиктивный клиент/не рвать активную сессию) и сразу закрывает соединение; статус и версия — из `/health`.
- `hotkey` в конфиге получил дополнительное поле `modifiers` (u32, по умолчанию 0, обратная совместимость) для обычных клавиш с модификаторами; UI его не редактирует, захват хоткея заполняет.
- HUD — окно Tauri с `focus:false`/alwaysOnTop (не NSPanel); при показе не активирует приложение, кликов не содержит.
- Самостоятельный сертификат не доверен системе (Keychain Access → Always Trust — ручной шаг); подпись работает, designated requirement стабилен.


---

## Дополнение оркестратора (интеграция и финальные проверки, 2026-12-31)

- Клиент переведён на типизированный `ClientToServer::Error(ErrorPayload)` из общего крейта (вместо сырого конверта); `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib` — 90 тестов OK.
- Приложение пересобрано скриптом `scripts/build_app.sh` (14.74 MiB) и подписано тем же постоянным сертификатом (`VoiceInput Self-Signed`, designated requirement стабилен); `codesign --verify --deep --strict` проходит. Установлено в `/Applications/VoiceInput.app` (`ditto`, подпись сохранена).
- В реальном `$HOME` подготовлен `~/Library/Application Support/com.alex.voiceinput.mac/config.json` (0600) с `client_token` из конфига сервера, сгенерированным `client_id` и именем компьютера (`MacBook Pro — Alex`), URL `ws://127.0.0.1:8720/ws/client` / `http://127.0.0.1:8720`; значения токенов не печатались. Приложение ещё не запускалось в реальном `$HOME`, чтобы не вызывать TCC-диалоги до появления пользователя (остаются ручные шаги из отчёта выше).
- Живой интеграционный прогон с реальным сервером и MLX (временный `HOME`, подписанный release-бинарь): клиент подключился, получил `hello_ok`, `target (auto_activity)`, `recording.started`, `recording.finalized (ready)`, `text` и отправил `text.ack`. На машине был включён Secure Input (другой процесс), поэтому клиент корректно применил fallback `clipboard_fallback` с `error=secure_input_enabled`; сервер отметил `delivery_status=failed` с этим кодом. Это подтверждает WS-контракт, приём текста и ack; реальная вставка Cmd+V требует выдачи Accessibility и отключения Secure Input (ручной шаг).


---

## Повторная проверка после пробуждения пользователя (TCC выданы, 2026-12-31)

- Реальный запуск `/Applications/VoiceInput.app` в реальном `$HOME` с подготовленным конфигом: приложение подключилось к серверу (`ws.hello_ok`, цель `auto_activity`), окно настроек открывается вторым экземпляром, клик по Dock (`dock.reopen`) показывает HUD «Этот Mac» и возвращает фокус прежнему приложению (пользователь видел HUD).
- Права: **Microphone — разрешено** (`permission.microphone request completed granted=true`, тест микрофона открыл поток `48000 Hz / 1 ch / F32`); **Accessibility — выдано пользователем**, после чего лог показал `hotkey.started`/`hotkey.active` (event tap активен, без перезапуска приложения); **Input Monitoring — не выдавалось** («нет» в UI), но listen-only event tap работает через Accessibility. Запросы `permission.request kind=accessibility/input_monitoring` отправлены из UI.
- Хоткей проверен синтетическим `CGEvent` правого Option (`flagsChanged`, keycode 61): PTT-удержание 2.3–3.1 с, в логе `hotkey.button down/up`, сервер создал промпты (`recording.started` → `recording.finalized`, архив FLAC сохранён).
- **Проблема микрофона после пробуждения**: сырой сигнал встроенного микрофона сейчас шумный/клиппированный — независимая запись через `AVAudioEngine` при закрытом VoiceInput даёт RMS ≈ −6…−10 дБ и peak ≈ 3–6 (перегруз > 0 dBFS), шум постоянный даже в тишине; изменение системной громкости входа (кроме полного mute 0) почти не помогает, перезапуск `coreaudiod` не исправил. Воспроизведение тестовой речи через динамики в этом шуме не коррелирует с записью (норм. корреляция −0.1), финальный TinyASR вернул пустой текст → промпты PTT получили `status=failed, error=asr_error` (это корректная обработка пустого ASR). Проблема не в коде клиента (подтверждено AVAudioEngine). Нужна проверка микрофона после перезагрузки Mac / в Voice Memos; возможно аппаратная/драйверная особенность после сна или очень громкий фоновый шум.
- **Реальная вставка проверена** через сквозной сценарий с сервером и реальным клиентом (без участия микрофона): эмулятор шайбы отправил `ru_commands.wav` → сервер выдал готовый промпт «Открой файл настроек.» → клиент получил `text`, вставил его в документ TextEdit методом `clipboard_paste` (документ TextEdit содержит «Открой файл настроек. »), восстановил буфер обмена (`ORIGINAL_CLIPTEXT`) и отправил `text.ack` → сервер отметил `delivery_status=delivered`. Лог клиента: `text.delivered ... method=clipboard_paste`.
- Проверено восстановление WS-соединения после перезапуска сервера (`ws.read_error` → reconnect backoff → `ws.hello_ok`).
- Добавлена диагностика в `capture.rs`: лог фактического формата устройства в `capture.mic_open` и debug-лог `capture.raw_level` (RMS/peak сырого сигнала раз в секунду). После проверки конфиг клиента возвращён на `logging.level=info`, `voice_commands_on_builtin_mic=false`; громкость системы возвращена к исходной (input 22, output 56). Временный документ TextEdit и файл `/tmp/vi_insert_test.txt` закрыты/удалены, приложение пересобрано и установлено в `/Applications/VoiceInput.app`, запущено и подключено к серверу.


---

## Дополнение оркестратора: live-preview во время диктовки (2026-12-31)

- Добавлены `post_backspaces`, `TextInjector::replace_live` и `LivePreviewState` в `app.rs`: клиент обрабатывает `preview`, печатает/допечатывает Unicode-текст в фокусном поле во время диктовки, при изменении удаляет прежний preview бэкапами и печатает новый, на финальном `text` удаляет preview и вставляет итог штатным clipboard+Cmd+V с восстановлением буфера; при failed/cancelled preview очищается. Проверено в TextEdit сквозным тестом с сервером/MLX: промежуточный текст появился в поле до финализации, финальный текст вставлен без дублей, буфер восстановлен. `cargo fmt/clippy/test --lib` — 90 passed; приложение пересобрано и установлено в `/Applications/VoiceInput.app`.
