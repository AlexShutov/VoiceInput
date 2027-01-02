# Сервер 02 — ASR-движок TinyASR (основной путь: локальный MLX-сервер mlx-audio; CPU — эталон/резерв)

> **Редакция 2027-01-01 (Voice Lock):** сервис enrollment (B3) использует существующие live-слова TinyASR с таймстемпами как адаптер T2 для выравнивания телепромптера; финальный проход и live-путь ASR не меняются; при enrollment-потоке слова идут в alignment engine (T3), аудио исключено из промптов/архива. Дизайн — `Biometric log/02_plan.md` §5.1 (T2–T3).

## 0. Решение 2026-12-31 (D17): отдельный локальный MLX-сервер на MacBook

- **Основной путь — `mlx-audio.server`** (проект `Blaizzy/mlx-audio`, MIT; Python ≥3.11 + MLX + FastAPI/uvicorn) на **MacBook M1 Pro**, адрес **`http://127.0.0.1:8731`**, только loopback. Мотивация: CPU часто занят сборками (голос мог бы подвисать), GPU Metal почти всегда свободен; отдельный процесс также изолирует сбои и позволяет менять модель без переписывания Rust-сервера. Mac Studio не используется.
- **Модель и веса**: `TelegramMessenger/TinyASR`, пакет **`en-ru-uk`** (`models/en-ru-uk.tzf.gz` ~31.9 MiB, оригинальные веса без конвертации; Apache-2.0). `mlx-audio` скачивает пак с Hugging Face через `huggingface_hub` (токен не нужен) в HF-кэш (`~/.cache/huggingface/hub` или `$DATA/mlx-cache`); первый запуск требует интернет, далее офлайн (`HF_HUB_OFFLINE=1`). В `$DATA/models/manifest.json` закрепить ревизию HF-репозитория/пака, SHA-256 файла `.tzf.gz`, версию `mlx-audio`/`mlx`, дату; для офлайна допускается локальный путь к `.tzf.gz` в `$DATA/models/hf/`.
- **Язык**: пакет English, один язык на распознавание; **в MVP язык голоса и команд всегда `en`** (D21; другие языки позже — future hook/ручной выбор позже, переключение раскладки клавиатуры не влияет); язык передаётся явно в каждом запросе (`language=en`). `tinylid` в `mlx-audio` TinyASR нет (в MVP не используем); серверный VAD — опционально `mlx-community/silero-vad` в `mlx-audio` (realtime-эндпоинт), для финала достаточно пака TinyASR.
- **Режимы**: live/partials — streaming WebSocket (`/v1/realtime` OpenAI-realtime-подобный, либо `/v1/audio/transcriptions/realtime` с серверным VAD) с **greedy** декодированием; финал — полный проход `POST /v1/audio/transcriptions` (multipart WAV/PCM, `model=TelegramMessenger/TinyASR`, `language=en`, полный контекст `beam=4` по умолчанию у TinyASR; проверить проброс параметров/gen_kwargs в закреплённой версии `mlx-audio`). Альтернатива для финала — локальный вызов Python API, но HTTP-эндпоинт сохраняет единый интерфейс смены модели.
- **Что даёт `mlx-audio`**: OpenAI-совместимый `POST /v1/audio/transcriptions` (JSON/NDJSON stream, verbose с сегментами/словами), realtime WebSocket, `/v1/models` (list/load/unload/LRU), единый интерфейс для Whisper/Qwen3-ASR/Parakeet/Nemotron и др. → смена модели = смена `model`/конфига + прогрев и проверка возможностей (языки, streaming, timestamps, VAD), без переписывания сервера.
- **Ограничения MLX-пути (учесть в MVP)**: в TinyASR-части `mlx-audio` нет `tinylid`, end-of-turn классификатора, `tinypar` и **context biasing** (keywords для английских терминов) — см. §5: список терминов хранить в конфиге; проверить, принимает ли endpoint `context`; если качество смешанных терминов/команд страдает — предусмотреть CPU-резерв или добавить пост-обработку/модель с подсказками; EOU/команды реализовать на сервере по partial/commit и VAD (не полагаться на встроенный eou); VAD серверный/свой; word timestamps в `mlx-audio` — оценки по 40 мс эмиссиям (проверить точность для обрезки команд).
- **Супервизор и рестарт (обязательно)**: Rust-сервер запускает `mlx-audio.server` (venv `$DATA/mlx-venv`), следит за процессом: health-check `GET /v1/models` раз в ~2 с с таймаутом, прогрев модели до `asr.ready=true`, логи в `$DATA/logs/mlx-audio.log`, PID в `$DATA/run/mlx-audio.pid`, контроль RSS/PID; при падении/зависании/исключении (в т.ч. kill системой/OOM/Metal) — перезапуск с экспоненциальным backoff (1→2→4…≤30 с), сброс после стабильной работы, защита от циклов; статус в `/api/v1/status` (`asr.ready`, `asr_backend`, `mlx_pid`, `mlx_restarts`, `mlx_last_error`). Внешний LaunchAgent с `KeepAlive` — опциональная страховка. При недоступности MLX промпты не теряются (аудио в буфере/$DATA), финальный проход повторяется после восстановления; опциональный CPU-fallback за тем же трейтом `AsrEngine`.
- **Адаптер**: `MlxAsrEngine` за трейтом `AsrEngine` нормализует ответы MLX-сервера в общие события `partial`/`commit`/`replace` и `Word {text,start_s,end_s}`; интеграционные тесты — с `MockAsrEngine` и с реальным `mlx-audio.server` на loopback (фикстуры WAV en/смешанные), замеры RTFx/латентности/качества на M1 Pro (сравнить с CPU-эталоном TinyASR).
- **CPU-эталон/резерв** (ниже §1–§7): встроенный крейт/C API `tinyasr` на CPU — эталон качества и fallback за тем же трейтом (не активен при `engine="mlx_audio"`).

