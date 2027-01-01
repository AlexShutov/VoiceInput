# AGENTS.md — указатель компонента `device_s3/`

Правила всего монорепозитория: корневой `AGENTS.md` (таблица «задача → knowledge/skill»), методология git — `knowledge/methodology.md`, состояние — `HANDOFF.md`, история — `SESSION_MEMORY.md`.
Профильные knowledge: `knowledge/puck.md`; навык: `voiceinput-puck`.

## Локальные правила

- **Эталонные примеры:** локальная папка `device_s3_samples/` (в `.gitignore`, в git не коммитится): Waveshare `ESP32-S3-Touch-LCD-1.85B` @ `5a98b8da1948340c07032a408ac0d93c47ca558f` и ESP-Brookesia @ `b9f415fd79eb462a2230c3635e4fdfd5f7e4f3e2`. Точные URL/команды — `SAMPLES_SOURCES.md`; разбор примеров — `SAMPLES_ANALYSIS.md`; **правила «золотая фича» обязательны перед кодом — `GOLDEN_FEATURE.md`**.
- Планы компонента: `../plans/device_s3/PLAN.md` (обзор и среда ESP-IDF), `../plans/device_s3/01-hardware-bringup-toolchain.md` (ESP-IDF/Espressif IDE, пины, BSP, bring-up), `../plans/device_s3/02-audio-pipeline.md` (ES7210/I2S stereo 16 кГц, кольца PSRAM, лучеформирование), `../plans/device_s3/03-power-sleep-wake.md` (питание, QMI8658 WoM, кнопка/тач, сон, заряд), `../plans/device_s3/04-ui-touch-zones.md` (LVGL круглый UI, сектора mac/win, таймауты экрана), `../plans/device_s3/05-network-protocol.md` (Wi-Fi, WS-клиент, кадры, реконнект, провижининг, NVS), `../plans/device_s3/06-ble-control-wake.md` (BLE только управление/пробуждение), `../plans/device_s3/07-ambient-future-hooks.md` (future hooks под Room Audio Hub), `../plans/device_s3/08-contracts-tests-milestones.md` (C++17-классы/роли GoF и контракты модулей, тесты, этапы, приёмка).
- Плата: Waveshare ESP32-S3-Touch-LCD-1.85B (ESP32-S3R8, 8 МБ PSRAM, 16 МБ Flash; TF-слот, LCD 360×360 ST77916, PMU/BQ27220, QMI8658A); аудио stereo 16 кГц PCM16 по Wi-Fi без lossy; BLE — не аудио. Второй вариант (заказан 2027-01-01): **ESP32-S3-Touch-AMOLED-1.75C** — другая ревизия (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**); PINMAP `firmware/docs/PINMAP_AMOLED-1.75C.md`, исследование `hardware/ESP32-S3-Touch-AMOLED-1.75C/README.md`.
- 8 МБ PSRAM не вместит 5 минут stereo: на устройстве только pre-roll (2 с) и буфер обрыва связи до 60 с (3.84 МБ), основной промпт на сервере.
- Язык — **C++17 с ООП и явными GoF-паттернами** (C-интерфейс только на границе BSP/ESP-IDF/LVGL). PINMAP по схеме Rev1.1 — `firmware/docs/PINMAP.md`: BOOT/GPIO0, TP_INT/GPIO4, QMI_INT1/GPIO8 (R51 0Ω), INT2→3V3; VBUS→GPIO нет (USB-детект по току BQ27220 с гистерезисом). В MVP (P4a) кнопка будит и сразу стартует запись, тач будит экран; WoM (P4b после MVP) — экран/Wi-Fi/pre-roll без старта записи; режим ожидания голосовых команд (opt-in) — на USB всегда, на батарее опция.
- Секреты Wi-Fi и токены не логировать; провижининг и выбор зоны хранить в NVS.
- Память исследований и решений по шайбе: `SESSION_MEMORY.md`; даташиты и схема платы: `datasheets/` (`README.md` с происхождением и SHA-256).
- Кнопки по схеме Rev1.1: **BOOT — маленькая Key2 на GPIO0/IO0** (подтяжка 10 кОм к 3V3, активный низкий) — PTT и пробуждение; **PWR — большая Key1** в блоке POWER ON/OFF (`PWR_EN` через ECJ23001), только питание, не GPIO-ввод.
- Рабочий статус на 2027-01-01: только планы + `firmware/docs/PINMAP.md`, кода ещё нет; планы переписаны под C++17 и финал `recording.finalized`; эталонные примеры склонированы в `device_s3_samples/` и проанализированы в `SAMPLES_ANALYSIS.md`.

## Методология разработки шайбы (Espressif-IDE / ESP-IDF)

Порядок обязателен; **перед тем как приступить к разработке клиента на шайбу (`device_s3`), нужно строго по порядку**:

1. установить/проверить Espressif-IDE (расширение VS Code рядом с Kilo Code);
2. **ПЕРЕСОБРАТЬ все примеры и заново загрузить приложение на шайбу**, чтобы удостовериться, что всё работает, в том числе при помощи MCP-сервера;
3. только затем создать собственное приложение, сбилдить и загрузить его на S3;
4. и только потом начинать кодить наше приложение; после каждого изменения — ручное ревью пользователя.

Дополнительно: установку/проверку IDE делает пользователь (прошлая установка через LLM не получилась) — агент ждёт подтверждения; после каждого изменения агент останавливается, пользователь вручную проверяет/ревьюит, большие пакеты кода без промежуточного ревью не выдавать.
