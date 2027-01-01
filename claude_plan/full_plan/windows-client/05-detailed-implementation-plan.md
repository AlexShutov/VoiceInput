# Windows-клиент 05 — подробный план реализации (паритет с Mac + Voice Lock)

Дата: 2027-01-01. Статус: план (кода `windows-client/` ещё нет). Основа: реализованный macOS-клиент (`mac-client/`, 101 тест, живая интеграция), существующие планы `windows-client/{PLAN,01..04}.md` и канонический план Voice Lock (`Biometric log/02_plan.md` + финальная редакция после ревью GLM раунда 2).

Этот документ — единый подробный план для `VoiceInput.exe`: какие модули делать, в каком порядке, какие системные API/техники использовать и как проверить паритет с Mac. Он уточняет выбор библиотек: захват делается **напрямую через WASAPI COM** (`windows` crate), а не через `cpal`; контракты форматов/ресемплера/кадров из `02-wasapi-capture.md` сохраняются.

## 1. Цель, границы и паритет с реализованным Mac-клиентом

`VoiceInput.exe` — отдельное приложение для Windows 10 22H2+/Windows 11 x64 (ARM64 — проверка позже), Tauri 2 (Rust backend + TS UI), общается с сервером на MacBook по протоколу `protocol/*` через WS `/ws/client` и HTTP API в домашней LAN.

Клиент делает: трей/меню/окно настроек/онбординг/HUD, выбор цели (`select_target`), WS-клиент и протокольные состояния, захват микрофона ПК (WASAPI), ресемпл/даунмикс/кадры/pre-roll, архивный буфер исходного качества и загрузку FLAC, активность ввода (`idle_ms`), глобальный хоткей PTT (правый Ctrl), вставку текста с UIPI-проверкой, live-печать `preview` с diff-обновлением и фокус-контролем, `auto_enter`, переподключение/сон/пробуждение. В фазе W6 — паритет Voice Lock и Archive UI с Mac (UI/управление; вся биометрия на сервере).

Не делает в MVP: ASR, выбор цели/источника (сервер), работу с шайбой напрямую, локальный инференс биометрии, БД архива, клиентский resume аудио-потока после обрыва WS.

### 1.1. Таблица паритета (Mac → Windows)

| Возможность Mac (реализовано) | Windows-реализация |
|---|---|
| Tauri 2 Rust+TS, один экземпляр, трей/menu bar, скрытое окно настроек, автозапуск | Tauri 2 + `tauri-plugin-single-instance` + `tauri-plugin-autostart` (реестр `HKCU\...\Run`), трей через `TrayIconBuilder`, окно скрыто по закрытию |
| Клик по иконке = `select_target {mode:"self"}`, меню «Авто», язык, голосовые команды, «Выход» | Левый клик трея (`show_menu_on_left_click(false)`) → `select_target self`; правый клик — меню; пункт «Авто» → `select_target auto`; язык; `preferences.set` для голосовых команд |
| WS: `hello/hello_ok`, `target`, `state`, `language`, `capture.start/stop`, `recording.*`, `text`, `preview`, `error`, `pong` | Тот же `ws.rs` (tokio-tungstenite) и те же обработчики; протокол-крейт общий |
| Захват встроенного микрофона: нативный формат → моно → band-limited ресемпл 16 кГц → кадры 20 мс + pre-roll 250 мс; `mic_warm_policy=ac_only` | WASAPI shared mode напрямую (COM), event-driven; те же ресемплер/кадры/flags/кольца; стратегия питания через `GetSystemPowerStatus` |
| Активность: `idle_ms` раз в 1 с без содержимого нажатий | `GetLastInputInfo` + `GetTickCount64`; учитывать собственные `SendInput` (игнор `LLKHF_INJECTED`) |
| Хоткей правый Option (`both`: hold/tap, Esc cancel; `button` override в commands-потоке) | `WH_KEYBOARD_LL` (правый Ctrl `VK_RCONTROL=0xA3`), та же `HotkeyMachine`, те же сообщения `button tap/down/up` / свежий `audio.begin{activation:"hotkey"}` |
| Вставка: clipboard snapshot + Cmd+V + restore; Unicode typing; Secure Input/focus fallback; ack | Clipboard snapshot + Ctrl+V (`SendInput`), restore по `GetClipboardSequenceNumber`; Unicode typing через `KEYEVENTF_UNICODE`; UIPI-проверка; `text.ack` с фактическим методом |
| Live-preview: `live_preview_delta` (общий префикс, удаление/печать суффикса), Backspaces + Unicode, финал заменяет черновик, `failed/cancelled` очищает | Тот же алгоритм и очередь вставки; фокус-контроль через `FocusSnapshot`; при уходе фокуса — `cancel` и без печати в чужое окно |
| Фокус на старте: `FocusSnapshot`, проверка перед preview/финалом/Enter, отмена при смене фокуса | `GetForegroundWindow` + `GetWindowThreadProcessId` + `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)`; хранить последний не-свой foreground; отмена и HUD-тост |
| Enter во время preview помечает `submitted`, финал не вставляется повторно | Перехват `VK_RETURN` в `WH_KEYBOARD_LL` без модификаторов и без `LLKHF_INJECTED`; та же логика `LivePreviewState.submitted` |
| `text.auto_enter=true` → после успешной вставки нажать Enter один раз | `SendInput` `VK_RETURN` (keydown/up), проверка фокуса; при ошибке тост, ack не врёт |
| Архив: кольцо исходного качества 330 с, срез по sample-диапазону, FLAC, `PUT /archive-audio` с retry | Native i16 ring + отображение 16k↔native, `flacenc`, `reqwest`, тот же путь и ретраи; кэш в `%LOCALAPPDATA%` |
| Переподключение backoff 250 мс…10 с, close 4413 `server_shutdown` с обработкой финала перед реконнектом | То же в `ws.rs`; перед закрытием обработать `recording.finalized{error.code:"server_shutdown"}` |
| Сон/пробуждение: событие питания, переоткрытие микрофона/хука/WS | `WM_POWERBROADCAST` (`PBT_APMSUSPEND/PBT_APMRESUMEAUTOMATIC`) + `RegisterPowerSettingNotification(GUID_ACDC_POWER_SOURCE)`; сброс runtime, реоткрытие, принудительный reconnect |
| Логи с дневной ротацией 7 файлов, без текстов/токенов; диагностика | `%LOCALAPPDATA%\VoiceInput\logs\windows-client.log`, те же поля, ротация; кнопка «Скопировать диагностику» |
| Voice Lock/Archive UI (план B5 Mac, ещё не реализовано) | Фаза W6 после финализации контрактов Voice Lock: `win_mic`, телепромптер-редьюсер на фикстурах, HUD, per-device delete/disable, архив-панель |

## 2. Стек, крейты и решения