## 1. Выбор и закрепление версии (CPU-эталон/резерв)

- Движок: **TinyASR** (`github.com/dkaraush/tinyasr`, веса `huggingface.co/TelegramMessenger/TinyASR`), текущая лицензия Apache-2.0 (проверить LICENSE при фиксации ревизии; в старых ревизиях/производных указывалась GPL-3.0-or-later — если планируется распространение бинарника, зафиксировать и задокументировать лицензию выбранного коммита).
- В `server/Cargo.toml` зависимость на git с закреплённым `rev` (не `branch`), либо вендоринг крейта в `server/vendor/tinyasr` для воспроизводимой сборки без сети (предпочтительно вендоринг + запись ревизии в `manifest.json`). Проверить API крейта перед стартом кодинга (он менялся: в v10 убрали мультиязычные сессии и `start_lang`; в README/примерах встречается старый вид `Session::new(&models, &[lang], Options::default())` — не полагаться на примеры, сверить с исходниками закреплённой ревизии).
- Модели: `en-ru-uk.tzf` (31.9 МиБ gz), `silero_vad.onnx` (1.8 МиБ gz), опционально `tinypar.tpar` (0.6 МиБ gz). Загрузка через `tinyasr_load_file` / Rust-обёртку; версия ABI должна совпадать с моделью (TZF7 для текущей ревизии; библиотека проверяет при загрузке и возвращает ошибку с причиной).
- Языки модели: получить после загрузки (`tinyasr_lang_count` / `tinyasr_lang`), сверить с конфигом (`allowed_languages ⊆ языков модели`); в MVP разрешены `en` (пакет также содержит `uk`). Один вызов распознавания = **ровно один язык**; язык выбирает сервер (не список, не auto внутри сессии). `tinylid.bin` в MVP не обязателен; возможно позже для авто-выбора языка на длинных промптах (на коротких командах детект ненадёжен — ~70% на первых 1.5 с по публичному бенчмарку).

## 2. C API как референс (v10, из `include/tinyasr.h` закреплённой ревизии)

Сервер может работать через Rust API крейта или через C API (FFI). Ниже — минимальный набор, который обёртка обязана покрыть (имена сверить с закреплённой ревизией):

