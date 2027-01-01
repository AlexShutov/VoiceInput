# Windows-клиент 04 — Контракты, конфиг, тесты, этапы

## 1. Конфигурация клиента (`config.json`)

Путь: `%APPDATA%\VoiceInput\config.json` (права текущего пользователя; токен не логировать). Создаётся при первом запуске/онбординге; атомарная запись (tmp+rename).

```json
{
  "version": 1,
  "client_id": "6f1d5a8e-3b2a-4a9e-9c7d-2f0b1c3d4e5f",
  "name": "Windows-PC",
  "zone": "win",
  "server": {
    "ws_url": "ws://MacBook-Pro.local:8720/ws/client",
    "http_base": "http://MacBook-Pro.local:8720",
    "client_token": "REPLACE_ME",
    "connect_timeout_ms": 3000
  },
  "ui": {
    "launch_at_login": true,
    "show_notifications": true,
    "notify_on_target_change": true
  },
  "hotkey": {
    "enabled": true,
    "vk": 163,
    "is_modifier": true,
    "side": "right",
    "label": "Правый Ctrl",
    "mode": "both",
    "hold_threshold_ms": 200,
    "double_tap_ms": 350,
    "esc_cancels": true
  },
  "capture": {
    "device_id": null,
    "mic_warm_policy": "ac_only",
    "pre_roll_ms": 250,
    "archive_ring_ms": 330000,
    "archive_upload_enabled": true
  },
  "injection": {
    "method": "clipboard_paste",
    "live_typing": true,
    "restore_clipboard": true,
    "restore_delay_ms": 300,
    "unicode_char_delay_ms": 1
  },
  "language": {
    "preferred": "en",
    "voice_commands_on_pc_mic": false
  },
  "logging": { "level": "info", "log_transcripts": false }
}
```
`vk`: 0xA3 = правый Ctrl; 0xA2 левый Ctrl; 0xA1 правый Shift; 0xA0 левый Shift; 0xA5 правый Alt (`VK_RMENU`; исправлено в 05: 0x5C — правый Win); 0x5C правый Win; обычные клавиши — их VK. Валидация/миграция как в macOS-клиенте: отсутствующие поля — default, неизвестные игнорировать, битый файл — в `config.json.bak` и новый.

## 2. Rust-модули и контракты (сводка)

```rust
// app.rs
pub struct AppState {
    pub cfg: Arc<RwLock<ClientConfig>>,
    pub ui: Arc<RwLock<ClientUiState>>,
    pub ws: WsClientHandle,
    pub capture: CaptureController,
    pub hotkey: HotkeyService,
    pub injector: Arc<dyn TextInjector>,
    pub archive: ArchiveUploader,
}
// main.rs: single-instance, tray, скрытое окно настроек, autostart, команды; обработка close→hide;
// закрытие окна не завершает процесс; выход из трея завершает (WS close, audio.end, очистка hook).
```

