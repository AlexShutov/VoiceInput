# План анализа VoiceInput для GLM (более сильной модели)

Цель: независимо проверить **все шаги реализации MVP** (протокол, сервер, MLX/TinyASR, голосовые команды/live-preview/вставка, архив/БД, шлюз-клиент) и найти причины **повторяющихся багов** в голосовом пайплайне и live-тексте. Результат — отчёт с воспроизводимыми находками, приоритетами и предложенными фиксами/регрессионными тестами. Код можно предлагать патчами, но основное — доказательный анализ.

## 1. Что прочитать сначала (источники контрактов и состояния)
1. `AGENTS.md`, `HANDOFF.md`, `ПАМЯТЬ_СЕССИИ.md` (последние записи 2026-12-31), `знания/методология.md`.
2. `знания/{протокол,сервер,mac-клиент,тестирование}.md`, `server/BENCH.md`, `server/docs/RUNBOOK.md`, отчёты `server/ОТЧЁТ_СУБАГЕНТА.md`, `mac-client/ОТЧЁТ_СУБАГЕНТА.md`.
3. Планы-контракты: `план работы/PLAN.md` (D1–D21), `план работы/protocol/*`, `план работы/server/*`, `план работы/mac-client/*`.
4. Навык `voiceinput-testing` (`.kilo/skills/voiceinput-testing/SKILL.md`).
5. История git: `git log --oneline -20`; ключевые фиксы: `git show 931ade4` (команды/glued/очистка), `863d8a0` (Documents-архив), `7b1c467` (фаззи-стоп и первая live-вставка), `3d2a631` (патч MLX partial), `b6062d5` (partial is_partial ≠ Commit, команды в любом месте, replay-скрипт), `b3a8c25` (не резать «промпт», preview без таймстемп-фильтра, cadence 1.4 с).

## 2. Реализованная архитектура (что именно проверять по шагам)
- **Протокол** `protocol/rust/voiceinput-protocol` (Rust, edition 2024): конверт `{v,type,request_id?,ts_ms?,payload}` с вложенным payload; 20-байтовый LE аудио-заголовок и кадры 320 сэмплов/20 мс, флаги; типизированные сообщения client↔server/puck↔server (включая `ClientToServer::Error`), HTTP DTO, UUID v7 `NewId`, `ErrorCode`, `Validate`. Тесты: 21 passed.
- **Сервер** `server/` (Rust/axum/tokio, SQLite WAL+FTS5, flacenc/claxon, reqwest, tokio-tungstenite, clap, tracing):
  - конфиг `$DATA/config.toml` (роли-токены генерируются, не логируются), CLI `serve/models/doctor/tokens/db/version`;
  - WS `/ws/client`, `/ws/puck`, реестр, роутинг (auto/pinned/one-shot/приоритет шайбы/автосброс pin при офлайне), активный промпт один + ≤2 фоновых финализаций, доставка `text→text.ack` без переотправки (D20);
  - аудио-таймлайн (`shift += g − min(g,2000 мс)`), кольца/pre-roll/RecordingBuffer, BF `select_mic1` и др.;
  - команды ru: `CommandsMatcher` (`server/src/audio/commands.rs`) — нормализация, Левенштейн ≤1 (включая первый токен), склеенные слова на границе (`промптатест`, `тестконец промпта`), partial-подтверждение двумя событиями или Commit; фразы старта/стопа в конфиге (`начала/начало промпта…`, `конец промпта…`);
  - движок `server/src/engine/mod.rs`: обработка `AsrEvent` (`Partial{preview_only}`, `Commit`, `Replace`, `Eou`), старт/стоп по командам, auto-stop по тишине 30 с / лимиту 5 мин, кнопка/хоткей, live-preview (`PreviewPayload`), очистка финала (`finalize.rs`), доставка, архив;
  - финализация `server/src/engine/finalize.rs`: обрезка по span команд, второй проход MLX final (beam=4), `clean_final_words` (полные команды в любом месте при `start_span/stop_span Some`, частичные/усечённые обрывки на краях с осторожностью к легитимным последним словам «промпт/промпта…»), запись FLAC/WAV/`asr_mono.wav`, SQLite, дневной `transcriptions.txt`;
  - ASR-адаптер `server/src/asr/mlx.rs`: финал `POST /v1/audio/transcriptions` (language=ru, default beam=4), live WS `/v1/audio/transcriptions/realtime` (60 мс чанки под WebRTC VAD 30 мс). **Важно**: `complete` с `is_partial=true` — снимок частичного буфера → `AsrEvent::Partial{preview_only:false}` (не Commit); token-delta → `Partial{preview_only:true}` (только preview, без детекции команд); настоящий финальный `complete` → `Commit`;
  - супервизор MLX (`server/src/asr/supervisor.rs`): adopt внешнего по `lsof` PID или spawn из `$DATA/mlx-venv`, лог/pid, прогрев, health-check, backoff, статус в `/api/v1/status`; IOKit power assertion (`power.rs`); LaunchAgent `com.alex.voiceinput.server` (установлен).
  - MLX-патч `server/scripts/patch_mlx_partials.py`: применён к `$DATA/mlx-venv/.../mlx_audio/server.py` (бэкап рядом): вместо одного partial на 1.5 с — повторные partial каждые ~1.4 с при росте буфера ≥0.9 с, без очистки буфера. При пересоздании venv повторить.
  - пользовательский архив `server/src/archive/userdir.rs`: `~/Documents/voice/input/<YYYY-MM-DD>/<HHMMSS>_<prompt_id>.flac|.wav`, `_asr.wav`, дневной `transcriptions.txt` (`[YYYY-MM-DD HH:MM:SS] текст\n\n`); миграция старых файлов; ручное удаление файлов безопасно (API 404, текст остаётся); upload tmp→перенос; retention по путям из БД.
  - HTTP API/Hermes: `/health`, `/api/v1/status`, `/prompts` (курсоры), detail/assets, `/audio`, `/asr-audio` Range/ETag, PUT `/archive-audio`, `/search` FTS5 unicode61+префикс, `/export.jsonl`, `/clients`, `/pucks`, `/target`, `/language`, `/config/public`.
