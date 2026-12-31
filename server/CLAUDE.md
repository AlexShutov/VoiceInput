# CLAUDE.md — указатель компонента `server/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/сервер.md`, `voiceinput-server`.
- Планы компонента: `../план работы/server/PLAN.md`, `../план работы/server/01-runtime-launchd-config.md`, `../план работы/server/02-asr-engine.md`, `../план работы/server/03-audio-pipeline-commands.md`, `../план работы/server/04-routing-clients.md`, `../план работы/server/05-archive-db-hermes.md`, `../план работы/server/06-tests-milestones.md`.
- Хаб — MacBook M1 Pro; ASR — локальный MLX-сервер `mlx-audio.server` (TinyASR `en-ru-uk`, `127.0.0.1:8731`, супервизор/рестарт) с CPU-резервом TinyASR за трейтом; архив FLAC + SQLite WAL/FTS5; токены не логировать.
