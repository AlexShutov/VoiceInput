# AGENTS.md — указатель компонента `windows-client/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → knowledge/skill»), методология git — `knowledge/methodology.md`, состояние — `HANDOFF.md`, история — `SESSION_MEMORY.md`.
Профильные knowledge: `knowledge/windows-client.md`; навык: `voiceinput-windows-client`.

## Локальные правила

- Планы компонента: `../plans/windows-client/PLAN.md` (обзор), `../plans/windows-client/01-app-ui-tray.md` (Tauri 2, трей, выбор цели, автозапуск), `../plans/windows-client/02-wasapi-capture.md` (WASAPI захват, ресемпл, архивный захват), `../plans/windows-client/03-activity-hotkeys-injection.md` (GetLastInputInfo, хоткеи, SendInput/буфер, UIPI), `../plans/windows-client/04-contracts-tests.md` (контракты Rust, тесты, приёмка), `../plans/windows-client/05-detailed-implementation-plan.md` (подробный план реализации: паритет с Mac, системные методы Win32/WASAPI, Voice Lock/Archive UI W6).
- Артефакт: `VoiceInput.exe`, Tauri 2 (Rust+TS); захват микрофона делает клиент, не сервер.
- Клиент шлёт только `idle_ms` (без содержимого нажатий); ручной выбор цели ставит pin и перекрывает авто.
- Хоткей по умолчанию правый Ctrl (настраивается), Esc отменяет.
- Вставка через SendInput/буфер обмена; для приложений с повышенными правами действует UIPI — при неудаче оставить текст в буфере и уведомить.
- Рабочий статус на 2026-12-31: только планы, кода ещё нет.