- **macOS-клиент** `mac-client/` (Tauri 2 Rust+TS, `/Applications/VoiceInput.app`, подпись `VoiceInput Self-Signed`): конфиг `~/Library/Application Support/com.alex.voiceinput.mac/config.json` (0600; реальный конфиг с токеном, `voice_commands_on_builtin_mic=true`, `mic_warm_policy=ac_only`), логи `~/Library/Logs/VoiceInput/mac-client.log`; захват cpal 48 кГц моно F32 → rubato 48→16 кГц, кадры 320, pre-roll/архивный ринг 330 с и PUT 48 кГц FLAC; хоткей правый Option `both` через CGEventTap (Accessibility выдан, Input Monitoring нет — tap работает через Accessibility); активность HIDSystemState раз в 1 с; WS-клиент `/ws/client` (hello/hello_ok, reconnect backoff, capture.start/stop, audio.begin/end, button, text→вставка→text.ack, дедуп prompt_id в памяти, без переотправки D20); вставка `clipboard+Cmd+V` с восстановлением буфера и fallback; **live-preview**: `handle_preview` печатает Unicode-текст в фокусном поле во время речи, при росте допечатывает суффикс, при изменении удаляет старое число символов бэкспейсами и печатает новое; финальный `text` удаляет preview и вставляет итог clipboard+Cmd+V; при failed/cancelled preview очищается. Тесты: 90 unit.
- **Тестирование на реальной истории**: см. раздел 5.

