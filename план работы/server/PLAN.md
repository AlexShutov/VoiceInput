# Сервер VoiceInput — обзор и архитектура

> **Редакция 2027-01-01 (Voice Lock + AMOLED-1.75C):** вся биометрия — в сервере-хабе (модель CAM++/инференс, реестр шаблонов, состояния/политика замка, сегментный/командный гейты, пороги, сервис выравнивания телепромптера `enroll.*`, политика архива dual-storage `ArchiveStoragePolicy`/`ArchiveStorageStrategy`). Порядок разработки: сервер первым — **B1** контракты → **B2** ядро биометрии → **B3** рантайм-гейты + enrollment/телепромптер → **B4** dual archive/API; затем Mac (B5, Gate G-Mac, U1), шайба последней (B6), калибровка B7. Подробности — `Biometric log/02_plan.md`, `04_puck_variants_and_archive_strategy.md`; аудит — `05_audit_2027-01-01.md`.
>
> **Редакция 2027-01-01 (список приёмников для шайбы):** Hub ведёт реестр известных клиентов-приёмников и отдаёт шайбе снимок устройств (`hello_ok.devices` + broadcast `devices.list` при register/unregister/rename/zone/selection, throttle ≤2 Гц), хранит `pucks.selected_client_id`/`pin_on_return`, принимает выбор приёмника с шайбы `select_target explicit` (`manual_puck_receiver`; `zone.set` legacy). Контракт — `04-routing-clients.md` (раздел «Список приёмников» и §2–§7), `protocol/03` §1.3/§4.5; `GET /api/v1/devices`/`/api/v1/clients`.

Компонент: `voice-input-server` — отдельная программа на MacBook (хаб). Запускается автоматически при входе в систему через LaunchAgent и работает всё время, пока MacBook включён (дома и в поездке). Отдельная от клиентских программ.

## 1. Ответственность сервера

1. Принимать WS-соединения шайбы (`/ws/puck`) и клиентов (`/ws/client`), аутентифицировать, держать реестр источников/клиентов и **список подключённых приёмников ввода** (для выбора на шайбе: `devices.list`/`hello_ok.devices`; online/offline, имена без токенов).
2. Принимать аудио-потоки PCM16 16 кГц (моно от клиентов, stereo от шайбы), валидировать кадры, вести таймлайн по сэмплам.
3. Выполнять распознавание TinyASR через локальный MLX-сервер `mlx-audio.server` на MacBook (Metal GPU): потоковые live-сессии для голосовых команд и PTT, полный второй проход по записи для финального качества (решение D17). CPU-библиотека TinyASR — эталон/резерв через тот же трейт.
4. Детектировать голосовые команды «начало промпта» / «конец промпта» по partial/commit событиям с обрезкой аудио по word timestamps; поддерживать кнопочный/хоткейный режим без парсинга фраз.
5. Управлять выбором цели (ручной pin с иконок/клиента/кнопки приёмника шайбы; авто по активности ввода с гистерезисом) и выбором активного источника по правилам (шайба приоритетнее при совпадении зоны; иначе локальный микрофон цели). Цель фиксируется на старте записи; для записи от локального триггера (кнопка шайбы/хоткей) цель — сам триггер (one-shot: выбранный приёмник шайбы / зона / клиент), без изменения pin/auto; выбор приёмника шайбы (`selected_client_id`) хранится и восстанавливает pin при возврате клиента (см. `04-routing-clients.md`).
6. Доставлять финальный текст выбранному клиенту, получать `text.ack`, хранить статус доставки.
7. Архивировать каждый промпт без потерь: канонический FLAC/WAV (stereo 16 кГц от шайбы; исходное качество от клиентов через upload; fallback 16 кГц моно), транскрипт со словами, метаданные — в SQLite (WAL, FTS5) + файлы на диске.
8. Отдавать HTTP API для клиентов, Hermes (инкрементальные промпты, поиск, аудио, экспорт) и статуса.
9. Вести логи, метрики, переживать перезапуски/обрывы, аккуратно завершаться по SIGTERM.

