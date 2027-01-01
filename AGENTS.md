# AGENTS.md — указатель проекта VoiceInput

Монорепозиторий: общий протокол, сервер распознавания, клиенты macOS/Windows и прошивка шайбы ESP32-S3.
Глобальные правила пользователя: `~/.config/kilo/AGENTS.md`.

**Этот файл всегда загружается в промпт — держи его коротким (< ~5 КБ).** Подробности лежат в `knowledge/*.md` и читаются по мере задачи; хронология — в `SESSION_MEMORY.md` (архив, читать выборочно через grep/заголовки, не целиком). Текущие планы — `plans/PLAN.md` и `plans/<компонент>/*.md`.

## Маршрутизатор знаний

Перед работой по теме прочитай соответствующий файл знаний (и при желании загрузи проектный навык тем же именем):

| Если задача про… | Навык | Файл знаний |
|---|---|---|
| общая архитектура, границы MVP, решения D1–D11, этапы M0–M7 | `voiceinput-overview` | `knowledge/project-overview.md` |
| протокол, порт 8720, токены, кадры PCM, WS/HTTP API, ошибки | `voiceinput-protocol` | `knowledge/protocol.md` |
| сервер на MacBook, TinyASR, аудио-пайплайн, команды, роутинг, архив/БД, Hermes API | `voiceinput-server` | `knowledge/server.md` |
| клиент macOS: Tauri 2, Dock/menu bar, CoreAudio, TCC, хоткеи, вставка | `voiceinput-mac-client` | `knowledge/mac-client.md` |
| клиент Windows: Tauri 2, трей, WASAPI, UIPI, хоткеи, вставка | `voiceinput-windows-client` | `knowledge/windows-client.md` |
| шайба ESP32-S3: ESP-IDF, ES7210/I2S, PSRAM, LVGL, питание/WoM, Wi-Fi WS, BLE | `voiceinput-puck` | `knowledge/puck.md`; эталоны/правила — `device_s3/SAMPLES_ANALYSIS.md`, `device_s3/GOLDEN_FEATURE.md` |
| тестирование голосовой логики, регрессии на реальной истории, replay-скрипт | `voiceinput-testing` | `knowledge/testing.md` |
| git, ветки, коммиты, методология агента, memory сессий | — | `knowledge/methodology.md` |

Если тема смешанная — прочитай нужные файлы и `grep` по `knowledge/` и `SESSION_MEMORY.md` по ключевым словам.

## Текущие ключевые точки проекта

- Статус на 2026-12-31: **MVP протокол + сервер + macOS-клиент реализованы, протестированы и запущены** (LaunchAgent `com.alex.voiceinput.server`, MLX/TinyASR под супервизором на 8731, `/Applications/VoiceInput.app`); Microphone и Accessibility выданы, реальная вставка в TextEdit проверена; Input Monitoring не выдавался (хоткей работает через Accessibility); голосовые команды «начала промпта … конец промпта» включены на встроенном микрофоне; пользовательский архив — `~/Documents/voice/input/<дата>/` (аудио + дневной `transcriptions.txt`), старые промпты мигрированы; после перезагрузки 2026-12-31 ~18:10 встроенный микрофон работает чисто (кратковременный шум после пробуждения был устранён перезагрузкой); правки ГЛМ5 по протоколу/серверу внесены (PuckToServer::Error, graceful shutdown 4413, `recording.finalized` шайбе); шайба `device_s3` последней (планы на C++17/ООП/GoF, PINMAP Rev1.1), Windows в TODO. Детали — `HANDOFF.md`, `knowledge/{протокол,сервер,mac-клиент}.md`, `server/BENCH.md`, отчёты компонентов.
- Компоненты: `protocol/` (Rust crate `voiceinput-protocol` + спека), `server/` (`voice-input-server`, Rust, LaunchAgent), `mac-client/` (`VoiceInput.app`, Tauri 2 Rust+TS), `windows-client/` (`VoiceInput.exe`, Tauri 2 Rust+TS), `device_s3/` (ESP-IDF под ESP32-S3). В каждой папке компонента есть свой локальный `AGENTS.md`/`CLAUDE.md` — читать при работе внутри компонента.
- Сервер/хаб — **MacBook Pro 14″ M1 Pro, 16 ГБ RAM** (Mac Studio не трогаем); ASR — локальный MLX-сервер `mlx-audio.server` (`127.0.0.1:8731`, multilingual TinyASR с HF, язык голоса всегда `en`, финал `beam=4`/live streaming greedy, супервизор/рестарт), CPU TinyASR — резерв; порт протокола **8720**.
- Архив: FLAC lossless + SQLite (WAL, FTS5); аудио и тексты не покидают домашнюю LAN; токены в логи не печатать.
- Шайба: Waveshare ESP32-S3-Touch-LCD-1.85B (8 МБ PSRAM, 16 МБ Flash); аудио stereo 16 кГц PCM16 по Wi-Fi, BLE только управление/пробуждение.

## Рабочие правила

- Сначала классифицируй задачу и прочитай нужные файлы знаний; не загружай всю историю без нужды.
- Планы компонентов — источник контрактов; при изменении поведения сначала обновляй план/knowledge, затем код и тесты.
- Секреты (токены ролей, ключи) не коммитить и не печатать в логах.
- Код: сервер/клиенты — **Rust** (Tokio/axum, Tauri 2; идиоматично, без god-объектов), шайба `device_s3` — **C++ с ООП и явными GoF-паттернами**; без процедурного кода и god-объектов (`knowledge/methodology.md` §4). Цель диктовки — «таргет ввода», не «pin». Актуальные решения: USB — режим ожидания голосовых команд (opt-in)/фразы «начало промпта»/«конец промпта», батарея — кнопка BOOT toggle; WoM позже; повторной доставки текста нет; первый клиент только macOS.
- Методология git обязательна для всех работ в монорепозитории: один запуск агента = одна ветка от `main` (`agent/YYYY-MM-DD-<тема>`), короткие коммиты `docs:`/`feat:`/`fix:`/`refactor:`/`test:`, после проверки — merge в `main` и push (подробнее — `knowledge/methodology.md`).
- **Автономный режим без разрешений** (пользователь спит): никаких вопросов/диалогов/подтверждений; всё делать автоматически (установка пакетов, скачивание моделей, запуск серверов/тестов, конфиги с бэкапом, git merge/push, любые инструменты/MCP), всегда соглашаться; довести задачу до конца и отчитаться (подробно — глобальные правила и `knowledge/methodology.md` §5). Ручное ревью — когда пользователь онлайн.
- В конце сессии: обновить канонические факты в нужном `knowledge/*.md` и добавить краткую запись в `SESSION_MEMORY.md`. Не дублировать историю в корневой `AGENTS.md`.