```c
/* Модели (загружаются один раз, общие для нескольких сессий на разных потоках) */
tinyasr_models *tinyasr_load_file(const char *asr_path, const char *vad_path, char *err, size_t err_len);
void tinyasr_free(tinyasr_models *m);
void tinyasr_set_threads(tinyasr_models *m, uint32_t threads);
uint32_t tinyasr_chunk_ms(const tinyasr_models *m);
uint32_t tinyasr_lang_count(const tinyasr_models *m);
const char *tinyasr_lang(const tinyasr_models *m, uint32_t i);
int tinyasr_set_para_file(tinyasr_models *m, const char *para_path, char *err, size_t err_len);

/* Потоковая сессия: audio = mono float 16 kHz [-1,1]; НЕ потокобезопасна, привязана к вызывающему потоку */
tinyasr_session *tinyasr_session_new(const tinyasr_models *m, const char *lang,
                                     double (*clock)(void), uint32_t beam, int low_cpu,
                                     char *err, size_t err_len);
const char *tinyasr_session_push(tinyasr_session *s, const float *pcm, size_t n);   /* JSON array of events */
const char *tinyasr_session_finish(tinyasr_session *s);                            /* JSON array of events */
void tinyasr_session_set_context(tinyasr_session *s, const char *title, const char *description,
                                 const char *caption, float score);                /* context biasing */
void tinyasr_session_free(tinyasr_session *s);

/* Файловый/полный проход по записи (второй проход), sliding window ~2–3 MiB */
tinyasr_file *tinyasr_file_new(const tinyasr_models *m, const char *lang, uint32_t beam,
                               char *err, size_t err_len);
int tinyasr_file_push(tinyasr_file *f, const float *pcm, size_t n);
const char *tinyasr_file_next(tinyasr_file *f);     /* JSON array words или NULL */
const char *tinyasr_file_finish(tinyasr_file *f);
void tinyasr_file_free(tinyasr_file *f);
```

События сессии (JSON-массив на каждый `push`/`finish`, UTF-8, строки живут до следующего вызова):
- `{"type":"commit","words":[{"text":"Начало","start":0.52,"end":0.9}, ...]}` — финальные слова, добавляются;
- `{"type":"partial","open":[...],"tail":[...]}` — черновик (заменяет предыдущий partial; слова имеют `start`/`end`, у последнего может быть `"..."`);
- `{"type":"eou","at":3.1,"p":0.93}` — end-of-turn (p > 0.5 — фраза закончена);
- `{"type":"replace","words":[...]}` — при `finish` с `tinypar` (заменяет все commit-слова сессии полным контекстом).
Пустые/некорректные события — логировать, не паниковать.

Важно: `tinyasr_session_push/finish` возвращают указатель на внутреннюю строку, валидную только до следующего вызова этой сессии → копировать JSON (`CString`/`serde_json::from_str`) сразу.

## 3. Rust-контракт обёртки (изолирует API движка от остального сервера)

