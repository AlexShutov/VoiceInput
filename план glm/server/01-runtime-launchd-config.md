# Сервер 01 — Рантайм, установка, LaunchAgent, конфиг, модели, логи

## 1. Артефакт и установка

- Бинарник: `voice-input-server` (release, `aarch64-apple-darwin`), ставится в `~/Library/Application Support/VoiceInputServer/bin/voice-input-server` (или `/usr/local/bin/voice-input-server`; выбираем путь в Application Support, чтобы всё было в одном каталоге и не требовался root).
- Каталог данных: `~/Library/Application Support/VoiceInputServer/` (далее `$DATA`):
  ```
  $DATA/
    bin/voice-input-server
    config.toml              # 0600, содержит токены
    models/
      en-ru-uk.tzf           # распакованная модель (или .tzf.gz? TinyASR ждёт .tzf)
      silero_vad.onnx
      tinypar.tpar           # опционально
      manifest.json          # версия/ревизия/SHA-256/дата скачивания
    voiceinput.sqlite3       # БД (WAL: -wal, -shm рядом)
    audio/
      prompts/<prompt_id>/archive.flac|archive.wav
      prompts/<prompt_id>/asr_mono.wav
      tmp/
    logs/
      server.log.YYYY-MM-DD
    run/server.lock          # flock для single-instance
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
bind = "0.0.0.0"            # адрес привязки при lan_policy="always"
lan_policy = "always"        # "always" | "trusted_subnets" — вне доверенных сетей сервер слушает только 127.0.0.1 (поездка/отладка; Windows тогда не подключится)
trusted_subnets = []         # например ["192.168.1.0/24"]; адреса локальных интерфейсов проверяются при старте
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
engine = "tinyasr"
model = "en-ru-uk"           # имя папки/файла модели; en-ru-uk.tzf
model_revision = "pinned"    # в manifest.json фиксируется commit/SHA-256
threads = 2                  # tinyasr_set_threads(models, N); 2 достаточно для 1–2 потоков
stream_beam = 0              # 0 = default tinyasr для потокового режима (greedy), см. 02
final_beam = 4               # полный второй проход
low_cpu_streaming = true     # флаг low_cpu для стриминговых сессий
max_live_sessions = 2        # одновременно активных потоковых ASR-сессий
max_pending_jobs = 16        # очередь финальных проходов
default_language = "ru"
allowed_languages = ["ru", "en"]   # uk поддержан моделью, но в UI v1 не показываем
session_rotate_ms = 480000   # 8 мин: перезапуск live-сессии в тишине (см. 03)
silence_rotate_ms = 120000   # тишина > 2 мин → ротация сессии

[asr.bias]                    # context biasing для английских терминов в русских промптах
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
  "начало промпта", "начало промта", "начало промт", "начало промпт",
]
stop_commands = [
  "конец промпта", "конец промта", "конец промт", "конец промпт",
]
command_fuzzy_max_distance = 1   # Левенштейн для слова "промпта" и вариаций
command_match_window_tokens = 4
listen_when_no_puck_commands_enabled = false  # непрерывное прослушивание на встроенном микрофоне Mac по умолчанию выкл (приватность/батарея)
button_mode = "toggle"          # "toggle" (button.action="tap") | "hold" ("down"/"up") — информационно: сервер реагирует на action
button_long_press_ms = 2000     # долгое нажатие — локальное действие шайбы (cancel во время записи)
auto_stop_on_silence_ms = 30000   # страховка для режима команд (если не сказали "конец промпта")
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
fts_trigram = true             # вторая FTS5-таблица (trigram) для русских словоформ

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
text_resend_window_ms = 600000  # повторная доставка text после реконнекта клиента (pending/unknown младше этого окна)

[future]
ambient_enabled = false      # задел под Pi 5 хаб; в MVP false
```

Заметки по валидации:
- `pre_roll_ms_puck` ≤ 2000; `max_prompt_ms` ≤ 600000; `delay_samples_mic1_to_mic2` в пределах `max_abs_delay_samples`.
- `allowed_languages` ⊆ языков установленной модели (`tinyasr_lang_count/ tinyasr_lang`), иначе ошибка старта `language_unsupported`.
- `port` не совпадает с занятым (проверка bind, ошибка с понятным сообщением).
- При `bind=127.0.0.1` mDNS можно оставить (рекламируется локально, но Windows не достучится); предупредить в логе.
- `lan_policy="trusted_subnets"`: если ни один адрес локальных интерфейсов не входит в `trusted_subnets` — сервер привязывается только к `127.0.0.1` с предупреждением в логе и `/api/v1/status`; пустой `trusted_subnets` при этой политике — тоже только loopback.

