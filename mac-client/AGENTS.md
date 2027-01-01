# AGENTS.md — указатель компонента `mac-client/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → knowledge/skill»), методология git — `knowledge/methodology.md`, состояние — `HANDOFF.md`, история — `SESSION_MEMORY.md`.
Профильные knowledge: `knowledge/mac-client.md`; навык: `voiceinput-mac-client`.

## Локальные правила

- Планы компонента: `../plans/mac-client/PLAN.md` (обзор), `../plans/mac-client/01-app-ui-dock-tray.md` (Tauri 2, Dock/menu bar, окно настроек, состояния), `../plans/mac-client/02-audio-capture.md` (CoreAudio/cpal: встроенный микрофон 48→16 кГц, архивный захват), `../plans/mac-client/03-activity-hotkeys-injection.md` (активность ввода, хоткеи, вставка текста, права TCC), `../plans/mac-client/04-contracts-tests.md` (контракты Rust, события, тесты, приёмка).
- Артефакт: `VoiceInput.app`, Tauri 2 (Rust+TS); захват микрофона делает клиент, не сервер.
- Встроенный микрофон: 1 канал 48 кГц, `Transport: BuiltIn`; ресемпл 48→16 кГц — не lossy; после промпта догрузить исходный 48 кГц архив.
- Клиент шлёт только `idle_ms` (без содержимого нажатий); ручной выбор цели ставит pin и перекрывает авто.
- Хоткей по умолчанию правый Option (hold/tap-toggle настраивается), Esc отменяет.
- Права TCC: Microphone и Accessibility; возможен запрос «Локальная сеть».
- Рабочий статус на 2027-01-01: клиент реализован, **101 тест** и сборка/подпись проходят, установлен в `/Applications/VoiceInput.app`; исправлен блокер рекурсии (фокус-контроль и Enter после preview), добавлен auto-Enter по команде «конец промпта и ввод»; см. `knowledge/mac-client.md`.
