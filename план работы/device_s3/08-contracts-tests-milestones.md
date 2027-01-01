# Шайба 08 — Контракты модулей, автомат состояний, тесты, этапы и приёмка

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы «Хранить архив на шайбе» — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.


## 1. Архитектура задач приложения (`app_main`) и C++ контроллеры

Прошивка — **C++17 с ООП и явными GoF-паттернами** (решение Ш-01; обязательное правило `AGENTS.md`/`знания/методология.md` §4); C-интерфейс только на границе ESP-IDF/BSP/LVGL (тонкие адаптеры). Точка входа `app_main` создаёт контроллеры и задачи, вся логика — в классах с одной ответственностью:

```
app_main()
  ├─ ConfigStore::load()            (NVS: wifi/server/token/zone/language/muted/device_id/калибровки)
  ├─ PowerController::init()        (wakeReason → RAM; power_monitor задача prio 3)
  ├─ MessageCodec/AudioFrameCodec   (puck_proto; host-тестируемые)
  ├─ AudioPipeline::start()         (ES7210/I2S/кольца PSRAM; audio_task ядро 1 prio 12)
  ├─ ImuDriver (Adapter)            (QMI8658A; при пробуждении прочитать/очистить STATUS1 WoM)
  ├─ FuelGaugeDriver (Adapter)      (BQ27220, первый замер)
  ├─ UiController::init()           (LVGL/LCD/тач; ui_task ядро 0 prio 5)
  ├─ NetClient::start(wake_reason)  (Wi-Fi/WS; net_task ядро 0 prio 8)
  ├─ BleController::start()         (фаза 2, опционально)
  └─ AppController (prio 6)         (State: события кнопки/тача/сети/сервера/питания → переходы)
```

Основной автомат `AppController` (**State**; классы-состояния или таблица переходов, но без процедурного «на всё»):
```cpp
enum class AppState {
    Boot = 0,        // инициализация после пробуждения
    PreArmed,        // P4b (WoM): экран on, ждём кнопку/зону; вне MVP (в MVP тач/кнопка будят сразу в Active/Recording)
    Listening,       // continuous commands-поток активен (по capture.start), экран может быть выкл (Dim)
    Recording,       // идёт запись промпта (кнопка или команда «начало промпта» от сервера)
    Processing,      // запись завершена, ждём recording.finalized (таймаут 20 с)
    Dim,             // бодрствуем (USB): экран off, аудио/команды активны
    Sleeping,        // подготовка deep/light sleep (в deep не возвращается)
};
struct AppEvent { AppEventKind kind; /* Button(tap|down|up), Cancel, TouchZone, TouchLang, TouchMute,
                    WakeMotion/Touch/Button/Charger, NetReady/NetLost, ServerEvent(ServerEvent),
                    BatteryLow, ScreenTimeout, MotionStill, BleCmd(фаза 2) */ };
```
Переходы:
- `Boot`: если `wakeReason==Button` → сразу `Recording` (локальный button-поток; `tap` при коротком нажатии / `down` при удержании; экран on; pre-roll после deep sleep пуст → `pre_roll_ms=0`, audio.begin с фактической длиной). Если тач в MVP → экран on `Dim`/`Listening` без записи и без PreArmed (PreArmed — только P4b после WoM). На USB → `Dim` (если без движения) / `Listening` при capture.start.
- `PreArmed` (**P4b**): button down/tap → `Recording` (свежий поток activation:"button", pre-roll из rings); touch zone/language/mute → остаёмся; сервер `capture.start` → `Listening` (если не идёт запись); motion timeout/screen timeout → `Dim` (USB) или `Sleeping` (батарея). В MVP PreArmed не используется: кнопка будит сразу в Recording, тач — в Dim/Listening.
- `Listening`: сервер `state recording` / `recording.started` (команда «начало промпта») → `Recording`; button `tap`/`down` в активном commands-потоке → `Recording` (override; второе `tap`/`up` шлём на сервер); `capture.stop` → `Dim`/`Listening`/сон по политике. При отказе источника (`error audio_unavailable`/`muted` от сервера на audio.begin или при capture.start) → локально не начинать поток, показать подсказку.
- `Recording`: стоп по кнопке зависит от жеста — в toggle это следующее нажатие (`down`), в push-to-talk — отпускание после удержания ≥ `button_ptt_threshold_ms` (~600 мс) → `audio.end` (локальный поток) или сервер `state processing`/`recording.finalized` (команда/override) → `Processing`. Долгое удержание в записи = PTT (не локальный сон/mute; старое правило ≥2 с убрано); промпт PTT не отменяется и `cancel` не шлётся; при `muted` кнопка запись не стартует; при свежем потоке по кнопке — end локального захвата, `audio.end`; ждём финализации (сервер шлёт `recording.finalized`) → показ текста из `recording.finalized.text` → затем `Listening`/`Dim`/сон по политике. Таймауты/обрыв источника → обработка как в серверном плане.
- `Processing`: ждём `recording.finalized` (не `text` — шайбе отдельное `text` в MVP не шлётся!), таймаут 20 с (второй проход длинного промпта идёт до 10+ с; при таймауте — тост «промпт не сохранён»/ошибка); на `recording.finalized`: `status=ready` → показать `text` 3–5 с; `status=failed`/`cancelled` → экран ошибки/тост; затем вернуться в `Listening` (если поток продолжается) или `Dim`/сон.
- `Dim`: screen off, аудио/команды активны (если voice-listen/commands), тач/кнопка/речь/сервер `state recording` → экран on (действие); `capture.stop`+батарея → сон; на батарее по таймауту → `Sleeping`.
- `Sleeping`: синхронизация с `NetClient` (буфер отправлен/таймаут 10 с), `AudioPipeline::stop()`, `UiController::showScreen(false)`, `ImuDriver::armWom()` (P4b), вооружить wake GPIO (кнопка/тач/IMU), `esp_deep_sleep_start()` (или light sleep по политике).
- События сервера: `state` обновляет UI/таймер записи (`source_lost=true` — индикатор «нет связи, ждём»); `target`/`language` обновляют цель/язык; `recording.started` — prompt_id/таймер; `recording.finalized` — финал (текст/failed/cancelled, снять ожидание); `preview` → UI partial; `zone.updated` → UI/подтверждение зоны; `error` → лог/UI (для `unexpected_message` на resume — тост «промпт не сохранён», сброс unsent ring); `config` сервером в MVP не шлётся (актуальна локальная политика NVS; `hello_ok.activation_config` — информационные значения).

