# Шайба 02 — Аудио-пайплайн (ES7210/I2S stereo 16 кГц, кольца PSRAM, кадры)

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы "Store archive on puck" — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.


## 1. Захват: ES7210 + I2S

- Микросхема: **ES7210** (4-канальный АЦП; MIC1+MIC2 — аналоговые MEMS; MIC3 — reference от NS4150B/динамика; MIC4 — резерв/не используется).
- Интерфейс: I²C управление (адрес `0x80` 8-бит / `0x40` 7-бит, проверить в BSP), I²S данные: MCLK GPIO2, BCLK GPIO48, LRCK GPIO38, DIN GPIO39 (из сессии; сверить с BSP).
- Конфигурация захвата по умолчанию: **16 000 Гц, stereo, PCM16** (как в рабочем примере Waveshare `06_mic_test`). Использовать инициализацию ES7210 из BSP/`esp_codec_dev` примера (регистры/gain проверить; не изобретать заново без необходимости). Проверить, что ES7210 действительно отдаёт 16 бит в слотах и порядок каналов L=MIC1, R=MIC2 (тест хлопком слева/справа). При необходимости — включить MIC3 (reference) как третий канал в будущем (для AEC при воспроизведении звука; в MVP не передаём).
- Формат I2S: стандартный (Philips) mode, 16 бит слот, stereo, sample rate 16 кГц от MCLK (проверить делители BSP; MCLK обычно 256×Fs = 4.096 МГц). **DMA-кольцо BSP: 6 дескрипторов × 240 фреймов** (240 сэмплов = 15 мс @16 кГц), а не «буферы по 20 мс»; формирователь кадров (`FrameAssembler`) накапливает сэмплы из DMA до ровно 320 на канал (20 мс, 1280 байт payload) и только затем отдаёт готовый кадр.
- Усиление/уровень: проверить RMS голоса на расстоянии 0.3–1 м (цель: средний голос ~ -20…-12 дБFS, пики < -3 дБFS без клиппинга; шум комнаты ~ -55…-65 дБFS). Регулировка gain — регистрами ES7210 (если есть в драйвере BSP/esp_codec_dev) или цифровым множителем в прошивке (осторожно с клиппингом). Сохранить значение в конфиге/NVS.
- Mute (семантика — `protocol/03` §3.4): при `muted=true` шайба не начинает и не продолжает потоки — активный поток завершается `audio.end {reason:"muted"}`, кадры не формируются/не отправляются (и/или обнуляются), кодек можно power-down (проверить регистры); иконка на экране. Сервер при mute исключает шайбу из источников и шлёт `capture.stop {reason:"muted"}`; `mute.set false` возвращает шайбу в кандидаты.
- Выключение динамика PA при записи: в примере `06_mic_test` PA выключен при захвате — оставить так в MVP (динамик не используется).

## 2. Поток данных и кольца в PSRAM

