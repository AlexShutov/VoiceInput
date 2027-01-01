# Прошивка шайбы VoiceInput — план (Waveshare ESP32-S3-Touch-LCD-1.85B)

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы "Store archive on puck" — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна/скрыта. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.
>
> **Редакция 2027-01-01 (UI: три экрана, синусоиды, приёмники):** главный экран — живые пересекающиеся синусоиды во время диктовки в центре, внешняя дуга заряда батареи толщиной ~3 мм (зелёный→красный), кольцо секторных кнопок выбора приёмника ввода (MacBook/Windows ПК и др.; список присылает сервер в `hello_ok.devices` и `devices.list`; выбор — `select_target explicit` с шайбы), внизу маленький сектор с шестерёнкой → экран настроек. Настройки — привязка/отвязка Voice Lock (и disable/enable по канону), toggle "Archive all dictations" только при наличии TF-слота (AMOLED скрыта), mute; третий экран — телепромптер с текстом предложениями почти на весь экран и подсветкой слов светло-небесно-синий → тёмно-синий. Дизайн/контракты — `04-ui-touch-zones.md` (переписан под три экрана), сообщения — `05-network-protocol.md`, сервер — `server/04-routing-clients.md`.


Отдельный компонент: прошивка для шайбы на **ESP32-S3R8** (Waveshare ESP32-S3-Touch-LCD-1.85B). Работает с сервером на MacBook по Wi-Fi через WebSocket (`/ws/puck`), с сырыми PCM-кадрами (без lossy-сжатия). В MVP шайба — портативный настольный микрофон с круглым тач-экраном, кнопкой, аккумулятором и сном с пробуждением по движению/кнопке/тачу; дома питается от USB-C; в поездках остаётся дома (диктовка в дороге идёт через встроенный микрофон MacBook). Будущий «Room Audio Hub (Pi 5 + комнатные ESP) пока не делаем — только совместимые хуки.

## 1. Аппаратные факты (проверено ранее в сессии «Качество микрофона ESP32-S3-Touch-LCD-1.85B»)

- **ESP32-S3R8**: 8 МБ PSRAM, 16 МБ Flash, Wi-Fi 2.4 ГГц + BLE 5.0, USB-C.
- **Микрофоны**: два аналоговых MEMS (dual-mic array) → **ES7210** (4-канальный АЦП, 24 бит, 8–100 кГц, 102 дБ SNR, −85 дБ THD+N; I²C `0x80`; I²S: MCLK GPIO2, BCLK GPIO48, LRCK GPIO38, DIN GPIO39).
  - MIC1 + MIC2 — дифференциальные входы ES7210;
  - MIC3 — reference-канал от усилителя/динамика (для AEC), не микрофон;
  - Waveshare пример `06_mic_test` пишет **16 кГц stereo PCM16** (MIC1/MIC2 раздельно) в PSRAM до 5 с; AEC/wake-word не запускает; динамик PA при записи выключен.
- **Аудиовыход**: ES8311 (24 бит, 100 дБ SNR, I²C/I²S) → **NS4150B** → пэды под внешний динамик (в комплект обычно не входит). В MVP динамик не обязателен (звуковые подтверждения — опция позже).
- **Экран**: 1.85″ круглый 360×360, ST77916 (QSPI) + тач CST816S (I²C).
- **IMU**: QMI8658A (6D, акселерометр + гироскоп; аппаратный Wake-on-Motion (WoM), Any/No/Significant-Motion, Tap; по даташиту акселерометр-only low-power 30–55 µA при 3–128 Гц, гироскоп ~651 µA, 6DOF ~0.75–1 мА). По схеме Rev1.1: **INT1 → GPIO8** (RTC, через R51 0Ω), **INT2 посажен на 3V3** (не использовать), адрес I²C `0x6B`.
- **Питание/прочее**: fuel gauge **BQ27220** (I²C) — заряд/напряжение/ток; RTC **PCF85063**; TF-слот (SDMMC 4-bit); батарейный разъём MX1.25 (часто 500 мА·ч в комплектах); кнопки BOOT/PWR; зарядник **ETA6098** (STAT только на LED), **VBUS→GPIO нет** — USB определяется по току BQ27220 с гистерезисом (см. `03` §7). Пады I²C/UART/USB.
- Точные GPIO для LCD/подсветки/тача/IMU/кнопок/батареи/SD зафиксированы по схеме Rev1.1 и BSP в `device_s3/firmware/docs/PINMAP.md`: INT1 QMI8658 → GPIO8, TP_INT → GPIO4, BOOT → GPIO0 (все RTC, wake из deep sleep ext1 ANY_LOW), INT2 → 3V3, PWR — аппаратный latch. На плате в P0 проверить запайку R51 (0Ω).

