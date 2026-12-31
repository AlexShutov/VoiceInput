# Шайба 01 — Окружение ESP-IDF, проект, пины/BSP, bring-up платы

## 1. Установка среды (Espressif IDE / VS Code расширение + ESP-IDF 5.5.4)

Пользователь будет писать код шайбы в этой же среде Kilo; среду нужно поставить один раз на MacBook.

**Вариант A (рекомендуется): VS Code + расширение «Espressif IDF»**
1. Установить VS Code (если нет) и расширение `espressif.esp-idf-extension` из Marketplace.
2. В расширении: `ESP-IDF: Configure ESP-IDF Extension` → режим Express/Advanced → выбрать версию **v5.5.4** (по README Waveshare для этой платы; не ставить v6.x без проверки совместимости BSP), каталог установки `~/esp/esp-idf` и инструменты `~/.espressif`.
3. Убедиться, что установлены Python 3.10–3.12 (через расширение — свой venv), компилятор xtensa-esp32s3, OpenOCD, CMake/Ninja поставляются инструментами IDF.
4. Проверка CLI: `source ~/esp/esp-idf/export.sh && idf.py --version` → `ESP-IDF v5.5.4`.
**Вариант B**: отдельный Espressif-IDE (Eclipse-based) с тем же IDF v5.5.4, если удобнее GUI; CLI остаётся тем же `idf.py`.

Драйверы/порт:
- Плата подключается USB-C; определить последовательный порт: `ls /dev/cu.usbmodem* /dev/cu.usbserial*`. Если плата использует USB-UART мост (проверить по схеме: CH343/CP2102 или нативный USB-Serial-JTAG ESP32-S3) — под macOS драйвер может потребоваться (для нативного USB-Serial-JTAG драйвер не нужен). Проверить `esptool.py --port <port> chip_id` (должен определить ESP32-S3 с 8 МБ PSRAM/16 МБ flash).
- Права на порт: macOS обычно `/dev/cu.usbmodem*` доступен пользователю; при проблеме — `dialout`-аналог не нужен, проверить владельца/группу.
- Питание при отладке: USB-C; батарея (если установлена) заряжается; для замеров тока от батареи USB отключать (и следить, чтобы плата не питалась от USB).

## 2. Проект прошивки и базовый BSP

- Создать `device_s3/firmware/` как ESP-IDF проект (`idf.py create-project` или скопировать структуру примера Waveshare).
- Взять за основу BSP-компонент Waveshare из `github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B` (пример `examples/esp-idf/06_mic_test/components/esp32_s3_touch_lcd_1_85B`, а также `factory`/esp_xiaozhi для LVGL/тача/питания) → скопировать в `components/bsp_ws185b` с записью ревизии в `device_s3/firmware/UPSTREAM.md`. Не тащить весь репозиторий.
- Проверить и сохранить в проекте `sdkconfig.defaults` из примера Waveshare (PSRAM Octal/Quad mode, flash 16 МБ, CPU 240 МГц, FreeRTOS, LVGL настройки, USB-Serial-JTAG/консоль, размер стека задач, watchdog). Не менять PSRAM/flash режимы наугад — взять из рабочего примера платы.
- `partitions.csv`: OTA-совместимая разметка под 16 МБ (два app-слота ~3–4 МБ каждый + otadata + nvs + недостающее; либо один app-слот на MVP и задел под OTA). Зафиксировать в проекте.
- CMake: `main` + компоненты `bsp_ws185b`, `puck_audio`, `puck_proto`, `puck_net`, `puck_power`, `puck_ui`, `puck_imu`, `puck_fuel`, `puck_ble` (последний — позже).
- Команды сборки (документировать в `device_s3/firmware/README.md`):
  ```
  idf.py set-target esp32s3
  idf.py build
  idf.py -p <port> flash monitor
  ```
- Консоль: USB-Serial-JTAG/CDC (проверить, какой порт у платы) — для логов и CLI-провижининга (см. §5).

## 3. Карта пинов и драйверов (сверить с BSP/схемой!)

Известно из сессии/схемы:
| Функция | Интерфейс | Пины/адрес | Источник |
|---|---|---|---|
| ES7210 (MIC1/MIC2/MIC3) | I²C | addr `0x80` (8-бит запись; 7-бит `0x40`) | схема/сессия |
| ES7210 данные | I²S | MCLK GPIO2, BCLK GPIO48, LRCK GPIO38, DIN GPIO39 | сессия |
| ES8311 (DAC/динамик) | I²C + I²S | адрес/пины I²S — проверить в BSP/схеме | BSP |
| LCD ST77916 360×360 | QSPI | пины — константы BSP (`BSP_LCD_*`) | BSP |
| Подсветка | GPIO/PWM (LEDC) | константа BSP | BSP |
| Тач CST816S | I²C + INT/RST | адрес/пины — BSP | BSP |
| QMI8658A IMU | I²C + INT1/INT2 | адрес/пины INT — проверить схему/BSP; INT → GPIO с поддержкой wake из deep sleep (проверить в bring-up, шаг 1a) | схема/BSP |
| BQ27220 fuel gauge | I²C | адрес проверить (обычно `0x55`) | схема/BSP |
| PCF85063 RTC | I²C | адрес проверить (обычно `0x51`) | схема/BSP |
| Кнопки BOOT/PWR | GPIO | пины — BSP; проверить, есть ли отдельная пользовательская кнопка, кроме BOOT (GPIO0); активный уровень/подтяжка; поддержка wake из deep sleep | BSP/схема |
| TF-карта | SDMMC 4-bit | пины — BSP | BSP |
| Батарея/заряд | BQ27220 + цепь заряда | — | схема |