- **Tauri 2**: Rust backend + минимальный TS UI (vanilla TS или React; без тяжёлых фреймворков). Плагины: `tauri-plugin-single-instance`, `tauri-plugin-autostart`, опционально `tauri-plugin-notification`/`tauri-plugin-dialog`.
- Rust-крейты: `tokio` (multi-thread, sync, time), `tokio-tungstenite` (ws:// в LAN), `serde`/`serde_json`, локальный `voiceinput-protocol`, `rubato` (`SincFixedIn`, те же параметры, что Mac), `flacenc`, `reqwest` (HTTP/1.1, без тяжёлого TLS или `rustls-tls`; локальный сервер по http), `uuid`, `tracing`/`tracing-appender` или собственный дневной логгер, `windows` crate с фичами Win32 (WASAPI/COM, клавиатура/ввод, буфер обмена, процессы/токены, окна/сообщения, питание).
- **Захват — прямой WASAPI COM (`windows` crate), не `cpal`**: нужны `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`, точные флаги `AUDCLNT_BUFFERFLAGS_SILENT/DATA_DISCONTINUITY`, `IMMNotificationClient` для горячего подключения/смены устройства и контроль формата для архива. Абстракция `CaptureBackend` позволит позже заменить реализацию на cpal, не меняя верхний код.
- **COM/потоки**: аудио-поток и поток Win32-событий (hook/питание/focus) — отдельные OS-потоки с собственными message loop, где требуется; audio thread делает `CoInitializeEx(None, COINIT_MULTITHREADED)` и `CoUninitialize()` при выходе. Не вызывать блокирующие/аллоцирующие операции в low-level hook callback.
- Название/ID: `VoiceInput.exe`, bundle id `com.alex.voiceinput.windows`; portable zip + NSIS installer (Tauri bundle) с проверкой WebView2 (Evergreen Bootstrapper) при первом запуске; установка в `%LOCALAPPDATA%\Programs\VoiceInput\`.
- Пути: конфиг `%APPDATA%\VoiceInput\config.json` (права пользователя NTFS ACL по умолчанию; токен не логировать), логи `%LOCALAPPDATA%\VoiceInput\logs\`, кэш архива `%LOCALAPPDATA%\VoiceInput\cache\archive\`, локальная папка ключа (W6) `%APPDATA%\VoiceInput\biometric\`.

Структура проекта (создать при реализации):

```
windows-client/
├── package.json, vite.config.ts, index.html, src/            # TS UI настроек/статуса/HUD
├── src-tauri/
│   ├── Cargo.toml, tauri.conf.json, build.rs, icons/
│   └── src/
│       ├── main.rs / lib.rs      # Tauri Builder, плагины, tray, окно скрыто, команды
│       ├── app.rs                # AppState, координация промптов, фокус, preview, dedup, auto_enter
│       ├── config.rs             # ClientConfig, атомарная запись, миграция
│       ├── logger.rs             # дневная ротация, редактирование токена
│       ├── ws.rs                 # WS-задача, hello/backoff/реконнект/close 4413
│       ├── state.rs              # ClientUiState, ConnectionState, target/source/prompt
│       ├── capture.rs            # WASAPI COM-захват, устройство, формат, колбэк через канал
│       ├── resampler.rs          # rubato SincFixedIn (порт mac-client)
│       ├── audio_stream.rs       # pre-roll ring, FrameBuilder, flags FIRST/PRE_ROLL/DISCONTINUITY/LAST
│       ├── strategy.rs           # GoF Strategy MicWarmPolicy (AC warm / battery cold)
│       ├── archive_ring.rs       # кольцо исходного качества, карта 16k↔native, срез
│       ├── archive.rs            # FLAC, SHA-256, PUT, retry, кэш
│       ├── activity.rs           # GetLastInputInfo, heartbeat 1 с, учёт своих SendInput
│       ├── hotkey_logic.rs       # чистая HotkeyMachine (порт Mac) + тесты
│       ├── hotkey.rs             # WH_KEYBOARD_LL поток с message pump, Esc, захват клавиши
│       ├── focus.rs              # SetWinEventHook(EVENT_SYSTEM_FOREGROUND), FocusSnapshot, проверка PID
│       ├── injection.rs          # clipboard snapshot/restore, SendInput Ctrl+V/Unicode/Backspace/Enter, UIPI
│       ├── clipboard_win.rs      # Win32 clipboard форматы, sequence number, отложенный рендеринг
│       ├── uipi.rs               # integrity level процесса foreground
│       ├── permissions.rs        # микрофон Windows (реестр/попытка), открытие ms-settings
│       ├── power_win.rs          # WM_POWERBROADCAST, GUID_ACDC_POWER_SOURCE, GetSystemPowerStatus
│       ├── platform_win.rs       # обёртки Win32 (hwnd/message-only окно, утилиты)
│       ├── voice_lock.rs         # W6: enroll/test/биометрия сообщения и состояние
│       ├── commands.rs           # #[tauri::command] для фронтенда
│       └── tray.rs               # TrayIconBuilder, меню, tooltip, обновление ≤2 Гц
└── tests/ (юнит-тесты в крейте + mock-сервер)
```

## 3. Жизненный цикл приложения, трей и окно

- Один экземпляр: `tauri-plugin-single-instance::init(|app, _args, _cwd| { show_settings(app); })`; при повторном запуске показать/сфокусировать окно настроек.
- Старт: окно настроек скрыто (`visible:false`); при отсутствии/битом конфиге показывается онбординг. Закрытие окна (`WindowEvent::CloseRequested`) → `api.prevent_close()` + `window.hide()`; выход только через пункт трея «Выходить» (остановить захват, отправить `audio.end` если активен, закрыть WS, снять hook, дождаться upload ≤2 с, выйти).
- Автозапуск: `tauri-plugin-autostart` создаёт значение в `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (имя `VoiceInput`), путь к установленному exe с аргументом `--minimized`. Настройка «Запускать при входе» в UI применяется сразу (`ManagerExt::autolaunch().enable()/disable()`).
- Трей: `TrayIconBuilder` встроенного Tauri:
  - иконка/варианты состояния (idle/listening/recording/processing/error/no-server) через PNG/ICO; tooltip `VoiceInput · <цель> · <состояние>`;
  - `show_menu_on_left_click(false)` (проверить имя метода для выбранной версии Tauri 2);
  - `on_tray_icon_event`: левый клик `MouseButton::Left`, `MouseButtonState::Up` → вызвать тот же путь, что `select_self()` (отправить `select_target {mode:"self"}`; если WS ещё не подключён — запомнить wish и отправить после `hello_ok`); правый клик — стандартное меню;
  - меню: статус (disabled item), цель, состояние, «Использовать этот компьютер» (checked при target=self & pinned), «Авто (по активности)», язык (ru/en), «Голосовые команды на микрофоне ПК» (checked; `preferences.set`), «Настройки…», «Выходить»;
  - обновление текста/галочек: использовать `MenuItem::set_text`/`set_checked` (если доступно) или пересоздавать меню по смене состояния с throttle ≤2 Гц; tooltip обновлять ≤2 Гц.
- Окно настроек: ~520×620, разделы «Сервер/токен», «Этот компьютер», «Микрофон», «Хоткей», «Вставка», «Архив», «Язык», «Общие», «Доступ к микрофону» (см. `01-app-ui-tray.md` §3); закрытие скрывает окно.
- HUD (опционально, паритет с Mac): отдельное Tauri-окно `focus:false`, `always_on_top:true`, `decorations:false`, `skip_taskbar:true`, `transparent:true` (на Windows прозрачность WebView2 может требовать проверки; допускается непрозрачная компактная плашка); показывать `show()` без `set_focus()`, чтобы не красть фокус у целевого поля. Основные индикаторы в трее и окне настроек — обязательны, HUD — enhancement.
- Конфиг: `%APPDATA%\VoiceInput\config.json`; атомарная запись через временный файл в той же папке → `File::sync_all()` → `ReplaceFileW`/`std::fs::rename` (на Windows rename может не перезаписать существующий файл: использовать `ReplaceFileW` или `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`); при битом JSON переименовать в `config.json.bak` и создать новый; неизвестные поля игнорировать, отсутствующие — defaults.
- Логи: дневная ротация (7 файлов), поля `event`, `connection`, `stream_id`, `prompt_id`, `error`, `duration_ms`, устройство/формат; тексты и токены не писать при `log_transcripts=false`; редактировать `client_token` в сообщениях диагностики.

## 4. WS-клиент, протокол и состояние

Модуль `ws.rs` повторяет контракт Mac (`mac-client/04-contracts-tests.md` §2):

1. Подключение `ws://<host>:8720/ws/client` через `tokio-tungstenite`; заголовок `Authorization: Bearer <client_token>`; таймаут 3 с. В LAN TLS не обязателен; при ошибке — статус «Нет сервера», backoff 250 мс … 10 с с jitter.
2. Отправить `hello` (поля протокола `protocol/03-ws-messages.md` §1.1, `capabilities` по возможностям, `preferences: {voice_commands: bool}` — локальная галочка приоритетнее серверного дефолта). `name` (по умолчанию `COMPUTERNAME`) попадает в реестр приёмников сервера и показывается в кольце выбора приёмника на шайбе (`devices.list`); менять имя — через окно настроек. Хранить `hello_ok`: `session_id`, `allowed_languages`, параметры capture, состояние цели/замка.
3. Циклическая обработка входящих JSON и binary-кадров аудио; таймеры: `activity` раз в 1000 мс, `ping` раз в 15 с, таймаут `pong`; при разрыве — переподключение и новый `hello`.
4. Таблица сервер→клиент (обработчики):
   - `hello_ok` — сохранить `session_id`/язык/параметры; если `voice_commands` локально включены и сервер прислал `capture.start` — запустить захват; отправить отложенный `select_self`, если был клик до подключения.
   - `target`, `state`, `language` — обновить `ClientUiState` и трей; `allowed_languages`: если `language.preferred` не поддерживается — откатиться на первый разрешённый (MVP `ru`) и отправить `set_language`.
   - `capture.start {stream_id, activation:"commands", ...}` — запустить потоковый захват (`CaptureController::start_stream`), отправить `audio.begin` c тем же `stream_id`, `activation:"commands"`, `channels:1`, `sample_rate:16000`, `frame_ms:20`, `pre_roll_ms` по стратегии; слать кадры; запомнить `active_stream`.
   - `capture.stop {reason}` — если идёт запись на этом потоке, отложить остановку до `recording.finalized` (таймаут 5 с), иначе остановить поток и отправить `audio.end {stream_id, reason}`.
   - `recording.started` — сохранить `prompt_id`, цель/язык, пометить архивируемый диапазон; если адресовано себе и промпт идёт по commands-потоку — снять `FocusSnapshot` текущего foreground (см. §9).
   - `recording.finalized` — обновить UI; при graceful shutdown сервера приходит `status:"ready", truncated:true, error.code:"server_shutdown"` перед close 4413 — успеть обработать; если этот клиент был источником (`source_kind=="win_mic"` и `source_id==client_id`) и `status=="ready"` — запустить архивный upload по `record_start_sample..record_end_sample`; при `failed/cancelled` освободить срез; очистить live-preview.
   - `preview {prompt_id, text, language}` — live-печать черновика (алгоритм §9.3), ≤5 Гц от сервера; не отправлять `text.ack`; проверить фокус.
   - `text {prompt_id, transcript_id, text, language, final:true, auto_enter?, mode?}` — дедуп по `prompt_id` (последние 64 в памяти, без диска; повтор → `text.ack{ok:true, duplicate:true}`); если `LivePreviewState.submitted` для этого prompt_id — не вставлять заново, ack `ok:true method:"preview_submitted"`; иначе blocking-очередь вставки: стереть черновик (если печатали), вставить финальный текст настроенным методом, при `auto_enter==true` и успехе нажать Enter, отправить `text.ack {prompt_id, ok, method, error?}`. Если фокус ушёл — не печатать/не жать Enter, ack `ok:false error:"focus_lost"`, текст можно оставить в буфере.
   - `error` — обновить `last_error`; `conflict` при попытке записи → тост «Занято»; `unknown_type` — показать «Сервер не поддерживает операцию».
   - `pong` — обновить watchdog.
5. Закрытие сервера `4413 server_shutdown`: перед реконнектом обработать очередь и пришедший финал; после реконнекта новый `hello`, новый поток по новому триггеру/`capture.start` (клиентский resume вне MVP).
6. `preferences.set {voice_commands}` при переключении галочки — сервер сразу шлёт `capture.start`/`capture.stop{reason:"commands_disabled"}` без реконнекта.
7. Очередь исходящих сообщений и binary-кадров — отдельный канал в WS-задачу; аудио-кадры не блокируют UI и не теряются при коротком всплеске (bounded channel + метка `DISCONTINUITY` при drop-oldest).

## 5. Захват звука: WASAPI COM (подробно)

### 5.1. Инициализация COM и выбор устройства

- На capture-потоке: `CoInitializeEx(None, COINIT_MULTITHREADED)`; ошибка `RPC_E_CHANGED_MODE` допустима (поток уже инициализирован), иначе считать фатальной. При завершении потока — `CoUninitialize()`.
- `CoCreateInstance::<_, IMMDeviceEnumerator>(&CLSID_MMDeviceEnumerator, None, CLSCTX_ALL)`.
- Если `capture.device_id` задан — получить `IMMDevice` по id: `IMMDeviceEnumerator::GetDevice(&HSTRING(id), &mut device)`. Если устройство исчезло/ошибка — фолбэк на системное по умолчанию + уведомление/лог, в конфиге пометить fallback (не стирать выбранный id без спроса).
- Системное по умолчанию: `GetDefaultAudioEndpoint(eCapture, eConsole)`; при `E_NOTFOUND` попробовать `eCapture, eCommunications`; если и там нет — `CaptureError::NotFound` → `error mic_unavailable`.
- Список устройств для настроек: `EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE | DEVICE_STATE_UNPLUGGED? для списка активных — ACTIVE)`, `GetCount`, `Item(i)`, `GetId()` (строка для конфига; освобождать `PWSTR` через `CoTaskMemFree`), `OpenPropertyStore(STGM_READ)`, `GetValue(PKEY_Device_FriendlyName)` → имя (через `PROPVARIANT`/`PropVariantToStringAlloc`, освобождать через `PropVariantClear`/`CoTaskMemFree`). Формат устройства получать после `Activate(IAudioClient)`: `GetMixFormat` → sample rate, channels, bits/format.
- `GetMixFormat` возвращает `*mut WAVEFORMATEX` (обычно `WAVE_FORMAT_EXTENSIBLE` с `SubFormat` `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` (float32) или `KSDATAFORMAT_SUBTYPE_PCM`). Разобрать:
  - `wFormatTag == WAVE_FORMAT_IEEE_FLOAT (0x0003)` → f32;
  - `WAVE_FORMAT_EXTENSIBLE (0xFFFE)` → читать `WAVEFORMATEXTENSIBLE.SubFormat` GUID (сравнить с `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`/`KSDATAFORMAT_SUBTYPE_PCM`) и `wValidBitsPerSample`;
  - PCM 16/24/32 (`wBitsPerSample`/`wValidBitsPerSample`) — распаковывать знаково, little-endian; 24-бит в 32-битном контейнере — учитывать `nBlockAlign`/`wValidBitsPerSample`.
  Освободить `CoTaskMemFree(mix_format)` после копирования параметров.
- Категория потока: использовать `AUDCLNT_SHAREMODE_SHARED`; для обычного захвата `IAudioClient::Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, 0, mix_format, None)` (в shared mode buffer duration/periodicity 0). При наличии `IAudioClient3` (Windows 10 1703+) и желании уменьшить задержку — проверить `GetSharedModeEnginePeriod`/`InitializeSharedAudioStream(flags, period_in_frames, format, None)`, но на MVP достаточно `IAudioClient::Initialize`. Не включать `AUTOCONVERTPCM`: хотим нативный формат для архива и одинаковый ресемплер с Mac.
- Событие: `CreateEventW(None, false, false, None)` (auto-reset, nonsignaled); `IAudioClient::SetEventHandle(event)`; `GetService::<IAudioCaptureClient>()`; `Start()`.

### 5.2. Цикл захвата (event-driven)

Отдельный поток (`std::thread`), не tokio runtime:

```text
loop:
  wait = WaitForSingleObject(event, 1000)   // watchdog-таймаут
  if stop_flag: break
  if wait == WAIT_TIMEOUT: continue (проверить устройство/флаг)
  loop:
    hr = IAudiocaptureClient::GetBuffer(&mut data, &mut frames, &mut flags, &mut dev_pos, &mut qpc_pos)
    если нет данных (frames == 0 или AUDCLNT_S_BUFFER_EMPTY): break
    f32/interleaved → локальный буфер (копия! ReleaseBuffer сразу после копирования)
    ReleaseBuffer(frames)
    если flags & AUDCLNT_BUFFERFLAGS_SILENT: заполнить нулями
    если flags & AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY: пометить следующий кадр DISCONTINUITY и reset() ресемплера
    отправить RawChunk в bounded channel (например, 64 чанка); при переполнении — drop oldest + пометка разрыва (лог)
```

- `WaitForSingleObject` таймаут 500–1000 мс — страховка от зависшего события; не крутить busy-loop. При остановке: `stop_flag=true`, `SetEvent(event)` для пробуждения, затем `IAudioClient::Stop()`, дождаться потока, `Reset()`/освободить интерфейсы, `CloseHandle(event)`, `CoUninitialize()`.
- Ошибка `StreamError`/`AUDCLNT_E_DEVICE_INVALIDATED`: немедленно остановить поток, отправить/отметить `mic_unavailable` или `audio.end{reason:"error"}` если идёт запись, переоткрыть на системном по умолчанию при idle; лог.
- `AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY` (0x1), `AUDCLNT_BUFFERFLAGS_SILENT` (0x2) — проверять битовую маску; `AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR` игнорировать (таймлайн ведём по своим сэмплам, не по `device_pos`).
- Горячее подключение: реализовать `IMMNotificationClient` (`windows::core::implement`/ручная COM-обёртка): `OnDeviceAdded`, `OnDeviceRemoved`, `OnDeviceStateChanged`, `OnDefaultDeviceChanged`, `OnPropertyValueChanged`; зарегистрировать через `IMMDeviceEnumerator::RegisterEndpointNotificationCallback(&client)`, снять при выходе `UnregisterEndpointNotificationCallback`. Колбэки быстрые: только отправить событие в канал. Политика: если запись не идёт — переоткрыть поток на новом устройстве и, если активен commands-поток, отправить `audio.end` + новый `audio.begin` с новым `stream_id`; если запись идёт и источник этого промпта — отложить смену до `recording.finalized` (или 5 с), чтобы не порвать промпт; уведомить UI.

### 5.3. Формат → моно f32 → ресемпл 16 кГц → кадры

- Даунмикс: для 1 канала — как есть; для 2 — `(L+R)*0.5`; для >2 — усреднение всех каналов (MVP-микрофоны 1–2 канала; зафиксировать формулу и покрыть тестом).
- Конвертация в f32: IEEE float — clamp [-1,1]; PCM16 `i16 / 32768.0`; PCM24/32 — знаково с учётом битов; затем `f32 -> i16` для протокола: `(x.clamp(-1.0, 1.0) * 32767.0).round() as i16`.
- Ресемплер: портировать `mac-client/src-tauri/src/resampler.rs` без изменений:
  `rubato::SincFixedIn::<f32>::new(16000/input_rate, 1.1, SincInterpolationParameters{ sinc_len:128, f_cutoff:0.95, oversampling_factor:128, interpolation:Cubic, window:BlackmanHarris }, chunk_size, 1)`, где `chunk_size = max(input_rate/50, 64)` (≈20 мс входа). Кормить моно-сэмплами; при finish — `flush()` с нулевым паддингом.
- Кадры: 320 сэмплов 16 кГц моно i16 (20 мс); заголовок через `voiceinput_protocol::audio::encode_frame`, `first_sample = seq * 320`; флаги `FIRST=0x01`, `DISCONTINUITY=0x02`, `PRE_ROLL=0x04`, `LAST=0x08`; последний неполный кадр — дополнить тишиной и `LAST`; `seq` монотонный на поток.
- Pre-roll: кольцо последних `pre_roll_ms` (по умолчанию 250 мс) моно 16 кГц i16 в тёплом режиме; при свежем hotkey на AC первые кадры помечать `PRE_ROLL` (выровнять по 320 сэмплов, отбросив старые); на батарее `pre_roll_ms=0`.
- Bounded channel между WASAPI-колбэком/потоком и tokio-захватчиком; при переполнении — drop oldest + `DISCONTINUITY`; аудио-поток никогда не блокируется на WS.

### 5.4. Устройство/питание: `mic_warm_policy=ac_only`

GoF Strategy: `MicWarmStrategy` (`AcWarmStrategy`, `BatteryColdStrategy`) и `MicWarmPolicy`; как в Mac (`strategy.rs`). Источник питания: `GetSystemPowerStatus(&mut SYSTEM_POWER_STATUS)`: `ACLineStatus == 1` → AC; `0` → battery; `255`/ошибка → считать battery (консервативно) и логировать. Опрос раз в 1.5 с или по событию `GUID_ACDC_POWER_SOURCE` (§10).
- AC: держать WASAPI-поток открытым в «тёплом» режиме (pre-roll кольцо 250 мс, кадры не отправляются, пока нет `audio.begin`); при `capture.start`/hotkey — сразу начинать поток с pre-roll.
- Battery: устройство закрыто; на hotkey открыть свежий поток (`pre_roll_ms=0`), первые ~30–80 мс открытия могут теряться (ожидаемо; логировать latency).
- При смене питания — переключение стратегии без реконнекта WS; если запись идёт — текущий поток не трогать до конца.

## 6. Архивный буфер исходного качества и FLAC upload

- `ArchiveRing` (порт Mac): кольцо i16 исходного формата (native rate, оригинальные каналы) размером `archive_ring_ms = max_prompt_ms (300 000) + pre_roll 250 + запас 30 000 ≈ 330 000 мс`; 48 кГц mono ≈ 31.7 МБ, stereo ≈ 63.4 МБ; ленивое выделение/настройка размера; хранить `native_rate`, `channels`, `start_frame`/базовый индекс.
- Карта `16k sample ↔ native frame`: учитывать групповую задержку ресемплера и накопление (как в `archive_ring.rs` Mac); при срезе по `recording.finalized.record_start_sample..record_end_sample` перевести в native frames `round(sample16k * native_rate / 16000)`, обрезать по доступному кольцу; если диапазон вне кольца — взять доступное и залогировать warning (сервер отметит `archive_mismatch` при >20%).
- Кодирование FLAC: `flacenc` (16 бит, native rate/channels), в blocking-потоке (не в tokio/WS); для 5 мин 48 кГц mono ≈ 28.8 МБ PCM; прогресс/ошибки в лог.
- Отправка: `PUT /api/v1/prompts/{id}/archive-audio` с `Authorization: Bearer <client_token>`, `Content-Type: audio/flac`, body файлом/потоком (`reqwest`, таймаут 30 с); повторы: 409 — подождать 1 с и повторить до 3 раз (промпт ещё не ready); 5xx/429/сетевые — экспоненциальный backoff ×3; 200 — успех; 413/415/404/507 — лог/ошибка в UI, сервер остаётся с fallback 16 кГц.
- Кэш: `%LOCALAPPDATA%\VoiceInput\cache\archive\<prompt_id>.flac`; автоочистка старше 1 ч и лимит 500 МБ; после успеха удалить запись промпта; срез памяти освободить после finalized/cancelled/failed.
- Загружает только клиент-источник `source_kind=="win_mic"` и `source_id==client_id` и только при `recording.finalized.status=="ready"`. Для промптов шайбы/Mac — не загружает.
- Если `archive_upload_enabled=false` — только лог/очистка кольца, сервер сохраняет свой 16 кГц fallback.

## 7. Активность ввода и питание

- `activity.rs`: раз в 1000 мс отправлять WS `activity {idle_ms, last_input}` (даже если значение не изменилось — heartbeat; сервер считает клиент онлайн по таймауту 5 с). Содержимое клавиш не передаётся.
- `GetLastInputInfo(&mut LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime })`: `idle = GetTickCount64().wrapping_sub(u64::from(dwTime as u32))`; использовать младшие 32 бита `GetTickCount`/`GetTickCount64` с saturating-кастом в `u32`; `idle_ms` насыщать `u32::MAX`.
- Ошибка вызова: `activity` не отправлять (не слать `0`: это сделало бы ПК вечно активным для авто-цели); лог/флаг `activity_unavailable`.
- Собственные `SendInput` (Ctrl+V, Unicode, Enter, Backspace) сбрасывают `GetLastInputInfo`; в low-level hook запоминать время последнего не-инжектированного события (`LLKHF_INJECTED` отсутствует) и при расчёте игнорировать собственные инъекции (использовать последнее внешнее время, если `dwTime` соответствует известному времени инъекции). Не считать собственную вставку активностью пользователя.
- `last_input`: без отдельного типа события ставить `Other` при `idle_ms < 1000`, иначе `None`; если hook видит клавиатуру/мышь — можно уточнять, но сервер использует только `idle_ms`.
- `GetSystemPowerStatus` (раз в 1.5 с) для `power_source` и стратегии микрофона; при смене питания — переключить `MicWarmStrategy`; для сервера `power_source` не обязан передаваться в `battery` (в MVP обновление только в hello; см. замечание IM-15 ревью — при финализации контракта добавить поле в `battery`/статус).

## 8. Глобальный хоткей и фокус

### 8.1. Хоткей: `WH_KEYBOARD_LL`

- Поток hook с обязательным message loop (`GetMessageW(&mut msg, None, 0, 0)`), установка `SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0)`, снятие `UnhookWindowsHookEx` при выходе/перенастройке. `HOOKPROC` — `unsafe extern "system" fn(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT`.
- В callback: если `code < 0` или сообщение не `WM_KEYDOWN/WM_KEYUP/WM_SYSKEYDOWN/WM_SYSKEYUP` — `CallNextHookEx(None, code, wparam, lparam)`; `let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT)`: `vkCode`, `scanCode`, `flags` (`LLKHF_INJECTED=0x10`, `LLKHF_EXTENDED=0x01`, `LLKHF_ALTDOWN=0x20`), `time` (ms с загрузки). Никаких блокировок/аллокаций/логов в callback: только вычислить и отправить компактное событие в bounded channel (или для смены состояния — atomic).
- Не «съедать» клавишу: всегда `CallNextHookEx` для обычной работы (возвращать `1` только в режиме захвата нового хоткея в окне настроек, если нужно перехватить комбинацию). Игнорировать `LLKHF_INJECTED` для логики хоткея и Enter-детекции.
- Состояние клавиши: хранить `pressed` (Windows при автоповторе шлёт повторные `WM_KEYDOWN` без `WM_KEYUP`); повторные keydown игнорировать; keyup сбрасывает. Правый Ctrl = `VK_RCONTROL (0xA3)`, левый = `0xA2`; правый Alt = `VK_RMENU (0xA5)` (исправить комментарий в `04`: `0x5C` — правый Win, не Alt); правый Shift = `0xA1`; правый Win = `0x5C`.
- Логика `HotkeyMachine` портируется из `mac-client/src-tauri/src/hotkey_logic.rs` без изменения поведения: `HotkeyMode { Hold, Tap, Both }` (по умолчанию `Both`), `HotkeyAction::{Start, Stop, Cancel}`, `press_id`, `hold_threshold_ms=200`, `double_tap_ms=350`, `esc_cancels=true`; комбинация хоткея с другой клавишей (например, правый Ctrl + C) отменяет hold-старт; Esc (`VK_ESCAPE=0x1B`) без модификаторов при активной записи → `Cancel`; одиночный tap в `both` ничего не делает, двойной tap ≤350 мс — toggle старт/стоп; hold ≥200 мс — старт по достижении порога, стоп на отпускании.
- Таймер порога: события hook имеют метку времени `KBDLLHOOKSTRUCT.time` (или `GetTickCount64` при получении события); логический tokio-таск получает события из канала и знает `next_deadline_ms()` из `HotkeyMachine`, спит до дедлайна (`tokio::time::sleep_until`) и вызывает `on_deadline(now)`. Не использовать таймеры внутри hook callback.
- Действие при нажатии: если нет активного commands-потока и сервер доступен — открыть свежий поток: `audio.begin {stream_id: UUID, activation:"hotkey", started_reason:"hotkey", channels:1, sample_rate:16000, frame_ms:20, pre_roll_ms}` + кадры; стоп → `audio.end {reason:"hotkey_released"}`. Если активен commands-поток этого клиента — не открывать второй поток, послать `button {action:"down"/"up", press_id, hold_ms?, gesture?}` (сервер вырезает запись из кольца; см. итоговые правки Voice Lock BL-1 для `gesture`/USB; для клиента используется существующий контракт `button`). Нет WS/сервер вернул `conflict` — не начинать запись, статус «Нет сервера»/«Занято».
- Захват нового хоткея в настройках: временный режим hook (или отдельный захват) берёт следующее keydown (для модификаторов — по `vkCode` + `LLKHF_EXTENDED`/стороне), возвращает `HotkeyConfig` в UI по событию `client://hotkey_captured`, сохраняет в конфиг; Esc отменяет захват. Не блокировать клавишу вне окна настроек.
- Живучесть hook: после сна/пробуждения и при `LowLevelHooksTimeout` (Windows может снять медленный hook) переустановить hook по таймеру/после wake и залогировать `hotkey.restarted`; проверять, что message loop жив.

### 8.2. Фокус (`FocusSnapshot`) и отмена при смене фокуса

- В `app.rs`: `FocusSnapshot { hwnd: isize, pid: u32, title: Option<String> }`; снимать при старте локального промпта (нажатие хоткея / fresh stream / button override) и при получении адресованного себе `recording.started` (commands-поток).
- Отслеживание foreground: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND=0x0003, EVENT_SYSTEM_FOREGROUND, None, Some(win_event_proc), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)`; нужен message pump на потоке (тот же выделенный `platform_win` поток с message loop, где обрабатываются power/focus; либо отдельный). В колбэке `hwnd` → `GetWindowThreadProcessId(hwnd, &mut pid)`; быстрый канал в tokio. Дублирующий fallback-опрос раз в 100 мс `GetForegroundWindow()` в housekeeping (на случай пропущенного события/после сна).
- Хранить `last_external_foreground` (последний foreground с PID != наш): если foreground сейчас — наше окно настроек/HUD, целью считается последний внешний foreground (это позволяет диктовать при открытом окне настроек, не печатая в себя); при отсутствии внешнего — считать фокус потерянным.
- Перед каждым `preview`, финальным `text` и `press_enter`: проверить текущий foreground PID == `FocusSnapshot.pid` (и что окно валидно `IsWindow`); при несовпадении:
  - отправить `cancel {prompt_id}` (если промпт ещё активен; сервер отменит запись);
  - очистить внутреннее состояние `LivePreviewState` без отправки Backspaces в чужое окно (если фокус уже не в целевом поле);
  - показать тост «Фокус сменился — диктовка отменена»;
  - финальный `text`, пришедший позже, не вставлять в другое окно: ack `ok:false error:"focus_lost"` (текст оставить в буфере/без восстановления) — как на Mac;
  - промпты с `targets_self=false` (цель не этот ПК) не контролировать по фокусу.
- Проверка также в housekeeping раз в 100 мс, пока промпт активен (проактивная отмена до прихода preview/text).
- `GetGUIThreadInfo`/`GetFocus` не обязательны: `SendInput` доставляет в текущий фокус foreground-потока; при желании логировать класс/заголовок окна для диагностики (`GetClassNameW`, `GetWindowTextW`, без текстов пользователя).

## 9. Вставка текста, live preview, Enter и UIPI

### 9.1. Метод по умолчанию: буфер обмена + Ctrl+V

Выполнять в отдельном blocking-потоке `injection` с последовательной очередью (не в tokio/WS задаче). Перед вставкой проверить фокус (§8.2).

1. **Проверка модификаторов**: `GetAsyncKeyState(VK_CONTROL/VK_MENU/VK_SHIFT/VK_LWIN/VK_RWIN)` — если зажаты, ждать до 300 мс (опрос раз в 10 мс); если отпущены не все — `InjectReport::fallback("modifiers_held")`, текст положить в буфер без Ctrl+V, ack `ok=false`.
2. **Снимок буфера** (до записи):
   - `hwnd_owner` — скрытое окно приложения (Tauri) или служебное message-only окно из `platform_win`; владелец нужен для корректного владения буфером и отложенного рендеринга (`WM_RENDERFORMAT`), на потоке вставки держать message loop/обработку сообщений окна;
   - открыть буфер с retry: `OpenClipboard(hwnd_owner)` до 10 попыток по 50 мс (буфер часто занят); при неудаче `clipboard_failed` → текст в буфер не записан/оставить как есть; вернуть ошибку;
   - `GetClipboardSequenceNumber()` до снимка;
   - перечислить форматы `EnumClipboardFormats(0)` (пока формат != 0; вызывать с предыдущим форматом), сохранить приоритетные: `CF_UNICODETEXT (13)`, `CF_TEXT (1)`, `CF_OEMTEXT (7)`, `CF_HTML` (`RegisterClipboardFormatW("HTML Format")`), `CF_RTF` (`RegisterClipboardFormatW("Rich Text Format")`), `CF_DIB (8)`, `CF_DIBV5 (17)`, `CF_HDROP (15)`, `CF_BITMAP (2)`, `CF_ENHMETAFILE (14)` и best-effort иные HGLOBAL-форматы; для HGLOBAL-форматов `GetClipboardData(format)` → `GlobalLock`/`GlobalSize` → копия байт → `GlobalUnlock`; для `CF_BITMAP` — `CopyImage(HBITMAP, IMAGE_BITMAP, 0, 0, LR_COPYRETURNORG|...)`/копия, для `CF_ENHMETAFILE` — `CopyEnhMetaFileW`; лимит суммарного снимка 16 МиБ, слишком большие/экзотические форматы пропустить с логом `clipboard_snapshot_partial`;
   - `CloseClipboard()`; сохранить `ClipboardSnapshot { seq, entries: Vec<(format, bytes/handle)> }`. При частичном снимке — пометить `partial:true` (всё равно восстанавливать то, что удалось).
3. **Записать текст и вставить**: `OpenClipboard(hwnd_owner)` → `EmptyClipboard()` → `GlobalAlloc(GMEM_MOVEABLE, (utf16_len+1)*2)` → `GlobalLock`/копия UTF-16LE с завершающим 0 → `GlobalUnlock` → `SetClipboardData(CF_UNICODETEXT, hglobal)` (владение передаётся системе; не освобождать `hglobal` при успехе) → при желании `CF_TEXT` (ANSI, замена не-ANSI на `?`) → `CloseClipboard()`; запомнить `seq_after = GetClipboardSequenceNumber()`.
4. **Отправить Ctrl+V**: собрать массив `INPUT` (`INPUT_KEYBOARD`, `KEYBDINPUT`): Ctrl down, V down, V up, Ctrl up; `wVk` = `VK_CONTROL`/`'V' as u16`; `wScan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC)` (совместимость с приложениями, читающими scan code); `dwFlags`: 0 для down, `KEYEVENTF_KEYUP` для up; при желании 1–5 мс паузы между down/up; вызвать `SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32)`; если вернул меньше — ошибка `sendinput_failed` (текст остаётся в буфере), лог.
5. **Восстановление**: подождать `restore_delay_ms` (по умолчанию 300 мс); если `restore_clipboard=true` и `GetClipboardSequenceNumber() == seq_after` (никто не менял буфер после нас) → `OpenClipboard`, `EmptyClipboard`, для каждого сохранённого формата создать новый HGLOBAL/GDI-объект и `SetClipboardData(format, h)` (владение передаётся), `CloseClipboard`. Если sequence изменился — не восстанавливать (пользователь скопировал новое). Если снимок был частичным — восстановить доступное; при ошибке открытия — не затирать буфер пустым, лог.
6. **Результат**: `InjectReport { ok: true, method_used: "clipboard_paste", error: None }`; иначе fallback с текстом в буфере и `ok:false`; отправить `text.ack` с фактическим методом/ошибкой. При `restore_clipboard=false` — оставить текст промпта в буфере, ack ok=true.
7. Особенности: отложенный рендеринг чужих форматов (`SetClipboardData(fmt, NULL)` + `WM_RENDERFORMAT`) — при снимке `GetClipboardData` форсирует рендер; если формат недоступен/возвращает NULL — пропустить и пометить partial; GDI-форматы требуют аккуратного владения (после `SetClipboardData` не удалять объект); `CF_HDROP` копируется как HGLOBAL с байтами `DROPFILES`; не пытаться восстанавливать неограниченные форматы.

### 9.2. Альтернатива: Unicode-печать (`unicode_typing`)

- `SendInput` с `INPUT_KEYBOARD` + `KEYEVENTF_UNICODE`: для каждого UTF-16 code unit текста — два события: keydown (`wVk=0`, `wScan=code_unit`, `dwFlags=KEYEVENTF_UNICODE`) и keyup (`KEYEVENTF_UNICODE|KEYEVENTF_KEYUP`); суррогатные пары отправлять двумя последовательными code unit'ами; батчи 16–64 событий, пауза `unicode_char_delay_ms=1` мс между символами/батчами; перед печатью — проверка модификаторов (зажатый Ctrl/Alt превращает символы в сочетания клавиш).
- Спецсимволы: `\r`/`\n` отправлять как `VK_RETURN` (keydown/up со scan code `MapVirtualKeyW(VK_RETURN, MAPVK_VK_TO_VSC)`), `\t` — как `VK_TAB`; обычные символы — Unicode. Не отправлять Unicode `\r` как code unit (некоторые Edit-контролы его игнорируют/рисуют квадрат).
- Backspaces для удаления: `VK_BACK (0x08)` keydown/up со scan code; количество — по UTF-16 code unit'ам удаляемого текста (не разрывать суррогатную пару при расчёте diff; удалять целые code units). Не трогать буфер обмена.
- UIPI-ограничение то же, что для paste; блокирующая очередь общая с paste, чтобы preview и финал не переслаивались.

### 9.3. Live-preview (`preview`) и финальный `text`

- `LivePreviewState { prompt_id: Option<String>, inserted: String, submitted: bool }` под mutex; очередь вставки `inject_lock` сериализует preview/text/finalized.
- При `preview` (текст `target = payload.text.trim()`; пустой игнорировать): проверить фокус и `submitted`; если `prompt_id` сменился — старый `inserted` очистить; вычислить `live_preview_delta(old, target)` — тот же алгоритм, что Mac: сравнить по Unicode scalar `char` (общий префикс), удалить `old_chars.len() - common` символов, напечатать `target_chars[common..]`; если target совпал с inserted — ничего не делать. Отправить в injector: сначала Backspaces (если есть), пауза 10 мс, затем Unicode-печать суффикса (`post_unicode` с задержкой 0). `text.ack` на preview НЕ отправлять.
- При фокус-потере до preview — отмена промпта (§8.2), не печатать в чужое окно.
- При финальном `text`: проверить `submitted` — если пользователь нажал Enter во время preview, не вставлять финал повторно (см. §9.4), ack `ok:true, method:"preview_submitted"`; иначе в blocking-очереди: если `inserted` не пустой — стереть его Backspaces (только если фокус всё ещё совпадает с ожидаемым PID!), затем вставить финальный текст настроенным методом (`clipboard_paste` по умолчанию или `unicode_typing`); очистить `inserted`; отправить `text.ack` с фактическим методом. Если вставка финала через clipboard — буфер восстанавливается по правилам §9.1. При `failed/cancelled` в `recording.finalized` — стереть `inserted` Backspaces (если фокус тот же) и очистить состояние, без `text`.
- Если фокус ушёл или UIPI заблокировал — не печатать/не стирать в чужое окно; очистить внутреннее состояние; ack `ok:false error:"focus_lost"/"uipi_blocked"`; текст оставить в буфере для ручного Ctrl+V; уведомление.
- Троттлинг: сервер шлёт preview ≤5 Гц; клиент обрабатывает последовательно; если пришёл новый preview во время печати старого — обработать последний после завершения (очередь/`latest-only` для preview; финал не терять).

### 9.4. Enter во время preview и `auto_enter`

- Hook (§8.1) видит `VK_RETURN` (`0x0D`) keydown без `LLKHF_INJECTED` и без модификаторов (`GetAsyncKeyState` Ctrl/Alt/Shift/Win не нажаты). Если есть активный `LivePreviewState` с непустым `inserted` для текущего промпта: пометить `submitted=true` для `prompt_id`, очистить внутренний `inserted` (не слать Backspaces — пользователь уже нажал Enter в поле, курсор ушёл на новую строку), игнорировать последующие preview этого промпта; лог `preview.submitted`. Пришедший финальный `text` этого промпта не вставлять и не нажимать Enter снова; ack `ok:true method:"preview_submitted"`. Если Enter нажат после замены preview финалом — обычное поведение (финал уже вставлен).
- `auto_enter` в `text`: если `auto_enter==true` и финальная вставка успешна и фокус всё ещё совпадает с `FocusSnapshot.pid`: `SendInput` `VK_RETURN` keydown+keyup один раз (через queue injection, после вставки; можно с задержкой 30–50 мс после paste); лог `text.delivered ... auto_enter=true pressed`; при неудаче/смене фокуса — не жать, тост `text.auto_enter_failed`. Если `inserted` был отправлен пользователем через Enter (`submitted`) — Enter не жать повторно.

### 9.5. UIPI и целостность процессов

- Перед `SendInput` (paste/typing/Enter/Backspace) проверить, что foreground-процесс не выше по integrity level:
  `GetForegroundWindow()` → `GetWindowThreadProcessId` → `pid`; если `pid == GetCurrentProcessId()` — вставка в себя допустима только для тестового поля в окне настроек или считать фокус потерянным (цель — внешнее окно); `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)` → `OpenProcessToken(TOKEN_QUERY)` → `GetTokenInformation(TokenIntegrityLevel)` (буфер `TOKEN_MANDATORY_LABEL` + `GetSidSubAuthorityCount`/`GetSidSubAuthority` для RID) → сравнить RID (`Medium=0x2000`, `High=0x3000`, `System=0x4000`, `Low=0x1000`) с собственным процессом.
- Если target RID > own RID → `uipi_blocked`: `SendInput` не доставит ввод; текст оставить в буфере (для paste записать текст в буфер и не восстанавливать), ack `ok:false method:"clipboard_fallback" error:"uipi_blocked"`, уведомление «Окно запущено от администратора — нажмите Ctrl+V»; для live preview/Unicode — не печатать, HUD-режим.
- Не-elevated `WH_KEYBOARD_LL` также не получает клавиши при фокусе elevated-окна: хоткей молча не сработает; при логировании/при проверке фокуса показывать подсказку «Окно от администратора» в UI; в настройках подсказка «Запускать VoiceInput от имени администратора» (ярлык/совместимость) для частых admin-целей. Автоматически права не повышать (`runas`/UAC на каждый запуск нежелателен).
- `ChangeWindowMessageFilterEx` для клавиатурного ввода не помогает; `AllowSetForegroundWindow` не нужен, так как мы не активируем своё окно и не крадём фокус. Для clipboard под elevated-окном clipboard-операции работают, но Ctrl+V от нашего процесса блокируется UIPI.

## 10. Сон/пробуждение, питание, сеть и устройства

- Создать выделенный поток `platform_win` с message-only окном: `CreateWindowExW(0, window_class, ..., HWND_MESSAGE)` (или скрытое окно Tauri) и message loop `GetMessageW`; в wndproc обрабатывать:
  - `WM_POWERBROADCAST` (`0x0218`): `PBT_APMSUSPEND (0x0004)` → остановить захват/пометить suspend, сбросить активные промпты (как Mac: закрыть raw-поток, лог `power.sleep`); `PBT_APMRESUMEAUTOMATIC (0x0012)`/`PBT_APMRESUMESUSPEND (0x0007)` → `recover_after_wake`: сбросить runtime-состояние промптов/preview, переоткрыть захват (`capture.system_wake`), переустановить low-level hook + focus hook, принудительно переподключить WS (`WsCommand::Reconnect`, выход из backoff), лог `power.wake`;
  - `PBT_POWERSETTINGCHANGE (0x8013)` — смена питания (см. `GUID_ACDC_POWER_SOURCE`) → обновить `PowerSource`, переключить `MicWarmStrategy`;
  - `WM_CLIPBOARDUPDATE` (если используется `AddClipboardFormatListener`) — необязательно для нашего снимка; можно не использовать, sequence number достаточен.
- Регистрация: `RegisterPowerSettingNotification(hwnd, &GUID_ACDC_POWER_SOURCE, DEVICE_NOTIFY_WINDOW_HANDLE)`; при завершении `UnregisterPowerSettingNotification`. Для сна/пробуждения `WM_POWERBROADCAST` приходит окну с `RegisterPowerSettingNotification` или любому window через `RegisterSuspendResumeNotification(hwnd, DEVICE_NOTIFY_WINDOW_HANDLE)` (Win8+); использовать `RegisterSuspendResumeNotification` для `WM_POWERBROADCAST` suspend/resume и `RegisterPowerSettingNotification(GUID_ACDC_POWER_SOURCE)` для питания. Обрабатывать в том же потоке с message pump; можно использовать скрытое окно Tauri/HUD через `tao::window::Window::hwnd()` или message-only окно.
- Watchdog пробуждения: если разрыв времени `GetTickCount64` > 5 с, считать это пробуждением и выполнить `recover_after_wake` (как Mac).
- Смена сети: достаточно переподключения WS по ошибке/таймауту с backoff; опционально `NotifyIpInterfaceChange(AF_UNSPEC, callback, None, false, &mut notify)` из iphlpapi, при событии форсировать reconnect. Проверять DNS/resolve при каждом подключении (`.local` в Windows без Bonjour может не резолвиться → онбординг проверяет и предлагает IP; предпочтителен статический DHCP-резерв IP).
- Смена/отключение микрофона: `IMMNotificationClient` (§5.2); при исчезновении выбранного устройства — фолбэк на системное по умолчанию; если запись на этом потоке — `audio.end{reason:"error"}`/сервер финализирует truncated, затем новый поток при следующем триггере; UI-уведомление.
- Блокировка экрана/сессия: для MVP достаточно `GetLastInputInfo` и таймаутов; опционально `WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION)` для lock/unlock и принудительной проверки фокуса после разблокировки.

## 11. Конфигурация, UI и Tauri-команды

`%APPDATA%\VoiceInput\config.json` (расширение конфига из `04`):

```json
{
  "version": 1,
  "client_id": "<uuid v4>",
  "name": "<COMPUTERNAME>",
  "zone": "win",
  "server": {
    "ws_url": "ws://MacBook-Pro.local:8720/ws/client",
    "http_base": "http://MacBook-Pro.local:8720",
    "client_token": "REPLACE_ME",
    "connect_timeout_ms": 3000
  },
  "ui": { "launch_at_login": true, "show_notifications": true, "hud_enabled": true },
  "hotkey": {
    "enabled": true, "vk": 163, "is_modifier": true, "side": "right",
    "label": "Правый Ctrl", "mode": "both",
    "hold_threshold_ms": 200, "double_tap_ms": 350, "esc_cancels": true
  },
  "capture": {
    "device_id": null, "mic_warm_policy": "ac_only", "pre_roll_ms": 250,
    "archive_ring_ms": 330000, "archive_upload_enabled": true
  },
  "injection": {
    "method": "clipboard_paste", "live_typing": true,
    "restore_clipboard": true, "restore_delay_ms": 300,
    "unicode_char_delay_ms": 1, "cancel_on_focus_change": true
  },
  "language": { "preferred": "ru", "voice_commands_on_pc_mic": false },
  "logging": { "level": "info", "log_transcripts": false }
}
```

- VK-коды: `0xA3` правый Ctrl, `0xA2` левый Ctrl, `0xA1` правый Shift, `0xA0` левый Shift, `0xA5` правый Alt (исправление: в `04` ошибочно указан `0x5C` — это правый Win), `0x5C` правый Win, `0x5B` левый Win; обычные клавиши — их `VK_*`.
- Онбординг первого запуска: сервер URL + токен → проверка `GET /health` + WS handshake (`hello/hello_ok`) → тест микрофона (RMS-уровень) → хоткей → готово. Шаги можно пропустить кроме сервера.
- Разделы окна настроек и тексты — по `01-app-ui-tray.md` §3 (сервер/токен, этот ПК, микрофон, хоткей, вставка, архив, язык, общие, доступ к микрофону); в W6 добавить вкладки/панели «Voice Lock» и «Архив» (паритет с Mac B5/U1).
- Tauri-команды (зеркало Mac `commands.rs`): `get_ui_state`, `get_config`, `save_config`, `select_self`, `select_auto`, `set_language`, `check_server`, `list_capture_devices`, `test_microphone(device_id)`, `begin_hotkey_capture`, `get_permission_status`, `open_permission_settings(kind)` (`Microphone` → `ms-settings:privacy-microphone`), `open_logs`, `copy_diagnostics`, `quit_app`; W6: `voice_lock_state`, `enroll_begin`, `enroll_finish`, `enroll_approve`, `voice_delete/disable`, `archive_status`.
- События Rust→фронтенд: `client://state` (снимок ≤10 Гц), `client://config`, `client://mic_level` (тест микрофона 10–20 Гц), `client://hotkey_captured`, `client://toast`, `client://log`; W6: `client://enroll_progress`, `client://biometric_state`.
- Доступ к микрофону: попытка открыть WASAPI; при ошибке доступа — сообщение и кнопка открытия `ms-settings:privacy-microphone`; best-effort проверка реестра `HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone` (`Value`=`Allow`; для классических приложений подраздел `NonPackaged`); упакованный MSIX-манифест не нужен для portable/NSIS.
- Уведомления: `tauri-plugin-notification`/Windows toast опционально; минимум — tooltip и сообщения UI.

