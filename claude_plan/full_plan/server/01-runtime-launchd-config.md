# Сервер 01 — Рантайм, установка, LaunchAgent, конфиг, модели, логи

> **Редакция 2027-01-01 (Voice Lock):** в **B1** добавить секции конфига `[biometric]` (модель/пороги/окна/диагностика), `[biometric.enrollment]`, `[biometric.confirm]`, `[button]` (`ptt_threshold_ms=600`, `button_talk_on_usb=true`), `[archive]` (`mode="auto"`, `archive_puck_id`, `min_free_bytes`, `backfill_on_enable`, `delete_local_after_puck_ack`, `pushback_include_ref`, пауза во время промпта, polling) и модель `$DATA/models/biometric/campplus_voxceleb_v1.onnx` + manifest; см. `Biometric log/02_plan.md` §12, аудит `05_audit_2027-01-01.md`.

## 1. Артефакт и установка

- Бинарник: `voice-input-server` (release, `aarch64-apple-darwin`), ставится в `~/Library/Application Support/VoiceInputServer/bin/voice-input-server` (или `/usr/local/bin/voice-input-server`; выбираем путь в Application Support, чтобы всё было в одном каталоге и не требовался root).
- Каталог данных: `~/Library/Application Support/VoiceInputServer/` (далее `$DATA`):
  ```
  $DATA/
    bin/voice-input-server
    config.toml              # 0600, содержит токены
    models/
      manifest.json          # ревизия/SHA-256 весов TinyASR и mlx-audio, дата скачивания
      hf/                    # (опционально) закреплённая локальная копия пака en-ru-uk.tzf.gz
      en-ru-uk.tzf           # (только CPU-резерв) распакованная модель
      silero_vad.onnx        # (только CPU-резерв/серверный VAD)
      tinypar.tpar           # (только CPU-резерв; опционально)
    mlx-venv/                # Python 3.11+ venv с mlx-audio[stt,server] и mlx
    mlx-cache/               # HF_HOME/кэш весов для mlx-audio (или ~/.cache/huggingface)
    voiceinput.sqlite3       # БД (WAL: -wal, -shm рядом)
    audio/
      prompts/<prompt_id>/archive.flac|archive.wav
      prompts/<prompt_id>/asr_mono.wav
      tmp/
    logs/
      server.log.YYYY-MM-DD
      mlx-audio.log          # stdout/stderr супервизируемого MLX-сервера
    run/
      server.lock            # flock для single-instance
      mlx-audio.pid          # PID супервизируемого MLX-сервера (если запускает он)
  ```
- Установочные скрипты (создать при реализации): `server/scripts/install.sh` (собирает/копирует бинарник, создаёт $DATA, генерирует config с токенами если нет, ставит LaunchAgent, стартует), `scripts/fetch-models.sh` (скачивает модели с HF/репо, проверяет SHA-256, распаковывает), `scripts/uninstall.sh` (выгружает LaunchAgent, НЕ удаляет данные без флага `--purge`).
- Никакого root: LaunchAgent пользователя.

## 2. Автозапуск: LaunchAgent

Файл: `~/Library/LaunchAgents/com.alex.voiceinput.server.plist` (шаблон в `server/launchd/com.alex.voiceinput.server.plist`).

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>com.alex.voiceinput.server</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Users/alex/Library/Application Support/VoiceInputServer/bin/voice-input-server</string>
    <string>serve</string>
    <string>--config</string>
    <string>/Users/alex/Library/Application Support/VoiceInputServer/config.toml</string>
  </array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key><false/>
    <key>NetworkState</key><false/>
  </dict>
  <key>ThrottleInterval</key><integer>5</integer>
  <key>ProcessType</key><string>Standard</string>
  <key>WorkingDirectory</key><string>/Users/alex/Library/Application Support/VoiceInputServer</string>
  <key>StandardOutPath</key><string>/Users/alex/Library/Application Support/VoiceInputServer/logs/launchd.out.log</string>
  <key>StandardErrorPath</key><string>/Users/alex/Library/Application Support/VoiceInputServer/logs/launchd.err.log</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>RUST_LOG</key><string>info</string>
    <key>VOICEINPUT_DATA_DIR</key><string>/Users/alex/Library/Application Support/VoiceInputServer</string>
  </dict>
