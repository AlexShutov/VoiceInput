# CLAUDE.md — указатель компонента `windows-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/windows-клиент.md`, `voiceinput-windows-client`.
- Планы компонента: `PLAN.md`, `01-app-ui-tray.md`, `02-wasapi-capture.md`, `03-activity-hotkeys-injection.md`, `04-contracts-tests.md`.
- `VoiceInput.exe` (Tauri 2, Rust+TS): WASAPI-захват на клиенте; хоткей правый Ctrl; клиент шлёт только `idle_ms`; вставка с учётом UIPI.
