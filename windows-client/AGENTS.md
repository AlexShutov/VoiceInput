# AGENTS.md — указатель компонента `windows-client/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → знания/skill»), методология git — `знания/методология.md`, состояние — `HANDOFF.md`, история — `ПАМЯТЬ_СЕССИИ.md`.
Профильные знания: `знания/windows-клиент.md`; навык: `voiceinput-windows-client`.

## Локальные правила

- Планы компонента: `../план работы/windows-client/PLAN.md` (обзор), `../план работы/windows-client/01-app-ui-tray.md` (Tauri 2, трей, выбор цели, автозапуск), `../план работы/windows-client/02-wasapi-capture.md` (WASAPI захват, ресемпл, архивный захват), `../план работы/windows-client/03-activity-hotkeys-injection.md` (GetLastInputInfo, хоткеи, SendInput/буфер, UIPI), `../план работы/windows-client/04-contracts-tests.md` (контракты Rust, тесты, приёмка), `../план работы/windows-client/05-detailed-implementation-plan.md` (подробный план реализации: паритет с Mac, системные методы Win32/WASAPI, Voice Lock/Archive UI W6).
- Артефакт: `VoiceInput.exe`, Tauri 2 (Rust+TS); захват микрофона делает клиент, не сервер.
- Клиент шлёт только `idle_ms` (без содержимого нажатий); ручной выбор цели ставит pin и перекрывает авто.
- Хоткей по умолчанию правый Ctrl (настраивается), Esc отменяет.
- Вставка через SendInput/буфер обмена; для приложений с повышенными правами действует UIPI — при неудаче оставить текст в буфере и уведомить.
- Рабочий статус на 2026-12-31: только планы, кода ещё нет.