```rust
// asr/mod.rs
#[derive(Debug, Clone)]
pub struct Word { pub text: String, pub start_s: f32, pub end_s: f32 }

#[derive(Debug, Clone)]
pub enum AsrEvent {
    Commit { words: Vec<Word> },
    Partial { open: Vec<Word>, tail: Vec<Word> },
    Replace { words: Vec<Word> },
    Eou { at_s: f32, p: f32 },
}

#[derive(Debug, Clone)]
pub struct StreamOptions {
    pub language: Language,        // "en"
    pub beam: u32,                 // 0 = default движка; для streaming обычно 0 (greedy)
    pub low_cpu: bool,             // low_cpu из конфига
    pub context: BiasContext,      // keywords/terms/score
}

#[derive(Debug, Clone, Default)]
pub struct BiasContext { pub keywords: Vec<String>, pub score: f32 }

#[derive(Debug, Clone)]
pub struct FileOptions { pub language: Language, pub beam: u32, pub context: BiasContext }

#[derive(Debug, Clone)]
pub struct FileTranscript { pub text: String, pub words: Vec<Word>, pub language: Language }

#[async_trait::async_trait]
pub trait AsrEngine: Send + Sync {
    async fn load(&self, cfg: &AsrConfig) -> Result<ModelInfo, AsrError>;
    fn model_info(&self) -> ModelInfo; // languages, chunk_ms, abi_version, revision
    async fn open_stream(&self, opts: StreamOptions) -> Result<Box<dyn AsrStream>, AsrError>;
    async fn transcribe_file(&self, pcm_mono_16k: Arc<[f32]>, opts: FileOptions) -> Result<FileTranscript, AsrError>;
}

#[async_trait::async_trait]
pub trait AsrStream: Send {
    async fn push(&mut self, pcm: &[f32]) -> Result<Vec<AsrEvent>, AsrError>; // pcm: mono 16k f32, кадры 320+ сэмплов
    async fn finish(&mut self) -> Result<Vec<AsrEvent>, AsrError>;
    async fn set_context(&mut self, ctx: BiasContext) -> Result<(), AsrError>;
    fn language(&self) -> Language;
    fn dropped_warnings(&mut self) -> Vec<String>; // напр. предупреждения движка
}

#[derive(Debug, Clone)]
pub struct ModelInfo {
    pub engine: &'static str, // "tinyasr"
    pub model_name: String,   // "en-ru-uk"
    pub revision: String,     // commit + sha256 из manifest
    pub abi_version: u32,     // tinyasr_version()
    pub languages: Vec<String>,
    pub chunk_ms: u32,
}
```

Реализация `TinyAsrEngine`:
- Хранит загруженный `tinyasr::Models` (или указатель `*tinyasr_models` + `Send+Sync` обёртку; движок допускает несколько сессий на разных потоках, каждая сессия — строго один поток). `load` вызывается один раз при старте, повторный — ошибка или no-op.
- `tinyasr_set_threads(models, config.asr.threads)` вызывается один раз до создания сессий (по C API менять потоки можно только когда нет активных сессий; при смене — пересоздать модели).
- `tinyasr_set_para_file` — один раз после загрузки, если `tinypar.tpar` скачан и включён.
- `transcribe_file` реализовать через эквивалент `tinyasr_file_*`: пушить PCM кусками (например, 1–5 с), забирать `next()` до NULL, собрать слова; после `finish()` — дососать остаток. Если Rust-крейт не предоставляет файловый API — использовать C API через FFI (вендорить `tinyasr.h`, собрать `libtinyasr.a` features `c-api` build.rs). Альтернативный путь для второго прохода: `Session::new` с `beam=config.final_beam` и `push` всей записи + `finish` — допустимо для коротких промптов (< 5 мин), но менее экономно по памяти; предпочтителен `tinyasr_file`.
- При `tinyasr_load_file` вернуть ошибку с текстом из `err`; на старте сервера — fail fast (`asr_not_ready` в HTTP до готовности, если порт открыт раньше).

### 3.1 Потоковая реализация (thread-affine)

```
AsrStreamWorker (std::thread "asr-stream-<id>"):
  loop {
    match rx.recv() {
      Cmd::Push(Vec<f32>) => { let json = tinyasr_session_push(...); parse; tx_events.send(events); }
      Cmd::SetContext(ctx) => { tinyasr_session_set_context(...); }
      Cmd::Finish => { let json = tinyasr_session_finish(...); parse; tx_events.send(...); break; }
      Cmd::Close => break,
    }
  }
  tinyasr_session_free(...)
```
- `Box<dyn AsrStream>` — это handle с двумя tokio/ std каналами: отправка команды, приём событий; `push` ждёт ответа (heartbeat сохраняет порядок). Никогда не вызывать `tinyasr_session_*` из tokio-потока напрямую (thread-affine и не потокобезопасно).
- Вход в `push`: ровно 16 кГц моно float; сервер режет поток на кадры 20 мс/320 сэмплов (или батчит до 40–60 мс для снижения накладных расходов, но не более 100 мс — иначе растёт задержка partial). Рекомендуемый шаг — 20 мс (каждый кадр источника) или 40 мс (два кадра).
- `finish` может вернуть `commit`/`replace`/`eou`; сервер обрабатывает их так же, как обычные события (важно для команд, попавших в хвост).
- Отмена (`cancel`/ошибка): послать `Close` без `finish` (TinyASR корректно освобождает сессию; незафиксированный хвост теряется — для отмены это ок).

