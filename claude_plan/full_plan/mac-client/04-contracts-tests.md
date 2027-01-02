# macOS-клиент 04 — Контракты, конфиг, тесты, этапы

> **Редакция 2027-01-01 (Voice Lock):** в **B5** добавить контракты Voice Lock/Archive UI (teleprompter reducer по progress-фикстурам сервера, enrollment orchestration, per-device delete/disable, `enroll.approve`, HUD `biometric.state`, archive storage status/dialog/fallback/clear, локальная папка `voiceprint.json`); этапы — B5 (Voice Lock + Archive UI) → Gate G-Mac → U1 редизайн настроек (`Biometric log/03`); тесты 101 не регрессируют, `npm run build` обязателен. Дизайн — `Biometric log/02_plan.md` §11, §13; аудит `05_audit_2027-01-01.md`.

## 1. Конфигурация клиента (`config.json`, 0600)

Путь: `~/Library/Application Support/com.alex.voiceinput.mac/config.json`. Создаётся при первом запуске; токен подставляется установщиком/пользователем. Не логировать значение токена.

```json
{
  "version": 1,
  "client_id": "7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10",
  "name": "MacBook Pro Alex",
  "zone": "mac",
  "server": {
    "ws_url": "ws://127.0.0.1:8720/ws/client",
    "http_base": "http://127.0.0.1:8720",
    "client_token": "REPLACE_ME",
    "discover_mdns": true,
    "connect_timeout_ms": 3000
  },
  "ui": {
    "show_in_dock": true,
    "launch_at_login": true,
    "menu_bar_icon": true,
    "hud_toast_on_target_change": true
  },
  "hotkey": {
    "enabled": true,
    "keycode": 61,
    "is_modifier": true,
    "side": "right",
    "label": "Правый Option",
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
    "restore_clipboard": true,
    "restore_delay_ms": 300,
    "unicode_char_delay_ms": 1
  },
  "language": {
    "preferred": "en",
    "voice_commands_on_builtin_mic": false
  },
  "logging": {
    "level": "info",
    "log_transcripts": false
  }
}
```
Валидация при загрузке: неизвестные поля игнорировать, отсутствующие — default; при повреждённом JSON — переименовать в `config.json.bak` и создать новый с предупреждением (не удалять старый файл).

## 2. Rust-модули и контракты (сводка)

```rust
// main.rs / app.rs
pub struct AppState {
    pub cfg: Arc<RwLock<ClientConfig>>,
    pub ui: Arc<RwLock<ClientUiState>>,
    pub ws: WsClientHandle,          // отправка сообщений/команд в WS-задачу
    pub capture: CaptureController,  // start/stop командный захват, локальный hotkey-захват
    pub hotkey: HotkeyService,
    pub injector: Arc<dyn TextInjector>,
    pub archive: ArchiveUploader,
}
fn main() -> tauri::Result<()>;
// Builder: single-instance, tray menu, settings window (hidden), plugin autostart
// .build(ctx).run(|app, event| match event {
//     RunEvent::Reopen { .. } => { app.state::<AppState>().select_self(); }
//     RunEvent::ExitRequested { .. } => { ... }   // при необходимости не выходить при закрытии окна
//     _ => {}
// });
```

