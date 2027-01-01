# AGENTS.md — указатель компонента `server/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → знания/skill»), методология git — `знания/методология.md`, состояние — `HANDOFF.md`, история — `ПАМЯТЬ_СЕССИИ.md`.
Профильные знания: `знания/сервер.md`; навык: `voiceinput-server`.

## Локальные правила

- Планы компонента: `../план работы/server/PLAN.md` (архитектура и модули), `../план работы/server/01-runtime-launchd-config.md` (Rust-бинарник `voice-input-server`, LaunchAgent, конфиг, пути, модели, логи), `../план работы/server/02-asr-engine.md` (обёртка TinyASR, потоки, сессии, второй проход), `../план работы/server/03-audio-pipeline-commands.md` (приём PCM, лучеформирование, буферы, автомат команд, PTT), `../план работы/server/04-routing-clients.md` (реестр клиентов, авто/ручной выбор цели, доставка текста), `../план работы/server/05-archive-db-hermes.md` (FLAC, SQLite/FTS5, retention, API Hermes), `../план работы/server/06-tests-milestones.md` (тесты, приёмка, этапы).
- Хаб работает на MacBook Pro 14″ M1 Pro (16 ГБ RAM), не на Mac Studio (Mac Studio не трогаем). Основной ASR — локальный MLX-сервер `mlx-audio.server` (`127.0.0.1:8731`, модель `TelegramMessenger/TinyASR`, пак `en-ru-uk`, язык явно `ru`/`en`, финал `beam=4`, live streaming greedy) с обязательным супервизором (health-check, рестарт с backoff); CPU-эталон TinyASR (`tinyasr` крейт/C API) — fallback за трейтом.
- CPU-эталон TinyASR thread-affine (каждая сессия в своём OS-потоке с каналами, не из tokio-задач); MLX-путь работает отдельным процессом. В MLX-пути нет `tinylid`/EOU/`tinypar`/context biasing — сервер компенсирует.
- Никакого lossy в тракте: сырой PCM16; архив — FLAC lossless + SQLite WAL/FTS5, атомарная запись tmp+rename; исходное 48 кГц клиентов догружается после промпта.
- Секреты и токены не логировать; сервер ничего не шлёт в облако.
- Рабочий статус на 2027-01-01: сервер реализован, протестирован (**91 passed**: 69 unit + 2 http_limits + 16 mock_flows + 3 real_mlx + 1 supervisor, 1 ignored bench) и запущен через LaunchAgent; MLX/TinyASR под супервизором; внесена группа «А» правок ГЛМ5 и команды-FSM на statig (повторный старт не перезапускает промпт, «конец промпта и ввод» → `text.auto_enter`) (`PuckToServer::Error`/немедленный фолбэк, graceful shutdown с финализацией и close 4413, `recording.finalized.text` шайбе); см. `server/docs/RUNBOOK.md`, `server/BENCH.md`, `server/ОТЧЁТ_СУБАГЕНТА.md`.