### 3.2 Ротация live-сессии

Live-сессия не должна жить бесконечно (memory/контекст растут, а команды могут быть часами в режиме listening). Сервер ведёт «сегменты» внутри одного потока:
- Ротация при тишине > `silence_rotate_ms` (по умолчанию 120 с после последнего commit/eou/speech) или при длительности сессии > `session_rotate_ms` (8 мин), а также при разрыве потока (`DISCONTINUITY`).
- При ротации: `finish` старой сессии → обработать оставшиеся события → дождаться конца → создать новую сессию с того же языка/контекста, `AsrSessionState { base_sample: next_sample_to_push }`. Пайплайн не сбрасывает буферы/таймлайн потока; просто следующие сэмплы идут в новую сессию. Слова из новой сессии маппятся в глобальный таймлайн через `base_sample` (см. `protocol/02` §3).
- В режиме записи промпта командами нельзя ротировать посреди активного промпта без необходимости — команда старта уже обработана; если промпт длится > `session_rotate_ms`, ротация допустима, но она не должна терять слова: после `finish` старой сессии дослать её commit в текущую запись.
- **Реализовано 2027-01-02** (`Engine::rotate_live_sessions` в 50 мс tick): ротация по возрасту `session_started_clock_ms >= session_rotate_ms` или по тишине `>= silence_rotate_ms` (тишина считается по энергии аудио RMS, а не по повторяющимся авторитетным partial-снимкам), только когда поток не пишет активный промпт и commands-FSM в `Idle`; помечает `feed.mark_restart()` и обновляет `session_started_clock_ms` (старый сегмент уходит через `finish()` → `Commit`, новый открывается с `session_base`, слова не теряются). Дополнительно `map_partial_char` использует бинарный поиск по `delta_checkpoints` (было O(words×checkpoints) на каждую дельту/авторитетный снимок), а `partial_chars` инкрементальный — иначе длинная persistent-сессия сжигала CPU и обгоняла обработку при быстрой речи (зависание live preview).

## 4. Второй полный проход (финальный текст)

- Триггер: завершение записи промпта (стоп-фраза, повторный `button tap` / `button up`, hotkey release; cancel не запускает) → сервер имеет `pcm_mono_16k` записи промпта (обрезанной по командам, после BF), длительность ≤ `max_prompt_ms` (5 мин по умолчанию).
- `transcribe_file(pcm, FileOptions { language = prompt.language, beam = cfg.asr.final_beam (4), context })` → `FileTranscript { text, words }`.
- Текст собирается из слов: склеивать `word.text` с пробелами, учитывать пунктуацию/`join` при наличии (в C API поля слов: `text`, `start`, `end`; склейка как в `commit` — просто через пробел, если иное не указано движком; проверить на реальном выводе финального прохода и при необходимости повторять логику движка). `tinypar` может вставлять `\n` в словах с флагом join — проверить и сохранить абзацы.
- Если файловый проход вернул пустой текст или ошибку: fallback на текст, собранный из live-сессии (committed + final partial за время записи), с пометкой `transcript.source="live_fallback"` и warning в метаданных. Если и его нет — промпт `failed` (`asr_error`), аудио всё равно сохраняется.
- Проверка «пустой/мусорный» результат: если длительность < `min_prompt_ms` (150 мс) или VAD не нашёл речи — промпт помечается `cancelled` с `error_code="empty_audio"`, текст не доставляется, аудио не сохраняется; `recording.finalized {status:"cancelled", error:{code:"empty_audio"}}` шлётся **всегда** (клиент-источник по нему освобождает временный архив и сбрасывает UI). Для кнопочного режима короткое нажатие без речи — просто игнор (клиент/шайба показывают «пусто»).
- Приоритет: финальный проход интерактивного промпта выполняется немедленно (отдельный слот/воркер; модель общая, сессия файла создаётся на выделенном blocking-потоке, не блокирует tokio). Если в этот момент идёт непрерывная live-сессия на том же языке — они могут работать параллельно (модель thread-safe для нескольких сессий; суммарно 2 потока `threads=2`, без перенастройки `set_threads`). Ограничить одновременные файловые проходы: 1–2 (`Semaphore`), остальные — очередь.
- Таймаут финального прохода: `max(10 s, duration_ms / 5)` (запас; на M1 Pro реально быстрее) → при таймауте fallback на live-текст, ошибка в лог.

