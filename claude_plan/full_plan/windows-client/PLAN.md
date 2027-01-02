# Windows-клиент VoiceInput — план

Отдельная программа `VoiceInput.exe` для Windows 10/11 ПК. Общается с сервером на MacBook по протоколу (`protocol/*`) через WS `/ws/client` и HTTP API по домашней LAN (например, `ws://MacBook-Pro.local:8720/ws/client` или `ws://<LAN-IP>:8720/ws/client`). Сервер на MacBook всегда включён дома (LaunchAgent), поэтому Windows-клиент — тонкий участник: захват микрофона ПК, выбор цели, активность, вставка текста, загрузка архива исходного качества. Распознавание и архивная БД — на сервере.

> **Редакция 2027-01-01:** подробный план реализации с паритетом реализованного Mac-клиента, перечнем системных методов Win32/WASAPI и фазой W6 Voice Lock/Archive UI — `05-detailed-implementation-plan.md`. Выбор захвата уточнён: прямой WASAPI COM (`windows` crate), не cpal; контракты форматов/ресемплера те же.

## 1. Роль клиента

1. **UI/переключатель в трее**: иконка в системном трее; клик левой кнопкой — `select_target {mode:"self"}` (ручной pin на этот ПК; в Tauri 2 обязательно `show_menu_on_left_click(false)`, двойной клик не назначается — 01 §2); контекстное меню: статус (цель/источник/состояние), «Использовать этот компьютер», «Авто (по активности)», язык — в MVP всегда `en` (переключатель языка — опционально позже), «Голосовые команды на микрофоне ПК» (вкл/выкл), «Настройки…», «Выйти». Отображает текущую цель/источник/состояние/язык.
2. **Захват микрофона ПК (WASAPI)**: по `capture.start` (режим непрерывных команд, если включено) или по локальному хоткею; нативный формат → моно для ASR (даунмикс + ресемпл 16 кГц) → PCM16LE кадры 20 мс по WS с заголовком протокола; параллельно кольцо исходного качества (частота устройства, оригинальные каналы) для архива.
3. **Активность ввода**: раз в 1 с `activity {idle_ms, last_input}` через `GetLastInputInfo`; содержимое нажатий не передаётся.
4. **Хоткей PTT**: по умолчанию правый Ctrl (hold / двойной тап toggle, настраивается), Esc отменяет запись; в активном commands-потоке хоткей шлёт `button {action:"tap"|"down"|"up"}`, без потока — свежий `audio.begin activation:"hotkey"` + кадры; цель такой записи — этот ПК (one-shot).
5. **Вставка текста**: получает `text` → вставляет в активное окно (по умолчанию: сохранить буфер обмена → положить текст → отправить Ctrl+V через SendInput → восстановить буфер; альтернатива — Unicode-печать через `SendInput` с `KEYEVENTF_UNICODE`) → `text.ack`. **Live-печать паритетна macOS-клиенту (решение W-02)**: `preview` печатается в фокусное поле по мере диктовки Unicode-печатью (допечатывание суффикса/замена бэкспейсами), финальный `text` заменяет preview без дублей, `failed`/`cancelled` очищает черновик. Повторной доставки текста нет (D20); клиентский resume аудио-потока после обрыва WS — вне MVP (сервер поддерживает resume для шайбы, клиент после реконнекта начинает новый поток).
6. **Архив исходного качества**: после `recording.finalized` (если этот ПК был источником `win_mic`) вырезает срез из локального кольца по `record_start_sample/record_end_sample`, кодирует FLAC lossless, отправляет `PUT /api/v1/prompts/{id}/archive-audio` с client-токеном.
7. **Настройки/онбординг**: server URL + client token (пользователь копирует токен с Mac), имя клиента, зона (`win` по умолчанию), микрофон, хоткей, метод вставки, язык, автозапуск, галочка голосовых команд; проверка подключения и тест микрофона/вставки.

Не делает: ASR, выбор цели/источника (сервер), работу с шайбой напрямую (шайба шлёт на сервер по Wi-Fi), БД архива.

## 2. Стек и структура

