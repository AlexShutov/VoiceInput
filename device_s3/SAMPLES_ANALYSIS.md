# Анализ заводских примеров Waveshare и ESP-Brookesia

Постоянные заметки проекта по эталонным исходникам в `device_s3_samples/` (папка локальная, в git не коммитится). Источники и команды клонирования — `SAMPLES_SOURCES.md`; правила использования эталонов — `GOLDEN_FEATURE.md`.

Ревизии на 2026-12-31:
- **Waveshare** `ESP32-S3-Touch-LCD-1.85B` — commit `5a98b8da1948340c07032a408ac0d93c47ca558f` (ветка master на момент клона).
- **ESP-Brookesia** — commit `b9f415fd79eb462a2230c3635e4fdfd5f7e4f3e2` (master/v0.8, а заводская прошивка — на 0.6.0-beta2).

Обозначения путей ниже: `WS/` = `device_s3_samples/ESP32-S3-Touch-LCD-1.85B/`, `BR/` = `device_s3_samples/esp-brookesia/`.

## 1. Карта источников (фича → эталон)

| Фича | Где эталон | Комментарий |
|---|---|---|
| Пины, BSP, драйверы платы | `WS/examples/factory/components/esp32_s3_touch_lcd_1_85B/include/bsp/esp32_s3_touch_lcd_1_85B.h`, `bsp_board.cpp`, `esp32_s3_touch_lcd_1_85B.cpp` | Единственный достоверный pin map; одинаков в factory и `examples/esp-idf/06_mic_test` (md5 совпал) |
| Аудио-сессия/арбитраж владельца | `WS/examples/factory/components/bsp_extra/{include/bsp_board_extra.h,src/bsp_board_extra.cpp}` | `owner` (none/music/recorder/xiaozhi), lease, PCM16, ES7210/ES8311 |
| Минимальный захват микрофона | `WS/examples/esp-idf/06_mic_test/main/{MicTest.cpp,MicTest.hpp}` | 16 кГц stereo 5 с в PSRAM, без AFE, PA off; логирует MIC1=slot0/MIC2=slot1 в 2-input режиме |
| Дисплей/LVGL 9.5/LVGL lock | `WS/examples/esp-idf/01_lvgl_demo/main`, `WS/examples/factory/components/esp32_s3_touch_lcd_1_85B/bsp_board.cpp`, `factory/main/main.cpp` | QSPI ST77916 360×360, `bsp_display_lock/unlock`, `LvLock::registerCallbacks` |
| SD-карта и lease | `WS/examples/esp-idf/02_sd_card/main`, `bsp/board.h` (`bsp_sdcard_acquire/release`), `Settings/service/settings_service.cpp` | 4-bit SDMMC; Settings не размонтирует карту при активном приложении |
| IMU QMI8658A | `WS/examples/esp-idf/03_qmi8658/main`, `components/waveshare__qmi8658`, `factory/components/Sensor/Sensor.cpp`, `APP_chipmunk2d/chipmunk2d_game.cpp` | I²C 0x6B (addr из BSP), опрос; в factory нет обработки INT/WoM |
| RTC PCF85063A | `WS/examples/esp-idf/04_pcf85063/main`, `components/waveshare__pcf85063a`, `network_service/wifi_manager.c` | RTC хранит локальный календарь Beijing/UTC+8 |
| Fuel gauge BQ27220 | `WS/examples/esp-idf/05_bq27220/main`, `factory/components/Battery/battery_service.cpp` | Опрос раз в 1 с, состояние по измеренному току (±5 мА) |
| Каркас ОС/приложений | `WS/examples/factory/components/brookesia_core/` (`docs/system_ui_phone.md`, `systems/base`, `systems/phone`) | Phone 0.6.0-beta2: App lifecycle, stylesheet, launcher/status/nav/recents/gestures |
| Сеть: Wi-Fi STA/AP, captive portal, HTTP, SNTP | `WS/examples/factory/components/network_service/{wifi_manager.c,wifi_manager.h,wifi_credentials.c,portal_dns.c}` | STA+APSTA, NVS `s35_wifi`, фиксированный UTC+8 |
| Настройки (яркость/звук) | `WS/examples/factory/components/Settings/{Settings.cpp,service/settings_service.cpp}` | NVS `ui_settings`, яркость 10–100 %, звук 0–100 % |
| Погода | `WS/examples/factory/components/Weather/{Weather.cpp,service/weather_service.c,custom/weather_model.c}`, Kconfig | HTTP JSON cn.apihz.cn, ключ по умолчанию в Kconfig, кэш в RAM |
| Голосовой чат | `WS/examples/factory/components/AIChats/*` + `components/esp_xiaozhi` (0.1.1) + `components/mcp-c-sdk` (2.0.1) | xiaozhi: OTA-активация, AFE WakeNet9, Opus, MCP tools, эмоции |
| Музыка MP3 | `WS/examples/factory/components/Music/{Music.cpp,service/music_file.c}` | MP3 с SD `/sdcard/music`, esp_mp3_dec, mono-mix |
| Фото JPEG | `WS/examples/factory/components/Photos/Photos.cpp` | JPEG с SD `/sdcard/photo`, 3 PSRAM-слота, кроп в 360×360 |
| Видео AVI/MJPEG | `WS/examples/factory/components/VideoPlayer/{VideoPlayer.cpp,video_init/video_init.c}` | `/sdcard/video/*.avi`, MJPEG ≤360×360, preview 240×240, без звука |
| Badge (6 слотов в Flash) | `WS/examples/factory/components/Badge/{Badge.cpp,badge_service.cpp,badge_service.hpp}` | SPIFFS `assets`, 6 слотов 360×360 JPEG ≤256 КБ, веб-редактор |
| Игры/часы/колесо | `Games/Games.cpp` (2048), `APP_chipmunk2d/chipmunk2d_game.cpp` (Gravity, Chipmunk2D 7.0.3), `LuckyWheel/`, `Watch/` | Badge/LuckyWheel/Watch адаптированы из M5Stack MIT (LICENSE сохранены) |
| Arduino-эталоны кодеков | `WS/examples/Arduino-V3.2.0/libraries/{es7210,es8311}`, `examples/06_esp_sr`, `examples/03_audio_out_no_tf` | Только для сверки регистров/инициализации; стиль процедурный |
| Сервисная архитектура/агент 0.8 | `BR/AGENTS.md`, `BR/docs/en/service/agent/*`, `BR/examples/agent/chatbot/main/*`, `BR/examples/gui/squareline_launcher` | Новая версия API (0.8), сверять с нашей 0.6.0-beta2 |