```rust
// ws.rs
pub enum WsCommand { SendJson(ClientToServer), StartAudio(StartAudioCfg), StopAudio(StreamId), Shutdown }
pub struct WsClientHandle { cmd_tx: mpsc::Sender<WsCommand>, status: watch::Receiver<ConnectionState> }
pub async fn ws_task(state: Arc<AppState>, mut cmd_rx: mpsc::Receiver<WsCommand>) -> !;
```
WS-задача:
1. Подключение к `server.ws_url` с заголовком `Authorization: Bearer <client_token>` (tokio-tungstenite; таймаут 3 с).
2. Отправка `hello` (поля из `protocol/03` §1.1; `capabilities` все true; `preferences: { "voice_commands": bool }` — значение локальной галочки; явное значение клиента приоритетнее серверного дефолта `listen_when_no_puck_commands_enabled`). Изменение галочки в рантайме — сообщение `preferences.set {voice_commands}` (protocol/03 §1.1a): сервер сразу шлёт `capture.start` (true) или `capture.stop {reason:"commands_disabled"}` (false), без реконнекта. Другие имена (`prefer_voice_commands`, `capabilities.voice_commands`) не используются.
3. Ожидание `hello_ok`; сохранить session/параметры, обновить UI.
4. Цикл выбора: входящие WS сообщения → обработка; команды `cmd_rx` → отправка. Периодические задачи: activity каждые 1000 мс; WS ping (control/JSON) каждые 15 с; таймаут pong; при разрыве — backoff 250 мс…10 с + jitter, переподключение и новый hello.
5. Обработка серверных сообщений:
   - `hello_ok`, `target`, `state`, `language`, `capture.start`, `capture.stop`, `recording.started`, `recording.finalized`, `text`, `preview`, `error`, `pong`.
   - `capture.start`: если `activation=="commands"` → запустить потоковый захват (`capture.rs`) с данным stream_id; отправить `audio.begin`; слать кадры; запомнить `active_stream`.
   - `capture.stop`: если идёт запись на этом потоке — отложить остановку до `recording.finalized`; иначе остановить поток и отправить `audio.end`.
   - `recording.started`: сохранить активный prompt_id, цель/язык; обновить UI; если этот клиент — источник (source_kind=="mac_mic" && source_id==self.id) — пометить для архива (буфер уже пишется при захвате).
   - `recording.finalized`: обновить UI; при graceful shutdown сервера сюда придёт `status=ready, truncated=true, error.code=server_shutdown` перед close 4413 (клиент переподключается с backoff); для `cancelled`/`failed` — освободить временный срез архива; если этот клиент — источник и статус ready → запустить задачу архива (upload принимается сервером только в `ready`; на 409 — повтор через 1 с): взять срез из ArchiveRing по `record_start_sample..record_end_sample`, закодировать FLAC, отправить HTTP PUT; затем очистить срез. Показать ошибку, если upload не удался (лог, не блокируя).
   - `text`: если `prompt_id` уже обработан (в памяти) — ответить ack `ok:true, duplicate:true`; иначе в blocking-задаче `injector.inject(text, opts)` → отправить `text.ack` с фактическим report. Показ тоста «Вставлено»/ошибка. Сервер старые тексты после реконнекта не пересылает (D20).
   - `error`: обновить UI last_error; для `conflict` при записи — тост «Занято».
   - `preview`: live-печать черновика в фокусное поле с минимальным diff (`live_preview_delta`: общий префикс сохраняется, удаляется/печатается только изменённый суффикс; без полного стирания при правках ASR; проверка Accessibility/frontmost/Secure Input и ожидаемого FocusSnapshot PID); финальный `text` заменяет preview без дублей, `failed`/`cancelled` очищает черновик. При смене фокусного приложения промпт отменяется (`cancel`), в чужое окно не печатается; при недоступности — только HUD.
   - `text.auto_enter`: если `true` (команда "end prompt and enter"), после успешной вставки нажать Return один раз (`press_enter(expected_focus_pid)`), лог `auto_enter=true pressed`; если Enter уже нажат во время preview (`submitted`) — финал вставляет только продолжение после отправленного префикса (или не вставляется при пустом продолжении), затем Enter нажимается по `auto_enter` только при наличии продолжения.
6. При закрытии приложения/выходе: послать `audio.end` если поток активен, закрыть WS, дождаться завершения upload? (таймаут 2 с), выйти.

```rust
// capture.rs — контроллер захвата (единый для commands и hotkey)
pub struct CaptureController { /* cpal stream, ресемплер, ArchiveRing, active stream */ }
impl CaptureController {
    pub async fn start_stream(&self, stream_id: StreamId, activation: Activation, pre_roll_ms: u32) -> Result<(), CaptureError>;
    pub fn stop_stream(&self, reason: StopReason) -> Result<(), CaptureError>; // шлёт audio.end через ws handle
    pub async fn start_hotkey(&self) -> Result<(), CaptureError>;  // fresh stream или button tap/down/up — решает ws-задача
    pub async fn stop_hotkey(&self) -> Result<(), CaptureError>;
    pub fn snapshot_archive(&self, start_16k: u64, end_16k: u64) -> Result<ArchiveSlice, ArchiveError>;
}
```