`ws.rs` — тот же контракт `WsCommand` / `WsClientHandle` / `ws_task`, что в `mac-client/04` §2: подключение с `Authorization: Bearer <client_token>`, `hello` (с `capabilities` и `preferences.voice_commands`; изменение галочки — `preferences.set`, применяется сразу), обработка `hello_ok/target/state/language/capture.start/capture.stop/recording.started/recording.finalized/text/preview/error/pong`; поле `text.auto_enter=true` (голосовая команда "end prompt and enter") — после успешной вставки финала нажать Enter (VK_RETURN) один раз, паритет с mac-клиентом; при focus_lost/неудаче не нажимать, activity каждые 1000 мс, ping 15 с, backoff 250 мс…10 с, реконнект после close **4413 server_shutdown** (сервер перед закрытием финализирует активную запись и шлёт `recording.finalized` с `error.code=server_shutdown`; клиент обрабатывает финал/очищает preview до переподключения). Язык: проверять `hello_ok.allowed_languages`; если `language.preferred` не входит — откатиться на первый разрешённый (в MVP `en`) и отправить `set_language`. Обработка `preview`: live-печать черновика в фокусное поле Unicode-печатью (допечатывание суффикса/замена бэкспейсами; паритет с macOS, решение W-02; опция `injection.live_typing=true`); финальный `text` заменяет preview без дублей; `failed`/`cancelled` очищает; при смене фокуса — HUD без печати. Обработка `text`: dedup по prompt_id в памяти (последние 64; на повтор — ack `ok:true, duplicate:true`; сервер старые тексты после реконнекта не пересылает — D20) → blocking-вставка → `text.ack` (фактический метод). Обработка `recording.finalized`: если источник = этот клиент (`source_kind=="win_mic"`, `source_id==self`) и статус ready → архивный upload (сервер принимает только в `ready`; на 409 — повтор через 1 с); затем очистка кольца промпта. `capture.stop` во время записи на этом потоке отложить до `recording.finalized` (таймаут 5 с). Клиентский resume аудио-потока после обрыва WS — вне MVP: после реконнекта новый поток по триггеру/`capture.start`; серверный grace финализирует прерванный промпт при необходимости.

`capture.rs`/`archive.rs` — контракты из `windows-client/02` §3–4 (StreamCapture, RawChunk, ArchiveRing, ArchiveUploader). `activity.rs`, `hotkey.rs`, `injection.rs` — контракты из `windows-client/03`.

Tauri команды (фронтенд → Rust) — зеркало macOS-клиента (`mac-client/04` §2): `get_ui_state`, `get_config`, `save_config`, `select_self`, `select_auto`, `set_language`, `check_server`, `list_capture_devices`, `test_microphone(device_id)`, `begin_hotkey_capture`, `get_permission_status` (микрофон-доступ Windows + статус сервера), `open_permission_settings(kind=Microphone)`, `open_logs`, `copy_diagnostics`, `quit_app`. События Rust → фронтенд: `client://state`, `client://config`, `client://mic_level`, `client://hotkey_captured`, `client://toast`, `client://log`.
Tрей: левый клик → `select_self()` (`show_menu_on_left_click(false)`, двойной клик не назначается); пункты меню и обновление статуса — см. `windows-client/01` §2 (Tauri tray menu events; при невозможности менять текст пунктов на лету — пересоздавать меню с throttle ≤2 Гц).

## 3. Порядок инициализации