</dict>
</plist>
```

Команды управления (документировать в `docs/RUNBOOK.md`):
- установка/обновление: `launchctl bootout gui/$(id -u) ~/Library/LaunchAgents/com.alex.voiceinput.server.plist; launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.alex.voiceinput.server.plist`
- статус: `launchctl print gui/$(id -u)/com.alex.voiceinput.server`; логи: `tail -f "$DATA/logs/server.log.*"`.
- «при старте системы» = при входе пользователя в GUI-сессию (LaunchAgent). LaunchDaemon (root, до логина) не нужен: серверу нужны пользовательские пути и сеть, а шайба/клиенты работают при залогиненном пользователе. Отметить это как принятое решение.

### 2.1 Сон MacBook и «всегда включён»

Сервер должен держать MacBook бодрствующим, пока он включён дома (пользователь за Windows ПК). Варианты в конфиге `[power] keep_awake_on_ac = true`:
- Сервер создаёт IOKit power assertion (`IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleSystemSleep, kIOPMAssertionLevelOn, "VoiceInput hub")`) на время работы, если питание от сети; снимает при выходе/батарее. Это не даёт системе уснуть от простоя, но **закрытая крышка в clamshell без внешнего дисплея** всё равно усыпит MacBook: документировать «либо крышка открыта на столе, либо внешний дисплей, либо `pmset -a disablesleep 1` (вручную, требует sudo; предупредить о расходе батареи)». В дороге/на батарее assertion не держим или держим только во время записи (`keep_awake_while_recording=true`).
- При пробуждении MacBook сервер автоматически переподключает WS/HTTP; клиенты переподключаются по backoff.

### 2.3 Локальный MLX-сервер ASR и супервизор

- ASR выполняется отдельным процессом `$DATA/mlx-venv/bin/python -m mlx_audio.server --host 127.0.0.1 --port 8731 --max-loaded-models 1` (модель `TelegramMessenger/TinyASR`, пак `en-ru-uk`; при использовании streaming-сервера с VAD — серверный Silero VAD из `mlx-audio`). Слушает только loopback; Mac Studio не участвует.
- Запуск/супервизор делает `voice-input-server`: стартует процесс при старте (до/параллельно открытию порта 8720), пишет stdout/stderr в `$DATA/logs/mlx-audio.log`, хранит PID в `$DATA/run/mlx-audio.pid` и завершает его при своём SIGTERM (процесс-группа, SIGTERM→SIGKILL по таймауту).
- Health-check: периодический `GET http://127.0.0.1:8731/v1/models` (таймаут ~1–2 с) + прогрев загрузки модели (`POST /v1/models?model_name=TelegramMessenger/TinyASR`) до `asr.ready=true`; запросы к ASR с таймаутами; при недоступности/исключении процесса — перезапуск с экспоненциальным backoff (1→2→4…≤30 с), сброс счётчика после стабильной работы, защита от циклов рестартов и статус в `/api/v1/status` (`asr.ready`, `asr_backend`, `mlx_pid`, `mlx_restarts`, `mlx_last_error`, RSS/PID).
- Внешняя страховка: при желании отдельный LaunchAgent `com.alex.voiceinput.mlx` с `KeepAlive` (если процесс должен выживать независимо от Rust-сервера); основной вариант MVP — супервизор внутри Rust-сервера, чтобы один владелец конфигурации/модели и предсказуемый рестарт. Если MLX-сервер долго не поднимается — промпты не теряются: финальный проход повторяется после `ready` (аудио уже в буфере/$DATA); опционально CPU-fallback через тот же трейт.
- Смена модели: конфиг `[asr].mlx_model`/`mlx_pack`/`allowed_languages` и перезагрузка через `/v1/models` (load/unload/LRU); после смены — прогрев, проверка поддерживаемых языков/возможностей (streaming/timestamps/VAD) и health. Интерфейс `/v1/audio/transcriptions` и `/v1/realtime` единый для TinyASR/Whisper/Qwen3-ASR/Parakeet в `mlx-audio`.