## 2. Роль прошивки в системе и протокол

- Источник аудио для сервера: stereo 16 кГц PCM16 (L=MIC1, R=MIC2), кадры 20 мс с 20-байтным заголовком протокола (`protocol/02`), сырой PCM по WS без сжатия (512 кбит/с на LAN).
- Управление сессиями по протоколу `protocol/03`: `hello/hello_ok`, `devices.list`, `select_target` (с шайбы `explicit`), `capture.start/capture.stop`, `audio.begin/audio.end`, `button {action:"tap"|"down"|"up"}`, `zone.set` (legacy), `mute.set`, `set_language`, `preferences.set`, `cancel`, `battery`, `ping/pong`, приём `state/target/language/preview/recording.started/recording.finalized/zone.updated/config/error` (финал промпта приходит шайбе в `recording.finalized` с полем `text`; отдельное `text` шлётся только целевому клиенту и шайбе в MVP не отправляется). Список приёмников приходит при подключении (`hello_ok.devices`) и при изменениях (`devices.list`).
- Приёмник ввода выбирается тапом по секторной кнопке кольца главного экрана; выбор сохраняется в NVS (`selected_client_id`) и отправляется серверу `select_target {mode:"explicit", target_client_id, source:"puck_touch"}`; сервер валидирует известный клиент, ставит закреплённый таргет (причина `manual_puck_receiver`), обновляет зону шайбы по зоне клиента и рассылает `target`/`devices.list`. Старые сектора зон `mac`/`win` заменены кольцом приёмников; `zone.set` остаётся совместимым legacy-путём. Кнопка шайбы закрепление не ставит: цель промпта от кнопки — выбранный приёмник шайбы (если онлайн), иначе клиент зоны/последний известный (one-shot).
- Экран шайбы — **три экрана** (`MainScreen`, `SettingsScreen`, `TeleprompterScreen`) по `04-ui-touch-zones.md`: главный (синусоиды + дуга батареи + кольцо приёмников + шестерёнка), настройки (привязка/отвязка Voice Lock + toggle архива только для flavor с TF-слотом + mute; AMOLED строка архива скрыта), телепромптер (текст предложениями почти на весь экран, слова светло-небесно-синий → тёмно-синий, "Done"). Файлы анимаций/синусоид/вёрстки — `components/ui_common/{animations,widgets,screens,theme,teleprompter}` (см. 04 §8).
- **Режимы активации (D18)**: **USB-питание** — микрофон в режиме ожидания голосовых команд (opt-in; можно отключить; запись начинается только по "start prompt") (ES7210+I2S, commands-поток ожидания команд (запись по "start prompt")), запись стартует только по фразе "start prompt" и заканчивается по "end prompt" (кнопка запись не запускает); **батарея** — первое нажатие кнопки BOOT стартует запись и будит экран, повторное останавливает, фразы не парсятся; экран загорается при нажатии/фразе/подъёме и гаснет по таймауту/бездействию/положению на стол; контент экрана — позже.
- Сон: глубокий сон по умолчанию на батарее, пробуждение от кнопки/тача/WoM (QMI8658); при пробуждении кнопкой запись стартует сразу и первые слова буферизуются в PSRAM до поднятия Wi-Fi, затем досылаются — потери начала фразы нет (pre-roll после deep sleep пуст: `pre_roll_ms=0`). Тач из deep sleep будит по GPIO4 (RTC, ext1). **WoM с существенным порогом** («взял в руку и готовлюсь нажать кнопку») реализуется позже, после MVP (P4b): будит экран/Wi-Fi/кольцо pre-roll, но запись не стартует; старт — только кнопкой. Состояние PRE_ARMED появляется в P4b; в MVP кнопка будит сразу в запись, USB — в ACTIVE/DIM. Возобновление после обрыва — `audio.begin` с `resume_of_stream_id`, таймлайн продолжается (сервер ждёт до 90 с). На батарее шайба отклоняет `capture.start` (`error audio_unavailable`), если режим ожидания голосовых команд (opt-in) не разрешено её политикой (`voice_listen_on_battery`); на USB commands-поток ожидания команд (запись по "start prompt") включён всегда (сервер шлёт `capture.start`).
- BLE (опционально, фаза 2): быстрый канал управления/пробуждения (зона, кнопка, пробуждение), **не аудио** (ESP32-S3 без LE Audio; сырой PCM по BLE на пределе).
- В MVP нет: лучеформирования на устройстве (делает сервер), AEC/esp-sr AFE (future hook), динамика/звуковых подсказок (future hook), фонового режима команд (future hook), Wi-Fi provisioning через приложение (MVP — USB-serial CLI/NVS).
- Отдельная прошивка не зависит от кода сервера/клиентов, кроме протокола и крейта `voiceinput-protocol` как эталонной спеки; на C++17 — своя реализация сообщений (cJSON через RAII-обёртку) и заголовка кадра.