Tauri команды (фронтенд → Rust):

```rust
#[tauri::command] fn get_ui_state(state: State<AppState>) -> ClientUiState;
#[tauri::command] fn get_config(state: State<AppState>) -> ClientConfig;
#[tauri::command] fn save_config(state: State<AppState>, cfg: ClientConfig) -> Result<ClientConfig, String>;
#[tauri::command] async fn select_self(state: State<'_, AppState>) -> Result<(), String>;
#[tauri::command] async fn select_auto(state: State<'_, AppState>) -> Result<(), String>;
#[tauri::command] async fn set_language(state: State<'_, AppState>, language: String) -> Result<(), String>;
#[tauri::command] async fn check_server(state: State<'_, AppState>) -> Result<ServerCheck, String>;
#[tauri::command] async fn list_capture_devices() -> Result<Vec<CaptureDeviceInfo>, String>;
#[tauri::command] async fn test_microphone(state: State<'_, AppState>, device_id: Option<String>) -> Result<(), String>;
#[tauri::command] async fn begin_hotkey_capture(state: State<'_, AppState>) -> Result<(), String>; // окно ждёт нажатие для переназначения
#[tauri::command] fn get_permission_status(state: State<AppState>) -> PermissionStatus;
#[tauri::command] async fn request_permission(state: State<'_, AppState>, kind: PermissionKind) -> Result<PermissionStatus, String>;
#[tauri::command] async fn open_permission_settings(kind: PermissionKind) -> Result<(), String>;
#[tauri::command] fn get_recent_events(state: State<AppState>, limit: usize) -> Vec<LogEvent>;
#[tauri::command] async fn quit_app(app: AppHandle);
```
Tauri события (Rust → фронтенд): `client://state` (ClientUiState, throttle ≤10 Гц), `client://config` (после сохранения), `client://mic_level` (тест микрофона), `client://hotkey_captured` (новый хоткей), `client://toast` (текстовые уведомления для UI), `client://log`.

PermissionKind: `Microphone | Accessibility | InputMonitoring`.

## 3. Порядок инициализации приложения

1. Загрузить/создать `config.json`, определить пути, инициализировать логирование.
2. Создать `AppState`, зарегистрировать Tauri команды/плагины (single-instance, autostart).
3. Построить окно настроек (скрытое) и tray-меню; применить `show_in_dock` (Regular/Accessory) и `launch_at_login`.
4. Запустить фоновые задачи: `ws_task` (подключение с backoff), `activity_task`, `hotkey_task` (если разрешение есть/запрошено), `archive` uploader.
5. При первом запуске без конфига/разрешений — показать окно онбординга.
6. Обработчик `RunEvent::Reopen` → `select_self()` (через WS `select_target {mode:"self"}`; если WS не подключён — попытаться подключиться и отправить после hello_ok; показать статус), затем вернуть фокус прежнему приложению (01 §2).

## 4. Диагностика и логи

- Лог: `~/Library/Logs/VoiceInput/mac-client.log` (daily rotation, хранить 7 файлов), уровень из конфига; поля: `event`, `connection`, `stream_id`, `prompt_id`, `error`, `duration_ms`, устройство/формат аудио, но не тексты и не токены (если не debug).
- В окне настроек кнопка «Открыть логи» (Finder/Console) и «Скопировать диагностику» (версия клиента, server_url без токена, статус разрешений, последние 20 событий без текстов).
- При ошибках показывать понятные сообщения (английский/английский по локали системы; MVP — английский UI с английскими техническими терминами/кодами).

## 5. Тесты и критерии приёмки macOS-клиента