Не отвечает за: захват встроенного микрофона MacBook и микрофона Windows (это делают клиенты), вставку текста (клиенты), UI (клиенты/шайба), ambient-хаб на Pi 5 (будущее).

## 2. Технологический стек и структура проекта

- Язык: **Rust (edition 2024)**, один бинарник `voice-input-server`.
- Асинхронный рантайм: `tokio`; HTTP/WS: `axum` + `tokio::net::TcpListener` (или `axum::serve`), WS через `axum::extract::ws`.
- ASR: отдельный локальный процесс **`mlx-audio.server`** (Python, MLX, `127.0.0.1:8731`, модель `TelegramMessenger/TinyASR`, пак `en-ru-uk`) + тонкий Rust-адаптер `MlxAsrEngine` за трейтом `AsrEngine` (HTTP для финального прохода, streaming WebSocket для live; см. `02-asr-engine.md`). Супервизор (health-check, таймауты, рестарт с backoff, логи/RSS/PID) — в Rust-сервере; внешний LaunchAgent `KeepAlive` — страховка. CPU-эталон TinyASR (`tinyasr` крейт/C API) — резерв/фолбэк за тем же трейтом.
- БД: `rusqlite` (bundled SQLite с FTS5; проверить наличие FTS5 в сборке — иначе включить feature/собрать с `SQLITE_ENABLE_FTS5`).
- FLAC: `flacenc` (чистый Rust, запись FLAC из PCM16) + `claxon`/`symphonia` при необходимости чтения; WAV — свой минимальный writer/parser.
- Конфиг: `serde` + `toml`; CLI: `clap` (подкоманды `serve`, `models`, `doctor`, `db`, `tokens`).
- Логи: `tracing` + `tracing-subscriber` + `tracing-appender`.
- ID: `uuid` (v4, v7).
- Аудио-математика: свои функции + при желании `rubato` не нужен серверу (ресемпл делают клиенты; сервер работает на 16 кГц).
- Протокол: локальный крейт `voiceinput-protocol` из `protocol/rust/`.
- LaunchAgent: `launchd/com.alex.voiceinput.server.plist` + скрипты установки.
- Тесты: `cargo test` (юнит + интеграционные), фикстуры WAV, фейковый ASR-движок.

Планируемая структура (создаётся при реализации, не сейчас):