## 2. Факты платформы

### Сборка и memory

- ESP-IDF **v5.5.4** (требование в `idf_component.yml` BSP и `bsp_extra`), цель `esp32s3`.
- Flash **16 МБ QIO**, PSRAM **8 МБ Octal 80 МГц** (`SPIRAM_FETCH_INSTRUCTIONS=y`, XIP), CPU 240 МГц, FreeRTOS 1000 Гц, main task stack 8192 в ESP-IDF примерах.
- Разметка `factory/partitions.csv`: `nvs` @0x9000 16 КБ, `otadata` @0xd000 8 КБ, `phy_init` @0xf000 4 КБ, `factory` @0x20000 0x9a0000 (~9.6 МБ), `model` SPIFFS @0x9c0000 1 МБ (речевые модели), `assets` SPIFFS @0xac0000 4 МБ (Badge).
- LVGL **9.5.0** (`lvgl/lvgl: "9.5.0"`), `esp_lvgl_adapter 0.3.2`, `esp_lv_decoder 0.3.5`, `esp_new_jpeg 0.6.1`, `esp_codec_dev 1.5.5`, `button 4.1.6`, `esp_lcd_touch_cst816s 1.1.1`, `bq27220 0.1.1`, `i2c_bus 1.4.2`, `knob 1.0.2`, `libpng 1.6.55`, `zlib 1.3.2`, `esp_mmap_assets 1.3.2`.
- Локальные компоненты: `brookesia_core` **0.6.0-beta2**; `AIChats`, `APP_chipmunk2d`, `VideoPlayer` версии 0.6.0; `esp32_s3_touch_lcd_1_85B` 1.0.0; `bsp_extra` без версии; `esp_xiaozhi` 0.1.1; `mcp-c-sdk` 2.0.1; `waveshare__pcf85063a`/`waveshare__qmi8658` 1.0.1; физика Chipmunk2D 7.0.3 вендорена в `APP_chipmunk2d/chipmunk`.
- Загружаемые зависимости AIChats: `esp_xiaozhi 0.1.1`, `mcp-c-sdk 2.0.1`; внутри `esp_xiaozhi` — `esp-sr` (WakeNet9, модель `wn9_nihaoxiaozhi_tts`), Opus (`esp_opus_enc/dec`), VAD/afe, WebSocket/MQTT, cJSON.

