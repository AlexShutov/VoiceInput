# CLAUDE.md — указатель компонента `windows-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/windows-клиент.md`, `voiceinput-windows-client`.
- Планы компонента: `../план работы/windows-client/PLAN.md`, `../план работы/windows-client/01-app-ui-tray.md`, `../план работы/windows-client/02-wasapi-capture.md`, `../план работы/windows-client/03-activity-hotkeys-injection.md`, `../план работы/windows-client/04-contracts-tests.md`, `../план работы/windows-client/05-detailed-implementation-plan.md`.
- `VoiceInput.exe` (Tauri 2, Rust+TS): WASAPI-захват на клиенте; хоткей правый Ctrl; клиент шлёт только `idle_ms`; вставка с учётом UIPI.
