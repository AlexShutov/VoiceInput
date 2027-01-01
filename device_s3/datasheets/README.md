# Даташиты и схемы шайб Waveshare

Полные PDF-файлы сохранены локально для разработки прошивки. В репозитории лежат материалы двух вариантов платы: **LCD-1.85B** (первая шайба) и **AMOLED-1.75C** (заказана 2027-01-01).

## ESP32-S3-Touch-LCD-1.85B (первая плата)

Скачаны в сессии «Качество микрофона ESP32-S3-Touch-LCD-1.85B» 2026-12-30.

| Файл | Что это | Страниц | Размер | Источник | SHA-256 |
|---|---|---|---|---|---|
| `ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf` | Полная схема платы Rev1.1 (Altium/PDF) | 1 | 202 КБ | https://raw.githubusercontent.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B/main/hardware/ESP32-S3-Touch-LCD-1.85B%20Rev1.1.pdf | `d4333dccd12f4c6a6f28351ee329eae08a4251cc61f083a37ef5ee59eff29b6d` |
| `ES7210_datasheet.pdf` | ES7210 4-канальный аудио-АЦП (MIC1/MIC2 + MIC3 reference) | 11 | 778 КБ | https://files.waveshare.com/wiki/common/ES7210-datasheet.pdf | `2928a1e361e8f549b189e596c766630a19a18e5a6f196702f3e153bccc20fce1` |
| `ES8311_datasheet.pdf` | ES8311 аудио-ЦАП/кодек (динамик через NS4150B) | 31 | 729 КБ | https://files.waveshare.com/wiki/common/ES8311.DS.pdf | `be42a2cb09093378feaccf55c227be579edc5a17786a11cc34254ea91264538a` |
| `QMI8658A_datasheet.pdf` | QMI8658A 6D IMU (WoM, INT1/INT2, токи) | 88 | 3.0 МБ | даташит QMI8658A | `bc371af17cd94fca481a3b40a89417776996b7baa50dacf20e9f53d5a6a57b85` |

Дополнительно:
- Репозиторий Waveshare (примеры ESP-IDF, BSP, схема): https://github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B
- Документация: https://docs.waveshare.com/ESP32-S3-Touch-LCD-1.85B
- Профиль платы/сессия: `../ПАМЯТЬ_СЕССИИ.md`, канонические факты: `../../знания/шайба.md`.

Важно по схеме: **BOOT — маленькая кнопка Key2 на GPIO0** (подтяжка 10 кОм к 3V3, замыкание на GND, активный низкий); **PWR — большая кнопка Key1** в блоке POWER ON/OFF (`PWR_EN` через ECJ23001), не GPIO-ввод.

## ESP32-S3-Touch-AMOLED-1.75C (новая плата, AMOLED)

Скачаны 2027-01-01 из репозитория/документации Waveshare и файловых хранилищ Waveshare. Описание платы, сравнение с LCD и анализ питания экрана — `../hardware/ESP32-S3-Touch-AMOLED-1.75C/README.md`, новый PINMAP — `../firmware/docs/PINMAP_AMOLED-1.75C.md`.

| Файл | Что это | Страниц | Размер | Источник | SHA-256 |
|---|---|---|---|---|---|
| `ESP32-S3-Touch-AMOLED-1.75C-schematic.pdf` | Полная схема платы (Altium/PDF) | 1 | 1.8 МБ | https://raw.githubusercontent.com/waveshareteam/ESP32-S3-Touch-AMOLED-1.75C/main/hardware/schematic/ESP32-S3-Touch-AMOLED-1.75C-schematic.pdf | `7bcc0a3a9dc02893741e1e555b203a17055b5cc9cce3b5c548e160e21683900d` |
| `ESP32-S3-Touch-AMOLED-1.75C-mechanical.pdf` | Механический чертёж (из 2D3D-архива Waveshare) | 1 | 20 КБ | https://files.waveshare.net/wiki/ESP32-S3-Touch-AMOLED-1.75C/ESP32-S3-Touch-AMOLED-1.75C-2D3D.zip | `0782d4041fad6c6a5b4d1d885fee0edad5a7b3f1d27db2ed76e4f7b0e57423c4` |
| `CO5300_datasheet.pdf` | Драйвер AMOLED-панели CO5300 (ChipONE), V0.01 2023: команды яркости/ACL/HBM/Sleep/Deep Standby, токи логики | 226 | 13 МБ | https://files.waveshare.com/wiki/common/Co5300_Datasheet.pdf (также V0.00: `CO5300_Datasheet_V0.00.pdf`) | `2ad0461aec31aa046e2661f52f43e9c36b36218c58c53f07217c73bef7d710c6` |
| `AXP2101_datasheet.pdf` | X-Powers AXP2101 PMU (заряд, ALDO/BLDO/DCDC, ADC VBAT/VBUS/VSYS, fuel gauge, RTC) — SWcharge V1.0 | 51 | 1.4 МБ | https://files.waveshare.com/wiki/common/X-power-AXP2101_SWcharge_V1.0.pdf | `e3754322312be3b3bbddba880efa036bd6575d59aac8a58e603608bcbc19a795` |
| `QMI8658C_datasheet.pdf` | QMI8658C 6D IMU (новая ревизия IMU на AMOLED-плате) | 63 | 2.7 МБ | https://files.waveshare.com/wiki/common/QMI8658C.pdf | `5518afa3ec3a5c3b05148c9d16c26bebfc34658b01f2099e7c80fb36ac30a305` |

ES7210 и ES8311 на AMOLED-плате те же микросхемы — используются уже сохранённые даташиты из раздела LCD выше.

Дополнительно по AMOLED-плате:
- Репозиторий Waveshare: https://github.com/waveshareteam/ESP32-S3-Touch-AMOLED-1.75C
- Документация: https://docs.waveshare.com/ESP32-S3-Touch-AMOLED-1.75C
- Карточка товара AliExpress (сохранена из браузера): `../hardware/ESP32-S3-Touch-AMOLED-1.75C/aliexpress_card/product_card.md`
- Схема BSP Waveshare (`esp_board_manager`): `../hardware/ESP32-S3-Touch-AMOLED-1.75C/board_devices.yaml.txt`, `board_peripherals.yaml.txt`
- Отдельного даташита самой AMOLED-панели (токи эмиссии) в публичных Resources-And-Documents нет — в исследовании это явно отмечено; токи панели требуют замера на железе.
