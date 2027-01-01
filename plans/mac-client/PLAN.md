# macOS-клиент VoiceInput — план

> **Редакция 2027-01-01 (Voice Lock + AMOLED-1.75C):** вся биометрия/инференс/политика замка и архива — на сервере-хабе (Mac-клиент: UI/управление, телепромптер привязки, HUD, локальная папка `voiceprint.json`; локального инференса в v1 нет). Клиент — первый после сервера (B5: Voice Lock + Archive UI с переиспользуемым телепромптером; затем U1 редизайн настроек в стиле System Settings, `Biometric log/03`), Gate G-Mac проверяет замок end-to-end на микрофоне Mac до шайбы. per-device ключи (перенос Mac→шайба удалён), замок сразу enforcing (advisory — опциональная диагностика), приоритет кнопки на USB, архив dual-storage (`mac_local` по умолчанию / `puck_card` для LCD с готовой картой и включением; AMOLED — всегда Mac). Подробности — `Biometric log/{README,02_plan,04}.md`, аудит — `05_audit_2027-01-01.md`.

Отдельная программа `VoiceInput.app` для MacBook (этот же MacBook M1 Pro, где работает сервер). Не входит в серверный бинарник и не зависит от его внутренностей — общается по протоколу (`protocol/*`) через WS/HTTP на `127.0.0.1:8720` (или иной `server_url`).

## 1. Роль клиента

1. **UI/переключатель**: иконка в Dock (обязательно по требованию пользователя) + пункт в menu bar; клик по Dock-иконке (Reopen) или пункт меню «Использовать этот компьютер» шлёт серверу `select_target {mode:"self"}` (ручной pin), пункт «Авто» — `{mode:"auto"}`. Клик по Dock показывает/поднимает окно настроек, приложение остаётся активным (прежнее приложение не реактивируется; 01 §2, исправлено 2027-01-01, коммит `9036c3d`). Отображает текущую цель/источник/состояние/язык; вкладки Voice Lock и Archive storage по плану Voice Lock (B5).
2. **Захват встроенного микрофона MacBook**: по команде сервера (`capture.start`, режим непрерывных команд) или по локальному хоткею (`audio.begin activation:"hotkey"`), с локальным pre-roll буфером; моно 48 кГц → 16 кГц (band-limited ресемпл) → PCM16LE кадры 20 мс с заголовком; параллельно сохраняет исходное качество (48 кГц mono) для загрузки архива.
3. **Активность ввода**: каждые 1 с шлёт `activity {idle_ms, last_input}`; содержимое клавиш не передаётся.
4. **Вставка текста**: получает `text {prompt_id, text, …}` → вставляет в активное приложение (по умолчанию: сохранить буфер обмена → положить текст → Cmd+V → восстановить буфер; альтернатива — Unicode-печать через CGEvent) → шлёт `text.ack`.
5. **Локальный хоткей**: правый Option (hold, double-tap toggle или both; настраивается) — PTT; Esc отменяет запись. В активном commands-потоке хоткей шлёт `button {action:"tap"|"down"|"up"}` (override); без активного потока — открывает свежий поток `audio.begin activation:"hotkey"`; цель такой записи — этот клиент (one-shot).
6. **Загрузка архива исходного качества**: после `recording.finalized` (если клиент был источником `mac_mic` для промпта) вырезает из локального буфера исходного качества фрагмент по `record_start_sample..record_end_sample`, кодирует во FLAC lossless и отправляет `PUT /api/v1/prompts/{id}/archive-audio`.
7. **Настройки/разрешения**: окно настроек (сервер URL/token, имя, хоткей, способ вставки, язык, вкл. голосовых команд на встроенном микрофоне (как `preferences.voice_commands`, применяется сразу через `preferences.set`), автозапуск, выбор микрофона, `mic_warm_policy=ac_only`); экран проверки разрешений Microphone/Accessibility/Input Monitoring с кнопками открытия системных настроек.

Не делает: ASR, выбор цели (решает сервер), архивную БД, работу с шайбой напрямую. В дороге (шайбы нет) этот клиент — единственный источник звука и цель по умолчанию для локального сервера.

## 2. Стек и структура

