# Клиент Windows (VoiceInput.exe)

План: `plans/windows-client/PLAN.md`, `plans/windows-client/01-app-ui-tray.md`, `plans/windows-client/02-wasapi-capture.md`, `plans/windows-client/03-activity-hotkeys-injection.md`, `plans/windows-client/04-contracts-tests.md`, **подробный план реализации — `plans/windows-client/05-detailed-implementation-plan.md`** (паритет с реализованным Mac, системные методы Win32/WASAPI, фокус/live-preview/вставка/UIPI, сон/пробуждение, Voice Lock/Archive UI W6).

## Назначение

- Отдельная программа для Windows 10/11 ПК: `VoiceInput.exe`, Tauri 2 (Rust+TS).
- Трей-иконка, выбор цели (MacBook/Windows/Авто), автозапуск, окно настроек, состояния диктовки, загрузка архива.
- Захват микрофона Windows делает клиент (D4).

## Захват аудио

- WASAPI shared mode напрямую через COM (`windows` crate: `IMMDeviceEnumerator`/`IAudioClient`/`IAudioCaptureClient`, event-driven; cpal — допустимая альтернатива), ресемпл `rubato` для TinyASR до 16 кГц; архивный захват исходного качества после завершения промпта (fallback — 16 кГц поток). Детали — `05` §5.

## Активность, хоткеи, вставка

- Активность ввода: `GetLastInputInfo` → клиент шлёт только `idle_ms` (без содержимого нажатий).
- Локальный PTT-хоткей: по умолчанию правый Ctrl на Windows (настраивается); Esc отменяет запись.
- Вставка текста: `SendInput`/буфер обмена; приложение с повышенными правами (UIPI) требует клиент с теми же правами — при неудаче оставить текст в буфере и уведомить.
- Ручной выбор цели (трей) ставит pin и перекрывает авто; снятие pin — явным действием (`select_target auto` / пункт «Авто»).

## Контракты и тесты

- Live-печать паритетна macOS (решение W-02): `preview` печатается Unicode-печатью в фокусное поле (суффикс/замена бэкспейсами), финальный `text` заменяет черновик без дублей, failed/cancelled очищает; при смене фокуса — HUD. Close 4413 `server_shutdown`: обработать `recording.finalized` (`error.code=server_shutdown`) перед переподключением с backoff. Язык сверяется с `hello_ok.allowed_languages` (откат на первый разрешённый, в MVP `en`). Токен копируется вручную из `~/Library/Application Support/VoiceInputServer/config.toml` (`client_token`); CLI `voice-input-server tokens` умеет только `generate`/`check` (существующие токены не печатает). IP MacBook предпочтителен (статический DHCP-резерв); `.local` — опция при работающем mDNS. Клиентский resume аудио-потока вне MVP. Интеграция с шайбой (сектор `win`) — P5b шайбы после W0–W3; шайба P0–P4 от Windows не зависит.
- Контракты Rust, события, тесты, приёмка — `plans/windows-client/04-contracts-tests.md`; проверка в LAN с MacBook (этап M5).

## Обновление 2027-01-02 (фоновая реализация)

- Создан Rust-крейт `windows-client/src-tauri` с чистой логикой preview/hotkey (MAC-01/02, WIN-01/02/03, Q-26), 6 тестов. Tauri/WASAPI/Win32/UIPI и остальные пункты W0–W7 — открыто.
