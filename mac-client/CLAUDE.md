# CLAUDE.md — указатель компонента `mac-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/mac-клиент.md`, `voiceinput-mac-client`.
- Планы компонента: `PLAN.md`, `01-app-ui-dock-tray.md`, `02-audio-capture.md`, `03-activity-hotkeys-injection.md`, `04-contracts-tests.md`.
- `VoiceInput.app` (Tauri 2, Rust+TS): захват микрофона на клиенте; CoreAudio 48→16 кГц; права TCC; хоткей правый Option; клиент шлёт только `idle_ms`.