- **Tauri 2** (Rust backend + маленький TypeScript/React или vanilla TS фронтенд для окна настроек и status HUD; минимум зависимостей). Причина: проверенный путь в `dictt` (macOS+Windows, tray, хоткеи, вставка, live typing); один стек с Windows-клиентом; Rust-бэкенд даёт прямой доступ к CoreAudio/CoreGraphics/AppKit через крейты/FFI.
- Крейты Rust: `tokio`, `tokio-tungstenite` (или `axum`-совместимый WS-клиент; проще `tokio-tungstenite`), `serde_json`, `voiceinput-protocol` (локальный крейт), `cpal` (захват CoreAudio), `rubato` (ресемпл), `flacenc` (архивный FLAC), `uuid`, `tracing`, `anyhow/thiserror`, `parking_lot` (по желанию), платформенные FFI через `objc2`/`objc2-app-kit`/`objc2-foundation` + `core-graphics`/`core-foundation` (или тонкие extern "C" обёртки; проверить доступность крейтов под Rust edition 2024/Tauri 2).
- Tauri плагины: `tauri-plugin-autostart`/`tauri-plugin-single-instance`/`tauri-plugin-notification` (опционально), `tauri-plugin-dialog` (опционально). Меню/трей — встроенный Tauri tray.
- Название/ID: `VoiceInput.app`, bundle id `com.alex.voiceinput.mac`; Info.plist: `NSMicrophoneUsageDescription`, `LSUIElement=false` (Dock-иконка видима; можно скрыть настройкой), `LSMinimumSystemVersion` (macOS 13+ — проверить поддержку M1 Pro, macOS пользователя).
- Структура (создаётся при реализации):

```
mac-client/
├── PLAN.md, 01..04 (этот план)
├── package.json, vite.config.ts, index.html, src/            # UI настроек/статуса (TS)
├── src-tauri/
│   ├── Cargo.toml, tauri.conf.json, build.rs
│   ├── Info.plist (или merge), capabilities/default.json
│   ├── icons/
│   └── src/
│       ├── main.rs               # Tauri builder, RunEvent::Reopen, tray menu, commands
│       ├── config.rs             # ClientConfig (JSON, 0600), пути, defaults
│       ├── ws.rs                 # WS клиент: connect/hello/backoff/send/recv, очередь
│       ├── state.rs              # ClientState (target, source, state, language, prompt...)
│       ├── capture.rs            # AudioCapture via cpal + ring pre-roll + ресемпл + кадры
│       ├── archive.rs            # локальный буфер 48 кГц, срез по сэмплам, FLAC, upload HTTP
│       ├── activity.rs           # CGEventSourceSecondsSinceLastEventType, heartbeat
│       ├── hotkey.rs             # CGEventTap listen-only, hold/tap логика, Esc
│       ├── injection.rs          # NSPasteboard+Cmd+V / CGEvent Unicode typing, AX проверки
│       ├── permissions.rs        # микрофон/accessibility/input monitoring статусы/запросы
│       ├── platform_mac.rs       # обёртки CoreGraphics/Carbon/AppKit
│       └── commands.rs           # #[tauri::command] для UI
└── tests/ (юнит-тесты внутри крейта + фикстуры)
```

## 3. Основные потоки данных

```
Сервер (WS 127.0.0.1:8720/ws/client)
   │  hello_ok/target/state/language/capture.start/capture.stop/recording.*/text/preview
   ▼
ws.rs ──► ClientState ──► Tray/Dock UI + события в окно настроек
   │
   ├─ capture.start (commands) ──► capture.rs (mic 48k mono → 16k PCM кадры) ──► WS binary frames
   │         │ full-rate temp buffer ──► archive.rs (по record range → FLAC → HTTP PUT)
   │
    ├─ hotkey press ──► button tap/down/up (если commands поток) ИЛИ audio.begin(hotkey)+frames
   │
   ├─ text ──► injection.rs ──► text.ack
   └─ activity каждые 1 с ──► WS activity
```

## 4. Файлы плана

- `01-app-ui-dock-tray.md` — приложение, Dock/menu bar, окно настроек, состояния, автозапуск, права.
- `02-audio-capture.md` — захват встроенного микрофона, ресемпл, pre-roll, кадры, архивный буфер/upload.
- `03-activity-hotkeys-injection.md` — активность ввода, горячие клавиши, вставка текста, разрешения TCC.
- `04-contracts-tests.md` — Rust-контракты, Tauri команды/события, конфиг, тесты и критерии приёмки.
