# CLAUDE.md — указатель компонента `mac-client/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/mac-клиент.md`, `voiceinput-mac-client`.
- Планы компонента: `../план работы/mac-client/PLAN.md`, `../план работы/mac-client/01-app-ui-dock-tray.md`, `../план работы/mac-client/02-audio-capture.md`, `../план работы/mac-client/03-activity-hotkeys-injection.md`, `../план работы/mac-client/04-contracts-tests.md`.
- `VoiceInput.app` (Tauri 2, Rust+TS): захват микрофона на клиенте; CoreAudio 48→16 кГц; права TCC; хоткей правый Option; клиент шлёт только `idle_ms`.