## 12. Фаза W6 — Voice Lock и Archive UI (паритет с Mac B5, после финализации контрактов)

Зависимость: канонический план Voice Lock `Biometric log/02_plan.md` (после финального прохода GLM раунда 2; учесть правки BL-1…BL-6 и др.). Вся биометрия/инференс/политика замка — на сервере; Windows-клиент — UI/аудио/локальная папка-бэкап; локального инференса нет. Шаблон Windows — `(owner, win_mic, client_id)`; привязка на микрофоне ПК; переноса ключа нет.

- **Voice Lock pane**: статус замка/режим (`biometric.lock`), кнопки «Привязать голос на этом ПК» (телепромптер), «Проверить голос» (`biometric.test.begin{purpose:"check"}`), «Отключить замок на этом ПК» (trusted client, без фразы), «Удалить голос с этого ПК» (удаляет шаблон `win_mic` + локальную папку; Mac/шайба не затрагиваются); локальная папка-бэкап `%APPDATA%\VoiceInput\biometric\voiceprint.json` (явное восстановление позже по контракту; в v1 — backup-only, если финал не решит иначе).
- **Телепромптер (T6/T7/T9/T10)**: TS-компонент/reducer на тех же серверных progress-фикстурах (`enroll.text`, `enroll.progress`): состояния слов unread→current→read, подсветка, переход предложений, прогресс, уровень микрофона, «Готово» по правилам канонического контракта; без локального alignment/ASR. Rust-оркестрация:
  - `enroll.begin` с `session_id` (итоговое имя может быть `enroll_id` по финальной правке IM-21), `source:"win_mic"`, `device_id=client_id`, `replace` (вычисляет хаб; клиент передаёт по контракту); сервер валидирует `source/device_id` по `SourceKey` соединения (BL-5);
  - приостановка commands-потока на время привязки по финальному контракту T4/T7 (вариант BL-2: `capture.stop{commands_disabled}` → `audio.end` → свежий `audio.begin{activation:"enrollment", pre_roll_ms:0}`; либо SIM-9 внутри потока — выбрать по финалу): клиент обязан поддерживать одну WASAPI-сессию захвата (не открывать второй поток поверх);

    `Idle → EnrollStarting → CaptureSwitching → Enrolling → AwaitingApproval? → Finishing → Done|Error|Aborted`
    с обработкой `enroll.done`, `enroll.progress`, `enroll.approved`, таймаутов и возвратом commands-потока после завершения (повторный `capture.start`/reconcile);
  - `enroll.finish` по кнопке «Готово» после минимума речи/по правилам финального плана; мягкие статусы показывать в телепромптере и продолжать сессию; после `enroll.done{status:"ok"}` хаб активирует замок сразу enforcing;
  - замена существующего шаблона `win_mic`: approval-flow `enroll.approve_required` (60 с) → диалог в Mac/Windows панели (trusted client) `enroll.approve{approve:true|false}`; путь отказа `enroll.done{status:"aborted", reason:"rejected"}`; таймаут → `aborted{approve_timeout}`;
  - текст/фразы подтверждения для отключения/удаления/теста — с сервера; `disable_lock` и `unbind` на Windows-клиенте (trusted client) выполняются кнопками без голосовой фразы, голосовая фраза нужна только для операций на экране шайбы; if в контракте появится фраза и для Windows — поддержать тот же teleprompter.