1. Загрузить/создать `config.json` в `%APPDATA%\VoiceInput\`, логи.
2. Создать `AppState`, зарегистрировать плагины (single-instance, autostart), tray, скрытое окно настроек.
3. Запустить фоновые задачи: `ws_task` (подключение с backoff), `activity_task`, `hotkey_task` (WH_KEYBOARD_LL на отдельном потоке с message loop), archive uploader; проверить доступ к микрофону (лениво при первом захвате/тесте).
4. При первом запуске без конфига — показать онбординг (шаги из `01` §3).
5. Трей-иконка и tooltip — по `ClientUiState`; левый клик → `select_self` (если WS не подключён — попытаться подключиться и отправить после `hello_ok`; статус обновится из broadcast `target`).

## 4. Диагностика и логи

- Лог: `%LOCALAPPDATA%\VoiceInput\logs\windows-client.log` (daily rotation, 7 файлов); поля как в mac-клиенте (`event`, `connection`, `stream_id`, `prompt_id`, `error`, `duration_ms`, формат устройства), без текстов/токенов по умолчанию.
- «Скопировать диагностику»: версия клиента/ОС build, server_url без токена, статус подключения, device/формат микрофона, статус доступа к микрофону, последние 20 событий без текстов.
- Логи сервера на MacBook видны отдельно (`server/01`); при проблемах связи проверять оба лога.

## 5. Тесты и критерии приёмки Windows-клиента

### Автотесты (cargo test)
- Конфиг (дефолты/валидация/битый JSON/миграция); сериализация сообщений протокола; ресемплер 44.1/48→16 (синусы/антиалиасинг), даунмикс, кадры/`LAST`, pre-roll, ArchiveRing (вытеснение/срез/границы), логика хоткея (таблица событий hold/tap/both/повтор/Esc), логика буфера обмена на модели (sequence number/форматы/отказ восстановления/частичный снимок), определение elevated (сравнение integrity), дедупликация prompt_id, разбиение Unicode на code units/суррогаты, логика live-печати preview (суффикс vs замена бэкспейсами, финал заменяет, failed очищает), выбор языка по `allowed_languages`.
- Интеграционный тест с mock-WS/HTTP сервером: hello→hello_ok (включая allowed_languages), capture.start→audio.begin/кадры→capture.stop→audio.end, preview→live-печать→финальный text заменяет→ack, failed/cancelled очищает черновик, recording.finalized→FLAC upload, реконнект с backoff (включая close 4413 и финал перед закрытием).

### Ручные проверки на реальном Windows ПК (приёмка)
- [ ] Приложение запускается без окна, есть иконка в трее; окно настроек открывается из меню; закрытие окна скрывает в трей, процесс живёт; «Выходить» завершает; автозапуск при входе работает.
- [ ] Левый клик по трей-иконке → сервер (`/api/v1/status`) показывает pinned на Windows-клиент; окно настроек не открывается; меню на левый клик не открывается (`show_menu_on_left_click=false`); пункт «Авто» возвращает авто-выбор; tooltip/меню отражают статус.
- [ ] Подключение к серверу по LAN (IP MacBook предпочтительно; `MacBook-Pro.local` при работающем mDNS): успешный hello, клиент онлайн в `/status`, активность обновляется (`idle_ms` растёт/сбрасывается при вводе), язык откатывается на разрешённый из `allowed_languages`.
- [ ] `capture.start (commands)` при включённой галочке → поток 16 кГц моно с микрофона ПК на сервер; `capture.stop` → `audio.end`, микрофон закрыт; при выключенной галочке `capture.start` не приходит/не запускает захват (клиент учитывает `preferences.voice_commands`).
- [ ] Хоткей правый Ctrl: hold (запись пока держим), двойной тап (toggle), Esc отмена; хоткей не ломает другие приложения (события не «съедаются»); свежий поток hotkey и override button tap/down/up в commands-потоке работают.
- [ ] Вставка в Блокнот/браузер/VS Code/Windows Terminal/Telegram/Word; буфер обмена восстанавливается (проверить прежний текст после вставки); «не восстанавливать» оставляет текст в буфере; live-печать: во время диктовки черновик `preview` появляется в поле, финал заменяет его без дублей/повторов, отмена/failed очищает черновик.
- [ ] Elevated окно (PowerShell от админа): обычный клиент → `ok=false uipi_blocked`, текст в буфере, уведомление; клиент, запущенный от админа → вставка проходит, `ok=true`.
- [ ] Нет доступа к микрофону в параметрах Windows → понятная ошибка + кнопка `ms-settings:privacy-microphone`; после включения захват работает.
- [ ] Архив: промпт с источником `win_mic` → клиент загружает FLAC нативного формата (48 кГц/каналы устройства) на сервер; `/api/v1/prompts/{id}` показывает `archive_source=client_upload`, корректные `sample_rate`/`channels`; при выключенной загрузке остаётся серверный fallback.
- [ ] Сон/пробуждение ПК, смена сети, перезапуск сервера: переподключение с backoff в пределах ≤10 с; статус в трее корректен.
- [ ] Ресурсы: в простое CPU <1%, RSS <150 МиБ (плюс архивное кольцо ≤70 МиБ на stereo 48k); 2 ч soak с повторными промптами без утечек и без `DISCONTINUITY` в логах под нагрузкой.

## 6. Этапы разработки Windows-клиента

**W0. Каркас Tauri (0.5 дня)**: проект, конфиг, tray, скрытое окно, single-instance, autostart; левый клик трея → лог/тост. Milestone: иконка в трее, окно настроек открывается, процесс живёт в фоне.

**W1. WS/состояние/активность (1 день)**: `ws.rs`, `activity.rs` (GetLastInputInfo), обработка target/state/language/error/pong/preview/recording.finalized, allowed_languages, backoff и close 4413; mock-сервер. Milestone: клиент онлайн в `/status`, idle_ms обновляется, pinned по клику трея; события preview/finalized доходят до UI.

**W2. Захват WASAPI (1–2 дня)**: `capture.rs` (cpal, ресемпл, кадры, pre-roll), тест микрофона/уровень, `capture.start/stop`, проверка доступа к микрофону; mock-приём потока. Milestone: валидный поток 16 кГц моно с микрофона ПК на сервер.

**W3. Хоткей и вставка (1–2 дня)**: WH_KEYBOARD_LL (правый Ctrl, hold/tap/both, Esc), захват хоткея в UI; вставка (clipboard snapshot+restore, Ctrl+V SendInput, Unicode typing, UIPI проверка), **live-печать preview и замена финалом без дублей**, обработка `text`/`text.ack`, дедуп; тесты на основных приложениях. Milestone: хоткей-запись + live-печать + финальная вставка работают, фолбэки UIPI/буфера.

**W4. Архивный upload (0.5–1 день)**: ArchiveRing, срез по finalized, FLAC, HTTP PUT с retry; проверка на сервере `client_upload`. Milestone: исходный архив Windows-микрофона сохранён.

**W5. UI настроек/онбординг/полировка (1–2 дня)**: полное окно настроек (сервер+токен, микрофон, хоткей, вставка, язык, архив, автозапуск, доступ к микрофону), онбординг, тосты, иконки трея, диагностика/логи; ручные тесты §5; сборка installer/portable (Tauri bundle NSIS с загрузкой WebView2 bootstrapper или portable zip с проверкой WebView2 при первом запуске; подпись не обязательна локально — задокументировать SmartScreen). Milestone: все чекбоксы §5 закрыты; приложение ставится и автозапускается.

## 7. Риски и зависимости

- Резолв `.local` в Windows: проверить на реальной сети; **решение — предпочтителен IP MacBook (статический DHCP-резерв)**, `.local` поддерживается как опция (Bonjour не обязателен); онбординг проверяет оба варианта и подсказывает IP при неудаче.
- Токен/URL на Windows вводятся вручную (копирование `client_token` из `$DATA/config.toml` на Mac; CLI существующие токены не печатает) — UX онбординга должен быть понятным; позже — pairing по коду/QR.
- WH_KEYBOARD_LL: callback должен быть быстрым; при зависании Windows может исключить hook (LowLevelHooksTimeout) — не делать тяжёлых операций в callback, только канал событий; после исключения hook переустанавливается (периодическая проверка живости/пересоздание после сна). Не-elevated hook не получает клавиши при фокусе elevated-окна — подсказка в UI. Проверить правый Ctrl на разных раскладках.
- Буфер обмена: полноценное восстановление всех форматов сложно (GDI/HTML/файлы); MVP — текст+DIB best-effort, при неудачном снимке не затирать буфер. Проверить восстановление текста в типичных сценариях (копировать текст → вставить промпт → Ctrl+V снова даёт прежний текст).
- UIPI: elevated окна требуют elevated клиента; задокументировать запуск от администратора как опцию для заядлых пользователей admin-консолей.
- Задержка открытия WASAPI при свежем hotkey: на AC стратегия тёплая (`mic_warm_policy=ac_only`) — микрофон открыт постоянно (индикатор/небольшой расход, pre-roll 250 мс и мгновенный старт); на батарее холодная — открытие по нажатию (первые ~30–80 мс могут теряться, pre-roll=0). Решение 9.12 закрыто.
- Общий код с macOS-клиентом не выносится в отдельный крейт в MVP (две папки), но контракты протокола синхронизированы через `protocol/`; при желании позже выделить `client-core`.