```
server/
├── Cargo.toml                    # workspace или единственный пакет voice-input-server
├── src/
│   ├── main.rs                   # clap, логирование, запуск
│   ├── config.rs                 # Config structs, load/validate, defaults, пути
│   ├── app.rs                    # AppState, сборка компонентов, graceful shutdown
│   ├── hub.rs                    # Hub: реестр источников/клиентов, состояние, broadcast
│   ├── ws/
│   │   ├── mod.rs                # upgrade/auth, общий конверт, send/recv очереди
│   │   ├── client.rs             # /ws/client handler
│   │   └── puck.rs               # /ws/puck handler
│   ├── http/
│   │   ├── mod.rs                # роутер, auth middleware, error mapping
│   │   ├── status.rs, prompts.rs, audio.rs, search.rs, export.rs, health.rs
│   ├── source/
│   │   ├── mod.rs                # SourceRegistry, SourceKind, источники, capture-команды
│   │   ├── frame.rs              # валидация кадров, конвертация PCM, discontinuity
│   │   ├── beamform.rs           # stereo→mono delay-and-sum, калибровка задержки
│   │   └── ring.rs               # кольцевые буферы сэмплов, таймлайн потока
│   ├── asr/
│   │   ├── mod.rs                # trait AsrEngine/AsrStream, фабрика, приоритетная очередь
│   │   ├── tinyasr_engine.rs     # реализация на крейте tinyasr (+FFI fallback)
│   │   ├── session.rs            # рабочий поток сессии, ротация, маппинг таймлайна
│   │   └── file_pass.rs          # второй полный проход (tinyasr_file / beam=4)
│   ├── dictation/
│   │   ├── mod.rs                # DictationManager: активная запись, состояние, события
│   │   ├── commands.rs           # нормализация текста, фразы, fuzzy matching, trim по словам
│   │   ├── state_machine.rs      # Idle/Listening/Recording/Processing, переходы, таймеры
│   │   └── pre_roll.rs           # pre-roll кольцо, обрезка, сборка PCM промпта
│   ├── routing.rs                # TargetManager: pin/auto, активность, гистерезис, выбор источника
│   ├── delivery.rs               # отправка text, ack, delivery_status; без переотправки после реконнекта (D20)
│   ├── archive/
│   │   ├── mod.rs                # ArchiveManager: сохранение FLAC/WAV, атомарность, upload
│   │   ├── flac.rs, wav.rs       # кодирование/парсинг заголовков
│   │   └── retention.rs          # очистка по политике/квоте
│   ├── db/
│   │   ├── mod.rs                # пул соединений (одно пишущее), миграции
│   │   ├── migrations/001_init.sql
│   │   └── repo.rs               # запросы промптов/транскриптов/клиентов/шайб
│   ├── models.rs                 # поиск/проверка/загрузка моделей TinyASR, SHA-256
│   └── util/ (clock, atomic_file, tokens, mdns)
├── launchd/com.alex.voiceinput.server.plist
├── scripts/fetch-models.sh, install-launchagent.sh, uninstall-launchagent.sh
├── config.example.toml
├── tests/ (fixtures/*.wav, integration_*.rs)
└── docs/ (RUNBOOK.md — как ставить/смотреть логи/обновлять)
```

## 3. Поток данных (крупными блоками)

```
WS /ws/puck ──frames──► PuckConnection ──► SourcePipeline(puck) ──┐
WS /ws/client ─frames─► ClientConnection ─► SourcePipeline(mic) ──┤
                                                                  ▼
                     SourceRegistry ──► ActiveSourceSelector ──► AudioPipe
                                                                  │
                     ┌────────────────────────────────────────────┤
                     ▼                                            ▼
            CommandsDetector (live ASR partial/commit)     RecordingBuffer (PCM mono/stereo,
                     │  start/stop phrase                    pre-roll, таймлайн)
                     ▼                                            │
            DictationStateMachine (Idle/Listening/Recording/Processing)
                     │                                            ▼
                     │                             FilePass (TinyASR full-context, beam=4)
                     ▼                                            │
            Prompt finalize: FLAC архив + SQLite (prompt, transcript, words)
                     │
                     ├──► Delivery (WS text → target client → text.ack)
                     ├──► HTTP API (prompts, audio, search, export) для Hermes
                     └──► Broadcast state/target/preview клиентам и шайбе
```

## 4. Ключевые принципы реализации

