# CLAUDE.md — указатель компонента `puck/`

- Корневые правила монорепозитория: `../AGENTS.md`; методология: `../знания/методология.md`; состояние: `../HANDOFF.md`; история: `../ПАМЯТЬ_СЕССИИ.md`.
- Профильные знания и навык: `../знания/шайба.md`, `voiceinput-puck`.
- Планы компонента: `PLAN.md`, `01-hardware-bringup-toolchain.md`, `02-audio-pipeline.md`, `03-power-sleep-wake.md`, `04-ui-touch-zones.md`, `05-network-protocol.md`, `06-ble-control-wake.md`, `07-ambient-future-hooks.md`, `08-contracts-tests-milestones.md`.
- Шайба Waveshare ESP32-S3-Touch-LCD-1.85B (ESP-IDF): stereo 16 кГц PCM16 по Wi-Fi, 8 МБ PSRAM (pre-roll 2 с + буфер до 60 с), WoM как основное пробуждение, BLE только управление.
- Память проекта шайбы: `ПАМЯТЬ_СЕССИИ.md`; схема и даташиты: `datasheets/` (BOOT — маленькая Key2/GPIO0 для PTT; большая PWR — питание).