### Автотесты
- `cargo test` для модулей без GUI: конфиг (дефолты/валидация/битый JSON), протокол-клиент сообщения (сериализация/десериализация типов крейта), ресемплер 48→16 (синусы/антиалиасинг), сборка кадров (заголовки/границы/LAST), кольцо pre-roll, ArchiveRing (вытеснение/срез/границы), логика хоткея (таблица событий hold/tap/both, ⌥-комбинация отменяет hold), логика буфера вставки с абстрактным pasteboard, ретраи/идемпотентность upload, дедупликация prompt_id.
- Интеграционный тест с mock-WS-сервером (в тесте поднять tokio-tungstenite сервер или использовать тот же крейт протокола): handshake/hello_ok, capture.start → audio.begin/кадры → capture.stop, recording.finalized → upload FLAC на mock HTTP, text → ack. Проверить реконнект после закрытия сервера (backoff).

### Ручные проверки на этом MacBook (приёмка)
- [ ] Приложение запускается, есть иконка в Dock и в menu bar; окно настроек скрыто; автозапуск при входе работает.
- [ ] Клик по Dock-иконке шлёт `select_target self`, открывает окно настроек (решение по аудиту E70) и возвращает фокус ввода прежнему приложению; сервер (`/api/v1/status`) показывает pinned на этот клиент; авто возвращается через меню «Авто»; вставка попадает в прежнее поле.
- [ ] Сервер в статусе показывает клиент онлайн, активность обновляется (`idle_ms` растёт в тишине, сбрасывается при печати/движении мыши).
- [ ] `capture.start (commands)` → клиент шлёт `audio.begin`/кадры 16 кГц 20 мс; сервер видит поток и состояние listening; `capture.stop` → `audio.end`, микрофон закрывается, оранжевая точка гаснет (при выключенном commands).
- [ ] Хоткей правый Option: hold (запись пока держим), двойной тап (toggle), Esc отменяет; запись доставляется в TextEdit/Terminal/браузер/Telegram; буфер обмена восстанавливается; ack ok.
- [ ] В активном commands-потоке хоткей шлёт `button {action:"tap"|"down"|"up"}`, сервер вырезает промпт из потока, поток продолжает слушаться.
- [ ] Вставка при отсутствии Accessibility: текст в буфере, ack ok=false/clipboard_fallback, понятное уведомление; после выдачи разрешения — вставка работает.
- [ ] Secure Input (поле пароля): корректный фолбэк/сообщение, нет зависания.
- [ ] Архив: после промпта с источником `mac_mic` клиент загружает 48 кГц FLAC на сервер; `/api/v1/prompts/{id}` показывает `archive_source=client_upload`, `sample_rate=48000`, `channels=1`; при отключённой загрузке остаётся серверный 16 кГц архив.
- [ ] Отключение сервера (kill): клиент показывает «Подключение…», переподключается при возврате; при рестарте сервера (close 4413) переподключается с backoff.
- [ ] Ресурсы: в простое (микрофон выкл) CPU < 1%, memory < 150 МиБ; при commands-захвате CPU ≤ несколько %, RSS с архивным кольцом ≤ 200 МиБ; нет утечек за 2 ч работы (повторные промпты).
- [ ] Live-печать: `preview` появляется в поле во время диктовки, финал заменяет без дублей; Enter во время preview отправляет текст один раз, дальнейшие preview печатаются как продолжение (граница устойчива к правкам ASR в отправленной части), финал вставляет только продолжение без дубля; при переключении в другое приложение промпт отменяется без вставки в чужое окно (тост «Фокус сменился — диктовка отменена»).
- [ ] Команда "end prompt and enter": после вставки финала нажимается Enter один раз (лог `text.delivered … auto_enter=true pressed`); при смене фокуса/неудаче Enter не жмётся и показывается тост; повторная "start prompt" внутри уже идущей диктовки не перезапускает промпт и сохраняется в тексте.

## 6. Этапы разработки mac-клиента

**C0. Каркас Tauri (0.5–1 день)**
- Создать проект Tauri 2 + TS UI (заглушка окна настроек), Info.plist, single-instance, tray и Dock-иконка, `RunEvent::Reopen` → `select_self` (пока без сервера: лог). Конфиг + пути.
- Milestone: приложение запускается, клик по Dock пишет событие в лог/тост.