## 5. Модели TinyASR

Источники: HuggingFace `TelegramMessenger/TinyASR` (файлы `models/en-ru-uk.tzf.gz`, `models/silero_vad.onnx.gz`, `models/tinypar.tpar.gz`) и/или репозиторий `dkaraush/tinyasr` (включает `models/`). Для воспроизводимости:
- Зафиксировать в `server/pinned-tinyasr.toml` (или `manifest.json`): git commit крейта `dkaraush/tinyasr`, URL и SHA-256 сжатых файлов + распакованных, дата. Скачивание только по HTTPS с проверкой SHA-256; распаковка gzip потоково на диск (без больших RAM-буферов); атомарная запись (`.tmp` → rename). Повторный запуск проверяет хэши; при несовпадении — ошибка `model_corrupt`.
- Требуемые файлы MVP: `en-ru-uk.tzf` (~распакованная модель INT4), `silero_vad.onnx` (обязателен для сессий/файлового прохода), `tinypar.tpar` (опционально, абзацы; по умолчанию включить если скачан). `tinylid.bin` — опционально (не используем в MVP для коротких команд).
- Загрузка в память: один раз при старте (в фоне до готовности? Рекомендуется: загрузить модель синхронно в blocking-потоке до открытия порта или открыть порт раньше и отвечать `asr_ready=false`/`asr_not_ready` до готовности; предпочтительно второе, чтобы не рвать соединения при старте; в `/status` видно `asr.ready`). Время загрузки модели — доли секунды–секунды; логировать.
- Проверка после загрузки: `tinyasr_lang_count` и список языков (должны включать ru, en); `tinyasr_chunk_ms`; логировать версию библиотеки `tinyasr_version()` (ожидается 10 для текущего API; зафиксировать в manifest).
- Модель и VAD загружаются через `tinyasr_load_file(asr_path, vad_path, err, err_len)` (C API) или соответствующий Rust API; пути в `$DATA/models/…`. Никаких сетевых обращений во время работы после первичного скачивания (модели локальны).
- Обновление модели — вручную (`models fetch --force`) при остановленном сервере или с рестартом LaunchAgent; в MVP без автообновления.

## 6. `doctor` и диагностика

`voice-input-server doctor` проверяет и печатает таблицу:
- версия бинарника/протокола, платформа/архитектура;
- наличие и права `config.toml`, валидность, наличие токенов (не печатать значения, только «set»);
- свободный порт 8720 / возможность bind на `0.0.0.0` и `127.0.0.1`; при `lan_policy="trusted_subnets"` — попадает ли текущая сеть в доверенные (иначе «только loopback»);
- наличие моделей, SHA-256, размеры, языки модели (если удаётся загрузить), ожидаемая версия tinyasr ABI;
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
- Метрики (внутренние счетчики в `/api/v1/status`): uptime, active ws clients/pucks, active prompt, prompts total, archive bytes, ASR jobs queued, average final pass ms (rolling), last error. Без внешних зависимостей (без Prometheus в MVP).
- Healthcheck для launchd не нужен (KeepAlive по exit); при зависании добавить watchdog-таймер на 5 с? В MVP не обязателен; предусмотреть позже.

## 8. Обновление/эксплуатация (Runbook)

- Обновление сервера: собрать release → `launchctl bootout` → заменить бинарник → `launchctl bootstrap`; БД миграции применяются при старте (вниз совместимы; бэкап БД перед обновлением: `sqlite3 .backup`).
- Бэкап: `$DATA/voiceinput.sqlite3` + `audio/` (rsync/Time Machine); модели можно перекачать.
- При переполнении диска: retention/ручная очистка `audio/` старше даты с сохранением БД; `storage_error` в статусе.
- Смена токена: остановить сервер, поменять `config.toml`, обновить клиентов/шайбу/Hermes, запустить.
- Перенос на другой Mac: скопировать `$DATA` (config/models/db/audio), поправить пути в LaunchAgent (имя пользователя), переустановить LaunchAgent.
