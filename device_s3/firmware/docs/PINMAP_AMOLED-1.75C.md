# PINMAP шайбы Waveshare ESP32-S3-Touch-AMOLED-1.75C (новый вариант, схема + BSP)

Дата фиксации: 2027-01-01. Вторая плата заказана пользователем (AMOLED-вариант); старый `PINMAP.md` для LCD-1.85B остаётся в силе для первой платы. Источники: `device_s3/datasheets/ESP32-S3-Touch-AMOLED-1.75C-schematic.pdf`, репозиторий Waveshare `waveshareteam/ESP32-S3-Touch-AMOLED-1.75C` (`examples/arduino/libraries/board_config/pin_config.h`, `examples/esp-idf/common/amoled_display.c`), плата-пак `waveshare_boards/boards/esp32_s3_touch_amoled_1_75c/{board_devices,board_peripherals}.yaml`. Пины — канонические для прошивки; при P0 проверить на реальной плате (особенно QMI_INT1 и адрес CST9217).

## Отличия от LCD-1.85B — сначала прочитать

- **Другой экран**: 1.75" AMOLED 466×466 (CO5300, QSPI 4-bit), нет отдельных линий подсветки `BL_PWM`/`LEDA/LEDK` — яркость через регистр CO5300 `0x51` (BSP пишет команду `0x02005100` + байт яркости 0..255; в примере 255). Фабричная инициализация CO5300 в `setup_device.c` содержит две задержки по 600 мс (после `0x2B` и `0x11`) — экран после холодного старта может появиться позже старта аудио (см. research).
- **Другой тач**: CST9217 (адрес I²C 0xB4 / 7-бит 0x5A), INT **GPIO11**, RST **GPIO2** (на старой плате CST816S INT GPIO4, RST GPIO1).
- **Другой PMU**: AXP2101 (I²C 0x34) вместо ETA6098 + BQ27220; заряд/питание/процент батареи/VBUS-детект — через AXP2101, отдельного `BQ27220` нет. `power_manager.c` включает ALDO1(MIC) записью `0x90=0x01`.
- **Другой IMU**: QMI8658C (0x6B), INT1 → **GPIO21** (на старой QMI8658A INT1 → GPIO8). INT2 — проверить трассировку в P0.
- **Нет TF-слота**: на плате/в схеме нет SDMMC/TF разъёма и линий SD_*; старые SD-пины (15/14/16/17/12/13) заняты другим (I²C, LCD_CS, LCD_TE, MCLK). Это критично для Voice Lock «архив на TF» (см. research).
- **Нет отдельного PCF85063**: RTC-функции — у AXP2101 (проверить VBACKUP/регистры в P0); старый драйвер/будильник PCF85063 не применим напрямую.
- **Другая разводка аудио/дисплея**: полностью изменены GPIO для I²S/QSPI (ниже).
- **Flash 32 МБ** (QIO 80 МГц) вместо 16 МБ; PSRAM 8 МБ octal 80 МГц; CPU ESP32-S3R8 240 МГц — как на старой плате.
- **Кнопки**: BOOT — Key2 на GPIO0 (активный низкий); PWR/Key1 — через PWRON AXP2101 («Controls power on/off and supports custom functions» по докам; поведение GPIO/IRQ проверить в P0). На старой плате PWR был аппаратным latch ECJ23001.

## Цифровые и аналоговые линии