```
ES7210 → I2S DMA → audio_task (ядро 1, prio 12)
   ├─► pre-roll ring (2 с stereo)                — для свежего потока/кнопки
   ├─► reconnect/unsent ring (до 60 с stereo)    — если WS не готов/оборвался
   └─► формирователь кадров 20 мс → очередь кадров → net_task (WS binary)
```
- Все аудио-буферы — в PSRAM (`heap_caps_malloc(size, MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT)`), кроме маленьких DMA-буферов I2S (внутренняя RAM, DMA-capable).
- **Pre-roll ring**: последние `pre_roll_ms=1000` (настраиваемо до 2000) мс stereo: 1000 мс × 16000 × 2 канала × 2 байта = 64 КБ (2 с = 128 КБ). Кольцевой буфер i16; при старте свежего потока по кнопке/пробуждению содержимое копируется в начало потока первыми кадрами (флаги `PRE_ROLL`), затем идут новые кадры. После пробуждения кнопкой из deep sleep PSRAM обесточен — кольцо пусто: фактический `pre_roll_ms=0` (в `audio.begin` слать фактическую длину pre-roll, а не константу 1000; ~1000 бывает только после пробуждения из light sleep/активного PRE_ARMED или на USB).
- **Буфер дозаливки (unsent ring)**: до `max_buffer_s=60` с stereo = 3.84 МБ PSRAM. Используется, когда Wi-Fi/WS ещё не подключён после пробуждения или оборвался во время записи. В кольце хранятся **готовые кадры с отдельными метаданными** `{seq, first_sample, flags, payload[1280]}`; 20-байтный заголовок **сериализуется при выборке** (`AudioFrameCodec::encode`) — тогда первый кадр после разрыва получает `FIRST|DISCONTINUITY`, не переписывая уже накопленные данные. При переполнении старые кадры отбрасываются и на первом отправленном ставится `DISCONTINUITY`; при реконнекте после обрыва — новый `audio.begin` с `resume_of_stream_id`; `seq`/`first_sample` продолжаются со старого потока. Если поток на момент обрыва ещё не был анонсирован серверу (`StreamContext::announced=false`, кадры копились до первого `hello_ok`) — после подключения шлётся свежий `audio.begin` без `resume_of_stream_id` (первый кадр `FIRST|PRE_ROLL`), повторная досылка идёт как новый поток.
- **Формирователь кадров**: каждые 20 мс из I2S-данных формируется кадр ровно 320 сэмплов на канал (1280 байт payload) + 20-байтный заголовок протокола (`protocol/02`):
  ```
  offset 0: magic u32 = 0x31414956 ('V','I','A','1' на проводе)
  offset 4: version u16 = 1
  offset 6: channels u8 = 2
  offset 7: flags u8 (FIRST|DISCONTINUITY|PRE_ROLL|LAST)
  offset 8: seq u32 (с 0, +1 на кадр)
  offset 12: first_sample u64 (= seq * 320 на канал)
  offset 20: payload i16 LE interleaved: L0,R0,L1,R1,... (MIC1, MIC2)
  ```
  Итого 1300 байт на кадр. Отправка одним бинарным WS-сообщением (≤4096 байт лимита протокола). Таймлайн: при старте нового потока (`audio.begin`) `seq=0`, `first_sample=0`; pre-roll включается первыми кадрами (флаг `PRE_ROLL`), затем новые кадры продолжают нумерацию. При возобновлении (`AudioPipeline::streamResume`) `seq`/`first_sample` продолжаются с последнего значения старого потока. Заголовок сериализуется побайтово (явные LE-байты через `memcpy`/сдвиги), без `packed`-структур с невыровненным `u64` — так же, как в Rust-крейте (`protocol/PLAN` §4).
- Джиттер I2S: DMA-буферы; при переполнении/потере сэмплов (маловероятно) — пометить следующий кадр `DISCONTINUITY` и сдвинуть таймлайн (лог).
- Отправка только когда поток активен (сервер прислал `capture.start` или идёт локальный button-поток). В глубоком сне аудио-тракт выключен (ES7210 power-down, I2S остановлен).

## 3. Контракт модуля `puck_audio` (C++17, классы и роли GoF)

Компонент `components/puck_audio/` (C++17). Роли: `AudioPipeline` — **Facade** над захватом/кольцами/формирователем; `ICaptureSource` — **Adapter** к ES7210/I2S (`EspCodecCapture`); `FrameAssembler` — **Strategy** накопления 240→320 сэмплов; `AudioFrameCodec` (из `puck_proto`) сериализует заголовок при выборке; `IFrameObserver` — **Observer** для `net_task`/UI; `StreamContext` — **State** текущего потока. Никаких глобальных функций/структур — только классы с одной ответственностью и RAII; тонкий C-интерфейс допустим лишь на границе BSP/ESP-IDF.