### 2.2 Права macOS и локальная сеть

- Сервер — голый бинарник в LaunchAgent, без бандла: разрешение «Микрофон» ему не нужно (микрофон захватывает клиент), «Универсальный доступ» не нужен. Он слушает входящие соединения в LAN; macOS 15+ может показать запрос «Локальная сеть» для процесса/родителя при первом входящем контакте или при mDNS-регистрации. Если это станет проблемой — упаковать сервер в минимальный `.app`-бандл с `Info.plist` (`NSLocalNetworkUsageDescription`, `NSBonjourServices=[_voiceinput._tcp]`) и запускать бинарник из бандла через LaunchAgent. В плане предусмотреть оба варианта, начать с голого бинарника и проверить на машине.
- Брандмауэр macOS (если включён): разрешить входящие для бинарника (диалог при первом запуске) или добавить в исключения; документировать.

## 3. CLI-контракт

```
voice-input-server serve   [--config PATH]                 # основной режим (по умолчанию)
voice-input-server doctor  [--config PATH]                 # проверка окружения/прав/портов/моделей/БД/диска
voice-input-server models fetch [--force]                  # скачать/проверить модели по manifest
voice-input-server models list                             # показать установленные модели/языки/размеры/SHA
voice-input-server tokens generate                         # напечатать новые токены (не перезаписывая config)
voice-input-server db migrate                              # применить миграции (serve делает это сам)
voice-input-server db stats                                # количество промптов/размер аудио/последний seq
voice-input-server version                                 # версия сервера и протокола
```

- `serve`: логирование в stdout (launchd перенаправляет в `launchd.out.log`) + собственный файловый лог через `tracing-appender` (ротация по дням, хранить 14 дней); уровень из конфига/env.
- Single-instance: `flock` на `$DATA/run/server.lock`; если занят — выйти с кодом 0 и сообщением (второй экземпляр не нужен).
- Коды выхода: 0 — нормальный SIGTERM/выход; 1 — ошибка конфига/старта (launchd перезапустит с ThrottleInterval); 2 — ошибка валидации конфига (человекочитаемо в лог).
- Graceful shutdown по SIGTERM/SIGINT: stop accepting; отменить активные таймеры; финализировать активную запись с таймаутом 2 с (сохранить как `ready` с `truncated=true`, если есть аудио); закрыть WS кодом 4413; закрыть БД; отпустить assertion; выйти. Второй сигнал — немедленный выход.

## 4. Конфигурация (`config.toml`)

Полный контракт конфига (значения по умолчанию). Файл создаётся установщиком с правами `0600`; токены генерируются один раз (случайные ≥ 32 байта, base64url без padding). Валидация при старте: неизвестные ключи — предупреждение в лог, не ошибка; невалидные значения — ошибка старта с понятным сообщением.

