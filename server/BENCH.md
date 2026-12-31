# TinyASR / MLX — закрепление модели и замеры на MacBook Pro 14″ M1 Pro

Дата замеров: 2026-12-31. Машина: Apple M1 Pro (MacBookPro18,3), 8 ядер (6P+2E), 16 ГБ RAM, macOS. ASR: отдельный локальный `mlx-audio.server` на `127.0.0.1:8731` (Metal GPU).

## Закреплённая модель (манифест `$DATA/models/manifest.json`)

| Поле | Значение |
|---|---|
| HF repo | `TelegramMessenger/TinyASR` |
| HF revision (commit) | `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239` (2026-12-29) |
| Пакет | `en-ru-uk` |
| Файл пака | `models/en-ru-uk.tzf.gz` |
| Размер пака | `33 400 935` байт (33.4 МБ) |
| SHA-256 пака (gz) | `5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53` |
| runtime SHA-256 (HF manifest) | совпадает с SHA-256 пака |
| checkpoint SHA-256 (HF manifest) | `e5c47d158af0c31fe0dde7471876b967f6b0cadb99964caa9e2e3108dc72f461` |
| Языки пака | `en`, `ru`, `uk` (в MVP голос всегда `ru`, D21) |
| `mlx-audio` | `0.6.13`, git commit `264110a753ae37f31c6813e23ee1ed5ea90e5326` |
| Локальная копия пака | `$DATA/models/hf/en-ru-uk.tzf.gz` |
| HF-кэш | `$DATA/mlx-cache` (`HF_HOME`/`HF_HUB_CACHE`) |

Важно: PyPI-wheel `mlx-audio==0.6.13` не содержал поддержку TinyASR (`mlx_audio/stt/models/tinyasr` появился в upstream main); venv обновлён из git на закреплённый commit. Если venv пересоздаётся:

```bash
GIT_TERMINAL_PROMPT=0 "$DATA/mlx-venv/bin/pip" install --no-deps --force-reinstall \
  "git+https://github.com/Blaizzy/mlx-audio.git@264110a753ae37f31c6813e23ee1ed5ea90e5326"
```

Важно (live-preview, обновлено): live-поток сервера теперь использует **`/v1/realtime?model=TelegramMessenger/TinyASR&language=ru`** — постоянную `StreamingSession` TinyASR (`feed()` + инкрементальный `step()`), которая отдаёт токены по мере речи без передекодирования всего буфера. Для этого установленный в venv `mlx_audio/server.py` пропатчен скриптом `server/scripts/patch_mlx_realtime_language.py` (передаёт `language` из query в `create_streaming_session`, бэкап рядом). Ранее применённый `server/scripts/patch_mlx_partials.py` (повторные partial каждые ~1.4 с в старом `/v1/audio/transcriptions/realtime`) больше не используется live-путём, но безвреден. При пересоздании venv применить оба скрипта и перезапустить MLX. Замер на реальном длинном промпте 01a2ccd8: 170 preview-обновлений, текст растёт по мере речи (~каждые 0.25 с), стоп-фраза ~1.5 с, без обрыва.

## Фактические API MLX-адаптера

- **Финал**: `POST /v1/audio/transcriptions` (multipart WAV 16 кГц моно, `language=ru`, `response_format=verbose_json`, `word_timestamps=true`). Поля `beam_size` в форме нет, но `TinyASR.generate()` по умолчанию использует `beam_size=4` — это и есть полный второй проход `beam=4`.
- **Live**: WS `/v1/audio/transcriptions/realtime` (`model`, `language=ru`, `sample_rate=16000`, `streaming=true`); сервер шлёт PCM чанками по 60 мс (кратно 30 мс кадрам WebRTC VAD). Дельты идут как preview-подсказки; команды/обрезка работают по финальному complete-тексту с приближёнными пропорциональными таймстампами слов и дополнительной очисткой финального текста от просочившихся фраз-команд. `StreamingSession` TinyASR использует greedy-декодирование.
- `/v1/realtime` (OpenAI-совместимый) для TinyASR всегда открывает streaming-сессию с языком по умолчанию `en` из пака, поэтому для `ru` не используется.

## Замеры (release, M1 Pro, Metal GPU)

Команда:

```bash
cd server
cargo test --release --test real_mlx real_mlx_bench -- --ignored --nocapture
```

| Сценарий | Длительность аудио | Средняя латентность | min / max | RTFx (avg) | Текст |
|---|---:|---:|---:|---:|---|
| final `ru_short.wav` (beam=4) | 834 мс | **64 мс** | 59 / 75 мс | **12.99×** | «Открой файл.» |
| final `ru_prompt.wav` (beam=4) | 2413 мс | **121 мс** | 105 / 157 мс | **19.88×** | «Открой файл настройки, сохрани изменения.» |
| streaming `ru_prompt.wav` (greedy) | 2413 мс | **297 мс** | — | **8.12×** | «Открой файл настройки сохрани …» |

Дополнительно в ходе прогонов (debug/release тесты):

- Первый прогрев модели: **6.49 с** (включая первое скачивание пака 33.4 МБ); повторный прогрев из кэша: **0.65 с**.
- RSS процесса `mlx-audio.server`: ~**200–225 МБ** после прогрева/нагрузки; в покое после тестов ~34 МБ.
- RSS Rust-сервера в простое: ~**15 МБ**; сервер держит `PreventUserIdleSystemSleep` assertion «VoiceInput hub» на AC (проверено `pmset -g assertions`).
- Сквозной e2e (реальный MLX + сервер + реальный mac-клиент + эмулятор шайбы, команды «начало промпта … конец промпта»): финальный текст «Открой файл настроек.», длительность промпта ~2.12 с, архив FLAC stereo 16 кГц + `asr_mono.wav`, слова с таймстампами, поиск FTS5 и Range/ETag работают.

## Фикстуры

`server/tests/fixtures/{ru_prompt,ru_commands,ru_short}.wav` — синтезированы на macOS `say -v Milena` и сконвертированы в 16 кГц моно PCM16 (`afconvert`/`ffmpeg`); в репозитории лежат небольшие WAV (30–135 КБ), веса модели не коммитятся.
