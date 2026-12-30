# Даташиты и схема шайбы Waveshare ESP32-S3-Touch-LCD-1.85B

Полные PDF-файлы сохранены локально для разработки прошивки (скачаны в сессии «Качество микрофона ESP32-S3-Touch-LCD-1.85B» 2026-12-30).

| Файл | Что это | Страниц | Размер | Источник | SHA-256 |
|---|---|---|---|---|---|
| `ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf` | Полная схема платы Rev1.1 (Altium/PDF) | 1 | 202 КБ | https://raw.githubusercontent.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B/main/hardware/ESP32-S3-Touch-LCD-1.85B%20Rev1.1.pdf (единственный hardware-файл в репо Waveshare) | `d4333dccd12f4c6a6f28351ee329eae08a4251cc61f083a37ef5ee59eff29b6d` |
| `ES7210_datasheet.pdf` | ES7210 4-канальный аудио-АЦП (MIC1/MIC2 + MIC3 reference) | 11 | 778 КБ | https://files.waveshare.com/wiki/common/ES7210-datasheet.pdf | `2928a1e361e8f549b189e596c766630a19a18e5a6f196702f3e153bccc20fce1` |
| `ES8311_datasheet.pdf` | ES8311 аудио-ЦАП/кодек (динамик через NS4150B) | 31 | 729 КБ | https://files.waveshare.com/wiki/common/ES8311.DS.pdf | `be42a2cb09093378feaccf55c227be579edc5a17786a11cc34254ea91264538a` |
| `QMI8658A_datasheet.pdf` | QMI8658A 6D IMU (WoM, INT1/INT2, токи) | 88 | 3.0 МБ | даташит QMI8658A (ср. сессию по шайбе) | `bc371af17cd94fca481a3b40a89417776996b7baa50dacf20e9f53d5a6a57b85` |

Дополнительно:
- Репозиторий Waveshare (примеры ESP-IDF, BSP, схема): https://github.com/waveshareteam/ESP32-S3-Touch-LCD-1.85B
- Документация: https://docs.waveshare.com/ESP32-S3-Touch-LCD-1.85B
- Профиль платы/сессия: `../ПАМЯТЬ_СЕССИИ.md`, канонические факты: `../../знания/шайба.md`.

Важно по схеме: **BOOT — маленькая кнопка Key2 на GPIO0** (подтяжка 10 кОм к 3V3, замыкание на GND, активный низкий); **PWR — большая кнопка Key1** в блоке POWER ON/OFF (`PWR_EN` через ECJ23001), не GPIO-ввод.