```toml
# config.toml — VoiceInput server
version = 1

[server]
bind = "0.0.0.0"            # адрес привязки при lan_policy="always"; при поездке вручную можно "127.0.0.1"
lan_policy = "always"        # MVP: только always (D16); trusted_subnets не делаем
port = 8720
instance_name = "voiceinput" # mDNS instance
mdns_enabled = true
health_public = false        # /health без токена только с loopback

[auth]
puck_token   = "REPLACE_ME"
client_token = "REPLACE_ME"
hermes_token = "REPLACE_ME"

[paths]
# пусто = "$DATA" (~/Library/Application Support/VoiceInputServer)
data_dir = ""
models_dir = ""
audio_dir = ""
db_path = ""                 # пусто = $DATA/voiceinput.sqlite3
log_dir = ""

[asr]
engine = "mlx_audio"         # основной путь: "mlx_audio" | резерв/эталон: "tinyasr_cpu"
mlx_base_url = "http://127.0.0.1:8731"   # локальный mlx-audio.server на MacBook (не Mac Studio)
mlx_model = "TelegramMessenger/TinyASR"  # HF-репозиторий весов (кэшируется, закрепить ревизию/SHA)
mlx_pack = "en-ru-uk"        # пак TinyASR; в MVP язык всегда en (D21)
mlx_pinned_revision = "pinned"   # ревизия HF-репозитория/пака в manifest.json
mlx_final_beam = 4           # финальный полный проход (generate default beam=4)
mlx_stream_greedy = true     # live streaming: greedy (без beam)
mlx_request_timeout_ms = 120000  # таймаут финального прохода/загрузки
mlx_health_interval_ms = 2000    # период health-check супервизора
mlx_restart_backoff_ms = 1000    # старт backoff рестарта (экспоненциально до 30 с)
mlx_max_restarts_per_10min = 10  # защита от циклов рестартов
mlx_warmup_on_start = true   # прогреть загрузку модели до asr.ready=true
default_language = "en"
allowed_languages = ["en"]   # MVP: голос всегда en (D21); other languages — future hook/ручной выбор позже (пакет en-ru-uk)
max_pending_jobs = 16        # очередь финальных проходов
# --- CPU-эталон/резерв (tinyasr_cpu; не активен при engine="mlx_audio") ---
model = "en-ru-uk"           # имя папки/файла модели; en-ru-uk.tzf
model_revision = "pinned"    # в manifest.json фиксируется commit/SHA-256
threads = 2                  # tinyasr_set_threads(models, N); 2 достаточно для 1–2 потоков
stream_beam = 0              # 0 = default tinyasr для потокового режима (greedy), см. 02
final_beam = 4               # полный второй проход
low_cpu_streaming = true     # флаг low_cpu для стриминговых сессий
max_live_sessions = 2        # одновременно активных потоковых ASR-сессий (CPU-резерв)
session_rotate_ms = 480000   # 8 мин: перезапуск live-сессии в тишине (см. 03)
silence_rotate_ms = 120000   # тишина > 2 мин → ротация сессии

[asr.bias]                    # context biasing для английских терминов в английских промптах
keywords = []                 # например ["Docker", "React", "TypeScript", "API", "PostgreSQL"]
score = 1.5                   # tinyasr_score по умолчанию

[audio]
sample_rate = 16000
frame_ms = 20
channels_clients = 1
channels_puck = 2
max_frame_bytes = 4096
max_queued_audio_ms = 3000
max_stream_gap_ms = 2000
puck_mic_order = "left_mic1_right_mic2"

[beamform]
enabled = true
mode = "select_mic1"         # "select_mic1" (default до калибровки) | "delay_and_sum" | "select_best"
delay_samples_mic1_to_mic2 = 0.0   # калибруется per-puck; дробная задержка в сэмплах при 16 кГц; при 0.0 delay_and_sum не используется
max_abs_delay_samples = 8
calibration = "manual"       # "manual" | "gcc_phat_calibrate_on_start" (позже)

[dictation]
max_prompt_ms = 300000
pre_roll_ms_clients = 250
pre_roll_ms_puck = 1000
start_guard_ms = 50
end_guard_ms = 30
min_prompt_ms = 150
commands = [
  "start prompt", "начало промта", "начало промт", "начало промпт",
]
stop_commands = [
  "end prompt", "конец промта", "конец промт", "конец промпт",
]
auto_enter_commands = [
  "end prompt and enter", "конец промта и ввод", "конец промт и ввод", "конец промпт и ввод",
  "end prompt enter", "конец промта ввод", "конец промт ввод", "конец промпт ввод",
]
auto_enter_grace_ms = 450       # окно ожидания суффикса «и ввод» после короткого стопа; затем финал без Enter
command_fsm = "statig 0.4"      # конечный автомат команд Idle/Recording/Stopping/Finishing (библиотека statig, MIT)
command_fuzzy_max_distance = 1   # Левенштейн для слова "промпта" и вариаций
command_match_window_tokens = 4
listen_when_no_puck_commands_enabled = false  # режим ожидания голосовых команд (opt-in) на встроенном микрофоне Mac по умолчанию выкл (приватность/батарея)
button_mode = "toggle"          # "toggle" (button.action="tap") | "hold" ("down"/"up") — информационно: сервер реагирует на action
button_long_press_ms = 2000     # информационно/локально у шайбы; сервер поле не использует (принимается для совместимости)
auto_stop_on_silence_ms = 30000   # страховка для режима команд (если не сказали "end prompt")
auto_stop_on_max = true
source_lost_grace_ms_puck = 90000    # ожидание resume после обрыва потока шайбы (буфер 60 с + реконнект)
source_lost_grace_ms_client = 10000  # то же для клиентов
max_background_finalizations = 2     # одновременных финализаций; новый триггер сверх — error conflict

[routing]
default_zone = "mac"
auto_enabled_default = true
activity_heartbeat_timeout_ms = 5000     # клиент считается офлайн
switch_hysteresis_ms = 800               # новый клиент должен быть свежее текущего на эту величину
current_idle_before_switch_ms = 2000     # текущая цель должна простаивать не меньше
debounce_ms = 500
activity_fresh_ms = 5000                 # давность ввода, чтобы считать клиент активным
lock_target_on_recording = true
trigger_target_one_shot = true   # цель записи от локального триггера (кнопка шайбы/хоткей) — сам триггер, без pin
puck_zone_default = "mac"
prefer_puck_for_matching_zone = true

[storage]
prompts_dir = ""             # $DATA/audio/prompts
keep_asr_audio = true        # сохранять 16k mono WAV, ушедший в ASR
archive_audio_retention_days = 0   # 0 = бессрочно (можно задать, напр. 180)
text_retention_days = 0      # 0 = бессрочно
max_archive_bytes = 536870912     # 512 MiB на файл upload
max_archive_duration_ms = 3600000 # 60 мин
archive_mismatch_tolerance = 0.20
min_free_disk_mb = 2048      # предупреждение в лог/статус при меньшем свободном месте
flac_compression_level = 5
vacuum_on_start = false
fts_prefix = true            # D15: unicode61 + префиксный запрос ("токен"* для ≥3 символов); trigram-таблицы нет

[power]
keep_awake_on_ac = true
keep_awake_while_recording = true
assertion_reason = "VoiceInput hub"

[logging]
level = "info"               # error|warn|info|debug|trace
file_enabled = true
max_files = 14
log_transcripts = false      # тексты промптов не логировать в info

[http]
max_json_body_bytes = 1048576
max_upload_bytes = 536870912
request_timeout_ms = 30000
rate_limit_search_per_min = 120

[protocol]
version = 1
max_json_message_bytes = 16384
hello_timeout_ms = 2000
ping_interval_ms = 15000
client_idle_timeout_ms = 10000
puck_idle_timeout_ms = 60000
# text_resend_window_ms — удалено решением D20: повторная доставка text после реконнекта не делается

[future]
ambient_enabled = false      # future hook под Pi 5 хаб; в MVP false
```

