# Шайба 01 — Окружение ESP-IDF, проект, пины/BSP, bring-up платы

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы "Store archive on puck" — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.


> **Новый вариант платы (2027-01-01):** заказана вторая шайба **ESP32-S3-Touch-AMOLED-1.75C** (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — это другая ревизия, не просто замена экрана. При работе с ней использовать отдельный PINMAP `../../firmware/docs/PINMAP_AMOLED-1.75C.md`, даташиты в `../../datasheets/` и исследование `../../hardware/ESP32-S3-Touch-AMOLED-1.75C/README.md` (питание/анимации/отличия BSP, IDF для примеров Waveshare — 5.5.5/6.0.2, LVGL 9.5 + adapter 0.8.0). Пункты ниже (pinmap/BSP LCD-1.85B, GPIO тач4/IMU8, PWM-подсветка, TF) относятся к первой плате; для AMOLED нужны ветки драйверов CO5300/CST9217/AXP2101 и проверка P0.

## 1. Установка среды (Espressif IDE / VS Code расширение + ESP-IDF; предложено общий 5.5.5)

Пользователь будет писать код шайбы в этой же среде Kilo; среду нужно поставить один раз на MacBook.

**Вариант A (рекомендуется): VS Code + расширение «Espressif IDF»**
1. Установить VS Code (если нет) и расширение `espressif.esp-idf-extension` из Marketplace.
2. В расширении: `ESP-IDF: Configure ESP-IDF Extension` → режим Express/Advanced → выбрать версию **v5.5.5** (предложено как общая для LCD-1.85B и AMOLED-1.75C; проверить сборку legacy LCD BSP в P0 — примеры LCD исторически на v5.5.4, AMOLED на v5.5.5/6.0.2; не ставить v6.x без проверки совместимости BSP; fallback — раздельные toolchain по flavor), каталог установки `~/esp/esp-idf` и инструменты `~/.espressif`.
3. Убедиться, что установлены Python 3.10–3.12 (через расширение — свой venv), компилятор xtensa-esp32s3, OpenOCD, CMake/Ninja поставляются инструментами IDF.
4. Проверка CLI: `source ~/esp/esp-idf/export.sh && idf.py --version` → выбранная версия (`ESP-IDF v5.5.5` предлагается по умолчанию; либо v5.5.4 для LCD при fallback).
**Вариант B**: отдельный Espressif-IDE (Eclipse-based) с тем же IDF, если удобнее GUI; CLI остаётся тем же `idf.py`.

Драйверы/порт:
- Плата подключается USB-C; определить последовательный порт: `ls /dev/cu.usbmodem* /dev/cu.usbserial*`. Если плата использует USB-UART мост (проверить по схеме: CH343/CP2102 или нативный USB-Serial-JTAG ESP32-S3) — под macOS драйвер может потребоваться (для нативного USB-Serial-JTAG драйвер не нужен). Проверить `esptool.py --port <port> chip_id` (должен определить ESP32-S3 с 8 МБ PSRAM/16 МБ flash).
- Права на порт: macOS обычно `/dev/cu.usbmodem*` доступен пользователю; при проблеме — `dialout`-аналог не нужен, проверить владельца/группу.
- Питание при отладке: USB-C; батарея (если установлена) заряжается; для замеров тока от батареи USB отключать (и следить, чтобы плата не питалась от USB).

## 2. Проект прошивки и базовый BSP

- Создать `device_s3/firmware/` как ESP-IDF проект (`idf.py create-project` или скопировать структуру примера Waveshare).
- Взять за основу BSP-компонент Waveshare из `github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B` (пример `examples/esp-idf/06_mic_test/components/esp32_s3_touch_lcd_1_85B`, а также `factory`/esp_xiaozhi для LVGL/тача/питания) → скопировать в `components/bsp_ws185b` с записью ревизии в `device_s3/firmware/UPSTREAM.md`. Не тащить весь репозиторий.
- Проверить и сохранить в проекте `sdkconfig.defaults` из примера Waveshare (PSRAM Octal/Quad mode, flash 16 МБ, CPU 240 МГц, FreeRTOS, LVGL настройки, USB-Serial-JTAG/консоль, размер стека задач, watchdog). Не менять PSRAM/flash режимы наугад — взять из рабочего примера платы.
- `partitions.csv`: OTA-совместимая разметка под 16 МБ (два app-слота ~3–4 МБ каждый + otadata + nvs + недостающее; либо один app-слот на MVP и future hook под OTA). Зафиксировать в проекте.
- CMake: `main` + компоненты `bsp_ws185b`, `puck_audio`, `puck_proto`, `puck_net`, `puck_power`, `puck_ui`, `puck_imu`, `puck_fuel`, `puck_ble` (последний — позже).
- Команды сборки (документировать в `device_s3/firmware/README.md`):
  ```
  idf.py set-target esp32s3
  idf.py build
  idf.py -p <port> flash monitor
  ```
- Консоль: USB-Serial-JTAG/CDC (проверить, какой порт у платы) — для логов и CLI-провижининга (см. §5).

## 3. Карта пинов и драйверов (сверить с BSP/схемой!)

Каноническая таблица — `device_s3/firmware/docs/PINMAP.md` (сверена по схеме Rev1.1 и BSP Waveshare):
| Функция | Интерфейс | Пины/адрес | Источник |
|---|---|---|---|
| ES7210 (MIC1/MIC2/MIC3) | I²C | 7-бит `0x40` (8-бит запись `0x80`) | схема/даташит |
| ES7210 данные | I²S | MCLK GPIO2, BCLK GPIO48, LRCK GPIO38, DIN GPIO39 (общие с ES8311) | BSP |
| ES8311 (DAC/динамик) | I²C + I²S | адрес `0x18`, DOUT GPIO47, общие клоки; PA NS4150B GPIO9 | BSP/схема |
| LCD ST77916 360×360 | QSPI | SCLK 40, D0 46, D1 45, D2 42, D3 41, CS 21, RST 3, BL 5, TE 18 | BSP/схема |
| Подсветка | GPIO/PWM (LEDC) | GPIO5 | BSP |
| Тач CST816S | I²C + INT/RST | RST GPIO1, INT GPIO4 (RTC), общая I²C | схема/BSP |
| QMI8658A IMU | I²C + INT1/INT2 | адрес `0x6B`; **INT1 → GPIO8 (RTC, через R51 0Ω)**; **INT2 → 3V3** (не использовать) | схема Rev1.1 |
| BQ27220 fuel gauge | I²C | адрес `0x55`, шунт 0.01 Ω | BSP/схема |
| PCF85063 RTC | I²C | адрес `0x51`; INT → GPIO6 (RTC) | BSP/схема |
| Кнопки BOOT/PWR | GPIO | BOOT — маленькая Key2 GPIO0 (active low, подтяжка 10 кОм к 3V3, RTC); PWR — большая Key1, аппаратный latch ECJ23001, не GPIO | схема Rev1.1 |
| TF-карта | SDMMC 4-bit | CLK 15, CMD 14, D0 16, D1 17, D2 12, D3 13 | BSP |
| Батарея/заряд | BQ27220 + ETA6098 (STAT только LED) | VBUS→GPIO нет; USB-детект по току BQ27220 с гистерезисом | схема Rev1.1 |
| Общая I²C | I2C_NUM_1 | SDA GPIO11, SCL GPIO10, 400 кГц | BSP |

Правило: **не выдумывать GPIO** — брать из `PINMAP.md`/констант BSP; при расхождении — сверять с схемой PDF и обновлять `PINMAP.md`.

## 4. Этапы bring-up (каждый — с критерием готовности)

1. **Hello + консоль**: собрать пустой проект с BSP, загрузить, увидеть логи в мониторе, `esp_get_free_heap_size`/PSRAM (`heap_caps_get_total_size(MALLOC_CAP_SPIRAM)` ≈ 8 МБ). Проверить чип/флеш/PSRAM через `esptool.py flash_id`.
1a. **Wake-пины (P0/P1)**: по схеме Rev1.1 все wake-источники MVP — RTC GPIO: BOOT/GPIO0, TP_INT/GPIO4, QMI_INT1/GPIO8 (через R51 0Ω). Проверить прозвонкой R51 между QMI_INT1 и GPIO8; собрать тест «уснул → нажал/коснулся/поднял → `esp_sleep_get_wakeup_cause()==EXT1`». На S3 ext1 будит только по **низкому** уровню (`ESP_EXT1_WAKEUP_ANY_LOW`): перед сном все пины маски высокие; `esp_deep_sleep_enable_gpio_wakeup()` для S3 не используется. Результат — отметка в `PINMAP.md`.
2. **Аудио mic test**: запустить Waveshare `06_mic_test` (или наш `puck_audio_test`) — записать 5 с stereo 16 кГц MIC1/MIC2 в PSRAM, выгрузить по USB/консоли или воспроизвести через динамик (если есть) для проверки. Убедиться: MIC1 и MIC2 не перепутаны (хлопок слева/справа), нет клиппинга (gain), уровень разумный (RMS голоса ~ -20…-12 дБFS на расстоянии 0.3–1 м; проверить записью и анализом на Mac).
3. **Экран + тач**: инициализировать LVGL через BSP, нарисовать тестовый круг/сектора, обработать касания CST816S (координаты/события в лог). Проверить яркость/подсветку (LEDC), выключение подсветки/экрана (sleep command ST77916) и включение.
4. **IMU**: прочитать WHO_AM_I/данные QMI8658A по адресу `0x6B`, проверить акселерометр (наклон/подъём), настроить INT1 → GPIO8 (INT2 на плате посажен на 3V3 — отключить; DRDY→INT2 также отключить), проверить WoM по полной последовательности `03` §3 (ручной драйвер, не брать заводской `qmi8658_enable_wake_on_motion()` — он не посылает CTRL9-команду `0x08`) и пробуждение из deep sleep по GPIO8. Проверить отсутствие ложных мгновенных пробуждений (начальный уровень INT1 = 1).
5. **Кнопки**: прочитать BOOT/PWR GPIO, определить активный уровень и возможность пробуждения из deep sleep (ext wake GPIO); проверить дребезг (программный debounce 20–50 мс), короткое/длинное нажатие. Кнопки определены по схеме: **BOOT — маленькая Key2/GPIO0** (активный низкий, подтяжка 10 кОм) — PTT/wake; **PWR — большая Key1** только питание (PWR_EN). Тап по центру экрана — опциональная альтернатива позже (решение PLAN §9.14; проверка пробуждения GPIO0 на железе).
6. **Battery/fuel gauge + USB-детект**: прочитать BQ27220 (voltage, SOC%, current, charging), проверить при USB подключении/отключении и при полностью заряженной батарее (ток ≈0 — неоднозначно); проверить сигнал USB-Serial-JTAG/переподключение порта как возможный признак USB и поведение light sleep при втыкании кабеля; зафиксировать политику «липкого» USB (гистерезис по току ≥60 с, см. `03` §7). В deep sleep втыкание USB не будит — задокументировать.
7. **Wi-Fi**: подключиться к домашней сети (2.4 ГГц; 5 ГГц ESP32-S3 не поддерживает), получить IP, пинг до MacBook, открыть TCP/WS до сервера (можно временным тестовым сервером). Проверить стабильность RSSI в местах использования.
8. **USB CLI и NVS**: реализовать простой CLI в консоли (`wifi set ssid pass`, `server set host port token`, `zone set mac|win`, `status`, `reboot`, `sleep`) с сохранением в NVS; это MVP-провижининг до появления BLE/touch настройки (см. `05` §5).
9. **Одно приложение**: объединить задачи (`app_main` создаёт C++ контроллеры `PowerController`, `AudioPipeline`, `NetClient`, `UiController`), проверить отсутствие watchdog-сбросов/зависаний при одновременной работе Wi-Fi+LVGL+аудио; ручное ревью пользователя после каждого изменения (gate `device_s3/AGENTS.md`).

## 5. Провижининг для MVP (USB-serial CLI)

Пока нет BLE provisioning/экрана ввода пароля, настройки Wi-Fi и сервера хранить в NVS и задавать через USB-консоль (REPL или текстовые команды с префиксом `puck>`) или через `idf.py menuconfig` defaults при первой прошивке:
```
puck> wifi set "MyWiFi" "password"
puck> server set 192.168.1.50 8720 <puck_token>
puck> zone set mac
puck> save
puck> reboot
```
NVS keys: `wifi_ssid`, `wifi_pass`, `server_host` (IP или hostname), `server_port`, `puck_token`, `device_id` (`puck-01` по умолчанию или случайный `puck-xxxxxxxx`), `zone`, `screen_timeout_s`, `voice_commands_enabled`, калибровки (порог речи, gain). CLI валидирует длины (SSID ≤32, pass ≤64, token ≤128, host ≤64), маскирует пароль/токен в логах и **отключает эхо ввода для аргумента-токена** (чтение скрытого ввода без отображения; строку команды с токеном не логировать и не печатать в истории консоли). Альтернативно — provisioning SoftAP/QR позже; BLE provisioning рассматривается в `06` как фаза 2.

## 6. Инструменты отладки и замеров

- `idf.py monitor` — логи (уровень info; аудио-данные не логировать).
- Сбор дампов аудио для анализа: временный режим `audio dump` (первые N секунд stereo PCM в файл на TF/через USB? проще стрим на тестовый HTTP/WS или запись в TF-карту WAV) — использовать при калибровке gain/BF (на сервере).
- Замеры тока: USB-мультиметр/USB-тестер или BQ27220 (напряжение/ток/заряд) при отключённом USB; фиксировать средний ток в состояниях (deep sleep+WoM, light sleep, pre-armed, streaming+screen on, streaming+screen off).
- Логика тестов прошивки — см. `08-contracts-tests-milestones.md`.