- **HUD/состояния**: `biometric.state` (owner/foreign/silent/disabled) → индикатор в трее/HUD (green/red/neutral, без постоянных бейджей); `biometric.result` (verified/partial/none/insufficient/error) → итог и маркер в UI; обработка `mic_changed`/смены устройства захвата (шаблон привязан к `win_mic`/client_id; при смене физического микрофона — fail-open + заметка «Привяжите голос заново», как I9 Mac; уточнить в финале); при `disabled`/`not_enrolled` события биометрии могут не слаться (см. финальную матрицу §7.6).
- **Archive pane**: статус режима (`mac_local`/`puck_card`), доступность карты/шайбы, диалог включения при `supported false→true`, предупреждение fallback, кнопка очистки — по финальным контрактам (`/api/v1/archive/storage/enable`, `POST /api/v1/archive/clear`, `/api/v1/status`); для Windows-клиента без собственной шайбы отображать статус/управлять через хаб как trusted client (уточнить в финале; в v1 достаточно статуса и загрузки архива). Локальный архивный upload исходного качества остаётся как в §6.
- Команды/голосовые фразы на микрофоне ПК: галочка `voice_commands_on_win_mic` (в конфиге `language.voice_commands_on_pc_mic` — читать контракт `preferences.voice_commands`), поведение как у Mac: при включённой галочке сервер шлёт `capture.start`; при выключенной — только хоткей.