Заметки по валидации:
- `pre_roll_ms_puck` ≤ 2000; `max_prompt_ms` ≤ 600000; `delay_samples_mic1_to_mic2` в пределах `max_abs_delay_samples`.
- `allowed_languages` ⊆ языков установленной модели (`tinyasr_lang_count/ tinyasr_lang`), иначе ошибка старта `language_unsupported`.
- `port` не совпадает с занятым (проверка bind, ошибка с понятным сообщением).
- При `bind=127.0.0.1` mDNS можно оставить (рекламируется локально, но Windows не достучится); предупредить в логе.
- `lan_policy="always"` (D16): сервер слушает `bind` (по умолчанию `0.0.0.0:8720`); `trusted_subnets` не используется; ручной `bind="127.0.0.1"` — для поездки/отладки (шайба тогда недоступна).

## 5. Модели TinyASR (скачивание с Hugging Face, кэш, закрепление)

Основной путь — **MLX-сервер `mlx-audio`**, который загружает оригинальные веса TinyASR с Hugging Face через `huggingface_hub`:
- Репозиторий `TelegramMessenger/TinyASR`, файл **`models/en-ru-uk.tzf.gz`** (~31.9 MiB; пак English, язык выбирается явно `en`). Для языка `en` скачивается один и тот же пак `en-ru-uk`; токен HF не нужен (публичный репо, Apache-2.0).
- Кэш: по умолчанию `~/.cache/huggingface/hub` (или `$DATA/mlx-cache` через `HF_HOME`/`HF_HUB_CACHE`); первый запуск требует интернет, далее офлайн. В манифесте (`$DATA/models/manifest.json`) закрепить: ревизию HF-репо/пака (`revision`/commit), SHA-256 файла `.tzf.gz`, версию `mlx-audio` и дату скачивания; уметь грузить локальный файл `.tzf.gz` из `$DATA/models/hf/` для офлайна и воспроизводимости; после скачивания — `HF_HUB_OFFLINE=1` (никаких сетевых обращений во время работы).
- Установка: `scripts/install.sh` создаёт `$DATA/mlx-venv` (Python ≥3.11) и ставит `mlx-audio[stt,server]` (MLX, FastAPI/uvicorn); `voice-input-server models fetch` префетчит выбранный пак и пишет манифест; `--force` — перекачать/перепроверить хэши. Проверка после старта сервера: `/v1/models` показывает загруженную модель; язык/пак проверить через запрос/конфиг (`allowed_languages ⊆ языков пака`).
- Серверный VAD для streaming-эндпоинта (если используется realtime с VAD) — отдельная модель `mlx-community/silero-vad` из `mlx-audio`; для финального прохода достаточно пака TinyASR.
- Сторонние одноразовые MLX-порты (`Axiomorph-TinyASR-en-ru-uk-MLX`, `joeynyc/TinyASR-MLX-*`, `AMAImediacom/TinyASR-MLX-fp16`) в MVP не используем: основной путь — встроенная поддержка TinyASR в `mlx-audio`.