1. **Один писатель в БД**: SQLite в WAL; все записи через один актор/мьютекс (`DbActor` с mpsc-каналом) или пул с одним writer-соединением; чтения — отдельные read-only соединения. Никаких длинных транзакций во время ASR.
2. **Аудио-обработка не блокирует сеть, вход без потерь**: приём кадров кладёт их в актор потока, который сразу пишет аудио в кольцо/буфер записи (архивная ветка не отбрасывает кадры); тяжёлая работа (BF, конвертация, ASR) в отдельных задачах/потоках. Backpressure (`max_queued_audio_ms` = 3 с) действует только на очередь потребителя ASR: при отставании ASR пропускает старшее аудио с `DISCONTINUITY`, архив/запись сохраняют всё.
3. **ASR-сессия — за адаптером `AsrEngine`**: основной путь — `MlxAsrEngine` ходит по loopback к `mlx-audio.server` (live — streaming WS с greedy, финал — полный `POST /v1/audio/transcriptions`, `beam=4`); потоки событий нормализуются в общие `partial`/`commit`/`replace` и word timestamps. Для CPU-fallback TinyASR thread-affine: отдельный OS-поток с каналами `Push/Finish/SetContext`, никаких вызовов FFI из async-задач. Супервизор MLX-процесса живёт в серверном адаптере (см. 01/02).
4. **Приоритеты задач ASR**: интерактивный финальный проход (после стоп-команды/кнопки/хоткея) — высокий приоритет и отдельный слот, чтобы не ждать; фоновые/архивные задачи (будущий ambient, переобработка) — низкий. Очередь ограничена; при переполнении — `asr_busy`/ошибка.
5. **Состояние — в одном месте**: `HubState` (tokio `RwLock` или актор) хранит target/pin/state/active prompt/источники; изменения идут через методы, которые возвращают список событий для broadcast. Все WS-подписчики получают `state`/`target`/`language`.
6. **Идемпотентность и атомарность**: промпт создаётся один раз на `stream_id`+trigger; аудио пишется в `tmp/` и публикуется rename+fsync; запись в БД — транзакция; при ошибке промпт помечается `failed`, но аудио/частичный текст не теряются.
7. **Тестируемость**: `AsrEngine` за трейтом → интеграционные тесты с `MockAsrEngine` (управляемые partial/commit события и тайминги) без загрузки модели; отдельные «медленные» тесты с реальной моделью.
8. **Грейсфул-шатдаун**: по SIGTERM/SIGINT — перестать принимать новые соединения, дождаться финализации активной записи (таймаут ~2 с), закрыть WS с кодом 4413, сбросить БД, выйти; LaunchAgent перезапустит при падении (KeepAlive).
9. **Восстановление при старте**: после сбоя/kill -9 «зависшие» промпты (`recording`/`processing`) помечаются `failed` (`error_code=server_restart`), `delivery_status=pending` → `unknown`, tmp-файлы сверяются с БД (server/05 §2.1).
10. **Один активный промпт + фоновые финализации**: во время финализации предыдущего промпта разрешена новая запись (≤ 2 одновременных финализаций); цель записи от локального триггера — сам триггер (one-shot, без изменения pin/auto).

## 5. Модули и их контракты верхнего уровня

(Детали в файлах 01–06; здесь — сводка имён/ответственностей для ревьюера.)

```rust
// app.rs
pub struct AppState {
    pub cfg: Arc<Config>,
    pub hub: Arc<Hub>,
    pub sources: Arc<SourceRegistry>,
    pub routing: Arc<TargetManager>,
    pub dictation: Arc<DictationManager>,
    pub asr: Arc<AsrService>,
    pub archive: Arc<ArchiveManager>,
    pub db: Arc<Db>,
    pub models: Arc<ModelSet>,
}
pub async fn run(cfg: Config) -> anyhow::Result<()>;

// hub.rs
pub struct Hub { /* state, clients, pucks, broadcast */ }
impl Hub {
    pub async fn register_client(&self, conn: ClientConnHandle, hello: ClientHello) -> Result<HelloOk>;
    pub async fn register_puck(&self, conn: PuckConnHandle, hello: PuckHello) -> Result<HelloOk>;
    pub async fn broadcast_state(&self, state: HubStateSnapshot);
    pub fn devices_snapshot(&self, puck_device_id: &DeviceId) -> DevicesSnapshot; // приёмники: client_id,name,os,zone,online,selected
    pub async fn broadcast_devices(&self); // devices.list шайбам (опц. клиентам), throttle <= 2 Гц
    pub async fn broadcast_target(&self, target: TargetRef);
    pub async fn broadcast_language(&self, language: Language);
    pub async fn send_to_client(&self, client_id: &ClientId, msg: ServerToClient) -> DeliveryResult;
    pub async fn send_to_puck(&self, device_id: &DeviceId, msg: ServerToPuck);
}

// routing.rs
pub struct TargetManager { /* pinned, activity map, config thresholds */ }
impl TargetManager {
    pub async fn on_activity(&self, client_id: ClientId, act: Activity) -> Option<TargetChange>;
    pub fn on_select(&self, actor: ClientId, mode: SelectMode) -> TargetChange;
    pub fn on_puck_zone(&self, device_id: DeviceId, zone: Zone) -> TargetChange;
    pub async fn resolve_current(&self) -> TargetResolution;
    pub fn snapshot_for_recording(&self, trigger: Option<&Trigger>) -> RecordingTarget; // фиксация на старте; для локального триггера цель = сам триггер (one-shot)
}

// source/mod.rs
#[async_trait]
pub trait AudioSource: Send + Sync {
    fn info(&self) -> SourceInfo;
    async fn request_capture(&self, req: CaptureRequest) -> Result<()>;
    async fn stop_capture(&self, stream_id: StreamId, reason: StopReason) -> Result<()>;
}
pub struct SourceRegistry { /* source handles, active streams */ }
impl SourceRegistry {
    pub async fn ingest_frame(&self, src: SourceKey, stream_id: StreamId, frame: AudioFrame) -> Result<()>;
    pub async fn on_audio_begin(&self, src: SourceKey, begin: AudioBegin) -> Result<StreamHandle>;
    pub async fn on_audio_end(&self, src: SourceKey, end: AudioEnd) -> Result<()>;
    pub async fn select_for(&self, target: &RecordingTarget) -> Option<SourceKey>; // приоритет шайбы по зоне
}
```