### Pin map BSP (`esp32_s3_touch_lcd_1_85B.h`)

| Функция | Пины |
|---|---|
| Общая I²C (CST816S, ES8311, ES7210, PCF85063, QMI8658) | `I2C_NUM_1`, SDA **GPIO11**, SCL **GPIO10**, 400 кГц |
| LCD ST77916 QSPI | SCLK **GPIO40**, D0 **GPIO46**, D1 **GPIO45**, D2 **GPIO42**, D3 **GPIO41**, CS **GPIO21**, RST **GPIO3**, подсветка (PWM) **GPIO5** |
| Touch CST816S | RST **GPIO1**, INT **GPIO4** (координаты по общей I²C) |
| BOOT | **GPIO0**, active-low, `bsp_user_button_get_press_count()` |
| SDMMC 4-bit | CLK **GPIO15**, CMD **GPIO14**, D0 **GPIO16**, D1 **GPIO17**, D2 **GPIO12**, D3 **GPIO13**, точка `/sdcard` |
| I²S (ES8311 + ES7210, общие клоки) | `I2S_NUM_1`, MCLK **GPIO2**, BCLK **GPIO48**, LRCLK **GPIO38**, DOUT **GPIO47**, DIN **GPIO39** |
| PA усилителя NS4150B | **GPIO9** |
| Кнопки PWR | не GPIO (аппаратная Key1 через `PWR_EN`/ECJ23001) |

- DMA аудио: 6 дескрипторов × 240 фреймов.
- `BSP_LCD_BACKLIGHT` удерживается выключенным до первого кадра; `bsp_display_show()` рисует активный экран, ждёт SPI DMA и отпускает hold подсветки.
- Заголовок `bsp/board.h` даёт `bsp_user_button_get_press_count()` и SD lease; `bsp/display.h` — яркость и dummy draw.

### Аудио-тракт ES7210/ES8311 и арбитраж владельца (`bsp_extra`)