## 13. Этапы реализации (порядок и DoD)

- **W0 — Каркас (0.5–1 день)**: проект Tauri 2, конфиг/логи, single-instance, autostart, tray, скрытое окно настроек, онбординг-заглушка. DoD: иконка в трее, левый клик → `select_self` (лог/тост), окно скрывается по закрытию, автозапуск создаёт ключ Run.
- **W1 — WS/состояние/активность (1 день)**: `ws.rs` (connect/hello/hello_ok/backoff/close 4413/preferences), обработка всех серверных сообщений, `activity.rs` + `GetLastInputInfo`, mock WS-сервер, тесты. DoD: клиент виден в `/status`, `idle_ms` растёт/сбрасывается, язык откатывается на `allowed_languages`, reconnect ≤10 с.
- **W2 — WASAPI-захват (1.5–2.5 дня)**: прямой WASAPI (COM), событие/поток/форматы, даунмикс/ресемпл/кадры/pre-roll, warm/cold стратегия, тест микрофона/уровень, доступ к микрофону, `IMMNotificationClient`. DoD: валидный поток 16 кГц моно на сервер, тест микрофона, фолбэк устройства, нет блокировки аудио-потока.
- **W3 — Хоткей, фокус, live preview, вставка, Enter (1.5–2.5 дня)**: `WH_KEYBOARD_LL` + `HotkeyMachine`, `SetWinEventHook`/FocusSnapshot, clipboard snapshot/restore, SendInput Ctrl+V/Unicode/Backspace, UIPI, `LivePreviewState`/`live_preview_delta`, `submitted`-детект Enter, `auto_enter`, dedup/ack. DoD: паритет live-печати/финала/отмены/focus-loss на Блокноте, браузере, VS Code, Windows Terminal, Telegram/Word; UIPI-фолбэк; тесты машины хоткея и дельты.
- **W4 — Архивный upload (0.5–1 день)**: ArchiveRing, срез, FLAC, HTTP PUT/retry/кэш; проверка `archive_source=client_upload` на сервере. DoD: FLAC native-rate загружен, сервер видит sample_rate/channels устройства.
- **W5 — UI/онбординг/полировка (1–2 дня)**: полное окно настроек, тесты микрофона/вставки, иконки трея, тосты, диагностика/логи, installer NSIS/portable + WebView2 bootstrapper. DoD: все чекбоксы приёмки §14 закрыты, приложение ставится/автозапускается.
- **W6 — Voice Lock/Archive UI (после финала Voice Lock и B5 Mac; ~1–2 дня после стабилизации протокола)**: телепромптер-reducer на фикстурах, enrollment orchestration, Voice Lock pane, HUD, delete/disable, archive pane, тесты parity T9 (TS reducer на тех же JSONL). DoD: enrollment на `win_mic`, замок enforcing сразу, owner/foreign HUD, удаление только `win_mic`; контрактные тесты на фикстурах.
- **W7 — Надёжность/приёмка (0.5–1 день)**: сон/пробуждение, смена сети/устройств, 2 ч soak, замеры CPU/RSS, регресс всех тестов, ручной чек-лист §14, документация/скриншоты.