Правило: **не выдумывать GPIO** — использовать константы BSP (`bsp_board_internal.h`/заголовки BSP) или явно выписать из схемы PDF перед прошивкой; записать итоговую таблицу в `device_s3/firmware/docs/PINMAP.md`.

## 4. Этапы bring-up (каждый — с критерием готовности)

1. **Hello + консоль**: собрать пустой проект с BSP, загрузить, увидеть логи в мониторе, `esp_get_free_heap_size`/PSRAM (`heap_caps_get_total_size(MALLOC_CAP_SPIRAM)` ≈ 8 МБ). Проверить чип/флеш/PSRAM через `esptool.py flash_id`.
1a. **Wake-capable пины (P0/P1, до выбора deep sleep+WoM как основного сценария)**: по схеме/BSP зафиксировать GPIO INT QMI8658A, INT CST816S, кнопок; проверить для каждого поддержку пробуждения из deep sleep на ESP32-S3 (ext0/ext1 — только RTC GPIO0–21; `esp_deep_sleep_enable_gpio_wakeup` — проверить доступность в IDF 5.5.4); собрать тест «уснул → поднял/нажал → причина пробуждения». Если INT QMI8658 не wake-capable — зафиксировать fallback (light sleep с WoM или пробуждение только кнопкой) в `03`. Результат — в `device_s3/firmware/docs/PINMAP.md`.
2. **Аудио mic test**: запустить Waveshare `06_mic_test` (или наш `puck_audio_test`) — записать 5 с stereo 16 кГц MIC1/MIC2 в PSRAM, выгрузить по USB/консоли или воспроизвести через динамик (если есть) для проверки. Убедиться: MIC1 и MIC2 не перепутаны (хлопок слева/справа), нет клиппинга (gain), уровень разумный (RMS голоса ~ -20…-10 дБFS на расстоянии 0.3–1 м; проверить записью и анализом на Mac).
3. **Экран + тач**: инициализировать LVGL через BSP, нарисовать тестовый круг/сектора, обработать касания CST816S (координаты/события в лог). Проверить яркость/подсветку (LEDC), выключение подсветки/экрана (sleep command ST77916) и включение.
4. **IMU**: прочитать WHO_AM_I/данные QMI8658A, проверить акселерометр (наклон/подъём), настроить INT1/INT2 (проверить на каком GPIO реально приходит прерывание), проверить WoM и пробуждение из deep sleep по INT (см. шаг 1a и `03`).
5. **Кнопки**: прочитать BOOT/PWR GPIO, определить активный уровень и возможность пробуждения из deep sleep (ext wake GPIO); проверить дребезг (программный debounce 20–50 мс), короткое/длинное нажатие. Кнопки определены по схеме: **BOOT — маленькая Key2/GPIO0** (активный низкий, подтяжка 10 кОм) — PTT/wake; **PWR — большая Key1** только питание (PWR_EN). Тап по центру экрана — опциональная альтернатива позже (решение PLAN §9.14; проверка пробуждения GPIO0 на железе).
6. **Battery/fuel gauge**: прочитать BQ27220 (voltage, SOC%, charging flag, current), проверить при USB подключении/отключении; настроить периодический опрос; проверить, что показания не «прыгают».
7. **Wi-Fi**: подключиться к домашней сети (2.4 ГГц; 5 ГГц ESP32-S3 не поддерживает), получить IP, пинг до MacBook, открыть TCP/WS до сервера (можно временным тестовым сервером). Проверить стабильность RSSI в местах использования.
8. **USB CLI и NVS**: реализовать простой CLI в консоли (`wifi set ssid pass`, `server set host port token`, `zone set mac|win`, `status`, `reboot`, `sleep`) с сохранением в NVS; это MVP-провижининг до появления BLE/touch настройки (см. `05` §5).
9. **Одно приложение**: объединить задачи (`app_main` создаёт `puck_power`, `puck_audio`, `puck_net`, `puck_ui`), проверить отсутствие watchdog-сбросов/зависаний при одновременной работе Wi-Fi+LVGL+аудио.

## 5. Провижининг для MVP (USB-serial CLI)

Пока нет BLE provisioning/экрана ввода пароля, настройки Wi-Fi и сервера хранить в NVS и задавать через USB-консоль (REPL или текстовые команды с префиксом `puck>`) или через `idf.py menuconfig` defaults при первой прошивке:
```
puck> wifi set "MyWiFi" "password"
puck> server set 192.168.1.50 8720 <puck_token>
puck> zone set mac
puck> save
puck> reboot
```
NVS keys: `wifi_ssid`, `wifi_pass`, `server_host` (IP или hostname), `server_port`, `puck_token`, `device_id` (`puck-01` по умолчанию или случайный `puck-xxxxxxxx`), `zone`, `screen_timeout_s`, `voice_commands_enabled`, калибровки (порог речи, gain). CLI валидирует длины (SSID ≤32, pass ≤64, token ≤128, host ≤64), маскирует пароль/токен в логах. Альтернативно — provisioning SoftAP/QR позже; BLE provisioning рассматривается в `06` как фаза 2.

## 6. Инструменты отладки и замеров

- `idf.py monitor` — логи (уровень info; аудио-данные не логировать).
- Сбор дампов аудио для анализа: временный режим `audio dump` (первые N секунд stereo PCM в файл на TF/через USB? проще стрим на тестовый HTTP/WS или запись в TF-карту WAV) — использовать при калибровке gain/BF (на сервере).
- Замеры тока: USB-мультиметр/USB-тестер или BQ27220 (напряжение/ток/заряд) при отключённом USB; фиксировать средний ток в состояниях (deep sleep+WoM, light sleep, pre-armed, streaming+screen on, streaming+screen off).
- Логика тестов прошивки — см. `08-contracts-tests-milestones.md`.