- Адреса: ES7210 7-бит `0x40` (8-бит `0x80`), ES8311 `0x18` — по схеме/даташитам и старому коду.
- `bsp_extra` определяет владельцев: `NONE`, `MUSIC`, `RECORDER`, `XIAOZHI` (enum `bsp_extra_audio_owner_t`); сессия `bsp_extra_audio_session_acquire/release(owner)` с `opened`-счётчиком; для Music/Recorder — отдельный lease `bsp_extra_audio_acquire/release` с mutex и таймаутом.
- Голосовая сессия (`owner == XIAOZHI` или `RECORDER`) открывает оба кодека и I²S:
  - **XIAOZHI**: частота устройства **24 кГц**, захват 4 слота TDM (`BSP_AUDIO_VOICE_RX_CHANNELS=4`), каналы: `MIC_SLOT=1` (MIC1), `SECOND_MIC_SLOT=3` (MIC2), `REFERENCE_SLOT=0` (reference с усилителя), усиление микрофона 30 дБ, `channel_mask` каналов 0+1 для AEC-пути; воспроизведение stereo PCM16. В чате Opus: вход ресемплится 24к→**16 кГц**, кадр 60 мс, воспроизведение декодируется в 24 кГц (ресемпл с серверных rate до 24к).
  - **RECORDER (Mic Test)**: захват **2 канала** (2-input режим ES7210), `MIC_SLOT=1?` — фактически в 2-input логе `MIC1=slot0, MIC2=slot1` (см. `MicTest.cpp:242`), усиление 24 дБ, PA **выключен** во время записи (`gpio_set_level(BSP_AUDIO_PA, 0)`), воспроизведение канала — stereo PCM16 на одном канале с PA on.
- Обычные приложения (`Music`, `Photos`-не аудио, `Video` без звука) используют `bsp_extra_i2s_write/read`; `bsp_extra_codec_set_fs(rate, bits, channels)` перестраивает формат; speaker микширует stereo в mono. `bsp_extra_codec_volume_set/get`, `bsp_extra_audio_drain`.
- Правило: перед стартом аудио-приложения выйти из других аудио-приложений; закрывать сессию после остановки I/O; инициализировать периферию до worker-задач; держать SD lease на время файловых операций.
- В заводской прошивке **нет deep sleep/light sleep** вообще (0 упоминаний `esp_sleep_*` в factory), нет Wi-Fi power-save настроек и нет выключения экрана по таймауту; есть только опрос батареи 1 с и RTC. Старая сборка имела `power_save_timer` и настройку `sleep_mode`, но это не наш план сна.

### UI-архитектура Phone (Brookesia 0.6.0-beta2)

- `main/main.cpp`: `bsp_init()` → сервисы (`settings`, `battery`, `badge::prepare`, `wifi_manager_init`) → `new (std::nothrow) Phone(bsp_display_get())`, `setTouchDevice(lv_indev)`, stylesheet `dark` (360×360), установка приложений через `phone->installApp(entry.app)`, таймер обновления статус-бара 1 с, `bsp_display_show()`.
- `LvLock::registerCallbacks(bsp_display_lock/unlock)` — единая блокировка LVGL; UI-потоки обязаны брать её, worker-потоки LVGL не трогают, а публикуют снимок под mutex/portMUX/atomic.
- Жизненный цикл `App`: `init()`, `run()`, `pause()`, `resume()`, `close()/deinit()`, `back()`; доступ к экземпляру — синглтон `requestInstance()` (`new (std::nothrow)`), приложения обычно наследуют `systems::phone::App` и передают иконку/флаги статус-бара/навигации.
- Phone-система даёт launcher (2×2 иконки на страницу, свайп страниц), status bar (часы/Wi-Fi/батарея/SRAM/PSRAM), navigation bar, recents снимки, жесты (свайп от краёв/снизу), stylesheet-менеджер, `notifyCoreClosed()`.
- Конфигурация приложения: `App::Config::SIMPLE_CONSTRUCTOR(&icon, status_bar, nav_bar)`, флаги `enable_navigation_gesture` и т.п.; ассеты иконок — C-массивы `LV_IMAGE_DECLARE(img_app_*)` (109 файлов ассетов `.c` в factory).
- `app_support.hpp` даёт общие хелперы UI (`app_ui::box/label/button`), RAII-леса (`Lock`/`ScopedSemaphoreLock`), тип `AppWorker` для worker-потоков (стек в PSRAM с проверкой перед flash-операциями, публикация снимков, отмена по флагу).
- Приложение может быть «полноэкранным» без nav bar и с отключённым жестом навигации (`Watch`, `LuckyWheel`).

### Сервисы, потоки, NVS, SPIFFS, сеть