**C1. WS-клиент и состояние (1 день)**
- `ws.rs`: подключение, auth header, hello/hello_ok, обработка target/state/language/error/pong, activity каждые 1 с, backoff/реконнект, UI-события. Mock-сервер для тестов.
- Milestone: клиент подключается к mock/реальному серверу, видит статус цели/состояния, шлёт активность; в `/api/v1/status` клиент онлайн с idle_ms.

**C2. Захват микрофона и команды (1–2 дня)**
- `capture.rs`: cpal захват, ресемплер rubato, кадры, pre-roll; обработка `capture.start/stop`; тестовый уровень микрофона; проверка TCC микрофона; mock-приём кадров.
- Milestone: сервер (или mock) получает валидный поток 16 кГц моно от клиента, state/listening; тестовый WAV из микрофона распознаётся на сервере (после готовности сервера).

**C3. Хоткей и вставка (1–2 дня)**
- `hotkey.rs` CGEventTap, логика hold/tap/both, Esc; `injection.rs` pasteboard+Cmd+V с восстановлением, Unicode typing; права Accessibility/Input Monitoring + UI разрешений; обработка `text`/`text.ack`, дедупликация.
- Milestone: хоткей-запись и вставка в основные приложения работают; ack ok; фолбэки при отсутствии прав.

**C4. Архивный буфер и upload (1 день)**
- ArchiveRing, срез по `record_start_sample/end_record_sample`, FLAC-кодирование, HTTP PUT с retry; очистка временных файлов; тест на реальном промпте → сервер показывает client_upload 48 кГц.
- Milestone: архив исходного качества загружается и заменяет серверный fallback.

**C5. UI настроек/онбординг и полировка (1–2 дня)**
- Полное окно настроек (сервер, микрофон, хоткей-захват, вставка, язык, разрешения, автозапуск, dock), онбординг, тосты/статусы, иконки tray, логи, HUD при смене цели; ручные тесты из §5, замеры ресурсов; сборка `.app`/DMG (подпись стабильным сертификатом Apple Development/self-signed — ad-hoc не использовать: TCC-разрешения слетают при каждой сборке; задокументировать обход Gatekeeper).
- Milestone: все чекбоксы §5 закрыты; приложение ставится в `/Applications` и автозапускается.

## 7. Зависимости и риски

- Tauri 2 + Rust toolchain (установить Rust, Node/Bun для фронтенда, Tauri CLI; проверить версии и совместимость с macOS пользователя).
- Крейты CoreGraphics/AppKit через `objc2`/FFI: проверить доступность и API на момент реализации (альтернатива — минимальные extern "C" обвязки, как в dictt).
- CGEventTap для модификаторов: проверить поведение правого Option именно на этой раскладке/клавиатуре; при проблемах — вариант с `RegisterEventHotKey` для обычных комбинаций + отдельный режим для правого Option.
- `rubato` качество/задержка: проверить на реальном голосе (WER на сервере до/после ресемпла; сравнить с 48→16 без ресемпла не получится — TinyASR требует 16 кГц; проверить антиалиасинг на спектре).
- Память архивного кольца 48 кГц mono 330 с ≈ 32 МБ (в пределах бюджета; при 2 каналах ~64 МБ — предупредить в логе/настройках, при необходимости уменьшить ring_ms до max_prompt+20 с).
- TCC-разрешения: если Accessibility/Input Monitoring не выданы, хоткей/вставка деградируют с понятными сообщениями; основной сценарий с шайбой от этого не зависит (шайба шлёт на сервер, сервер шлёт текст клиенту, вставка требует только Accessibility; хоткей на Mac — опция).
- Event tap: обрабатывать отключение (`kCGEventTapDisabledByTimeout`/`ByUserInput`) и пересоздание после сна — иначе хоткей молча не работает (03 §2).
- Если сервер недоступен в момент хоткея: в MVP запись не стартует (сообщение); при желании позже — локальная буферизация и досылка после реконнекта (вне MVP).

## Решения владельца 2027-01-02 (реестр)