```cpp
enum class AudioMode { StereoRaw, MonoAfe }; // MVP: StereoRaw (MIC1/MIC2, BF на сервере); MonoAfe — future hook

struct AudioConfig {
    uint32_t sample_rate_hz = 16000;
    uint8_t  channels = 2;
    uint16_t frame_ms = 20;
    AudioMode mode = AudioMode::StereoRaw;
    uint16_t pre_roll_ms = 1000;   // <= 2000; фактическая длина после deep sleep = 0
    uint32_t max_buffer_ms = 60000; // буфер дозаливки
    int8_t   gain_db = 0;
};

struct AudioFrameMeta {            // метаданные кадра хранятся отдельно от payload
    uint32_t seq = 0;              // номер кадра
    uint64_t first_sample = 0;     // таймлайн на канал
    uint8_t  flags = 0;            // FIRST|DISCONTINUITY|PRE_ROLL|LAST
};

struct StreamContext {             // State потока
    uint32_t seq = 0;
    uint64_t first_sample = 0;
    bool active = false;           // поток открыт (audio.begin отправлен/разрешён)
    bool announced = false;        // сервер уже знает stream_id (audio.begin ушёл по WS)
    bool pre_roll_pending = false;
    bool discontinuity = false;
    uint8_t pending_flags = 0;
    uint16_t actual_pre_roll_ms = 0; // 0 после deep sleep
};

struct AudioStats {
    uint32_t frames_captured = 0;
    uint32_t frames_dropped = 0;
    uint32_t buffer_overruns = 0;
    int16_t  last_peak_l = 0, last_peak_r = 0;
    uint32_t last_rms_l = 0, last_rms_r = 0;
};

class ICaptureSource {             // Adapter: ES7210 + I2S DMA (6×240)
public:
    virtual ~ICaptureSource() = default;
    virtual esp_err_t open(const AudioConfig& cfg) = 0;
    virtual esp_err_t start() = 0;
    virtual esp_err_t stop() = 0;
    virtual esp_err_t readSamples(int16_t* interleaved_lr, size_t frames, TickType_t timeout) = 0;
};

class IFrameSink {                 // Observer: очередь кадров для net_task
public:
    virtual ~IFrameSink() = default;
    virtual bool push(const AudioFrameMeta& meta, const int16_t* interleaved_lr) = 0;
};

class AudioPipeline {              // Facade
public:
    AudioPipeline(const AudioConfig& cfg, std::unique_ptr<ICaptureSource> capture,
                  IFrameSink& sink, IPsrAllocator& alloc);
    esp_err_t start();             // включить захват и audio_task
    esp_err_t stop();              // остановить захват (сон/пауза)
    esp_err_t setMuted(bool muted);
    esp_err_t setGainDb(int8_t gain_db);

    esp_err_t streamBegin();       // новый поток: seq/first_sample=0, pre-roll (если есть) первыми кадрами
    esp_err_t streamResume(uint32_t base_seq, uint64_t base_first_sample);
    esp_err_t streamEnd();
    bool      streamActive() const;
    void      markAnnounced();     // вызывается NetClient после фактической отправки audio.begin

    size_t readUnsent(uint8_t* dst, size_t max_len, uint32_t timeout_ms); // сериализует заголовок при выборке
    bool   hasUnsent() const;
    AudioStats stats() const;

private:
    FrameAssembler assembler_;     // 240→320 сэмплов
    PreRollRing pre_roll_;         // PSRAM
    UnsentRing unsent_;            // PSRAM, хранит метаданные + payload, заголовок не сериализуется заранее
    StreamContext stream_;
    std::unique_ptr<ICaptureSource> capture_;
    IFrameSink& sink_;
};
```

Примечания к контракту:
- `AudioPipeline::streamBegin()` инициируется до/независимо от WS: `NetClient` после фактической отправки `audio.begin` вызывает `markAnnounced()`; до этого `StreamContext::announced=false`. Если WS поднялся позже, кадры уже лежат в unsent ring и досылаются как свежий поток (`audio.begin` без `resume_of_stream_id`, первый кадр `FIRST|PRE_ROLL`), а не как resume.
- Заголовок кадра формируется **при выборке** из кольца/очереди (`AudioFrameCodec::encode(meta, payload)`): при resume первый выданный кадр получает `meta.flags |= FIRST|DISCONTINUITY`, при этом уже накопленные данные не переписываются. При переполнении кольца старые кадры отбрасываются, на следующем выданном ставится `DISCONTINUITY`, счётчик `frames_dropped` растёт.
- Callback/observer кадра вызывается из `audio_task` и не должен блокировать: складывает готовый кадр в очередь (`StreamBufferHandle_t`/ringbuf) для `net_task`. Если очередь переполнена — кадр уходит в кольцо дозаливки (до 60 с), а не теряется.
- Оба кольца живут в `AudioPipeline` (там же аудио-memory и таймлайн); `NetClient` забирает досылку через `readUnsent(dst, max_len, timeout_ms)`/`hasUnsent()`. При активном WS `net_task` забирает свежие кадры из очереди; при неактивном — они накапливаются в кольце дозаливки (до 60 с), после реконнекта сначала вычитываются накопленные, затем свежие (порядок по `seq`/`first_sample`).
- Потокобезопасность: доступ к кольцам — через мьютекс/критическую секцию или SPSC-структуры (audio_task — единственный писатель, net_task — единственный читатель; счётчики/флаги — atomic/portMUX). Не вызывать `malloc`/`printf` в audio_task; memory колец выделяется один раз при старте из PSRAM.
- Память: pre-roll 128 КБ + unsent 3.84 МБ + очередь кадров (~64 КБ) в PSRAM; DMA-буферы I2S во внутренней RAM (6×240 кадров, ~5.8 КБ на 2 канала).

## 4. Уровень сигнала, речь/тишина, экран от речи