Оценка суммарно ~8–12 рабочих дней без W6; W6 — после сервера/Mac и финала Voice Lock.

## 14. Тесты и критерии приёмки

### 14.1. Автотесты (`cargo test`)

- Конфиг: дефолты, валидация, битый JSON → `.bak`, атомарная запись, миграция.
- Протокол: сериализация/десериализация `voiceinput-protocol`, `hello/preferences/target/recording/text/preview/button/audio.*`, unknown fields; `allowed_languages` fallback.
- Ресемплер/аудио: 44.1/48→16 кГц синусы (частоты сохранены, антиалиасинг >8 кГц подавлен, без клиппинга), даунмикс моно/стерео/>2, сборка кадров 320/заголовки/first_sample/флаги FIRST/PRE_ROLL/DISCONTINUITY/LAST, pre-roll ring, flush.
- WASAPI: парсер `WAVEFORMATEX/WAVEFORMATEXTENSIBLE` (float32/PCM16/PCM24/PCM32), конвертация в f32/i16, состояния `SILENT/DATA_DISCONTINUITY`, stop/reset, ошибки устройства (часть через mock-обёртку; интеграционные — на реальном устройстве).
- ArchiveRing: вытеснение/срез по карте 16k↔native/границы/задержка ресемплера; FLAC-заголовок/SHA/классы HTTP/retry/кэш.
- HotkeyMachine: таблица последовательностей hold/tap/both, автоповтор, комбинация (Ctrl+C), Esc, press_id, пороги 200/350 мс — портировать тесты Mac.
- Focus/preview/injection: `live_preview_delta` (рост/правка суффикса/полная замена/пустой/сурогаты), `LivePreviewState` submitted, дедуп 64 prompt_id, clipboard sequence-модель (восстановление при неизменном seq, отказ при изменении, частичный снимок), integrity-сравнение RID, Unicode разбиение на code units/суррогаты/CRLF.
- Mock WS/HTTP сервер: hello→hello_ok, capture.start→audio.begin/кадры→capture.stop→audio.end, preview→live-печать→финал заменяет→ack, failed/cancelled очищает, finalized→FLAC upload, reconnect/close 4413.
- W6: TS reducer телепромптера на progress JSONL (нормальный/быстрый/медленный темп, пропуски/повторы, ошибки ASR, ручной финиш, approve/deny, timeout) — identical states с Mac-фикстурами; Rust enrollment state machine.

