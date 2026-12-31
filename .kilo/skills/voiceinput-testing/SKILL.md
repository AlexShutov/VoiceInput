---
name: voiceinput-testing
description: Регрессионное тестирование VoiceInput на реальной истории пользователя (аудио из ~/Documents/voice/input + распознанные тексты из SQLite/дневного transcriptions.txt): replay_history.py, проверка команд, preview, обрезки и задержек. Использовать перед/после любых изменений голосового пайплайна, команд, VAD, ASR, preview и клиентской вставки.
---

# VoiceInput testing on real history

## Данные истории (уже сохраняются)
- Аудио: `~/Documents/voice/input/YYYY-MM-DD/<HHMMSS>_<prompt_id>.flac` (оригинал 48 кГц от mac-клиента / stereo 16 кГц от шайбы) и `<HHMMSS>_<prompt_id>_asr.wav` (16 кГц моно для ASR).
- Тексты: SQLite `~/Library/Application Support/VoiceInputServer/voiceinput.sqlite3`, таблицы `prompts`/`transcripts` (`text`, `words_json`, `model`, `source`) + дневной `~/Documents/voice/input/YYYY-MM-DD/transcriptions.txt` (таймстамп + абзац на промпт). Сырые live-тексты модель выдаёт заново при replay и сохраняются в отчёте скрипта.

## Обязательный пайплайн (полный — `знания/тестирование.md`)
1. Перед изменением голосовой логики сними baseline: `"$HOME/Library/Application Support/VoiceInputServer/mlx-venv/bin/python" server/scripts/replay_history.py --limit 5 --verbose`.
2. Внедряй изменение; синтетические фикстуры (`server/tests/fixtures`, `say`) — только дополнительно, не вместо истории.
3. После изменения прогони `--limit 5`, затем `--all-mic` (вся история mac-клиента); разбери PASS/FAIL и предупреждения (`report-*.md/json` в `~/Library/Logs/VoiceInput/history-replay/`).
4. Прогони Rust-тесты (`protocol`/`server`/`mac-client`) и живую проверку в TextEdit/поле ввода; при баге добавь regression-тест и запись в память.
5. Проверяй: нет фраз-команд («начала/начало промпта», «конец промпта») в preview и финале, preview появляется до финализации, стоп-фраза останавливает запись ≤ ~6 с, финал не дублирует команды, текст близок к историческому.