## 3. Карта данных/секретов (не печатать токены!)
- Служебное: `$DATA = ~/Library/Application Support/VoiceInputServer` (`config.toml` 0600 с `client_token/puck_token/hermes_token`, `voiceinput.sqlite3`, `bin/voice-input-server`, `logs/server.log.YYYY-MM-DD`, `logs/mlx-audio.log`, `run/`, `backups/`). В логах токенов нет.
- История: `~/Documents/voice/input/<дата>/` — аудио + дневной `transcriptions.txt`; SQLite таблицы `prompts`, `transcripts` (`text`, `words_json`, `model`, `source`), `prompts_fts`, `clients`, `pucks`, `settings`. Бэкапы БД/дневного файла в `$DATA/backups/` и `*.bak.*`.
- Логи клиента: `~/Library/Logs/VoiceInput/mac-client.log`; отчёты replay: `~/Library/Logs/VoiceInput/history-replay/report-*.md/json`.
- Запущенное: LaunchAgent сервера `com.alex.voiceinput.server` (бинарник `$DATA/bin/voice-input-server`), MLX `127.0.0.1:8731` под супервизором сервера, клиент `/Applications/VoiceInput.app`, порт 8720. На MacBook M1 Pro 16 ГБ; Mac Studio не трогать.

## 4. Недавние баги и что уже исправлено (проверить, не регрессировало ли)
1. Стоп-фраза распознавалась как «Кондец промпта» → матчер требовал точный первый токен → запись шла до автостопа 30 с, финал содержал команды. Фикс: fuzzy ≤1 для первого токена (`fuzzy_misrecognized_first_command_word`).
2. Стоп/старт-фразы протекали в окончательный текст в любом месте (например, «Конец промпта начала промпта 1, 2, 3, тест, тест.»). Фикс: в commands-режиме `clean_final_words` вырезает полные фразы-команды в любом месте + частичные/fuzzy/склеенные обрывки; в hotkey/button — не вырезает.
3. Периодический partial-патч MLX: каждый `is_partial=true complete` ошибочно превращался в `Commit` → дублирование `live_words` и фраз-команд в preview. Фикс: `PartialComplete` → `Partial{preview_only:false}`, команды детектируются по нему и Commit, token-delta только отображение.
4. Preview фильтровал слова по пропорциональным таймстемпам `>= rec_start` → при росте фразы preview обрезался до одного слова («Я», «Так»). Фикс: committed слова с `start_floor_idx` + полный partial-снимок, чистка команд по тексту.
5. Очистка стоп-фразы срезала легитимное последнее слово «промпт» (совпадало с вариантом «конец промпт»). Фикс: одиночный хвостовой токен срезается только для первого слова стоп-фразы («конец/коне») или усечённого префикса последнего («пром»), полные «промпт/промпта/промт/промта» сохраняются (`clean_final_keeps_dictated_final_word_promt`).
6. Периодические partial каждые 0.8 с по всему растущему буферу перегружали MLX → лаг ~5 с, длинные промпты обрывались автостопом тишины. Интервал увеличен до 1.4 с / прирост ≥0.9 с. Но скорость/качество live-текста всё ещё основная жалоба пользователя.

## 5. Инструменты анализа и воспроизведения
```bash
# Rust-проверки
cd protocol/rust/voiceinput-protocol && source "$HOME/.cargo/env" && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test   # полный прогон лучше при остановленном живом клиенте
cd mac-client/src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib

# Регрессии на реальной истории (главный инструмент; python из mlx-venv)
PY="$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python"
"$PY" server/scripts/replay_history.py --limit 5 --verbose
"$PY" server/scripts/replay_history.py --prompt-id <uuid> --verbose
"$PY" server/scripts/replay_history.py --all-mic            # вся история mac_mic
"$PY" server/scripts/replay_history.py --live --limit 3      # против живого сервера :8720
```
- Скрипт по умолчанию поднимает **отдельный изолированный сервер :8721 на каждый промпт** с временными DATA/Documents и пустой БД (живая история не засоряется), переиспользует внешний MLX :8731 и копию конфига с токенами (0600). Для каждого реального `_asr.wav` (обёрнут фразами команд через `say Milena` с паузами 0.75 с после старта и 0.9 с перед стопом) шлёт поток через WS `/ws/puck` с фиктивным клиентом-таргетом, собирает все preview/finalized и проверяет: нет фраз-команд в preview/финале, preview появляется до финала, стоп ≤ `--max-stop-latency` (6 с), финал не пустой; предупреждения: несколько финалов на старом аудио, повторы, отличие от исторического текста.
- **Наблюдаемая проблема скрипта/окружения**: при одновременном живом клиенте (его постоянный commands-поток держит вторую realtime-сессию MLX) длинные replay-промпты могут не успеть финализироваться за deadline или ловить финал предыдущего промпта; уже добавлены свежий сервер на промпт и deadline 45 с, но это требует проверки/возможной изоляции MLX (второй инстанс на отдельном порту) — кандидат в находки GLM.
- Ручные проверки: `curl -s http://127.0.0.1:8720/health`, `/api/v1/status` с токеном из конфига (не печатать), `sqlite3 ... "select p.id,p.status,p.duration_ms,t.text from prompts p left join transcripts t on t.prompt_id=p.id order by p.seq desc limit 5;"`, `tail ~/Library/Logs/VoiceInput/mac-client.log`, `tail $DATA/logs/server.log.$(date +%F)`, `tail ~/Documents/voice/input/$(date +%F)/transcriptions.txt`, прослушивание `_asr.wav`/`.flac`.