- **MAC-01/02**: состояние preview на каждый `prompt_id`; превью B удерживается до терминального исхода A; сброс без Backspace на disconnect/wake/focus loss/любой terminal-статус; новый промпт начинает с пустого `inserted` и не стирает чужой текст; хранить PID/время.
- **MAC-E1**: `stream.pause()` в `close_raw` и `test_microphone`, `open_generation` в `RawChunk`, cpal ≥ 0.16.
- **MAC-E2/E3/E5**: карта сэмплов архива по `stream_id` и сегментам; срез фиксируется на StreamEnded; при ошибке среза не грузить всё кольцо (серверный 16 кГц остаётся); при `clipped` > ~50 мс не грузить; `archive_ring_ms >= max_prompt_ms + pre_roll + 10 с`.
- **MAC-52**: замер системного idle до/после собственной инъекции; при подтверждённом сбросе вычитать собственные инъекции из активности пользователя.
- **Q-25**: при смене окна диктовку довести до конца без вставки в поле; текст в буфер обмена + уведомление (одно правило Mac/Windows).
- **Q-26**: дельта-хвост финальной правки меняет только отличающийся хвост черновика; буфер/paste только для промптов без черновика; ack `unicode_typing`; тест «число Backspace = длине изменённого хвоста».
- **Q-09**: пустой `ready` очищает напечатанное превью; `live_fallback` только из owner-verified слов.
- **VL-65**: панели Voice Lock и Archive строятся сразу на дизайн-токенах/компонентах U1.
- **Язык UI**: только английский в MVP, без переключения по локали (уточнение MAC-E74).
- **Дефолтный микрофон**: системный default input (`device=None`), а не жёстко «MacBook Pro microphone» (MAC-E71); tёплый захват не открывается при `NotDetermined` (MAC-E11).
- **MAC-12/13/14/18**: Enter-listener независимо от хоткея; граница после Enter только по границе слова/выравнивание по словам; `last_target` после реальной инъекции, Enter ждёт `inject_lock`; финал меняет минимальный хвост, а не сотни Backspace+paste.
- **MAC-15/16/17/24/43/44/45**: буфер сохраняет пустые типы и transient/currentHostOnly; при пропуске >8MB/16 типа буфер не использовать; инъекции через один worker; Paste по UCKeyTranslate; синтетика с нулевыми modifier flags; Backspace по графемам.
- **MAC-03..09/26/28/30/31/32/36/37**: хоткей-FSM от `recording.started/finalized` и всех отказов; состояние модификатора читать по биту стороны; свои синтетические события помечать `CGEventSourceSetUserData`; Esc/blur/10с отменяют захват; клик отменяет захват; `press_id` старта передаётся в stop; сброс состояния соединения в одном месте; фокус по AX окну/элементу; при чужом вводе прекращать коррекцию; terminal-статусы чистят превью без Backspace; ошибки матчить по `request_id`/`stream_id`.
- **MAC-E6..E16**: `CaptureBackend` + fake backend; permission check/mic_unavailable; default input listener; comparison opened_device/ring; Bluetooth = cold; UID + exact match; post-roll 150 мс + drain + двойной flush; один непрерывный ресемплер; `delay_native` 0/2; watchdog 1 с.
- **MAC-E21..E31, E33..E40, E41..E63**: архив капить каналы ≤2 и ставку ≤96 кГц; ретрай кэша после hello_ok и раз в час; quit ждёт upload до 2 с; один адрес сервера с производным `http_base`; язык по умолчанию `en`; token chars().take(3) и visible ASCII; миграции и сохранение неизвестных полей/бэкап; единый mutex конфига; Save в footer всех вкладок; check connection по форме; отдельное поле capture device; mic test peak/-45 dBFS; idle timeout ≥ 2×ping; hello_ok deadline 15 с; backoff сбрасывать после 30 с здоровья; reconnect при смене конфига; UI на английском.
- **Дополнительно из ревью**: MAC-E4 (idle держит только pre-roll ~0.5 с, полное кольцо только в сессии); MAC-E60 CSP; MAC-E61 HUD focusable:false/click-through; MAC-E72 enrollment не пишет в архивное кольцо; MAC-50 применять muted/язык из hello_ok.