- В `audio_task` раз в кадр (20 мс) считать RMS по MIC1/MIC2 (сумма квадратов i16 → RMS) и пик; обновлять `AudioStats` (лёгкие целочисленные операции).
- Порог «начало речи» для пробуждения/подсветки экрана: RMS выше `speech_threshold_dbfs` (по умолчанию −38…−45 дБFS, настраивается в NVS) в течение ≥ 2 кадров (40 мс); это не полноценный VAD, только индикатор активности для UI/экрана (сервер сам делает детекцию команд/тишины). Не использовать для старта записи (запись стартует по кнопке или по команде, распознанной сервером).
- Экран загорается при превышении порога речи, когда устройство бодрствует (LISTENING/DIM; PRE_ARMED — в P4b) и экран был выключен по таймауту; при глубоком сне аудио выключено — речь экран не разбудит (см. `03`).

## 5. Future hook под улучшения (не в MVP)

- **Лучеформирование на сервере** — основной режим MVP: шайба шлёт сырое stereo; сервер делает лучеформирование (по умолчанию `select_mic1`, после калибровки — delay-and-sum; см. `server/03` §3). Преимущество: можно менять алгоритм/калибровку без прошивки, stereo сохраняется в архив.
- **esp-sr AFE на устройстве** (позже): dual-mic beamforming + NS + VAD (+ AEC с MIC3 при использовании динамика); ESP32-S3 с 8 МБ PSRAM тянет; включение флагом конфига `audio_mode=MONO_AFE`; тогда шайба шлёт моно 16 кГц (как клиентский источник) и сервер не применяет свой BF. Не реализовывать в MVP; оставить перечисление/поле в конфиге.
- **MIC3 reference/AEC**: если позже добавить динамик и воспроизведение (подсказки/звуки), включить MIC3 как 3-й канал/использовать в AFE; в протоколе резерв для `channels` расширить позже (сейчас `channels=2` жёстко для шайбы).
- **24-бит/48 кГц архив с шайбы**: ES7210 поддерживает 24 бит/высокие частоты; для речи и TinyASR 16 кГц достаточно (полоса до 8 кГц); 48 кГц stereo по Wi-Fi удвоит трафик и memory буфера (60 с = 11.5 МБ > PSRAM) — оставить на будущее, если понадобится «аудиофильский» архив.
- **TF-буферизация**: см. `07-ambient-future-hooks.md`.

## 6. Тесты аудио-пайплайна

- On-device mic test (из Waveshare) на нашей прошивке: запись 5–10 с stereo 16 кГц MIC1/MIC2; выгрузка сырого PCM по USB/через тестовый сервер; анализ на Mac: частота 16 кГц, 2 канала, нет клиппинга, RMS, спектр, корреляция MIC1/MIC2 (для BF), правильный порядок каналов.
- Проверка заголовков кадров: `magic/version/channels/flags/seq/first_sample`; размер кадра 1300 байт; `seq` без пропусков; при переполнении — `DISCONTINUITY`; первый кадр потока `FIRST`; pre-roll кадры помечены `PRE_ROLL`; после resume `seq`/`first_sample` продолжаются (нет сброса в 0), первый кадр после разрыва `FIRST|DISCONTINUITY` (сериализация заголовка при выборке из unsent ring); после deep sleep `pre_roll_ms=0` и pre-roll кадров нет.
- Проверка отказа resume: сервер отвечает `error unexpected_message` (поток истёк по grace 90 с/был удалён) — `NetClient` логирует, показывает тост «Промпт не сохранён», сбрасывает unsent ring и завершает локальный поток без зависания; отдельно проверить fresh-поток, не анонсированный до `hello_ok` (`announced=false`) — уходит без `resume_of_stream_id`.
- Проверка кольца дозаливки: имитация отключения WS на 5–30 с во время записи → после реконнекта досылка без потери порядка, таймлайн корректен, сервер собирает полный промпт (или помечает разрыв при >60 с).
- Проверка экран-от-речи: порог срабатывает на голос, не срабатывает на тишину/шум вентилятора (подстроить порог на месте); задержка включения подсветки ≤100 мс после порога.
- Проверка памяти: свободный PSRAM после инициализации LVGL и буферов ≥ 2 МБ; отсутствие фрагментации/утечек после 100 циклов wake/sleep (мониторить `heap_caps_get_free_size` в логе).
- Проверка отсутствия blocking в audio_task: под нагрузкой Wi-Fi/LVGL нет пропусков кадров (счётчик dropped = 0 в обычной работе).