Полные контракты каждого модуля — в соответствующих файлах плана сервера.

## 6. Ресурсные бюджеты (M1 Pro)

| Ресурс | Бюджет | Примечание |
|---|---|---|
| RSS сервера | Rust-сервер ≤ 500 МиБ в простое; отдельный `mlx-audio.server` (Python/FastAPI/MLX) — ориентировочно сотни МБ RSS + TinyASR (~32 МиБ весов и активации) | суммарный бюджет проверить на 16 ГБ; модели загружены один раз; сессии лёгкие |
| CPU | Rust-сервер лёгкий; ASR не конкурирует со сборками (идёт на GPU); CPU-эталон/fallback: ~2–5% одного P-ядра на поток + короткий burst финала | основной путь — Metal через MLX |
| GPU | используется MLX (TinyASR на Metal); на M1 Pro почти всегда простаивает | освобождает CPU для сборок; замерить Metal-латентность TinyASR |
| Диск | веса TinyASR 32 МиБ в HF-кэше (или закреплённая копия) + VAD + архив (150–250 МБ/ч FLAC 48 кГц mono, stereo 16 кГц ~2× к mono) | retention настраивается |
| Порт | 8720 TCP | LAN + localhost |
| Задержка | старт записи → первый кадр: локально/клиент <50 мс; шайба после пробуждения — Wi-Fi; стоп → финальный текст: доли секунды (см. критерии в 06) | измерять на M1 Pro |

## 7. Файлы плана сервера

- `01-runtime-launchd-config.md` — установка, LaunchAgent, конфиг, модели, пути, логи, CLI, безопасность запуска.
- `02-asr-engine.md` — ASR: основной MLX-сервер `mlx-audio` (TinyASR), скачивание с HF, адаптер, супервизор/рестарт, live/финал, языки; CPU TinyASR — эталон/резерв.
- `03-audio-pipeline-commands.md` — приём кадров, буферы, stereo BF, автомат команд, обрезка, PTT/кнопка, финализация.
- `04-routing-clients.md` — реестр клиентов, активность, pin/auto, выбор источника, доставка текста, офлайн-поведение.
- `05-archive-db-hermes.md` — FLAC/upload, SQLite схема/миграции/FTS, retention, HTTP реализация для Hermes.
- `06-tests-milestones.md` — тесты, критерии приёмки, метрики, этапы реализации сервера.