## 3. Технологический стек и среда разработки

- **ESP-IDF**: предложен общий **v5.5.5** для обоих flavor (LCD-1.85B и AMOLED-1.75C) — проверить сборку legacy LCD BSP в P0; исторические примеры LCD использовали v5.5.4, AMOLED — v5.5.5/6.0.2; fallback при несовместимости — раздельные версии/toolchain по flavor (подтвердить у пользователя, см. `Biometric log/README.md` п.7).
- Среда: **VS Code + расширение «Espressif IDF»** (или отдельный Espressif-IDE) с выбранным ESP-IDF (5.5.5 предлагается по умолчанию) и инструментами для `esp32s3`; альтернатива — только CLI (`idf.py`). Пользователь просил «скачать и настроить esp studio» — в плане шаги установки в `device_s3/01-hardware-bringup-toolchain.md`.
- Язык: **C++17** с ООП и явными GoF-паттернами (обязательно по `AGENTS.md`/`knowledge/methodology.md` §4): классы с одной ответственностью, RAII, без процедурного кода и god-объектов. C-интерфейс — только на границе BSP/LVGL/ESP-IDF (тонкие адаптеры); LVGL вызывается из C++-обёрток под `LvLock`. Примеры GoF-ролей: `AudioPipeline` (Facade/Strategy формирования кадров), `NetClient` (State жизненного цикла соединения), `PowerController`/`AppController` (State), `UiController` (Observer), драйверы `ImuDriver`/`FuelGaugeDriver` (Adapter).
- Компоненты ESP-IDF / managed components: `esp_wifi`, `esp_netif`, `nvs_flash`, `esp_event`, `esp_timer`, `freertos`, `esp_websocket_client`, `esp_http_client` (опц.), `esp_driver_i2s`, `esp_driver_i2c`, `esp_lcd_st77916` + `esp_lcd_touch_cst816s` (из BSP Waveshare), `esp_codec_dev` (ES7210/ES8311, из BSP), `lvgl` (версия из BSP Waveshare), `cJSON` (в IDF), `driver/gpio`, `esp_sleep`, `esp_pm`, `mdns` (опц.), `nvs_flash`, `sdmmc` (future hook под TF), драйверы QMI8658A/BQ27220/PCF85063 (свои лёгкие или из SensorLib Waveshare — проверить лицензию/размер; рекомендовано свои минимальные драйверы по даташитам).
- Основа проекта: скопировать/адаптировать BSP-компонент из Waveshare репозитория `github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B` (пример `06_mic_test` как база для I2S/ES7210, `factory`/esp_xiaozhi как пример LVGL/тача/питания) в `device_s3/firmware/components/bsp_ws185b` с фиксацией ревизии; не тянуть весь репозиторий примеров.
- Структура проекта (создаётся при реализации):

```
device_s3/
├── PLAN.md, 01..08 (этот план)
└── firmware/
    ├── CMakeLists.txt, sdkconfig.defaults, partitions.csv
    ├── main/ (app_main, задачи, конфиг, CLI)
    ├── components/
    │   ├── bsp_ws185b/        # BSP Waveshare (I2C, LCD, touch, backlight, SD, buttons, IMU/PMIC шины)
    │   ├── puck_audio/        # C++: AudioPipeline (ES7210+I2S 16k stereo, кольца PSRAM, кадры)
    │   ├── puck_proto/        # C++: AudioFrameCodec, MessageCodec (JSON, заголовок кадра)
    │   ├── puck_net/          # C++: NetClient (State), Wi-Fi, WS, реконнект, буфер, CLI
    │   ├── puck_power/        # C++: PowerController (State), сон, WoM, кнопка/тач, батарея
    │   ├── puck_ui/           # C++: UiController (Observer) + LVGL круглый UI
    │   ├── puck_imu/          # C++: ImuDriver (Adapter) QMI8658A + WoM/no-motion
    │   ├── puck_fuel/         # C++: FuelGaugeDriver (Adapter) BQ27220
    │   └── puck_ble/          # (фаза 2) BLE управление/пробуждение
    └── tests/ (host-тесты протокола/FSM на ПК + on-device тесты)
```

