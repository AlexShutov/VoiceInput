# Сервер 05 — Архив (FLAC/WAV), SQLite/FTS5, retention, API для Hermes

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы «Хранить архив на шайбе» — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.


## 1. Хранилище аудио

### 1.1 Структура каталогов

```
$DATA/audio/
  prompts/
    <prompt_id>/
      archive.flac        # канонический архив (lossless): сначала из потока, потом может быть заменён client_upload
      archive.wav         # альтернатива, если клиент загрузил WAV (или храним как есть; см. ниже)
      asr_mono.wav        # 16 кГц моно PCM16, ушедшее в распознавание (если keep_asr_audio)
  tmp/
    <prompt_id>.upload.tmp
    <prompt_id>.flac.tmp
    <prompt_id>.wav.tmp
```

Правила:
- Все записи — атомарно: писать в `audio/tmp/<...>.tmp` на том же томе, `fsync` файла, `rename` в целевую папку; при ошибке — удалить tmp. Папка промпта создаётся заранее.
- При старте сервер удаляет «сиротские» файлы в `audio/tmp` старше 24 ч (кроме `audio/tmp/<prompt_id>/` промптов с `storage_error` — они хранятся 7 дней на восстановление).
- `archive.flac`/`archive.wav` — ровно один канонический файл на промпт (путь в БД + meta). Если клиент загрузил WAV, храним его как `archive.wav` и удаляем старый `archive.flac` (или конвертируем WAV→FLAC без потерь и храним FLAC? Проще и меньше диска: сконвертировать WAV PCM в FLAC тем же `flacenc` без потерь и хранить только `archive.flac`, сохранив исходные параметры sample_rate/channels/bits. Решение: **всегда нормализуем канонический архив к FLAC без потерь** (PCM16/PCM24 → FLAC с теми же sample_rate/channels/bits), независимо от того, пришёл ли upload как FLAC или WAV; если пришёл уже FLAC — сохраняем как есть после валидации (без перекодирования, чтобы не тратить CPU и сохранить бит-в-бит; проверить, что FLAC валиден и параметры в пределах). Если пришёл WAV — кодируем в FLAC на лету (потоково) и удаляем tmp WAV. Итог: канонический файл всегда `archive.flac` (кроме случая, когда клиент прислал WAV, а кодирование не удалось — тогда fallback на серверный потоковый архив).
- Fallback-архив из потока:
  - шайба: `archive.flac` из `raw_stereo_16k` (stereo, 16 кГц, 16 бит) — кодируется сразу в `finalize` до ответа `recording.finalized` (быстро; 5 мин stereo = 19.2 МБ PCM → FLAC за доли секунды на M1 Pro; делать в blocking-потоке).
  - клиенты: `archive.flac` из моно 16 кГц потока (16 кГц mono 16 бит).
- `asr_mono.wav`: минимальный WAV (RIFF PCM16, 16 кГц, моно) из обрезанного промпта; пишется всегда, если `keep_asr_audio=true` (по умолчанию). Полезен для отладки/повторного распознавания. Если `keep_asr_audio=false` — не пишем, в БД `asr_audio_path=NULL`.

### 1.2 Кодирование FLAC (`archive/flac.rs`)

```rust
pub struct FlacEncodeSpec {
    pub sample_rate: u32,      // 16000..96000 (для стрима 16000)
    pub channels: u8,          // 1|2
    pub bits_per_sample: u8,   // 16 (24 — при загрузке 24-бит PCM; кодировать в 24-бит FLAC)
}
pub fn encode_pcm16_to_flac_file(
    spec: &FlacEncodeSpec,
    pcm_interleaved_i16: &[i16],   // или поток чанков через callback
    out_path: &Path,
    compression_level: u8,         // 0..8 (конфиг flac_compression_level=5)
) -> Result<FlacInfo, ArchiveError>;

pub struct FlacInfo {
    pub sample_rate: u32, pub channels: u8, pub bits: u8,
    pub total_samples: u64, pub duration_ms: u64,
    pub size_bytes: u64, pub sha256: String,
}
```
- Использовать `flacenc` (pure Rust). Проверить поддержку нужной разрядности/каналов и API при старте кодинга; при ограничениях — кодировать только 16 бит, а 24-битный upload хранить как WAV (без потерь) — допустимо; зафиксировать выбранный вариант в коде и тестах. Альтернатива: вызывать `flac`/`ffmpeg` CLI нельзя (лишняя зависимость; pure Rust предпочтительно).
- Писать чанками (например, по 8192 сэмплов на канал), чтобы не держать второй большой буфер; `sha256` считать параллельно при записи файла (`Sha256` обновляется по мере вывода байтов — проще после записи прочитать файл потоково и посчитать хэш; файл ≤ 512 МиБ, читать чанками 1 МиБ).
- `FlacInfo.duration_ms = total_samples * 1000 / sample_rate`.
- Для upload FLAC (без перекодирования): валидировать через `claxon` метаданные STREAMINFO (sample_rate, channels, bits, total_samples), проверить `total_samples > 0`; прочитать весь файл потоково для sha256; если `total_samples` отсутствует/0 (streaminfo не заполнен) — вернуть `bad_audio` или декодировать для подсчёта (предпочтительно требовать корректный FLAC).

### 1.3 Парсинг/валидация upload (`archive/wav.rs`, `archive/mod.rs`)

Upload принимает один файл (WAV PCM или FLAC). Потоково писать тело запроса в `audio/tmp/<id>.upload.tmp`, считая байты (лимит `max_archive_bytes`, при превышении — `payload_too_large`, удалить tmp) и sha256. После приёма:
1. Определить формат по первым байтам (`RIFF....WAVE` → WAV; `fLaC` → FLAC) — Content-Type может быть неточным; ориентироваться на magic, при несоответствии — `bad_audio`/`unsupported_media_type`.
2. **WAV**: разобрать RIFF-чанки потоково (не читая весь файл в память): `fmt ` (audio_format=1 PCM; channels 1..2 (допустимо до 8? ограничим 1..2 в MVP для простоты, иначе 400 `bad_audio`), sample_rate 8000..96000, bits 16 или 24), `data` (размер). Отклонить compressed/float/ADPCM (`audio_format != 1`), неизвестные битности. Параметры и длительность: `frames = data_size / (channels * bits/8)`, `duration_ms`. Проверить лимиты (`max_archive_duration_ms` 60 мин). Затем закодировать PCM→FLAC (`flacenc`; для 24 бит — поддержка проверить; если нет — сохранить как `archive.wav` и пометить `archive_codec="wav"`, это допустимо контрактом API).
3. **FLAC**: `claxon` metadata STREAMINFO; проверить channels 1..2 (MVP; больше — 400), bits 16/24, sample_rate 8000..96000, duration ≤ лимит. Файл уже канонический — переместить tmp в `audio/prompts/<id>/archive.flac` (atomic rename).
4. Сверка с промптом: `duration_ms` загруженного файла vs `prompts.duration_ms` (по потоку записи): если `|Δ|/stream_duration > archive_mismatch_tolerance (0.20)` → `archive_mismatch=true` (warning; всё равно сохраняем — пользователь мог загрузить с другим пре-роллом/тишиной; в ответе поле). Статус промпта: upload принимается **только** при `status=ready` (после `recording.finalized`); для `processing`/`cancelled`/`failed` → 409 `conflict`, клиент повторяет запрос через 1 с (до 3 раз) после `recording.finalized`. Никакого `pending_upload`/перекладывания tmp при `processing` нет — гонка с `finalize` исключена порядком «серверный архив → PUT заменяет». Замена присваивает промпту новый `updated_seq`. Зафиксировать в коде/тестах.
5. Идемпотентность: если `sha256` совпадает с текущим `archive_sha256` → 200 без замены. Иначе заменить атомарно: новый файл в `tmp`, rename поверх `archive.flac`, старый удалить (на POSIX rename атомарен). Обновить БД в транзакции (`archive_source='client_upload'`, новые метаданные). Если запись в БД не удалась после rename — откатить сложно; порядок: записать новый файл под временным именем в папке промпта, обновить БД (путь/мета) в транзакции, затем удалить старый/переименовать? Для простоты: держать каноническое имя `archive.flac`; делать `rename(tmp, archive.flac)` затем транзакцию БД; при сбое БД — при старте reconciliation (сверить файл/хэш с БД; можно пересчитать). В плане отметить reconciliation-задачу при старте (сверить наличие файлов и БД, удалить осиротевшие tmp; не удалять данные пользователя без нужды).

### 1.4 Контракт `ArchiveManager`

```rust
pub struct ArchiveManager { pub cfg: Arc<Config>, pub db: Arc<Db> }
impl ArchiveManager {
    /// Сохранить серверный архив из потока (вызывается в finalize до записи БД).
    pub async fn write_stream_archive(&self, prompt_id: &PromptId,
        mono: &[f32], raw_stereo: Option<&[i16]>, keep_asr_audio: bool)
        -> Result<ArchiveAssets, ArchiveError>;
    /// Принять upload от клиента (HTTP PUT); вернуть итоговые метаданные.
    pub async fn accept_upload(&self, prompt_id: &PromptId, body: UploadBody,
        content_type: Option<&str>, expected_sha: Option<&str>)
        -> Result<ArchiveUploadResult, ArchiveError>;
    pub async fn delete_audio(&self, prompt_id: &PromptId) -> Result<(), ArchiveError>;
    pub fn path_archive(&self, prompt_id: &PromptId) -> PathBuf;
    pub fn path_asr(&self, prompt_id: &PromptId) -> PathBuf;
}
pub struct ArchiveAssets {
    pub archive: AssetMeta,     // codec=flac, source=server_stream, ...
    pub asr_mono: Option<AssetMeta>,
}
pub struct AssetMeta {
    pub role: AssetRole,        // Archive | AsrMono
    pub codec: String,          // "flac"|"wav"
    pub sample_rate: u32, pub channels: u8, pub bits: u8,
    pub duration_ms: u64, pub size_bytes: u64, pub sha256: String,
    pub source: String,         // "server_stream"|"client_upload"
    pub path_rel: String,
}
```
`UploadBody` — поток байтов с лимитом (axum body stream); `accept_upload` пишет tmp потоково, не собирая 512 МиБ в памяти (важно для памяти на M1 Pro).

## 2. SQLite: схема, миграции, репозиторий

Файл: `$DATA/voiceinput.sqlite3`. Настройки соединения при открытии:
```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
PRAGMA temp_store = MEMORY;
```
Один writer (актор `DbActor` или mutex), отдельные read-only пулы для HTTP-чтения (или одно соединение под `RwLock` — при нагрузке Hermes лучше read-pool из 2–4 соединений). Миграции: таблица `schema_migrations`, файлы `migrations/001_init.sql`, применяются в транзакции при старте; версия проверяется в `/status`.

### 2.1 DDL (001_init.sql)

```sql
CREATE TABLE IF NOT EXISTS schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS clients (
  client_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  os TEXT NOT NULL CHECK (os IN ('macos','windows')),
  zone TEXT NOT NULL,
  app_version TEXT,
  first_seen_ms INTEGER NOT NULL,
  last_seen_ms INTEGER NOT NULL,
  last_ip TEXT
);

CREATE TABLE IF NOT EXISTS pucks (
  device_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  hardware TEXT,
  fw_version TEXT,
  zone TEXT NOT NULL,
  muted INTEGER NOT NULL DEFAULT 0,
  first_seen_ms INTEGER NOT NULL,
  last_seen_ms INTEGER NOT NULL,
  last_battery_percent INTEGER,
  last_battery_charging INTEGER,
  last_ip TEXT
);

CREATE TABLE IF NOT EXISTS prompts (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,          -- курсор Hermes
  updated_seq INTEGER NOT NULL DEFAULT 0,         -- монотонный счётчик изменений (курсор обновлений Hermes)
  id TEXT NOT NULL UNIQUE,                        -- UUID v7
  kind TEXT NOT NULL DEFAULT 'dictation',         -- 'dictation' | 'ambient' (future)
  status TEXT NOT NULL,                           -- 'recording'|'processing'|'ready'|'failed'|'cancelled'
  truncated INTEGER NOT NULL DEFAULT 0,           -- 1: финализировано с усечением (source_lost, лимит длины)
  created_at_ms INTEGER NOT NULL,
  started_at_ms INTEGER NOT NULL,
  ended_at_ms INTEGER,
  duration_ms INTEGER,
  language TEXT NOT NULL,
  source_kind TEXT NOT NULL,                      -- 'puck'|'mac_mic'|'win_mic'|'ambient_node'(future)
  source_id TEXT NOT NULL,
  target_client_id TEXT,
  target_zone TEXT,
  activation TEXT NOT NULL,                       -- 'commands'|'button'|'hotkey'|'ambient'
  delivery_status TEXT NOT NULL DEFAULT 'pending',-- 'pending'|'delivered'|'failed'|'unknown'|'no_target'|'not_required'
  delivery_error TEXT,
  delivered_at_ms INTEGER,
  delivery_method TEXT,
  archive_source TEXT,                            -- 'server_stream'|'client_upload'|NULL
  archive_path TEXT,                              -- относительно $DATA, напр. audio/prompts/<id>/archive.flac
  archive_codec TEXT,                             -- 'flac'|'wav'
  archive_sample_rate INTEGER,
  archive_channels INTEGER,
  archive_bits INTEGER,
  archive_duration_ms INTEGER,
  archive_size_bytes INTEGER,
  archive_sha256 TEXT,
  archive_mismatch INTEGER NOT NULL DEFAULT 0,
  asr_audio_path TEXT,
  asr_model TEXT,
  asr_transcript_source TEXT,                     -- 'final_pass'|'live_fallback'
  error_code TEXT,
  warnings_json TEXT,
  metadata_json TEXT,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_prompts_status_seq ON prompts(status, seq);
CREATE INDEX IF NOT EXISTS idx_prompts_created ON prompts(created_at_ms);
CREATE INDEX IF NOT EXISTS idx_prompts_target ON prompts(target_client_id, created_at_ms);
CREATE INDEX IF NOT EXISTS idx_prompts_source ON prompts(source_kind, source_id, created_at_ms);

CREATE TABLE IF NOT EXISTS transcripts (
  id TEXT PRIMARY KEY,                            -- UUID v7
  prompt_id TEXT NOT NULL UNIQUE REFERENCES prompts(id) ON DELETE CASCADE,
  model TEXT NOT NULL,                            -- 'tinyasr'
  language TEXT NOT NULL,
  text TEXT NOT NULL,
  words_json TEXT,                                -- [{text,start_ms,end_ms},...]
  source TEXT NOT NULL,                           -- 'final_pass'|'live_fallback'
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_transcripts_language ON transcripts(language);

-- Полнотекстовый поиск (standalone FTS5; синхронизируется вручную в той же транзакции, что и transcripts)
CREATE VIRTUAL TABLE IF NOT EXISTS prompts_fts USING fts5(
  prompt_id UNINDEXED,
  text,
  tokenize = 'unicode61 remove_diacritics 2'
);

CREATE INDEX IF NOT EXISTS idx_prompts_updated_seq ON prompts(updated_seq);

CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
```

Замечания:
- FTS5: одна таблица `prompts_fts` (`unicode61`, D15). Без стемминга: поиск по началу слова через префиксный запрос (для токенов ≥3 символов сервер строит `"токен"*`; «открыл» → «открыла»; «открой» ≠ «открыл» — это не триггер и не морфология). Trigram-таблицы нет; сниппет/ранжирование всегда по `prompts_fts` (`bm25(prompts_fts)`).
- Вставка/обновление транскрипта: в той же транзакции `INSERT OR REPLACE INTO transcripts ...` + `DELETE FROM prompts_fts WHERE prompt_id=?` + `INSERT INTO prompts_fts(prompt_id,text) VALUES(?,?)`. Один транскрипт на промпт в MVP.
- `words_json`: массив слов с `start_ms`/`end_ms` (целые мс относительно начала промпта; из TinyASR `start_s`/`end_s` × 1000, округление). Для очень длинных промптов ≤ 5 мин — размер приемлем (сотни слов).
- `metadata_json`: версия протокола, id сессий, `discontinuities`, `trim_warnings`, `archive_mismatch_reason`, версия модели/ревизия, `client_app_version`, задержки (recording→final ms) и т.п. Гибкое поле для будущего.
- При `recording` промпт создавать сразу (status recording, seq уже выделен) или вставлять только при финализации? Курсор Hermes видит только ready, поэтому можно вставлять при финализации с `seq` монотонным по времени завершения. Но `prompt_id` нужен клиенту в `recording.started` и для папки; БД-запись можно создать при старте (status recording) — тогда seq растёт по времени старта; Hermes фильтрует status=ready; если промпт failed/cancelled — seq остаётся «дыркой» для курсора? Курсор Hermes `since_seq` по странице ready: если между ready-промптами есть failed с большим seq, курсор прыгает на max seq ready в странице и failed пропускается — ок; но если failed имеет seq меньше следующего ready — он не нужен. Если промпт создаётся при старте и остаётся failed, курсор по ready-странице корректно движется (следующий ready имеет больший seq). Хорошо, создаём запись при старте записи (recording) и обновляем при финализации; это также даёт промпту seq сразу и позволяет сохранить метаданные при сбое. При отмене — status cancelled. При пустой записи промпт (строка создаётся при подтверждённом старте) помечается `cancelled` (`empty_audio`), без аудио.
- **Восстановление при старте**: после crash/kill -9 строки `status='recording'` → `failed`, `error_code='server_restart'`; `status='processing'` → если в `audio/prompts/<id>/` есть готовый `asr_mono.wav`/архив и транскрипт — дозавершить финализацию, иначе `failed(server_restart)`; `delivery_status='pending'` → `unknown`, `delivery_error='server_restart'`; затем reconciliation файлов. Тест на «убить во время записи/финализации».
- `updated_seq`: монотонный счётчик в `settings` (key `updated_seq_counter`), инкрементируется в той же транзакции, что и изменение промпта (финализация → `ready`, изменение `delivery_status`, замена архива, обновление транскрипта); `list_prompts(q.since_updated_seq)` возвращает промпты любого статуса по `updated_seq ASC`; при переданном `since_updated_seq` фильтр `status` не применяется (по умолчанию `all`); `next_since_updated_seq` = максимальный отданный `updated_seq` или прежний курсор при пустой странице. Несколько изменений между опросами отдают последнее состояние один раз; первый вызов с 0 отдаёт все `updated_seq>0` (Hermes дедуплицирует/ставит курсор после первичной синхронизации).
- `prompts.id` — UUID v7 генерировать библиотекой `uuid` (feature v7) или своей функцией; проверить сортируемость.

### 2.2 Контракт `Db`

```rust
pub struct Db { /* writer actor + read pool */ }
impl Db {
    pub async fn migrate(&self) -> Result<()>;
    pub async fn insert_prompt_recording(&self, rec: NewPrompt) -> Result<PromptRow>;
    pub async fn finalize_prompt(&self, fin: PromptFinalizeWrite) -> Result<PromptDto>;
    pub async fn mark_prompt_cancelled(&self, id: &PromptId, reason: &str) -> Result<()>;
    pub async fn update_delivery(&self, id: &PromptId, status: DeliveryStatus, error: Option<&str>, method: Option<&str>) -> Result<()>;
    pub async fn replace_archive_meta(&self, id: &PromptId, meta: &AssetMeta, mismatch: bool) -> Result<()>;
    pub async fn get_prompt(&self, id: &PromptId) -> Result<Option<PromptDto>>;
    pub async fn list_prompts(&self, q: PromptQuery) -> Result<PromptPage>;
    pub async fn search(&self, q: SearchQuery) -> Result<SearchPage>;
    pub async fn upsert_client(&self, c: ClientRow) -> Result<()>;
    pub async fn upsert_puck(&self, p: PuckRow) -> Result<()>;
    pub async fn stats(&self) -> Result<DbStats>;
    pub async fn retention_cleanup(&self, policy: &RetentionPolicy) -> Result<RetentionReport>;
}
```
`PromptQuery`, `PromptPage`, `PromptDto`, `SearchQuery`, `SearchPage` — из крейта `voiceinput-protocol::http` (см. `protocol/04`). SQL-запросы параметризованы; никакой конкатенации пользовательских строк в SQL, кроме экранированного FTS5 MATCH (функция `escape_fts5_query`: обернуть каждый токен в двойные кавычки, экранировать внутренние кавычки удвоением; опционально поддержать префиксный `*` для последнего токена).

## 3. Retention и обслуживание диска

- Политика из конфига: `archive_audio_retention_days` (0 = бессрочно), `text_retention_days` (0 = бессрочно). Задача запускается при старте и раз в сутки (tokio interval), и при превышении квоты (если задана `storage.max_total_audio_bytes` — добавить в конфиг позже; в MVP опционально):
  1. Для промптов старше N дней (по `created_at_ms`, status ∈ ready/failed) удалить файлы `audio/prompts/<id>/` и обнулить `archive_path/asr_audio_path` (+ `archive_sha256` можно оставить/обнулить; в API `archive.available=false` если пути нет), `prompts.archive_available` через `archive_path IS NOT NULL`.
  2. Тексты старше M дней — удалить transcripts+pfs + пометить промпты? Или удалять промпты целиком (каскадно transcripts, FTS) с сохранением аудио? Решение: `text_retention_days` удаляет строки transcripts и FTS для старых промптов; промпты остаются с аудио и пустым текстом (API transcript=null). Если оба 0 — ничего не удаляется.
  3. Удалять папки промптов, отсутствующих в БД (осиротевшие) старше 24 ч (кроме tmp) — только по флагу `storage.gc_orphans=true` по умолчанию true? Осторожно: не удалять данные без спроса; по умолчанию выключить сбор осиротевших папок или только tmp. В плане: удалять только `audio/tmp` старше 24 ч; осиротевшие папки — логировать, не удалять (правило пользователя «ничего не удалять без спроса»).
- Проверка свободного места: перед записью нового промпта/upload проверить `statvfs`; если свободно < `min_free_disk_mb`, писать warning в статус и `error_code="storage_low_space"`? Всё равно пытаться записать (промпт важнее); при ошибке записи — `storage_error`, промпт failed; принятое аудио остаётся в `audio/tmp/<prompt_id>/` для ручного восстановления (хранится 7 дней), предупреждение в `/status`. Предусмотреть алерт в `/status` (`storage.free_bytes`).
- Backup (вручную/по желанию): `sqlite3 $DATA/voiceinput.sqlite3 ".backup '$DATA/backup/voiceinput-YYYYMMDD.sqlite3'"` или `VACUUM INTO`; аудио — rsync/Time Machine. Автобэкап в MVP не обязателен; документировать в RUNBOOK.

## 4. Реализация HTTP API для Hermes и клиентов

- Роутер `http/prompts.rs`:
  - `GET /api/v1/prompts`: парсинг query в `PromptQuery` (валидация типов/диапазонов; `limit <= 200`); роль `client`/`hermes`; запрос к `Db::list_prompts` с фильтрами и `include`; для каждого prompt собрать `transcript` (если include содержит transcript или всегда? По умолчанию include=transcript — да; words только по запросу; audio всегда метаданные + `audio_url`, если файл есть). Никаких чтений файлов — только БД; URL строятся относительно (`/api/v1/prompts/{id}/audio`). Параметр `since_updated_seq` — отдельный режим: промпты любого статуса с `updated_seq > …`, сортировка `updated_seq ASC`, в `page.next_since_updated_seq` (курсор обновлений после `ready`: доставка, замена архива).
  - `GET /api/v1/prompts/{id}`: роль `client`/`hermes`; `Db::get_prompt` + assets (проверить существование файлов, вернуть метаданные); 404 если нет или если `hermes` и status != ready? Контракт: `hermes` видит только ready (иначе 404 `not_found`), `client` — любые статусы.
  - `GET /api/v1/prompts/{id}/audio`: аудио появляется в `finalize`; для роли `client`: статус `processing` → 409 `audio_not_ready`, прочие не-ready → 404; для роли `hermes`: всё кроме `ready` → 404 `not_found`; открыть файл `archive.flac` (или `archive.wav`) потоково; заголовки `Content-Type`, `Content-Length`, `ETag` (sha256), `Accept-Ranges: bytes`; поддержка `Range: bytes=start-end` (один диапазон; 206 с `Content-Range`; при некорректном диапазоне 416 `range_not_satisfiable` — добавить код/или 416 стандартный); если файла нет — 404 `not_found`/`audio_not_ready`.
  - `GET /api/v1/prompts/{id}/asr-audio`: аналогично для `asr_mono.wav` (если `keep_asr_audio`), Range поддержать.
  - `PUT /api/v1/prompts/{id}/archive-audio`: роль `client`; проверить существование промпта и статус (`ready`, иначе 409 `conflict`); стриминг тела в `ArchiveManager::accept_upload`; ответ 200 JSON (см. protocol/04 §8) или ошибки.
  - `GET /api/v1/search`: валидация `q` (len 2..=256), `limit 1..=100`, `offset`, фильтры; запрос к `prompts_fts` (`unicode61`): токены в двойных кавычках, для токенов ≥3 символов префикс `"токен"*`, для коротких — точный; snippet из `prompts_fts` (`snippet(prompts_fts, 1, '<mark>', '</mark>', '…', 16)`, текст HTML-экранируется до вставки маркеров); join с prompts для фильтров/метаданных; сортировка relevance (`bm25(prompts_fts)`) или time_desc; total — отдельный count запрос; rate limit per token/IP в памяти (`rate_limit_search_per_min`).
  - `GET /api/v1/export.jsonl`: роль `hermes`/`client`; потоковый ответ (axum `Body::from_stream`) — читать страницы из БД по `seq > since_seq` (батчи 200), писать JSON-строку на промпт, обновлять `X-Next-Since-Seq` (сложно с потоковым заголовком — заголовок ставится до тела; вычислить max seq заранее запросом `SELECT COALESCE(MAX(seq),0) FROM prompts WHERE status='ready' AND seq <= ...` или не ставить заголовок, а последнюю строку-метаданные? Договорённость: заголовок `X-Next-Since-Seq` вычисляется как `MAX(seq)` среди ready ≤ `since_seq + limit`? Для простоты: клиент сам берёт последний `seq` из строк; заголовок опционален. В плане: возвращать `X-Next-Since-Seq` равным максимальному seq в выборке (запрос max до тела — приемлемо) и лимит строк `limit` (1..1000). Если строк 0 — `X-Next-Since-Seq: <since_seq>`; клиент использует последний полученный seq и повторяет, пока строки есть; для точного курсора без потерь: `since_seq` включительно/исключительно? В API prompts — строго `>`; в export так же `>`; тогда клиент передаёт последний полученный seq, и никакие пропуски невозможны, даже если строки между страницами failed/cancelled — они не выбираются (filter ready), но seq ready монотонен; если между ready есть failed с большим seq, курсор перескочит через него и не увидит будущие? Будущие ready всегда имеют seq больше, так что ок).
  - `GET /api/v1/clients`, `/pucks`: из БД + live-статус из Hub (online, idle_ms, capturing, battery) — сборка DTO.
- Ошибки: маппинг `ArchiveError`/`DbError`/`AsrError` → `AppError { status, code, message, details }` через `IntoResponse`; не отдавать внутренние пути/стектрейсы наружу (только в лог).
- Аутентификация: middleware проверяет Bearer и роль (`AuthRole::Client | Hermes | Puck`); для каждого маршрута — разрешённый набор ролей; `puck_token` допускается только для `/api/v1/status`/`/health` (если нужно шайбе для диагностики; в MVP шайба использует только WS, HTTP не нужен).
- Rate limit: простой token bucket в памяти для `/search` и `/export` (per role/IP), остальные без лимита (LAN).

## 5. Тесты архива/БД/API

- Юнит: encode PCM→FLAC→decode (claxon) равенство сэмплов (16/24 бит, 1/2 канала, разные частоты); WAV-парсер на фикстурах (PCM16 mono/stereo, PCM24, битый заголовок, обрезанный data, compressed → ошибка); FLAC-парсер (валидный/битый); расчёт duration/mismatch; retention-запросы.
- БД: миграции с нуля и повторно (идемпотентно); вставка промпта recording → finalize; восстановление после crash (recording/processing/pending → failed/unknown); уникальность prompt_id/transcript; FTS-поиск (`unicode61` + префикс: «открыл» находит «открыла»; без trigram/стемминга), экранирование кавычек/операторов, snippet; пагинация since_seq/limit/filter и since_updated_seq; конкурентные чтения при записи (WAL).
- HTTP интеграция (axum test или реальный сервер на localhost): все эндпоинты с токенами ролей, 401/403/404/409/413/415/400; Range-запросы аудио; upload FLAC и WAV (потоковый, лимит, sha, идемпотентность, замена, mismatch; до `ready` → 409); export.jsonl курсор; search rate limit.
- Память: upload 200 МиБ не должен поднимать RSS сервера более чем на ~20–30 МиБ (потоковая запись); проверить `ps rss` до/после.
- Reconciliation при старте: tmp-файлы чистятся, БД и файлы согласованы (простой тест).