## 2. Сводка C++ классов/контрактов (по файлам и ролям GoF)

- `puck_audio` (`02` §3): **Facade** `AudioPipeline` (start/stop/setMuted/setGainDb/streamBegin/streamResume/streamEnd/streamActive/markAnnounced/readUnsent/hasUnsent/stats), **Adapter** `ICaptureSource` (ES7210/I2S DMA 6×240), `FrameAssembler` (240→320 сэмплов), `IFrameSink`/**Observer**, `StreamContext`/**State** (+ `announced`), `PreRollRing`, `UnsentRing` (метаданные seq/flags отдельно; заголовок сериализуется при выборке).
- `puck_proto` (`05` §6): `AudioFrameCodec` (побайтовая LE-сериализация заголовка при выборке, кадр 1300 байт), `MessageCodec` (**Adapter** к cJSON с RAII), `ServerEvent`/`ServerMessageKind` — типизированный разбор (включая `RecordingStarted`, `RecordingFinalized`, `Target`, `Language`; `Text` — опция, шайбе в MVP не шлётся).
- `puck_net` (`05` §6): **State** `NetClient` (NET_IDLE/CONNECTING/READY/RECONNECTING/SLEEPING), `INetTransport` (**Adapter** к esp_websocket_client), `INetObserver` (**Observer**), очередь `NetEvent`; одна задача `net_task` шлёт всё по порядку; `capture.start`/ошибки/resume-отказ обрабатываются в `NetClient`.
- `puck_imu` (`03` §3): **Adapter** `ImuDriver` (QMI8658A, адрес 0x6B): `init()`, `armWom(threshold_mg, odr_hz, blanking_samples, use_int1=true)`, `disarmWom()`, `clearWomStatus()`, `readAccel(x,y,z)`, `isStill(threshold_mg,duration_ms)`, `womIrqActive()`. Полная последовательность WoM по даташиту (CTRL9 0x08/ACK через STATUSINT, не заводская функция).
- `puck_fuel` (`03` §3/§7): **Adapter** `FuelGaugeDriver` (BQ27220, адрес 0x55): `read(BatterySample&)` (`percent, voltage_mv, current_ma, charging`) и политика «липкого» USB в `IPowerPolicy` (отдельная Strategy, тестируемая на хосте).
- `puck_power` (`03` §8): **State** `PowerController`, **Strategy** `IPowerPolicy` (USB/низкий заряд), **Adapter** `IWakeSource`, **Observer** `IPowerObserver`, `PowerConfig` (NVS), `PowerEvent`; состояния Boot/SleepDeep/PreArmed(P4b)/AwakeDim/Active.
- `puck_ui` (`04` §4): **Observer** `UiController`, модель `UiModel` под mutex, `IUiActions` (**Command**-приёмник), `ILvglPort` (**Adapter** к BSP/LVGL под LvLock); LVGL вызывается только из `ui_task`.
- `puck_ble` (`06` §6, фаза 2): **State** `BleController`, `IBleStack` (**Adapter** NimBLE), `IBleObserver`, `BleCommand`.
- Общее: `AppController` (**State**) и очередь `AppEvent` между задачами (кнопка/тач/сеть/питание/сервер); `Button`/`Touch` — отдельные небольшие классы-драйверы с debounce/жестами и Observer-уведомлениями. C-интерфейс только на границе ESP-IDF/BSP/LVGL.

## 3. Тестирование

### Host-тесты C++ (на Mac, без платы; clang++/g++, GoogleTest/Unity)
- `MessageCodec`/`AudioFrameCodec`: сборка JSON всех исходящих сообщений (сравнение с эталонными полями, парсинг обратно), экранирование строк, лимиты буферов; разбор всех серверных сообщений из golden-фикстур `protocol/fixtures/v1/*.json` (`hello_ok`, `target`, `state`, `recording.started`, `recording.finalized`, `preview`, `capture.start`, `capture.stop`, `zone.updated`, `language`, `config`, `error`, `pong`; `text` — опция), неизвестные типы, отсутствующие/лишние поля, обрезанный `text` для экрана; заголовок аудио-кадра: поля/размеры/little-endian, u64 по смещению 12 без невыровненного доступа, `AudioFrameCodec::buildFrame` (1300 байт, порядок L/R).
- Кольца/поток: сериализация заголовка при выборке из unsent ring (первый кадр после разрыва получает `FIRST|DISCONTINUITY`, данные не переписываются); переполнение → `DISCONTINUITY`/`frames_dropped`; pre-roll пуст после deep sleep → `pre_roll_ms=0`; `announced=false` → свежий audio.begin без resume; отказ resume `unexpected_message` → сброс буфера/тост.
- Логика FSM `AppController` с моками событий: button wake→recording, touch wake→dim/listening без записи (MVP), WoM→pre_armed→timeout→sleep (P4b), commands→recording→processing→listening, финал по `recording.finalized` (ready/failed/cancelled, таймаут 20 с без `text`), cancel, buffer/resume.
- Автомат кнопки: press-down сразу старт записи + экран; короткое нажатие (< `button_ptt_threshold_ms`) = toggle (latch до следующего нажатия; следующее нажатие стоп); долгое удержание ≥ порога = push-to-talk (стоп на отпускании); долгое нажатие не вызывает сон/mute и `cancel` не шлёт; покрыть таблицей переходов и проверить отсутствие потери первых слов.
- Политики `IPowerPolicy`: «липкий» USB (положительный ток/заряд → USB; ток≈0 не сбрасывает; отрицательный ток ≥60 с → батарея), критический заряд ≤3% → не писать/сон; порог/гистерезис тестируются без железа.

### On-device тесты (на плате, с логированием; строгий gate `device_s3/AGENTS.md`)
1. **Bring-up** (см. `01` §4): чип/PSRAM/flash, консоль, audio mic test, LCD/тач, IMU (INT1 GPIO8; проверить R51), кнопки GPIO0, battery/USB-детект по току, Wi-Fi.
2. **Аудио**: 10 с stereo запись → выгрузка/анализ на Mac (16 кГц, 2 канала, уровень/клиппинг, порядок MIC1/MIC2, корреляция для BF); заголовки кадров; буфер дозаливки при отключении WS; отсутствие dropped кадров под нагрузкой; DMA 6×240 → кадры 320.
3. **Сеть/протокол**: с тестовым сервером на Mac (WS-эмулятор из `server/06` или Python-заглушка) — hello/hello_ok, capture.start→audio.begin/кадры→capture.stop→audio.end, button-поток (tap/hold), zone.set→zone.updated, mute.set (кадры прекращаются), set_language, preferences.set, отказ `capture.start` на батарее (`error audio_unavailable` → сервер сразу берёт mic цели), battery, ping/pong; ошибочный токен; реконнект; resume после обрыва (таймлайн продолжается; первый кадр FIRST|DISCONTINUITY); отказ resume (`error unexpected_message`) → тост/сброс; приём `recording.started`/`recording.finalized` с текстом; провижининг CLI (токен без эха/логов).
4. **UI/тач**: сектора mac/win (локально/сервер/офлайн-цель/откат при ошибке), язык, mute, состояния idle/listening/recording/processing, таймер записи, partial ≤2 Гц, финальный текст из `recording.finalized`, экран ошибки failed/cancelled/таймаут 20 с, таймаут экрана 15 с (локальная политика, не серверный config), тач-пробуждение без случайного выбора, речь→экран.
5. **Питание/сон (P4a)**: кнопка BOOT/GPIO0 из deep sleep → запись сразу, экран ≤300 мс, буфер досылает всё (до 60 с буфер, засыпание ждёт отправки до 10 с независимо); тач GPIO4 из deep sleep → экран on без записи; pre-roll после deep sleep пуст (`pre_roll_ms=0`); «положил» (P4b) → экран гаснет → сон; замеры токов в состояниях (USB-тестер/BQ27220), оценка автономности; 100 циклов wake/sleep без утечек PSRAM/heap; поведение при ≤3% (не писать, «зарядите», сон); USB-детект по току с гистерезисом (втыкание USB в deep sleep не будит).
5b. **WoM (P4b)**: подъём со стола (порог, ложные при печати/стуке, причина пробуждения STATUS1.WoM), нет мгновенных повторных пробуждений (GPIO8 высокий перед сном, начальный уровень INT1=1), PreArmed 20 с → сон, запись только кнопкой, no-motion → сон.
6. **BLE (фаза 2)**: скан/подключение, статус, события, команды, токен, ток с BLE, отсутствие помех Wi-Fi/аудио.
7. **Soak**: 2–4 часа на USB в режиме commands (поток + периодические промпты/смена зоны/языка) — без watchdog-сбросов, утечек, роста dropped кадров; ночь на батарее в deep sleep с кнопкой/тачем (и WoM в P4b) и периодическими подъёмами — заряд/стабильность.

## 4. Критерии приёмки MVP шайбы (P0–P5a; WoM/PreArmed — P4b)

- [ ] Проект собирается и прошивается через выбранный ESP-IDF (предложено общий 5.5.5; fallback раздельные version для flavor при несовместимости LCD BSP) / Espressif IDE; `sdkconfig.defaults`/разметка зафиксированы; документация сборки/прошивки/провижининга в `device_s3/firmware/README.md`; язык C++17/ООП/GoF по методологии.
- [ ] PINMAP.md зафиксирован по схеме Rev1.1 (INT1 QMI8658→GPIO8/R51, TP_INT→GPIO4, BOOT→GPIO0, INT2→3V3, VBUS→GPIO нет) и проверен на плате в P0/P1.
- [ ] Аудио 16 кГц stereo PCM16 (MIC1/MIC2) идёт по WS кадрами 20 мс с корректным заголовком; DMA 6×240→320; уровень/порядок каналов проверены; без lossy-сжатия.
- [ ] `hello`/`hello_ok` с токеном; `capture.start` (commands) → непрерывный поток; `capture.stop` → `audio.end`; на батарее `capture.start` отклоняется `error audio_unavailable` и сервер сразу берёт mic цели; button-поток (activation:"button") с pre-roll (фактическая длина; после deep sleep 0); `audio.end` по повторному `tap` (toggle, по умолчанию) или по отпусканию (hold); сервер (настоящий или эмулятор) принимает поток без ошибок.
- [ ] Кнопка из deep sleep: пробуждение, экран on, немедленный локальный захват, Wi-Fi/WS догоняет, буфер досылает промпт целиком (без потери начала фразы) при задержке подключения до 10 с (буфер держит до 60 с; сон ждёт отправки до 10 с — разные параметры).
- [ ] Тач из deep sleep будит по GPIO4 (экран on, без записи); кнопка всегда будит; втыкание USB в deep sleep не будит.
- [ ] Финал промпта на шайбе приходит через `recording.finalized` (`status`, `text`, `error.code`, `delivery_status`), НЕ через отдельное `text`; показ текста 3–5 с; failed/cancelled/таймаут 20 с → экран ошибки/тост «промпт не сохранён».
- [ ] Экран загорается при начале речи (в бодрствующем режиме с voice-listen) и при кнопке/таче; гаснет по локальному таймауту 15 с (не во время записи/обработки); `activation_config` из hello_ok — информационный, источник истины NVS.
- [ ] Тач: сектора `MAC`/`WIN` меняют зону (локально+NVS+сервер), подтверждение `zone.updated`, корректная обработка офлайн-цели/ошибки; mute и язык работают; UI отражает idle/listening/recording/processing/partial/final/battery/wifi.
- [ ] Сон (P4a): на батарее deep sleep с wake кнопкой/тачем (замеренный средний ток и оценка автономности в `POWER.md`); на USB — бодрствование/DIM с командами; заряд отображается; низкий заряд обрабатывается (≤3% — не писать, «зарядите», сон).
- [ ] Провижининг через USB CLI сохраняет Wi-Fi/сервер/токен/зону в NVS и переживает перезагрузку; токен/пароль не логируются и **не эхоятся при вводе**.
- [ ] Нет watchdog-сбросов/утечек за soak; PSRAM свободно ≥2 МБ после инициализации; dropped кадров = 0 в штатной работе.
- [ ] **P4b (после MVP)**: WoM подъём со стола будит (экран/аудио, pre-roll заполняется), ложные срабатывания от печати минимальны; PreArmed 20 с→сон; запись только кнопкой; нет мгновенных повторных пробуждений; положенные на стол → экран гаснет/сон (no-motion).
- [ ] BLE — опционально фаза 2 (если включён: scanning/status/commands работают и не ухудшают аудио/питание существенно).

## 5. Этапы разработки прошивки (ориентировочно)

**P0. Среда и сборка (0.5–1 день)**: строгий gate `device_s3/AGENTS.md`: Espressif-IDE → пересобрать/прошить все примеры Waveshare (в т.ч. через MCP) → своё приложение → ручное ревью пользователя. Установить ESP-IDF (предложено общий 5.5.5 для обоих flavor; проверить сборку LCD BSP/примеров LCD, исторически 5.5.4; fallback раздельный toolchain), собрать пример `06_mic_test`, прошить, увидеть логи; создать проект `device_s3/firmware` (C++17, CMake) с BSP-компонентом и sdkconfig; зафиксировать UPSTREAM/revision; проверить чип/PSRAM/flash, запайку R51. Milestone: наш пустой проект собирается/шьётся/логирует; PINMAP.md сверён с платой и схемой Rev1.1 (INT1 GPIO8, TP_INT GPIO4, BOOT GPIO0, INT2 3V3, VBUS нет).

**P1. Bring-up платы (1–2 дня)**: mic test (stereo 16k в PSRAM), LCD/подсветка/тач, QMI8658 (данные + INT1 GPIO8 + ручная проверка WoM-последовательности), кнопки GPIO0, BQ27220/USB-детект по току, тач-wake GPIO4, проверка ext1 ANY_LOW. Milestone: периферия отвечает, PINMAP.md подтверждён на плате.

**P2. Аудио-модуль и протокол (1–2 дня)**: C++ `puck_audio` (AudioPipeline, DMA 6×240→320, кольца pre-roll/дозаливки с метаданными отдельно), `puck_proto` (AudioFrameCodec/MessageCodec + host-тесты на golden-фикстурах), `puck_net` (NetClient State, Wi-Fi, WS, hello/hello_ok, очередь, отправка кадров, `error audio_unavailable`, resume/отказ), CLI провижининга (токен без эха). Milestone: с тестовым сервером на Mac идёт валидный поток 16 кГц stereo по кадрам; логика сообщений покрыта host-тестами.

**P3. UI/тач/зоны/состояния (1–2 дня)**: C++ `puck_ui` (UiController Observer/UiModel, `recording.finalized` финал), сектора, статусы, partial/final/error, battery/wifi/mute, язык; тач-события, синхронизация зоны, локальные таймауты экрана, пробуждение от речи/кнопки/тача. Milestone: UI удовлетворяет §4; на реальном сервере видна смена зоны/mute; финал приходит через `recording.finalized`.

**P4a. Питание/сон/пробуждение кнопкой/тачем (1 день)**: `puck_power` (PowerController State, IPowerPolicy), deep sleep + ext1 ANY_LOW GPIO0/GPIO4, быстрый старт записи кнопкой с буфером дозаливки (pre_roll=0 после deep sleep), сон с ожиданием буфера 10 с, USB-детект по току с гистерезисом, BQ27220 ≤3%, замеры токов. Milestone: кнопка из сна даёт полный промпт без потери начала; тач будит экран; замеры токов в POWER.md; автономность оценена.

**P4b. WoM и no-motion (после MVP, 0.5–1 день)**: ручной драйвер QMI8658A WoM (CTRL9 0x08/ACK через STATUSINT, INT1 GPIO8 начальный уровень 1, INT2 off), PreArmed (20 с→сон), no-motion → сон, подбор порога/blanking. Milestone: подъём со стола будит экран/pre-roll без записи, кнопка стартует; ложные минимальны; замеры WoM-сна.

**P5a. Интеграция с реальным сервером и mac-клиентом (1–2 дня)**: сквозные сценарии дома: зона mac, кнопка/команды, auto-выбор цели, вставка на Mac, архив stereo в БД, финал/ошибка, переключение зоны. Milestone: сквозные сценарии с реальными сервером/mac-клиентом работают.

**P5b. Интеграция с Windows-клиентом (после реализации клиента Windows, 0.5–1 день)**: зона win, переключение сектора при работе за Windows ПК, вставка/архив на Windows; зависимость от этапа W-клиента (см. windows-client план).

**P6. Полировка/надёжность (1–2 дня)**: soak, реконнекты, resume, лимиты буфера, логи, README/RUNBOOK, обновление критериев приёмки; при желании — BLE фаза 2 и задел ambient (P7). Milestone: все чекбоксы §4 закрыты.

## 6. Риски и что проверить раньше

- **GPIO/wake (закрыто схемой Rev1.1, проверить на плате в P0/P1)**: BOOT/GPIO0, TP_INT/GPIO4, QMI_INT1/GPIO8 — RTC, доступны для ext1 ANY_LOW; INT2 посажен на 3V3; VBUS→GPIO нет. Проверить запайку R51 (0Ω). На S3 использовать `esp_sleep_enable_ext1_wakeup_io(..., ESP_EXT1_WAKEUP_ANY_LOW)`, не `esp_deep_sleep_enable_gpio_wakeup()`. Если R51 не запаян или тач не будит — задокументировать и оставить кнопку как основной wake.
- **WoM (P4b)**: заводская функция Waveshare дефектна (нет CTRL9 0x08); писать свой драйвер по даташиту; начальный уровень INT1=1 обязателен для ext1 ANY_LOW; STATUSINT для handshake; INT2/DRDY→INT2 отключить; линия INT1 переключается на события — не трактовать уровень как статус. Ложные от вибраций стола — подобрать порог/blanking и короткий PreArmed таймаут.
- **USB-детект**: нет VBUS GPIO, STAT только на LED; при заряженной батарее ток≈0 — «липкий» USB с гистерезисом ≥60 с; в deep sleep втыкание USB не будит (задокументировать); проверить USB-Serial-JTAG/light sleep в P1.
- **PSRAM в deep sleep обесточивается**: буфер дозаливки (до 60 с) теряется при засыпании; политика — не засыпать до отправки, но не дольше `sleep_buffer_timeout_ms` (10 с — отдельный параметр, не путать с буфером 60 с); при потере — явная ошибка на экране «Промпт не сохранён» (не молчать). Проверить в P4a.
- **Wi-Fi reconnect после deep sleep**: задержка 0.5–2 с; проверить на домашнем роутере; буфер досылки обязан покрывать; проверить, что сервер корректно склеивает `resume_of_stream_id`/DISCONTINUITY; отказ resume (`error unexpected_message`) обрабатывается тостом/сбросом буфера, не зависанием.
- **Ток deep sleep**: утечки LCD/регуляторов/тача могут превысить сам WoM; измерить реально, при необходимости отключать/переводить в power-down тач/кодек/экран, проверить `gpio_hold`/изоляцию пинов в сне.
- **CST816S в сне**: оставлять в low-power с INT wake (GPIO4) или выключать; проверить ток.
- **Батарея/глубокий разряд**: при ≤3% не писать во флеш, экран «зарядите», сон; проверить наличие protection-платы аккумулятора.
- **ESP-IDF/BSP**: не обновлять выбранную версию IDF без проверки сборки BSP обоих flavor; зафиксировать версии компонентов.
- **Память**: LVGL+буферы в PSRAM; не переполнить внутреннюю RAM стеками задач (особенно NimBLE/LVGL/WS); мониторить `heap_caps_get_free_size` для внутренней и PSRAM в логах.
- **BLE (фаза 2)**: не включать в MVP, чтобы не рисковать сроками/питанием; если включать — проверить сосуществование с Wi-Fi во время потока.