CPU-эталон/резерв (`tinyasr_cpu`, если включён `engine="tinyasr_cpu"`):
- Источники: HuggingFace `TelegramMessenger/TinyASR` (файлы `models/en-ru-uk.tzf.gz`, `models/silero_vad.onnx.gz`, `models/tinypar.tpar.gz`) и/или репозиторий `dkaraush/tinyasr` (включает `models/`). Зафиксировать в `manifest.json`: git commit крейта `dkaraush/tinyasr`, URL и SHA-256 сжатых/распакованных файлов, дата; скачивание по HTTPS с проверкой SHA-256, потоковая распаковка gzip, атомарная запись; проверка хэшей при запуске (`model_corrupt` при несовпадении).
- Файлы: `en-ru-uk.tzf` (~распакованная INT4-модель), `silero_vad.onnx` (обязателен для сессий/файлового прохода), `tinypar.tpar` (опционально), `tinylid.bin` (опционально). Загрузка через `tinyasr_load_file`; проверить `tinyasr_lang_count`/языки (en), `tinyasr_chunk_ms`, версию ABI (`tinyasr_version()` ожидается 10); `asr.ready=false`/`asr_not_ready` до готовности.
- Обновление модели — вручную (`models fetch --force`) при остановленном сервере или с рестартом LaunchAgent; в MVP без автообновления.

