# CLAUDE.md — указатель компонента `mac-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../knowledge/methodology.md`; состояние: `../HANDOFF.md`; история: `../SESSION_MEMORY.md`.
- Профильные knowledge и навык: `../knowledge/mac-client.md`, `voiceinput-mac-client`.
- Планы компонента: `../plans/mac-client/PLAN.md`, `../plans/mac-client/01-app-ui-dock-tray.md`, `../plans/mac-client/02-audio-capture.md`, `../plans/mac-client/03-activity-hotkeys-injection.md`, `../plans/mac-client/04-contracts-tests.md`.
- `VoiceInput.app` (Tauri 2, Rust+TS): захват микрофона на клиенте; CoreAudio 48→16 кГц; права TCC; хоткей правый Option; клиент шлёт только `idle_ms`.