## 5. Язык, biasing, двуязычность

- Язык сессии задаёт сервер: `default_language="en"` (в MVP всегда `en`, D21); `set_language` — опционально/позже меняет язык для новых сессий (активная запись сохраняет свой язык). В режиме непрерывного listening смена языка применяется при следующей ротации сессии или немедленно пересозданием сессии (на паузе; не теряя поток).
- Context biasing: `keywords` из конфига (английские термины в английских промптах) + опционально словарь пользователя (в MVP только конфиг). Передавать через `tinyasr_session_set_context` (title/description/caption/score — использовать поля по смыслу: title = список ключевых слов через запятую/пробел, score из конфига; проверить, что движок принимает текст без форматирования — в C API это raw text). Для файлового прохода контекст ставится в сессию перед push.
- Смешанная EN речь: TinyASR не делает code-switching внутри сессии; язык голоса всегда `en` (D21), английские термины могут транслитерироваться. В MLX-пути `mlx-audio` TinyASR нет `tinylid`, end-of-turn, `tinypar` и context biasing — в MVP keywords/подсказки не полагаются на встроенный API (опционально пост-обработка/словарь позже); EOU/команды/автостоп сервер реализует сам по partial/commit, стоп-фразам и тишине; VAD — серверный `mlx-community/silero-vad` или свой таймер тишины. Позже опция alternative ASR model (trait-хук `FinalPassEngine`, в MVP выключен).
- Фразы-команды и язык голоса — всегда английские `en` (D21); английские варианты фраз не нужны, переключение раскладки клавиатуры на язык ASR не влияет. Язык сессии задаётся сервером `en`; `set_language`/`en` — опциональный future hook позже.

## 6. Ошибки и деградация

- Модель не загрузилась/файл повреждён → сервер не стартует (или стартует с `asr.ready=false`, отвечает `asr_not_ready`/503; предпочтительно fail fast в `serve`, чтобы launchd показал ошибку в логе; `doctor` диагностирует).
- `asr_error` при финальном проходе → промпт `failed`, аудио сохраняется, клиенту можно отдать live-текст с пометкой (если есть) — решение: отдавать live-текст с `warning="final_pass_failed"` и статусом `ready`? Для простоты: если есть live-текст — статус `ready`, поле `transcript.model="tinyasr-live-fallback"`, иначе `failed`. Зафиксировать в тестах.
- Перегрузка: `max_pending_jobs` → новые финальные проходы ждут в очереди (FIFO с приоритетом interactive > background); при переполнении — `asr_busy`, промпт остаётся `processing` или `failed`? В MVP: ждать (очередь ≤ 16, промпты короткие); таймаут 60 с → `failed`.
- Память: после каждого промпта освобождать буферы (recording PCM дропается после сохранения); аудио-сессии закрываются; утечки проверить stress-тестом.
- Логирование метрик: длительность `transcribe_file`, время до первого partial, число ротаций, ошибки.

## 7. Тестирование ASR-слоя

- Юнит-тесты без модели: `MockAsrEngine`/`MockAsrStream` (скриптованные события) для автомата команд/ротации/таймлайна.
- Интеграционные с реальной моделью: короткие фикстуры WAV 16 кГц моно (английские фразы «start prompt … end prompt», English prompt, тишина, шум) — проверить распознавание, таймстемпы слов, второй проход, context biasing с термином.
- Проверка потокобезопасности: две сессии на разных потоках одновременно, финальный проход параллельно live-сессии; отсутствие data race/panic (запускать в release и debug).
- Замеры на M1 Pro: время загрузки модели, RSS после загрузки/после 100 промптов, latency partial, время финального прохода для 10 с и 60 с аудио; зафиксировать в `server/docs/BENCH.md`.