### 14.2. Ручные проверки на реальном Windows ПК

- [ ] Запуск без окна, иконка в трее; окно настроек из меню; закрытие скрывает в трей; «Выходить» завершает; автозапуск при входе.
- [ ] Левый клик трея → `/api/v1/status` pinned на Windows-клиент, окно не открывается/меню не появляется (`show_menu_on_left_click(false)`); «Авто» возвращает авто; tooltip/меню отражают статус.
- [ ] Подключение по LAN (IP MacBook предпочтителен; `.local` при работающем mDNS): hello_ok, клиент онлайн, `idle_ms` растёт в тишине и сбрасывается при вводе; язык откатывается по `allowed_languages`.
- [ ] `capture.start (commands)` при галочке → поток 16 кГц моно с микрофона ПК; `capture.stop` → `audio.end`, микрофон закрыт; при выключенной галочке `capture.start` не приходит/не запускает.
- [ ] Хоткей правый Ctrl: hold/двойной тап/Esc; не ломает другие приложения (события не съедаются); свежий hotkey-поток и override `button tap/down/up` в commands-потоке.
- [ ] Live-печать: preview появляется в поле во время диктовки, финал заменяет без дублей/повторов, failed/cancelled очищает; Enter во время preview отправляет один раз, финал не дублируется; при смене фокуса промпт отменяется, в чужое окно ничего не печатается, тост.
- [ ] Вставка в Блокнот, Chrome/Edge, VS Code, Windows Terminal, Telegram, Word; буфер восстанавливается (прежний текст возвращается); «не восстанавливать» оставляет текст; UIPI: elevated PowerShell → `ok=false uipi_blocked`, текст в буфере; клиент от админа → вставка проходит.
- [ ] `auto_enter`: фраза «конец промпта и ввод» → после вставки один Enter; при смене фокуса/ошибке — без Enter и тост.
- [ ] Доступ к микрофону выключен → понятная ошибка + кнопка `ms-settings:privacy-microphone`; после включения захват работает.
- [ ] Архив: промпт с источником `win_mic` → FLAC native rate/channels загружен; `/api/v1/prompts/{id}` показывает `archive_source=client_upload`; при выключенной загрузке остаётся серверный fallback.
- [ ] Сон/пробуждение ПК, смена сети, перезапуск сервера: переподключение ≤10 с, микрофон/хук восстановлены, статус корректен; смена устройства микрофона — фолбэк/уведомление.
- [ ] Ресурсы: простой CPU <1%, RSS <150 МиБ (+ архивное кольцо до ~70 МиБ на stereo 48k); 2 ч soak с повторными промптами без утечек и `DISCONTINUITY` под нагрузкой.
- [ ] W6: enrollment на `win_mic` через телепромптер (подсветка/переходы/«Готово»), замок enforcing сразу; owner зелёный/чужой красный/нейтральный HUD; «Проверить голос»; удаление голоса этого ПК не трогает Mac/шайбу; approval-flow замены; архив-панель показывает режим/статус.