## 6. `doctor` и диагностика

`voice-input-server doctor` проверяет и печатает таблицу:
- версия бинарника/протокола, платформа/архитектура;
- наличие и права `config.toml`, валидность, наличие токенов (не печатать значения, только «set»);
- свободный порт 8720 / возможность bind на `0.0.0.0` (и на `127.0.0.1`, если задан ручной bind); `lan_policy="always"`;
- наличие моделей, SHA-256, размеры, языки модели (если удаётся загрузить), ожидаемая версия tinyasr ABI (для CPU-резерва);
- MLX-сервер: порт 8731 на loopback, `GET /v1/models` отвечает, модель `TelegramMessenger/TinyASR` загружена/пак `en-ru-uk`, `mlx-audio` установлен в `$DATA/mlx-venv`, HF-кэш/локальная копия пака и SHA-256 в манифесте, версия `mlx-audio`/`mlx`, наличие `python`; статус процесса/рестартов;
- БД: файл существует, миграции применены, `PRAGMA integrity_check`, размер WAL;
- диск: свободное место ≥ `min_free_disk_mb`, права на запись в `audio/tmp`;
- mDNS: регистрация сервиса (попытка зарегистрировать/разрегистрировать);
- LaunchAgent: загружен ли (`launchctl print`), PID;
- power assertion статус, режим питания, крышка/сон (предупреждение про clamshell);
- сеть: список интерфейсов/IP, включён ли брандмауэр (предупреждение);
- тест записи/чтения маленького файла в tmp и SQLite.
`doctor` не меняет состояние (кроме временных проб).

## 7. Логирование и наблюдаемость

- `tracing` JSON или компактный текстовый формат с полями: `ts`, `level`, `module`, `event`, `conn_id`, `role`, `client_id`/`device_id`, `stream_id`, `prompt_id`, `code`, `duration_ms`. Токены/аудио/тексты — не логировать (кроме `logging.log_transcripts=true` на debug).
- Ротация: `tracing-appender` daily в `$DATA/logs/server.log.YYYY-MM-DD`, хранить 14 файлов; stdout — в `launchd.out.log` (можно отключить дублирование).
- Метрики (внутренние счетчики в `/api/v1/status`): uptime, active ws clients/pucks, active prompt, prompts total, archive bytes, ASR jobs queued, average final pass ms (rolling), last error, а также `asr.ready`, `asr_backend` (`mlx_audio`/`tinyasr_cpu`), `mlx_pid`, `mlx_restarts`, `mlx_last_error`, RSS/PID MLX-процесса. Без внешних зависимостей (без Prometheus в MVP).
- Healthcheck для launchd не нужен (KeepAlive по exit); watchdog MLX-сервера — обязательный таймер супервизора (health раз в `mlx_health_interval_ms`, рестарт с backoff, лог в `$DATA/logs/mlx-audio.log`). Для зависшего Rust-сервера предусмотреть позже отдельный watchdog-таймер на 5 с.

## 8. Обновление/эксплуатация (Runbook)

- Обновление сервера: собрать release → `launchctl bootout` → заменить бинарник → `launchctl bootstrap`; БД миграции применяются при старте (вниз совместимы; бэкап БД перед обновлением: `sqlite3 .backup`).
- Бэкап: `$DATA/voiceinput.sqlite3` + `audio/` (rsync/Time Machine); модели можно перекачать.
- При переполнении диска: retention/ручная очистка `audio/` старше даты с сохранением БД; `storage_error` в статусе.
- Смена токена: остановить сервер, поменять `config.toml`, обновить клиентов/шайбу/Hermes, запустить.
- Перенос на другой Mac: скопировать `$DATA` (config/models/db/audio), поправить пути в LaunchAgent (имя пользователя), переустановить LaunchAgent.