- Стиль сервисов в factory — компактные C/C++ модули со статическим состоянием, worker-задачей FreeRTOS и снимком состояния под crit/mutex; `settings_service` (NVS `ui_settings`: `brightness`, `volume`), `battery_service` (1 с), `weather_service` (задача 6 КБ стек, HTTP 10 с таймаут, кэш последнего ответа в RAM), `network_service` (worker).
- NVS: `s35_wifi` blob `credentials`; `ui_settings`; Wi-Fi по умолчанию `weather-wifi`/`12345678` если нет сохранённых.
- Wi-Fi: `WIFI_MODE_STA` для обычной работы, провижининг — `WIFI_MODE_APSTA`, SoftAP `S3-LCD-1.85B-XXXXXX` (последние 3 байта MAC), пароль `12345678`; captive portal DNS; один HTTP-сервер на `192.168.4.1`:
  - `/`, `/wifi`, `/wifi_config` (POST), `/status`, `/wifi/scan`, `/portal/close`, captive `/*`;
  - Badge: `/badge`, `/badge/state`, `/badge/image` (GET/DELETE), `/badge/active`, `/badge/upload`, `/badge/close`.
  - Сессия браузера истекает через 10 минут без запросов; сканы/настройка Wi-Fi блокируются, пока открыт редактор Badge.
- SNTP: серверы `ntp.aliyun.com`, `pool.ntp.org`; TZ `CST-8` (UTC+8 без DST); RTC при старте отдаёт сохранённый календарь Beijing, затем SNTP обновляет систему и пишет обратно в RTC.
- `Settings` показывает QR для входа в хотспот, яркость/звук, Wi-Fi скан/подключение, инфо SD; в `Settings/service` — кооперация с BSP lease, чтобы не размонтировать SD во время работы приложений.
- AIChats: отдельный сервис/адаптер `XiaozhiClient` поверх `esp_xiaozhi_chat` + `esp_mcp`; WebSocket или MQTT+UDP выбирается по ответу активации; активация через POST на OTA endpoint (`https://api.tenclass.net/xiaozhi/ota/`, `.../activate`), код/челлендж на экране; речевая модель в SPIFFS `model` (WakeNet9 `nihaoxiaozhi_tts`, слово «нихао сяочжи» — по-китайски «привет, Сяочжи»; китайский язык); локальный VAD + AFE feed/fetch (3 канала: MIC1/MIC2/ref), Opus 16 кГц uplink (60 мс кадры), 24 кГц playback; MCP-инструменты `self.audio_speaker.set_volume`, `self.screen.set_brightness`, `self.audio_speaker.get_status`; очередь/буферы в PSRAM; при отсутствии активации/сети/динамика чат бесполезен.
- Медиа-лимиты:
  - Photos: `photo/*.jpg|*.jpeg`, файл ≤ **1 МБ**, выходной буфер ≤ 4 МБ, 3 PSRAM-слота, decode RGB565_LE, центр-кроп к 360×360, свайп/выход снизу.
  - Music: `music/*.mp3`, буфер compressed 2 КБ, PCM 8 КБ в internal RAM, поиск кадров до 65536 шагов, длительность по сканированию кадров, ES8311 mono-mix stereo→mono.
  - Video: `video/*.avi`, MJPEG кадры ≤ 360×360, preview 240×240, `avi_player` буфер 512 КБ, вывод полосами по 8 строк, звук отключён (`audio_cb=NULL`), только SD.
  - Badge: SPIFFS `assets` (4 МБ), 6 слотов `slot_N.jpg`, baseline JPEG 360×360 ≤ **256 КБ**, атомарная замена через `.tmp/.bak`, веб-редактор кропа (Original M5Stack Badge, MIT).
