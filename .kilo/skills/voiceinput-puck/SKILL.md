---
name: voiceinput-puck
description: Прошивка шайбы ESP32-S3 (Waveshare ESP32-S3-Touch-LCD-1.85B, ESP-IDF): ES7210/I2S stereo 16 кГц PCM16, кольца PSRAM, LVGL круглый UI с секторами mac/win, питание/сон/Wake-on-Motion, Wi-Fi WS, BLE управление. Использовать при задачах о шайбе и прошивке.
---

Перед работой прочитай `знания/шайба.md` и нужные разделы `план работы/device_s3/PLAN.md` и `план работы/device_s3/01-hardware-bringup-toolchain.md` … `план работы/device_s3/08-contracts-tests-milestones.md`. Контракты транспорта — в `знания/протокол.md`. Для любой фичи шайбы сначала найди эталон в локальных `device_s3_samples/` и следуй правилам `device_s3/ЗОЛОТАЯ_ФИЧА.md` (разбор примеров — `device_s3/АНАЛИЗ_ПРИМЕРОВ.md`, источники — `device_s3/ПРИМЕРЫ_ИСТОЧНИКИ.md`). Порядок старта разработки — в `device_s3/AGENTS.md` (Espressif-IDE → пересборка/загрузка всех примеров, в т.ч. через MCP-сервер → своё приложение на S3 → код с ручным ревью каждого изменения).