## 6. Открытые/подозреваемые баги и зоны для глубокого анализа (ранжировать по severity)
**P0 — голосовой пайплайн и live-текст (жалобы пользователя продолжаются):**
1. **Скорость/качество live-preview**: текст во время речи обновляется пачками с задержкой ~1.5–5 с, partial от TinyASR отдаёт обрывки/неполные слова; проверить весь путь: периодический partial в пропатченном `mlx_audio/server.py` (полный буфер до 5 с на каждый partial, блокировка приёма аудио, очередь WS), маппинг в `MlxAsrStream` (`Delta`/`PartialComplete`/`Complete`, `partial_text`, таймстемпы), `process_asr_event` в engine (partial_words, preview throttling 200 мс, clean команд), клиентский `handle_preview` (инкрементальная печать/замена бэкспейсами). Идеал пользователя: слова появляются почти сразу во время речи, без «говорить в пустоту» и без отставания на секунды.
2. **Обрыв длинного промпта / автостоп тишины**: промпт 01a2ccd8 (36.55 с) оборван с предупреждением `auto_stop_silence`, хотя пользователь говорил ещё ~20 с. Проверить, почему ASR-события/`last_speech_clock_ms` перестают обновляться при загруженном realtime-эндпоинте (backlog очереди после тяжёлых partial), и не конфликтует ли автостоп с непрерывной речью; предложить надёжный критерий тишины (по сырому уровню/energy фреймам, не только по ASR-событиям).
3. **Детекция стоп/старт-фраз на partial-снимках**: подтверждение partial требует совпадения `end_sample` в пределах 1 с; при интервале partial 1.4 с и пропорциональных таймстемпах возможно неподтверждение/ложные срабатывания; проверить stop latency, ложные стопы на словах «конец/промпт/кончаются», пропуски стопа. Сравнить детекцию по partial-снимкам vs Commit, предложить устойчивый алгоритм (текстовая позиция/последние N токенов, а не sample-таймстемпы).
4. **Ложные срабатывания/ложная очистка команд**: пользователь может диктовать слова «начало промпта», «конец промпта», «промпт», «конец», «про»; текущая очистка вырезает фразы-команды в любом месте commands-текста и некоторые частичные обрывки на краях. Проверить конфликт ТЗ («фраза в любом месте отбрасывает предшествующее»?) и риск потери легитимного текста; проверить старт-фразу в середине диктовки.
5. **Клиентская live-вставка**: замена черновика бэкспейсами по числу Unicode-символов (эмодзи/комбинированные символы, IME, вставка в поля с автодополнением/маской), гонки `handle_preview`/`handle_text`/`clear_live_preview`, потеря фокуса/смена frontmost во время диктовки, Secure Input, восстановление буфера, дублирование при смене prompt_id или пропущенном финале, старое содержимое поля при старте новой диктовки (в тестах TextEdit накапливал старые черновики).
6. **Replay-инструмент и регрессии**: флаки при одновременном живом клиенте/нескольких MLX realtime-сессиях, перекрёстные финалы между последовательными промптами, отсутствие финализации за deadline; проверить изоляцию MLX (второй инстанс/порт), очистку состояния клиента, критерии PASS/WARN; прогнать `--all-mic` и составить реальную карту регрессий по всей истории (включая старые кривые записи).