| Функция | GPIO / адрес | RTC (wake из deep sleep 0–21) | Примечание |
|---|---|---|---|
| CO5300 QSPI SCLK | **GPIO38** | нет | LCD QSPI |
| CO5300 QSPI SDIO0/SI0 | **GPIO4** | да | «MOSI» в BSP |
| CO5300 QSPI SDIO1/SI1 | **GPIO5** | да | «MISO» |
| CO5300 QSPI SDIO2/SI2 | **GPIO6** | да | quadwp |
| CO5300 QSPI SDIO3/SI3 | **GPIO7** | да | quadhd |
| CO5300 CS | **GPIO12** | да | LCD_CS |
| CO5300 RESET | **GPIO1** | да | LCD_RESET; нужен низкий импульс >3 мс для выхода из Deep Standby |
| CO5300 TE (LCD_TE) | **GPIO13** | да | есть на схеме/J3, но BSP-адаптер использует `TEAR_AVOID_MODE_NONE`; проверить, нужен ли для синхронизации |
| Подсветка | — | — | Отдельного GPIO нет; яркость CO5300 `WRDISBV (0x51)` / HBM `0x63`, ACL `0x55` |
| CST9217 I²C | адрес **0xB4** (8-бит; `dev_addr = 0xB4>>1`) | — | Общая шина I²C master |
| CST9217 INT (TP_INT) | **GPIO11** | да | Прерывание тача; пробуждение/касание |
| CST9217 RST (TP_RESET) | **GPIO2** | да | Сброс тач-контроллера |
| Общая I²C (AXP2101 0x34, ES8311 0x30/8-бит, ES7210 0x80/8-бит, CST9217 0xB4, QMI8658C 0x6B) | SDA **GPIO15**, SCL **GPIO14** | да | I²C port 0, 400 кГц (BSP `i2c_master`) |
| QMI8658C INT1 | **GPIO21** | да | Схема: цепь `QMI_INT1` → GPIO21 (проверить в P0); на старой плате было GPIO8 |
| QMI8658C INT2 | — | — | Схема: `QMI_INT2` (проверить, NC/подтяжка); не использовать без проверки |
| BOOT (Key2) | **GPIO0** | да | Активный низкий, подтяжка к 3V3; strapping-пин |
| PWR (Key1) | AXP2101 PWRON | — | Аппаратный вход PMIC; прошивке напрямую как GPIO не виден (проверить IRQ/регистры AXP2101) |
| AXP2101 IRQ (`AXP_IRQ`) | проверить схему/P0 | — | На схеме есть цепь AXP_IRQ; в BSP `power_manager.c` не используется |
| USB-C (native USB) | GPIO19/20 (USB_P/USB_N) | — | USB-Serial/JTAG консоль/прошивка; VBUS→GPIO нет |
| I²S MCLK (ES7210/ES8311) | **GPIO16** | да | Общий MCLK |
| I²S BCLK (SCLK) | **GPIO9** | да | Общий BCLK |
| I²S LRCK/WS | **GPIO45** | нет | Общий LRCK |
| I²S DIN (ES7210 ADC → ESP32) | **GPIO10** | да | Захват микрофонов |
| I²S DOUT (ESP32 → ES8311 DAC) | **GPIO8** | да | Выход на динамик (ES8311 + NS4150B) |
| PA усилителя NS4150B | **GPIO46** | нет | Выключать при записи (как PA GPIO9 на старой плате) |
| TF/SDMMC | **нет** | — | Слота нет; SD-пины старой платы не совпадают |

## Адреса и питание

| Узел | Факт |
|---|---|
| ES7210 | I²C 8-бит `0x80` (7-бит 0x40); BSP: `adc_max_channel: 2`, labels `['NA','RE','FR','FL']` — 2 микрофона + echo/reference канал (проверить фактическую конфигурацию MIC1/MIC2 в P0) |
| ES8311 | I²C 8-бит `0x30` (7-бит 0x18); DAC включён, PA GPIO46 active high, gain 6 |
| AXP2101 | I²C `0x34`; `STATUS1` бит5 — внешнее питание (USB), `STATUS2` — состояние заряда, `0xA4` — процент батареи, ADC VBAT/VBUS/VSYS (14-бит); зарядный ток/напряжение настраиваются через 0x61–0x64; отдельного шунта/BQ27220 нет |
| QMI8658C | I²C `0x6B` (SDO/SA0=1 по схеме); даташит `QMI8658C_datasheet.pdf` |
| CO5300 | I²C нет; QSPI; питание VCC3V3; DC/DC внутренний; яркость/ACL/HBM/sleep — команды 0x51/0x55/0x63/0x10/0x11/0x28/0x4F |
| Батарея | Разъём PH1.25 2P (MX1.25), 3.7 В Li-ion; вариант «with Battery»; заряд/питание через AXP2101 |
| Flash / PSRAM | 32 МБ NOR QIO 80 МГц / 8 МБ octal PSRAM 80 МГц |
| Дисплей BSP | `esp_lcd_co5300` (QSPI, 4-bit, 32-bit command, CS GPIO12, reset GPIO1), буферы LVGL: `buffer_height=50`, `use_psram=true`, double buffer, `round_area` на `LV_EVENT_INVALIDATE_AREA` (CO5300 требует чётные координаты и чётное число пикселей) |

## Wake из deep sleep (предварительно)

- Доступные RTC-пины (0–21): BOOT GPIO0 (низкий), TP_INT GPIO11 (низкий), QMI_INT1 GPIO21 (низкий), LCD_RESET GPIO1/TP_RESET GPIO2 (осторожно — активные уровни), при необходимости AXP_IRQ (проверить, куда разведён и RTC-совместим ли).
- На ESP32-S3 использовать только `esp_sleep_enable_ext1_wakeup_io(..., ANY_LOW)`; на старой плате пробуждение тача было GPIO4, IMU — GPIO8; **на AMOLED пробуждение тача/IMU надо перенастроить на GPIO11/GPIO21** и проверить уровни перед сном.
- В deep sleep PSRAM теряется; экран/тач/IMU/PMU требуют новой инициализации при пробуждении (у CO5300 инициализация включает задержки 600+600 мс — см. research).
