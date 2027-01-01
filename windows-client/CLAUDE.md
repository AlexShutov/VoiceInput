# CLAUDE.md — указатель компонента `windows-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../knowledge/methodology.md`; состояние: `../HANDOFF.md`; история: `../SESSION_MEMORY.md`.
- Профильные knowledge и навык: `../knowledge/windows-client.md`, `voiceinput-windows-client`.
- Планы компонента: `../plans/windows-client/PLAN.md`, `../plans/windows-client/01-app-ui-tray.md`, `../plans/windows-client/02-wasapi-capture.md`, `../plans/windows-client/03-activity-hotkeys-injection.md`, `../plans/windows-client/04-contracts-tests.md`, `../plans/windows-client/05-detailed-implementation-plan.md`.
- `VoiceInput.exe` (Tauri 2, Rust+TS): WASAPI-захват на клиенте; хоткей правый Ctrl; клиент шлёт только `idle_ms`; вставка с учётом UIPI.