**P1 — команды/архив/роутинг/клиент:**
- Многопоточность/очереди engine: порядок `Preview`/`Commit`/`Replace`, `start_floor_idx`/`stop_search_from_idx` при повторах и длинных фразах; `started_by` Commands/Hotkey/Button и очистка команд только в commands; правильность обрезки по span при склеенных словах и пропорциональных таймстемпах.
- Хоткей PTT/toggle, Esc, комбинации; права Accessibility/Input Monitoring; энергополитика микрофона AC/battery (`ac_only`), тёплый поток и оранжевая точка; архивный ринг 330 с и загрузка 48 кГц FLAC после ready; failed/cancelled (оригинал не загружается).
- Архив/БД: ручное удаление файлов из `~/Documents/voice/input` (API 404, метаданные `available` в БД могут оставаться true), миграция старой раскладки, retention, атомарность tmp→rename, дневной `transcriptions.txt` (ручные правки/удаление, дубли при миграции), FTS-поиск/экспорт.
- MLX-супервизор: adopt внешнего процесса/PID, kill -9 сервера, перезапуск MLX, прогрев/ready, статус `/api/v1/status`.
- Клиент: автозапуск/LaunchAgent, одиночный экземпляр, Dock Reopen/HUD без кражи фокуса, обновление меню/трея, reconnect backoff и ресинк, дедуп `text.ack`.

**P2 — протокол/безопасность/доки:**
- Валидация кадров/сообщений, ограничения размеров, unknown fields/types, идемпотентность ack, токены не в логах, пути/права 0600, соответствие DTO плану; документация и воспроизводимость патча venv; отсутствие mDNS/CPU-fallback (известные заделы, не баги MVP).

## 7. Что должна сделать GLM (пошаговый план анализа)
1. Прочитать раздел 1, сверить реализацию с контрактами планов; составить таблицу «шаг ТЗ → где реализовано → тест/доказательство → отклонение».
2. Запустить Rust-тесты (раздел 5), зафиксировать результаты и пропущенные/флаки тесты.
3. Запустить `replay_history.py --limit 5 --verbose`, затем `--all-mic` (при необходимости остановить живой клиент или временно отключить ему commands-поток, чтобы избежать конкуренции MLX; зафиксировать, как это влияет). Для каждого FAIL/WARN разобрать: аудио, preview/final, логи, соответствующие строки кода; отделить баг кода от артефакта старого аудио.
4. Воспроизвести P0-баги на конкретных исторических prompt_id (01a2cca0, 01a2ccb9, 01a2ccbb, 01a2ccc2, 01a2ccd7, 01a2ccd8 и новые после правок) и на живом сценарии: сказать «начала промпта» → длинная диктовка → «конец промпта» в TextEdit/целевом поле; замерить задержку первого/обновлений preview, отсутствие команд/дублей, сохранение последних слов, стоп-латентность, появление файлов в Documents и `transcriptions.txt`.
5. Провести статический аудит кода по зонам P0–P2 (особенно `server/src/asr/mlx.rs`, `server/src/engine/mod.rs` (`process_asr_event`, Preview/Commit/Partial), `server/src/engine/finalize.rs` (`clean_final_words`), `server/src/audio/commands.rs`, `server/src/engine/routing.rs`, `server/src/engine/mod.rs` finalize/archive, `server/src/archive/userdir.rs`, `mac-client/src-tauri/src/app.rs` (`handle_preview`, `handle_text`, `handle_recording_finalized`), `injection.rs`, `capture.rs`, `hotkey.rs`, `ws.rs`, патч `patch_mlx_partials.py`).
6. Предложить архитектурно более надёжное решение live-текста/команд (например, постоянная StreamingSession/`/v1/realtime` с языком ru, либо лёгкий partial по скользящему окну/инкрементальный decode; детекция команд по стабильному тексту без sample-таймстемпов; критерий тишины по raw energy; замена preview без бэкспейс-хрупкости).
7. Оформить отчёт.

