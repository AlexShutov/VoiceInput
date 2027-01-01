# Тестирование VoiceInput на реальной истории пользователя

## Что сохраняется (источники истины)
- Аудио: `~/Documents/voice/input/YYYY-MM-DD/<HHMMSS>_<prompt_id>.flac` (оригинал 48 кГц от mac-клиента / stereo 16 кГц от шайбы) и `<HHMMSS>_<prompt_id>_asr.wav` (16 кГц моно, вход второго прохода ASR). Файлы можно слушать и удалять вручную; удаление не ломает текст в БД.
- Распознанные тексты: SQLite `$DATA/voiceinput.sqlite3` (`transcripts.text` — финальный текст, `words_json` — слова с таймстампами, `model`, `source`; `prompts.asr_model`, `error_code`, `warnings_json`, пути аудио) и дневной `~/Documents/voice/input/YYYY-MM-DD/transcriptions.txt` (`[дата время] текст`, абзац на промпт; failed — маркер «не распознано»). `failed`-промпты тоже сохраняют аудио для отладки.
- Сырые live-тексты ASR (partial/final от MLX) исторически не хранились отдельно: replay-скрипт заново прогоняет историческое аудио через MLX/сервер и сохраняет все preview/финальные тексты в отчёт JSON/MD. Финальный сырой текст модели (до очистки команд) при необходимости получается прямым вызовом финального MLX-эндпоинта на `_asr.wav`.

## Скрипт: `server/scripts/replay_history.py`
Запуск (нужен python из MLX venv, там установлен `websockets`):
```bash
"$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python" server/scripts/replay_history.py --limit 5 --verbose
"$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python" server/scripts/replay_history.py --all-mic   # вся история mac_mic
"$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python" server/scripts/replay_history.py --prompt-id <uuid> --verbose
```
- По умолчанию поднимает **изолированный сервер** на `127.0.0.1:8721` с временными DATA/Documents и пустой БД (живая история/дневной файл не засоряются), переиспользует внешний MLX 8731 и текущий конфиг (токены копируются во временный config 0600). `--live` — прогон против живого сервера :8720.
- История выбирается из живой SQLite: `status=ready`, непустой `transcripts.text`, `source_kind=mac_mic` и `archive_source=client_upload` (реальные надиктовки пользователя); `--all` включает все источники, `--all-mic` — всю историю mac_mic.
- Для каждого промпта: берёт реальный `_asr.wav`, оборачивает командами активации/стопа (голос Milena, кэш в `/tmp/voiceinput-replay-cmds/`, фразы из конфига), отправляет через WS `/ws/puck` в режиме команд (фиктивный клиент-таргет присутствует, чтобы работал роутинг), собирает все `preview`/`recording.finalized` с таймингами.
- Проверки (FAIL): нет финализации; фразы-команды в preview или финале (точные вхождения нормализованных фраз); задержка стоп-фразы > `--max-stop-latency` (по умолчанию 6 с); первый preview появился почти одновременно с финалом при длительности >1.8 с (preview не live). Предупреждения (WARN): несколько финализаций на одном потоке (старое аудио может содержать повторные команды), немедленные повторы в preview, финальный текст отличается от исторического (сравнение по пересечению слов; старое аудио могло содержать фрагменты прошлых багов).
- Отчёты: `~/Library/Logs/VoiceInput/history-replay/report-YYYYMMDD-HHMMSS.json` и `.md` (все preview, финалы, тайминги, diff с историей). Exit code 1 при FAIL.

## Пайплайн (обязательный для любых изменений голосового пайплайна)
1. **Baseline до правки**: `replay_history.py --limit 5 --verbose` на текущем main; зафиксировать PASS/WARN.
2. **Внедрение**: сервер (`commands`, `finalize`, `engine`, `asr`), клиент (`preview`/вставка), команды/VAD/обрезка.
3. **Replay после правки**: `--limit 5`, затем `--all-mic` (вся история). Разобрать все FAIL и новые WARN; для реальных регрессий — чинить, для устаревших кривых исторических аудио — явно классифицировать в отчёте.
4. **Rust-тесты**: `protocol`: `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`; `server`: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` (полный прогон делать при остановленном живом mac-клиенте, чтобы его постоянный commands-поток не конкурировал с real_mlx-тестами); `mac-client`: `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test --lib` + `scripts/build_app.sh`.
5. **Живая проверка**: поле ввода в TextEdit/целевом приложении, "start prompt" → dictation → "end prompt": черновой текст появляется во время речи, не содержит команд, финал заменяет черновик без дублей, буфер обмена восстановлен, аудио и текст появились в `~/Documents/voice/input/<дата>/` и `transcriptions.txt`.
6. **Защита от регрессий**: на каждый найденный баг добавить unit/integration тест (например, `clean_final_strips_command_phrases_anywhere`, `fuzzy_misrecognized_first_command_word`, `glued_words_at_command_boundary`) и запись в `SESSION_MEMORY.md`. Синтетические фикстуры допустимы только как дополнение; основная проверка — реальная история.
7. **После пересоздания `mlx-venv`** применить `python3 server/scripts/patch_mlx_realtime_language.py` (обязательно: язык `en` для persistent `/v1/realtime`) и перезапустить MLX/супервизор; `patch_mlx_partials.py` — устаревший патч старого `/v1/audio/transcriptions/realtime`, для live не нужен.

## Известные подводные камни
- Текущий live-путь — persistent `/v1/realtime?language=en` (TinyASR `StreamingSession`, патч `patch_mlx_realtime_language.py`): дельты `preview_only=true`, авторитетные снимки ~260 мс `preview_only=false` для команд. Исторический `/v1/audio/transcriptions/realtime` с патчем `patch_mlx_partials.py` больше не используется; в старом пути `complete` с `is_partial=true` был снимком частичного буфера, а не финалом.
- Команды детектируются по авторитетным partial-снимкам (`preview_only=false`) и Commit; token-delta (`preview_only=true`) только для отображения, чтобы не плодить ложные старты/стопы.
- В режиме команд фразы-активатор/стоп вырезаются в любом месте текста (full/partial/fuzzy/склеенные слова); в hotkey/button-режиме команды не вырезаются.
- Если микрофон после пробуждения шумит/клиппит — перезагрузить Mac/проверить VoiceAmp/Voice Memos; не путать с багом обработки.