- Badge/LuckyWheel/Watch — адаптации из `M5StopWatch-UserDemo` (MIT): Watch рисует векторно, LuckyWheel использует `esp_random`/`esp_timer` и равномерное распределение, Badge хранит кадр в PSRAM (360×360×2 = 259 200 байт) и обновляет LVGL-картинку под mutex.
- Chipmunk2D: `APP_chipmunk2d` — мини-игра Gravity на вендоренной физике (C, 2.5 МБ исходников + артефакты), калибровка IMU 100 выборок по 20 мс (порог размаха 0.1), кнопка BOOT перекалибровка, IMU опрашивается по I²C; вендоренный код процедурный.

### Кодстиль и идиомы примеров

- C++17-подобный стиль: классы `final`/наследники `App`, пространства имён `esp_brookesia::apps`, синглтоны `requestInstance()` с `new (std::nothrow)`, статические callback-функции LVGL и `user_data` через указатель на экземпляр/целочисленный ID.
- В ядре Brookesia — `std::shared_ptr`/`unique_ptr`, RAII-обёртки LVGL-объектов/таймеров/локов, `std::atomic`, `portMUX_TYPE`, условные переменные; в приложениях factory много C-подобного кода (глобальные статические функции, массивы, `malloc`/`heap_caps_malloc`), смешение C и C++.
- Обработка ошибок: `esp_err_t`, `ESP_RETURN_ON_ERROR`, `ESP_ERROR_CHECK` в примерах, `esp_err_to_name` в логах, `ESP_LOGI/W/E` с TAG; ошибки аудио/сети проверяются и логируются, но много «молчаливых» fallback.
- Компоненты: каждый APP — отдельный IDF-компонент с `CMakeLists.txt` (`idf_component_register`) и `idf_component.yml`; ассеты компилируются как C-массивы; заголовки с `#ifdef __cplusplus extern "C"`.
- Повторяющиеся приёмы: UI-таймеры LVGL (`lv_timer_create`) для обновления экрана, `lv_async_call`/очереди для передачи из worker в UI, критические секции для снимков, проверка `lv_obj_is_valid`, `heap_caps_malloc(..., MALLOC_CAP_SPIRAM)` для больших буферов.
- Что переиспользовать: BSP-пины/инициализацию, `bsp_extra` API сессии/кодека, `bsp_display_lock/unlock`, `LvLock`, схему Phone/App и жесты, подход NVS/SPIFFS/HTTP, медиа-лимиты и рецепты декодеров.
- Что не тащить: вендоренный Chipmunk2D целиком с `.so/.o.d`, ассеты и иконки всех 17 приложений, процедурные глобальные сервисы factory, Brookesia 0.8 runtime/сервисы целиком, Arduino-скетчи и библиотеки как есть.

### Ошибки, грабли, ограничения

- В `APP_chipmunk2d` остались артефакты сборки `.so/.o.d` (65 файлов, ~2.5 МБ) — не копировать.
- Время жёстко UTC+8 (Beijing), без настройки часового пояса; Watch показывает `RTC`/`SYNCED`/`Waiting for time`.
- Динамик в комплект платы обычно не входит; AIChats/музыка/видео-звук требуют подключённого динамика; в Video звук не реализован.
- AIChats требует Wi-Fi 2.4 ГГц, интернет и активацию на xiaozhi-сервере; слово активации китайское, модель в partition `model` (без полной прошивки модели нет).
- Один владелец аудио-сессии: нельзя одновременно Music/Recorder/Xiaozhi; переключаться через выход из приложения; PA выключается при записи Mic Test.
- Лимиты медиа: Photos ≤1 МБ JPEG и 3 слота; Badge ≤256 КБ baseline 360×360 и 6 слотов; Video только AVI/MJPEG без звука и только с SD; Music только MP3 с SD.
- Нет deep sleep/light sleep, нет таймаута подсветки/экрана, нет WoM — для плана шайбы это писать самим; старый `power_save_timer` был лишь идеей/настройкой старой сборки.
- `Settings` пишет яркость 10–100 %, звук 0–100 %; `bsp_extra` хранит владельца в `std::atomic`, но `opened`/формат — под mutex; закрывать сессию обязательно.
- Работа с SPIFFS/файлами из PSRAM-стека: worker-стек в PSRAM нельзя использовать во время flash-операций (см. комментарии `app_support.hpp`); Badge worker использует внутренний стек.
- HTTP-сервер на устройстве один для Wi-Fi и Badge; редактор Badge блокирует Wi-Fi-операции; сессия истекает через 10 мин.
- Погодный API ключ и город зашиты в Kconfig по умолчанию (Shenzhen, провинция Гуандун), а не пользовательские; в старой сборке был Open-Meteo без ключа и с широтой/долготой.
- Wi-Fi по умолчанию `weather-wifi`/`12345678` — заводская заглушка, не наша сеть.