## 8. Формат ожидаемого отчёта GLM (`ОТЧЁТ_GLM_АНАЛИЗ.md` в корне или `server/`)
- Краткое резюме (3–7 главных выводов).
- Таблица покрытия шагов реализации ТЗ (реализовано/отклонение/доказательство/тест).
- Список находок, отсортированный P0→P2; для каждой:
  - id/название, severity, статус (подтверждён/гипотеза),
  - симптом и пользовательский сценарий,
  - доказательства: `file:line`, prompt_id/аудио/логи/фрагменты preview/final, вывод тестов/replay,
  - воспроизведение (точные команды/шаги),
  - корневая причина (механизм),
  - предлагаемый фикс (конкретно: файлы/функции/алгоритм) и регрессионные тесты на реальной истории (какой prompt_id/сценарий),
  - риски фикса.
- Отдельно: результаты `replay_history.py` (PASS/FAIL/WARN по истории), флаки и ограничения анализа.
- План следующей итерации (что чинить первым, какие тесты добавить, как проверить).
Критерии приёмки анализа: каждая находка воспроизводима или явно помечена гипотезой; нет неподтверждённых утверждений без ссылок; покрыты все шаги реализации и все P0-зоны; предложены тесты на реальной истории; токены не раскрыты; пользовательские данные не изменены (кроме временных копий/изолированных серверов).

## 9. Ограничения и правила для GLM
- Не трогать Mac Studio и его модели; не печатать токены из `config.toml`; не удалять пользовательские данные/историю без бэкапа; для экспериментов использовать временные DATA/Documents и изолированный сервер/порт (как в replay-скрипте), либо бэкапить `$DATA/backups/`.
- Не перезаписывать `знания/*`, `ПАМЯТЬ_СЕССИИ.md`, `HANDOFF.md` без согласования; отчёт писать в отдельный файл.
- Учитывать, что исторические аудио, записанные во время старых багов, могут содержать повторные команды/обрывки — отличать баг текущего кода от артефакта старой записи; для чистых регрессий использовать свежие реальные промпты и replay с обёртками команд.
- Все команды неинтерактивные; не запускать/выгружать модели Mac Studio; MLX на 8731 можно использовать, но учитывать конкуренцию realtime-сессий.


## 10. Обновление после внедрения persistent `/v1/realtime` (2026-12-31, перед анализом GLM)

См. также более поздние документы: `план работы/ПЛАН_ПУЛА_MLX_ДЛЯ_ГЛМ5.md` (план пула MLX, обновлён после `ОТЧЁТ_ГЛМ5_ПУЛ_MLX.md`) и `план работы/ПЛАН_ВСЕЙ_СИСТЕМЫ_ДЛЯ_ГЛМ5.md` (сводный план всей системы для ревью, включая шайбу и Windows); раздел 2 этого файла частично устарел до перехода на persistent streaming.
- Live-путь сервера переведён с `/v1/audio/transcriptions/realtime` на `/v1/realtime?model=...&language=ru` (постоянная TinyASR `StreamingSession.feed()/step()`, manual commit), язык пропатчен в venv скриптом `server/scripts/patch_mlx_realtime_language.py`; старый partial-патч больше не используется live.
- В `MlxAsrStream`: дельты дают `Partial{preview_only:true}`, авторитетные снимки каждые ~260 мс — `Partial{preview_only:false}` для команд/preview, `finish()` шлёт `input_audio_buffer.commit` → `Commit`. Таймстемпы слов — по контрольным точкам дельт с компенсацией ~0.6 с задержки streaming.
- Replay 01a2ccd8 после перехода: PASS, 170 preview-обновлений мелкими порциями (~0.25 с), стоп ~1.56 с, финал совпал с историей (0.98), обрыва нет. `real_mlx` тесты зелёные.
- Остаётся для GLM: проверить стабильность эвристики задержки 0.6 с на разной речи/тишине (таймстемпы команд и обрезка), надёжность авторитетных partial-снимков для старта/стопа без Commit, качество partial-текста TinyASR и необходимость пула слотов (2 процесса MLX) для финального прохода/параллельных сессий, а также все ранее перечисленные P0–P2 зоны.
