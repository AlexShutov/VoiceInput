# VoiceInput — локальный голосовой ввод и архив промптов

Монорепозиторий проекта: общий протокол, сервер распознавания речи на MacBook, клиенты macOS и Windows, прошивка микрофона-шайбы на ESP32-S3, база знаний для агентов и планы реализации.

Статус на 2026-12-31: **реализованы и проверены MVP протокол + сервер (`voice-input-server`, LaunchAgent, MLX/TinyASR) + macOS-клиент (`VoiceInput.app`)**; шайба `device_s3` и Windows-клиент — позже. Детали — `HANDOFF.md`, `знания/*.md`, `server/BENCH.md`.

## Что в репозитории

- **Планы** — текущая редакция в `план работы/` (`PLAN.md` и планы компонентов), промпты уточнения в `уточнение плана/`.
- **Компоненты** (папки планов, далее — код и тесты):
  - `protocol/` — общий протокол и Rust crate `voiceinput-protocol` (транспорт, токены, аудио-кадры, WS/HTTP API, ошибки).
  - `server/` — `voice-input-server` (Rust, LaunchAgent на MacBook M1 Pro): приём аудио, TinyASR live + второй проход, команды, роутинг клиентов, FLAC-архив, SQLite/FTS5, API для Hermes.
  - `mac-client/` — `VoiceInput.app` (Tauri 2, Rust+TS): Dock/menu bar, захват встроенного микрофона, активность ввода, хоткеи, вставка текста.
  - `windows-client/` — `VoiceInput.exe` (Tauri 2, Rust+TS): трей, WASAPI-захват, активность ввода, хоткеи, вставка текста.
  - `device_s3/` — прошивка шайбы Waveshare ESP32-S3-Touch-LCD-1.85B (ESP-IDF): stereo 16 кГц PCM16 по Wi-Fi, круглый UI, питание/сон/WoM, BLE-управление.
- **База знаний для агентов** — короткий указатель `AGENTS.md`, тематические файлы `знания/*.md`, проектные навыки `.kilo/skills/voiceinput-*`, архив хронологии `ПАМЯТЬ_СЕССИИ.md`, методология работы и git в `знания/методология.md`.

## Ключевые решения

- Распознавание речи: Telegram TinyASR (`TelegramMessenger/TinyASR`, пак `en-ru-uk`, Apache-2.0) через локальный `mlx-audio.server` на `127.0.0.1:8731` (решение D17, закреплённая ревизия/SHA-256 — `server/BENCH.md`); язык голоса в MVP всегда `ru` (D21).
- Хаб — MacBook Pro 14″ M1 Pro (16 ГБ RAM), не Mac Studio; порт протокола 8720, Bearer-токены по ролям (`puck`, `client`, `hermes`), без TLS в MVP (домашняя LAN).
- Никакого lossy-сжатия в тракте диктовки: сырой PCM16 по LAN; архив — FLAC lossless + SQLite WAL/FTS5.
- «Хаб прослушки» на Pi 5 — вне MVP, только совместимые точки расширения.

## История

Методология работы с ИИ перенесена из проекта `mac-studio-stand` 2026-12-31 (AGENTS.md-маршрутизатор, знания, навыки `.kilo/skills`, память сессий, git-методология).
