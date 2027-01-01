# CLAUDE.md — указатель компонента `server/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../knowledge/methodology.md`; состояние: `../HANDOFF.md`; история: `../SESSION_MEMORY.md`.
- Профильные knowledge и навык: `../knowledge/server.md`, `voiceinput-server`.
- Планы компонента: `../plans/server/PLAN.md`, `../plans/server/01-runtime-launchd-config.md`, `../plans/server/02-asr-engine.md`, `../plans/server/03-audio-pipeline-commands.md`, `../plans/server/04-routing-clients.md`, `../plans/server/05-archive-db-hermes.md`, `../plans/server/06-tests-milestones.md`.
- Хаб — MacBook M1 Pro; ASR — локальный MLX-сервер `mlx-audio.server` (TinyASR `en-ru-uk`, `127.0.0.1:8731`, супервизор/рестарт) с CPU-резервом TinyASR за трейтом; архив FLAC + SQLite WAL/FTS5; токены не логировать.