## 15. Риски и меры

- Прямой WASAPI COM сложнее cpal: изолировать в `capture.rs`/`CaptureBackend`, покрыть парсер форматов тестами; при проблемах — заменить реализацию на cpal без изменения `StreamCapture`.
- Низкоуровневый hook: callback должен быть быстрым (только `KBDLLHOOKSTRUCT` → канал), иначе Windows снимает hook по `LowLevelHooksTimeout`; после сна/разблокировки переустанавливать; не-elevated hook не видит elevated-окна (UIPI) — подсказка в UI.
- Буфер обмена: отложенный рендеринг/GDI/большие форматы — частичный снимок, не затирать буфер при неудаче; тестить на реальных приложениях.
- UIPI: elevated target требует elevated клиента; MVP — текст в буфере + уведомление; задокументировать запуск от админа как опцию.
- WebView2: portable exe на чистой Windows 10 без WebView2 не стартует — проверка при первом запуске/NSIS bootstrapper.
- `.local` mDNS в Windows без Bonjour не гарантирован — предпочтителен IP со статическим DHCP-резервом; онбординг проверяет оба варианта.
- WASAPI shared mode формат может быть неожиданным (24-бит/многоканал/частота) — логировать формат, покрыть парсер; при неподдерживаемом формате — ошибка `mic_unavailable` с понятным сообщением.
- Гонки focus/preview/финал: вся вставка и preview в одной последовательной blocking-очереди + `inject_lock`; фокус проверяется до каждого действия; финал никогда не теряется.
- Секреты: токен не логировать/не печатать в диагностике и сообщениях об ошибках; конфиг и кэш — права пользователя.

## 16. Связь с существующими планами и что не делать

- `01-app-ui-tray.md` — UI/трей/онбординг (этот план уточняет системные API); `02-wasapi-capture.md` — формат/ресемпл/архив (в 05 уточнено: прямой WASAPI COM вместо cpal); `03-activity-hotkeys-injection.md` — активность/хоткей/вставка; `04-contracts-tests.md` — конфиг/команды/тесты/этапы (в 05 добавлены паритетные детали Mac и фаза W6 Voice Lock).
- Не менять серверный протокол без необходимости (использовать существующие сообщения `protocol/`; новые поля/сообщения Voice Lock — по финальному контракту `Biometric log`).
- Не делать локальный инференс биометрии/ASR, не работать с шайбой напрямую, не добавлять перенос ключа, не трогать код сервера/шайбы в рамках Windows-этапа; архивы и голосовые шаблоны других устройств не удалять.