## 4. Задачи/приоритеты FreeRTOS и распределение ресурсов

- Ядро 0 (pro): Wi-Fi/WS/TCP, LVGL/UI, кнопка/тач, энергоменеджмент.
- Ядро 1: аудио-захват (I2S DMA → кольцо PSRAM) и формирование кадров; приоритет аудио выше сетевого; никаких блокировок в аудио-задаче.
- Задачи и приоритеты (ориентир, настроить): `audio_task` prio 12, `net_task`/WS event 8, `ui_task`/LVGL 5, `power_monitor` 3, `cli` 2; стек задач из PSRAM/внутренней RAM по необходимости (стек LVGL/WS побольше; следить за внутренней RAM — PSRAM для буферов аудио/LVGL, внутренняя для DMA/стека).
- Бюджет PSRAM (8 МБ):
  - LVGL framebuffer(ы): 360×360×2 байта = 259 КБ ×2 (double buffer) ≈ 0.52 МБ + объекты/шрифты ~0.2–0.5 МБ;
  - кольцо pre-roll 2 с stereo 16 кГц i16: 2×16000×2×2 = 128 КБ;
  - буфер дозаливки при обрыве Wi-Fi до 60 с stereo: 60×16000×4 = 3.84 МБ;
  - DMA/буферы I2S/сети: ~100–300 КБ;
  - итого ~5 МБ, запас ≥2.5 МБ (не занимать весь PSRAM под аудио-буфер >4.5 МБ).
- Бюджет Flash (16 МБ): приложение + BSP + LVGL + шрифты (кириллица/латиница) + NVS; OTA (опционально позже): 2 слота приложений (например, 2×4 МБ) + otadata + NVS + оставшееся; `partitions.csv` предусмотреть OTA-совместимую разметку с самого начала.
- Внутренняя RAM: следить за DMA-capable буферами (I2S DMA, Wi-Fi); большие буферы — `heap_caps_malloc(..., MALLOC_CAP_SPIRAM)`; не выделять большие массивы на стеке.

## 5. Файлы плана

- `01-hardware-bringup-toolchain.md` — установка ESP-IDF/Espressif IDE, проект, пины/BSP, bring-up платы (mic test, LCD, touch, IMU, fuel gauge, кнопки, USB), USB-консоль и провижининг Wi-Fi/сервера.
- `02-audio-pipeline.md` — ES7210/I2S захват stereo 16 кГц, MIC1/MIC2/MIC3, кольца PSRAM, кадры протокола, gain/mute, приоритеты задач, (future hook AFE/лучеформирования).
- `03-power-sleep-wake.md` — конечный автомат питания, QMI8658A WoM и no-motion, пробуждение кнопкой/тачем/движением, экран/подсветка/кодек, Wi-Fi modem sleep, заряд/батарея, дозаливка после пробуждения, замеры токов.
- `04-ui-touch-zones.md` — круглый LVGL UI (три экрана): главный экран с живыми пересекающимися синусоидами, внешней дугой заряда ~3 мм (зелёный→красный), кольцом секторных кнопок приёмников и шестерёнкой; экран настроек (привязка/отвязка Voice Lock, toggle архива только при TF-слоте, mute); телепромптер (текст предложениями, подсветка слов светло-небесно-синий → тёмно-синий); файлы анимаций/синусоид/вёрстки в `ui_common`; таймауты/пробуждение экрана; NVS `selected_client_id`.
- `05-network-protocol.md` — Wi-Fi STA, WS-клиент `/ws/puck`, auth, hello, `devices.list`/`select_target explicit`, audio.begin/end, кадры, button/zone(mute)/battery, ping/pong, реконнект/backoff, буфер дозаливки, провижининг через USB-serial CLI, NVS (`selected_client_id`), mDNS/IP, время.
- `06-ble-control-wake.md` — опциональный BLE (фаза 2): сервис/характеристики, события пробуждения/кнопки/зоны, энергопотребление, ограничения (не аудио).
- `07-ambient-future-hooks.md` — future hooks for Room Audio Hub (Pi 5): режим `ambient`, непрерывный поток на Pi, TF-буферизация, триггеры — без реализации в MVP.
- `08-contracts-tests-milestones.md` — C++ классы/роли GoF и контракты модулей, состояние/события, тесты, этапы, критерии приёмки.