- **Tauri 2** (Rust backend + TS UI) — тот же стек, что у macOS-клиента, но отдельный проект/приложение в папке `windows-client/`. Причина: единые подходы (tray, хоткеи, вставка, протокол-крейт), проверено в `dictt` (Windows часть).
- Rust-крейты: `tokio`, `tokio-tungstenite`, `serde_json`, `voiceinput-protocol`, `rubato` (ресемпл), `flacenc` (архив FLAC), `uuid`, `tracing`, `reqwest`, `windows` crate (WASAPI COM напрямую, SendInput, GetLastInputInfo, clipboard, foreground/tokens, hooks, питание; cpal допустим как альтернатива через `CaptureBackend`); `enigo`/`arboard` допустимы как альтернатива для ввода/буфера, но прямой `windows` crate даёт контроль для clipboard restore/UIPI.
- Плагины Tauri: single-instance, autostart, notification (опционально), dialog (опционально).
- Название/ID: `VoiceInput.exe`, bundle id `com.alex.voiceinput.windows`; установка: portable exe или NSIS/MSI installer (Tauri bundle) в `%LOCALAPPDATA%\Programs\VoiceInput\` (позже; MVP — portable + автозапуск).
- Структура:

```
windows-client/
├── PLAN.md, 01..04
├── package.json, vite.config.ts, index.html, src/            # TS UI настроек/статуса
├── src-tauri/
│   ├── Cargo.toml, tauri.conf.json, build.rs, icons/
│   └── src/
│       ├── main.rs               # Tauri builder, tray menu, commands, single-instance
│       ├── config.rs             # ClientConfig JSON в %APPDATA%\VoiceInput\config.json (0600-аналог)
│       ├── ws.rs                 # WS клиент, hello/backoff/send/recv
│       ├── state.rs              # ClientState / UI state
│       ├── capture.rs            # cpal WASAPI capture + ring pre-roll + ресемпл + кадры
│       ├── archive.rs            # ArchiveRing исходного качества, срез, FLAC, HTTP upload
│       ├── activity.rs           # GetLastInputInfo → idle_ms, heartbeat
│       ├── hotkey.rs             # WH_KEYBOARD_LL (правый Ctrl) hold/tap, Esc; захват хоткея
│       ├── injection.rs          # clipboard save + SendInput Ctrl+V / Unicode typing, UIPI
│       ├── permissions.rs        # статус доступа к микрофону (Windows Privacy), ссылки настроек
│       ├── platform_win.rs       # обёртки Win32 API
│       └── commands.rs           # #[tauri::command] для UI
└── tests/
```

## 3. Основные потоки

```
Сервер (MacBook: ws://<mac>:8720/ws/client)
  │ hello_ok / target / state / language / capture.start / capture.stop / recording.started / recording.finalized / text / preview
  ▼
ws.rs ──► ClientState ──► tray UI + окно настроек
  ├─ capture.start (commands) ──► capture.rs (WASAPI mic → 16k mono кадры) ──► WS binary
  │        └─ исходное качество ──► archive.rs (срез по finalized → FLAC → HTTP PUT)
  ├─ hotkey ──► button tap/down/up (в commands-потоке) ИЛИ audio.begin(hotkey)+frames (свежий поток)
  ├─ preview ──► injection.rs (live-печать черновика Unicode) ──► финал text заменяет preview
  ├─ text ──► injection.rs ──► text.ack
  └─ activity (GetLastInputInfo) каждые 1 с ──► WS activity
```

## 4. Сетевая специфика Windows и провижининг

- Клиент делает только исходящие соединения к серверу (WS/HTTP), входящих портов не открывает → брандмауэр Windows не мешает (исходящие разрешены по умолчанию). Исключение — если пользователь настроит прокси/антивирус; документировать.
- Адрес сервера: поддерживаются и IP, и имя `.local`; **предпочтительно IP MacBook со статическим DHCP-резервом на роутере** (mDNS/`.local` в Windows 10/11 без Bonjour не гарантирован — онбординг проверяет резолв и предлагает ввести IP при неудаче). В конфиге по умолчанию `ws://MacBook-Pro.local:8720/ws/client`, поля `server.ws_url` + `server.http_base` редактируемые; кнопка «Проверить подключение».
- Токен: пользователь копирует `client_token` с MacBook из `~/Library/Application Support/VoiceInputServer/config.toml` (0600; значение `client_token`) и вставляет в настройки Windows-клиента (или файл конфига). CLI `voice-input-server tokens` умеет только `generate`/`check` (существующие токены не печатает — `tokens show` не существует). Токен хранится в конфиге с правами текущего пользователя (NTFS ACL пользователя; не логировать). Позже — pairing-код/QR (вне MVP).
- Часовые пояса: протокол в UTC ms; клиент отображает локальное время.
- Доменная сеть/VPN: если MacBook в другой сети (поездка), Windows-клиент не найдёт сервер — статус «Сервер недоступен», переподключение с backoff; дома при возвращении MacBook снова доступен.

## 5. Файлы плана

- `01-app-ui-tray.md` — приложение, трей-иконка, меню, окно настроек, автозапуск, статусы, провижининг.
- `02-wasapi-capture.md` — захват микрофона WASAPI через cpal, форматы/даунмикс/ресемпл/кадры, pre-roll, архивный буфер/upload.
- `03-activity-hotkeys-injection.md` — `GetLastInputInfo`, хоткей WH_KEYBOARD_LL/RegisterHotKey, вставка SendInput/буфер, UIPI, права микрофона.
- `04-contracts-tests.md` — Rust/Tauri контракты, конфиг, тесты, критерии приёмки, этапы.
- `05-detailed-implementation-plan.md` — подробный план реализации: паритет с Mac, системные методы Win32/WASAPI, фокус/live-preview/вставка/UIPI, сон/пробуждение, фаза W6 Voice Lock/Archive UI, тесты и приёмка.

## Решения владельца 2027-01-02 (Windows)

- **WIN-01 вариант (a)**: в режиме удержания правого Ctrl черновики показываются в HUD, печать в поле — только после отпускания клавиши; живая печать остаётся для тапа/переключения.
- **WIN-02**: перенести алгоритм Mac (`mark_submitted`, `effective_preview_text`, `take_for_final`, `sent_boundary_byte_index`) и его тесты в Windows-клиент; после Enter во время превью продолжение печатается/вставляется в финале, не теряется.
- **Q-25**: при смене окна диктовку довести до конца без вставки; текст в буфер обмена + уведомление; одно правило Mac/Windows.
- **Q-26**: дельта-хвост на обеих ОС: финальная правка меняет только отличающийся хвост черновика (число Backspace = длине изменённого хвоста); буфер/paste только для промптов без черновика; ack `unicode_typing`.
- **Q-27**: Windows-клиент делается последним, но сразу со всеми фичами, включая Voice Lock/W6 (протоколы, сервер, Mac и шайба к старту готовы); отметку post-v1 не ставим.
- **Q-02/WIN-08/09**: кнопка `down/up{gesture}`, `press_id`/`hold_ms` обязательны для `up`, `via_hold` в контракте действий.
- **WIN-03..14/19/23/25/30/42/59/60**: `text.ack.method:"preview_submitted"` допустим; две очереди control/audio (control never dropped); свой magic `dwExtraInfo` для игнорирования только собственных инъекций; `GetAsyncKeyState` + WTS session lock для hold; focus snapshot по `GetAncestor(GA_ROOT)`+owner chain; HUD `WS_EX_NOACTIVATE`/click-through; буфер исключает историю/облако (ExcludeClipboardContentFromMonitorProcessing/CanIncludeInClipboardHistory=0/CanUploadToCloudClipboard=0), один DIB-формат и лимит ~64 MiB; recover только на RESUMEAUTOMATIC; 32-bit tick wrap; один monotonic clock.
- **W0–W7**: скелет/трей/настройки на английском, `client_id` в `%LOCALAPPDATA%` (не roaming), DPAPI для токена, WebView2 проверка до окна, автозапуск; WS/состояние/активность с контрактами W0; WASAPI COM event-driven shared, таблица HRESULT→CaptureError, смена/потеря устройства, Bluetooth cold, MMCSS, `pre_roll_ms=250` для commands `audio.begin`; архив нативный до 2 каналов/96 кГц с кольцом и заголовками `X-Audio-Sha256`/`X-Client-Id`, retry кэша; UI/настройки; Voice Lock W6 полностью (teleprompter reducer на общих фикстурах, гибридный enrollment, HUD-состояния, удаление/отключение `win_mic`, archive UI, пороги per-source); приёмка на двух ПК/RDP/Win+L/UAC/Bluetooth/Smart App Control.