### Открытые проверки на железе

- **INT QMI8658A/Wake-on-Motion (закрыто по схеме Rev1.1, проверить на плате)**: INT1 → GPIO8 (RTC, через R51 0Ω), INT2 → 3V3 (не использовать), TP_INT → GPIO4, BOOT → GPIO0; все RTC/ext1 ANY_LOW. Заводская `qmi8658_enable_wake_on_motion()` дефектна (нет CTRL9 `0x08`, включает INT2) — свой драйвер по `plans/device_s3/03` §3. Проверить запайку R51 прозвонкой в P0/P1. PINMAP — `device_s3/firmware/docs/PINMAP.md`.
- Токи сна/активной работы через BQ27220 и USB-тестер; реальная автономность; нагрев/стабильность Wi-Fi при LVGL+аудио+WS.
- Качество/уровни MIC1/MIC2, соответствие слотов ES7210 (2-input 0/1 vs 4-slot TDM 1/3/0), усиление 24/30 дБ, клиппинг, работа AEC с reference слотом 0.
- Наличие динамика/PA, громкость ES8311, отсутствие звука в Video.
- Отсутствие в заводской прошивке deep sleep и таймаутов экрана — это наш объём работ; проверить пробуждение BOOT(GPIO0)/TP_INT(GPIO4)/IMU INT1(GPIO8) от deep sleep в IDF 5.5.4 (ext1 ANY_LOW; не `esp_deep_sleep_enable_gpio_wakeup` для S3).
- PSRAM под нагрузкой (3 слота Photos + JPEG decode + Badge 360×360×2 + AIChats AFE/Opus/очереди), фрагментация и размер внутренней RAM под LVGL/аудио.
- Wi-Fi APSTA + captive portal на реальных телефонах, поведение после 10-минутного таймаута, совместная работа с нашим протоколом порта 8720.

## 3. Сравнение старой заводской сборки 20260328 и текущей

Старая сборка `ESP32-S3-Touch-LCD-1.85B_FactoryOnly_20260328.bin` (скачана для анализа строк во временную папку; в samples не хранится) построена на том же ESP-Brookesia Phone + LVGL 9 + xiaozhi, но с другим набором приложений и старым кодом xiaozhi:

| Признак | 20260328 (старая) | Текущая (`examples/factory`, 20261109) |
|---|---|---|
| Строки приложений в бинарнике | `BS:AIChats`, `BS:PhoneMusic`, `BS:Photos`, `BS:Squareline`, `BS:VideoPlayer`, `BS:Weather`, `Settings`, `Recording`, `Battery`, `PhoneChipmunk2d`; пути `components/App_Music/music_play.cpp`, `components/brookesia_app_squareline_demo/...`, `main/settings.cc`, `main/boards/waveshare/.../esp32-s3-touch-lcd-1.85B.cc` | `main/main.cpp` + компоненты `AIChats/XiaozhiApp.cpp`, `Music`, `Photos`, `VideoPlayer`, `Weather`, `Settings`, `Battery`, `DisplayTest`, `DrawingBoard`, `Sensor`, `Games/2048`, `MicTest`, `ButtonTest`, `APP_chipmunk2d`, `Badge`, `LuckyWheel`, `Watch`, `network_service` |
| Часы/циферблат | `SquarelineDemo` (`BS:Squareline`, строки `Alloc clock ...`, `Invalid clock`, `Set clock format`) — SquareLine-демо-циферблат | `Watch` — векторный аналоговый циферблат с 3 видами и статусом `RTC/SYNCED` |
| Голосовой чат | Старый `AIChats.cpp` на xiaozhi-стеке: `Application`, `MqttProtocol`, `WebsocketProtocol`, `AfeWakeWord`, `CustomWakeWord`, `BoxAudioCodec`, `esp-ml307`, `esp-sr`/`esp_audio_front_end`/`esp_audio_processor`, MQTT+WebSocket, OTA URL `api.tenclass.net/xiaozhi/ota/` | Новый `AIChats/XiaozhiApp.cpp` на вендоренном `esp_xiaozhi 0.1.1` + `mcp-c-sdk 2.0.1`, activation client, AFE 3-channel, MCP tools volume/brightness, эмоции/текст; логика разделена на `XiaozhiClient`, `XiaozhiAudioProcessor`, `XiaozhiActivationClient`, `XiaozhiUi` |
| Погода | Open-Meteo: `https://api.open-meteo.com/v1/forecast?latitude=%s&longitude=%s&current_weather=true&timezone=Asia/Shanghai` (в строках `current_weather`, `Location fetch failed`) | `cn.apihz.cn/api/tianqi/tqyb.php` с ключом/провинцией/городом из Kconfig (по умолчанию Shenzhen, провинция Гуандун), кэш в RAM |
| Музыка/запись | `PhoneMusic` (`App_Music/music_play.cpp`), `Recording`, путь `/sdcard/recording.wav` | `Music` (MP3 с SD, `esp_mp3_dec`), `MicTest` (5 с stereo в PSRAM, MIC1/MIC2) |
| Игры/физика | `PhoneChipmunk2d` (Chipmunk2d, `Calibrating... %d%%`, `Final score:%d`) | `APP_chipmunk2d` (Gravity) + новая `Games/2048` |
| Доп. приложения | нет Badge/LuckyWheel/2048/Sensor/DisplayTest/ButtonTest/DrawingBoard/Settings как отдельного списка | Badge (6 слотов SPIFFS), LuckyWheel, Watch, 2048, Sensor, тесты дисплея/кнопки/тача |
| Питание/сон | Строки `power_save_timer.cc`, `Power save timer is disabled by settings`, `sleep_mode`, `remember_bssid`, `max_tx_power` в `main/settings.cc`; признаков реального deep sleep нет | Нет `power_save_timer`; нет упоминаний `sleep_mode`/`esp_sleep_*`; только батарейный сервис и RTC |
| Сеть/настройки | Свой `Settings/wifi_service_drv/wifi_service_drv.c`/`wifi_service_cfg.c`, веб-страница с `ota_url`, языковые строки, captive portal | `network_service` (единый worker, STA/APSTA, captive portal, SNTP UTC+8) + общий HTTP для WiFi и Badge; NVS `s35_wifi`/`ui_settings` |
| UI-каркас | Тот же Brookesia Phone 0.6.x, пути `components/brookesia_core/...` совпадают | Тот же каркас 0.6.0-beta2, но переписанные приложения и новый `esp32_s3_touch_lcd_1_85B` BSP с `bsp_extra` |

Вывод: старая сборка — предыдущая демо-ОС с другим набором приложений (Squareline вместо Watch, старый xiaozhi-стек в `AIChats`, Open-Meteo, отдельный wifi_service_drv). Текущая — преемник с переработанными приложениями, новым BSP/аудио-арбитражем, Badge/LuckyWheel/Watch, новым AIChats. Для VoiceInput обе полезны только как эталоны платформы/BSP/паттернов, не как готовый код протокола.
