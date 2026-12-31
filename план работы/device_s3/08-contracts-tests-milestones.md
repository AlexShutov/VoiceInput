# Шайба 08 — Контракты модулей, автомат состояний, тесты, этапы и приёмка

## 1. Архитектура задач приложения (`app_main`)

```
app_main()
  ├─ nvs_init, config_load (wifi/server/token/zone/language/muted/device_id, калибровки)
  ├─ puck_power_wake_reason() → сохранить в RAM (для hello/логов)
  ├─ puck_proto/утилиты, вывод в консоль (CLI)
  ├─ puck_audio_init(cfg)         (ES7210/I2S/кольца PSRAM; audio_task ядро 1 prio 12)
  ├─ puck_imu_init()              (QMI8658A; при пробуждении прочитать/очистить WoM)
  ├─ puck_fuel_init()             (BQ27220, первый замер)
  ├─ puck_ui_init(callbacks)      (LVGL/LCD/тач; ui_task ядро 0 prio 5)
  ├─ puck_net_init(...)/start(wake_reason) (Wi-Fi/WS; net_task ядро 0 prio 8)
  ├─ puck_ble_init/start (фаза 2, опционально)
  ├─ puck_power_init(cfg)         (power_monitor задача/таймер prio 3)
  └─ app_task (prio 6): обрабатывает события кнопки/тача/сети/сервера/питания → state machine
```

Основной автомат приложения (`app_state`):
```c
typedef enum {
    APP_BOOT = 0,            // инициализация после пробуждения
    APP_PRE_ARMED,           // проснулись по движению/тачу: экран on, ждём кнопку/зону/речь
    APP_LISTENING,           // continuous commands-поток активен (по capture.start), экран может быть выкл (DIM)
    APP_RECORDING,           // идёт запись промпта (кнопка или команда «начало промпта» от сервера)
    APP_PROCESSING,          // запись завершена, ждём recording.finalized/text
    APP_DIM,                 // бодрствуем (USB): экран off, аудио/команды активны
    APP_SLEEPING             // подготовка deep/light sleep (не возвращается в deep)
} app_state_t;
```
События (из очередей задач в `app_task`): `BUTTON(tap|down|up)`, `CANCEL`, `TOUCH_ZONE(zone)`, `TOUCH_LANG(lang)`, `TOUCH_MUTE(muted)`, `WAKE_MOTION/TOUCH/CHARGER`, `NET_READY/NET_LOST`, `SERVER_MSG(vi_srv_event_t)`, `BATTERY_LOW`, `SCREEN_TIMEOUT`, `MOTION_STILL`, `WAKE_BUTTON/...`, `BLE_CMD` (фаза 2). Переходы:
- `APP_BOOT`: если `awake_reason==button` → сразу `APP_RECORDING` (локальный button-поток: `tap` при коротком нажатии / `down` при удержании; экран on); иначе `APP_PRE_ARMED` (экран on на short timeout) или на USB → `APP_DIM` (если не было движения) / `APP_ACTIVE`.
- `APP_PRE_ARMED`: button down → `APP_RECORDING` (свежий поток activation:"button", pre-roll); touch zone/language/mute → остаёмся; сервер `capture.start` (если пришёл после hello) → `APP_LISTENING` (если не идёт запись); motion timeout/screen timeout → `APP_DIM` (USB) или `APP_SLEEPING` (батарея).
- `APP_LISTENING`: сервер `state recording` (команда «начало промпта») → `APP_RECORDING`; button `tap`/`down` в активном commands-потоке → `APP_RECORDING` (override; второе `tap`/`up` шлём на сервер); `capture.stop` → `APP_DIM`/`PRE_ARMED`/сон по политике.
- `APP_RECORDING`: повторное `tap`/`up` → `audio.end` (локальный поток) или сервер `state processing`/`recording.finalized` (команда/override) → `APP_PROCESSING`; долгое нажатие (≥2 с) — только локальное действие (экран/сон), промпт НЕ отменяется и `cancel` не шлётся; при `muted` кнопка запись не стартует; при свежем потоке по кнопке — end локального захвата, audio.end; ждём финализации (сервер шлёт recording.finalized) → показ text → затем `APP_LISTENING`/`APP_DIM`/сон по политике. Таймауты/обрыв источника → обработка как в серверном плане.
- `APP_PROCESSING`: `recording.finalized`/`text` (таймаут 20 с — второй проход длинного промпта идёт до 10+ с; при таймауте — тост «промпт не сохранён»/ошибка) → показать текст (3–5 с) → вернуться в `LISTENING` (если поток продолжается) или `DIM`/сон.
- `APP_DIM`: screen off, аудио/команды активны (если voice-listen/commands), тач/кнопка/речь/сервер `state recording` → экран on (`PRE_ARMED`/действие); `capture.stop`+батарея → сон; на батарее по таймауту → `APP_SLEEPING`.
- `APP_SLEEPING`: синхронизация с `net` (буфер отправлен/таймаут), `audio_stop`, `ui_show_screen(false)`, `imu_arm_wom`, wake GPIO (кнопка/тач/IMU), `esp_deep_sleep_start()` (или light sleep по политике).
- События сервера: `state` обновляет UI/таймер записи (`source_lost=true` — индикатор «нет связи, ждём»); `preview` → UI partial; `text` → UI final; `zone.updated` → UI/подтверждение зоны; `error` → лог/UI; `config` → применить/сохранить.

## 2. Сводка C-контрактов (по файлам)

- `puck_audio.h` (`02` §3): `puck_audio_init/start/stop/set_mute/set_gain_db/stream_begin/stream_resume/stream_end/stream_active/set_frame_sink/read_unsent/has_unsent/get_stats`.
- `puck_imu.h` (`03` §3):
  ```c
  esp_err_t puck_imu_init(void);
  esp_err_t puck_imu_arm_wom(uint16_t threshold_mg, uint8_t odr_hz, uint8_t blanking_samples, bool use_int1);
  esp_err_t puck_imu_disarm_wom(void);
  esp_err_t puck_imu_clear_wom_status(void);
  esp_err_t puck_imu_read_accel(float *x_mg, float *y_mg, float *z_mg);
  bool      puck_imu_is_still(uint16_t threshold_mg, uint32_t duration_ms); // программно/по прерыванию no-motion
  bool      puck_imu_wom_irq_active(void); // прочитать линию INT
  ```
- `puck_fuel.h`: `puck_fuel_init`, `puck_fuel_read(BatteryInfo*)` (`percent, voltage_mv, current_ma, charging`), `is_charging`.
- `puck_power.h` (`03` §8): состояния/причины пробуждения, таймеры, уведомления активности/записи, `enter_deep_sleep`, `request_sleep`, USB/заряд.
- `puck_ui.h` (`04` §4): init/update/show_screen/set_* callbacks.
- `puck_proto.h`/`puck_net.h` (`05` §6): сборка/разбор сообщений, заголовок кадра, очередь событий, `puck_net_start/post/send_audio_frame/stop/state`.
- `puck_ble.h` (`06` §6, фаза 2).
- Общий `app_events.h`: типы событий/очереди между задачами; кнопка: `puck_button.h` (`puck_button_init`, `puck_button_read_state`, debounce, callback down/up/hold).

## 3. Тестирование

### Host-тесты (на Mac, без платы)
- Компилировать `puck_proto.c` (+ парсер) обычным clang/gcc и прогнать тесты:
  - сборка JSON всех исходящих сообщений (сравнение с эталонными строками/полями, парсинг обратно cJSON), экранирование строк, лимиты буферов;
  - разбор всех серверных сообщений из фикстур `protocol/03` (`hello_ok`, `capture.start`, `capture.stop`, `zone.updated`, `state`, `preview`, `text`, `config`, `error`, `pong`), неизвестные типы, отсутствующие/лишние поля, обрезанный `text` для экрана;
  - заголовок аудио-кадра: поля/размеры/little-endian, `vi_build_audio_frame` (1300 байт, порядок L/R);
  - логика FSM app (если вынести в платформо-независимый модуль с моками событий) — таблица переходов: button wake→recording, motion→pre_armed→timeout→sleep, commands→recording→processing→listening, cancel, buffer/resume.
- Автомат кнопки: toggle (`tap`/`tap`, по умолчанию), hold (`down`/`up` + `hold_ms`), долгое нажатие — только локальное действие (экран/сон), запись не отменяет и `cancel` не шлёт; покрыть таблицей переходов.

### On-device тесты (на плате, с логированием)
1. **Bring-up** (см. `01` §4): чип/PSRAM/flash, консоль, audio mic test, LCD/тач, IMU, кнопки, battery, Wi-Fi.
2. **Аудио**: 10 с stereo запись → выгрузка/анализ на Mac (16 кГц, 2 канала, уровень/клиппинг, порядок MIC1/MIC2, корреляция для BF); заголовки кадров; буфер дозаливки при отключении WS; отсутствие dropped кадров под нагрузкой.
3. **Сеть/протокол**: с тестовым сервером на Mac (WS-эмулятор из `server/06` или Python-заглушка) — hello/hello_ok, capture.start→audio.begin/кадры→capture.stop→audio.end, button-поток (tap/hold), zone.set→zone.updated, mute.set (кадры прекращаются), set_language, preferences.set, отказ `capture.start` на батарее (`audio_unavailable`), battery, ping/pong; ошибочный токен; реконнект; resume после обрыва (таймлайн продолжается); провижининг CLI.
4. **UI/тач**: сектора mac/win (локально/сервер/офлайн-цель/откат при ошибке), язык, mute, состояния idle/listening/recording/processing, таймер записи, partial ≤2 Гц, финальный текст, таймаут экрана 15 с, тач-пробуждение без случайного выбора, речь→экран.
5. **Питание/сон**: WoM подъём со стола (порог, ложные при печати/стуке, причина пробуждения), кнопка из deep sleep, тач wake (если поддержан), экран ≤300 мс после пробуждения, быстрый старт записи: кнопка до готовности Wi-Fi → буфер досылает всё; «положил» → экран гаснет → сон; замеры токов в состояниях (USB-тестер/BQ27220), оценка автономности; 100 циклов wake/sleep без утечек PSRAM/heap; поведение при низком заряде.
6. **BLE (фаза 2)**: скан/подключение, статус, события, команды, токен, ток с BLE, отсутствие помех Wi-Fi/аудио.
7. **Soak**: 2–4 часа на USB в режиме commands (поток + периодические промпты/смена зоны/языка) — без watchdog-сбросов, утечек, роста dropped кадров; ночь на батарее в deep sleep с WoM и периодическими подъёмами — заряд/стабильность.

## 4. Критерии приёмки MVP шайбы

- [ ] Проект собирается и прошивается через ESP-IDF 5.5.4 / Espressif IDE; `sdkconfig.defaults`/разметка зафиксированы; документация сборки/прошивки/провижининга в `device_s3/firmware/README.md`.
- [ ] Аудио 16 кГц stereo PCM16 (MIC1/MIC2) идёт по WS кадрами 20 мс с корректным заголовком; уровень/порядок каналов проверены; без lossy-сжатия.
- [ ] `hello`/`hello_ok` с токеном; `capture.start` (commands) → непрерывный поток; `capture.stop` → `audio.end`; на батарее `capture.start` отклоняется `audio_unavailable`; button-поток (activation:"button") с pre-roll; `audio.end` по повторному `tap` (toggle, по умолчанию) или по отпусканию (hold); сервер (настоящий или эмулятор) принимает поток без ошибок.
- [ ] Кнопка из deep sleep: пробуждение, экран on, немедленный локальный захват, Wi-Fi/Win/WS догоняет, буфер досылает промпт целиком (без потери начала фразы) при задержке подключения до 10 с.
- [ ] WoM: подъём со стола будит (экран/аудио), ложные срабатывания от печати минимальны (настроенный порог/blanking); положил → экран гаснет/сон; кнопка всегда будит.
- [ ] Экран загорается при начале речи (в бодрствующем режиме с voice-listen) и при кнопке/таче; гаснет по таймауту 15 с (не во время записи/обработки).
- [ ] Тач: сектора `MAC`/`WIN` меняют зону (локально+NVS+сервер), подтверждение `zone.updated`, корректная обработка офлайн-цели/ошибки; mute и язык работают; UI отражает idle/listening/recording/processing/partial/final/battery/wifi.
- [ ] Сон: на батарее deep sleep с WoM (замеренный средний ток и оценка автономности в `POWER.md`); на USB — бодрствование/DIM с командами; заряд отображается; низкий заряд обрабатывается.
- [ ] Провижининг через USB CLI сохраняет Wi-Fi/сервер/токен/зону в NVS и переживает перезагрузку; токен/пароль не логируются.
- [ ] Нет watchdog-сбросов/утечек за soak; PSRAM свободно ≥2 МБ после инициализации; dropped кадров = 0 в штатной работе.
- [ ] BLE — опционально фаза 2 (если включён: scanning/status/commands работают и не ухудшают аудио/питание существенно).

## 5. Этапы разработки прошивки (ориентировочно)

**P0. Среда и сборка (0.5–1 день)**: установить Espressif IDE / VS Code + ESP-IDF 5.5.4, собрать пример Waveshare `06_mic_test`, прошить, увидеть логи; создать проект `device_s3/firmware` с BSP-компонентом и sdkconfig; зафиксировать UPSTREAM/revision; проверить чип/PSRAM/flash. Milestone: наш пустой проект собирается/шьётся/логирует, `esptool flash_id` ок; по схеме зафиксированы wake-capable пины (INT QMI8658/CST816S, кнопка) и наличие пользовательской кнопки, кроме BOOT — в PINMAP.md.

**P1. Bring-up платы (1–2 дня)**: mic test (stereo 16k в PSRAM), LCD/подсветка/тач, QMI8658 (данные + INT пин), кнопки (GPIO/wake), BQ27220. Milestone: все периферийные модули отвечают, таблица PINMAP.md заполнена по BSP/схеме.

**P2. Аудио-модуль и протокол (1–2 дня)**: `puck_audio` (кольца pre-roll/дозаливки, формирователь кадров, stats), `puck_proto` (JSON/заголовок + host-тесты), `puck_net` (Wi-Fi connect, WS client, hello/hello_ok, очередь событий, отправка кадров), CLI провижининга. Milestone: с тестовым сервером на Mac идёт валидный поток 16 кГц stereo по кадрам; логика сообщений покрыта host-тестами.

**P3. UI/тач/зоны/состояния (1–2 дня)**: `puck_ui` на LVGL (круглый экран, сектора, статусы, partial/final, battery/wifi/mute, язык), обработка тач-событий, синхронизация зоны с сервером, таймауты экрана, пробуждение экрана от речи/кнопки/тача. Milestone: UI удовлетворяет §4 UI-пунктам; на реальном сервере видна смена зоны/mute/языка.

**P4. Питание/сон/пробуждение (1–2 дня)**: `puck_power` FSM, deep sleep + wake GPIO (кнопка/тач/IMU), QMI8658 WoM + no-motion, быстрый старт записи с буфером дозаливки, свет/подсветка/кодек, BQ27220 политика, замеры токов. Milestone: пробуждение по подъёму/кнопке работает; кнопка из сна даёт полный промпт без потери начала; замеры токов в POWER.md; автономность оценена.

**P5. Интеграция с реальным сервером и клиентами (1–2 дня)**: сквозные сценарии дома: шайба zone mac/win, кнопка/команды, auto-выбор цели, вставка на Mac/Windows, архив stereo в БД, переключение сектора win при работе за Windows ПК; исправления по реальным ошибкам. Milestone: сквозные сценарии из `PLAN.md` §6 работают с реальными сервером/клиентами.

**P6. Полировка/надёжность (1–2 дня)**: soak, реконнекты, resume, лимиты буфера, логи, README/RUNBOOK, обновление критериев приёмки; при желании — BLE фаза 2 и задел ambient (P7). Milestone: все чекбоксы §4 закрыты.

## 6. Риски и что проверить раньше

- **GPIO/пины BSP и INT QMI8658/CST816S**: проверить по схеме/плате **в P0/P1** (не в P4 — от этого зависит выбор deep sleep+WoM как основного сценария D7), какие линии поддерживают wake из deep sleep (ext0/ext1 на S3 — только RTC GPIO0–21; поддержку `esp_deep_sleep_enable_gpio_wakeup` проверить в IDF 5.5.4); если INT QMI8658 не wake-capable — fallback: light sleep с WoM или пробуждение только кнопкой; если тач INT не будит — задокументировать, пробуждение тачем только из AWAKE_DIM/PRE_ARMED, из deep — кнопка/WoM.
- **PSRAM в deep sleep обесточивается**: буфер дозаливки теряется при засыпании; политика — не засыпать до отправки, но не дольше `sleep_buffer_timeout_ms` (10 с, единый в cfg); при потере — явная ошибка на экране «Промпт не сохранён» (не молчать). Проверить в P4.
- **Wi-Fi reconnect после deep sleep**: задержка 0.5–2 с; проверить на домашнем роутере; буфер досылки обязан покрывать; проверить, что сервер корректно склеивает `resume_of_stream_id`/DISCONTINUITY.
- **Ток deep sleep**: утечки LCD/регуляторов/тача могут превысить сам WoM; измерить реально, при необходимости отключать/переводить в power-down тач/кодек/экран, проверить `gpio_hold`/изоляцию пинов в сне.
- **CST816S в сне**: оставлять в low-power с INT wake или выключать; проверить ток.
- **ESP-IDF 5.5.4/BSP**: не обновлять IDF без проверки сборки BSP; зафиксировать версии компонентов.
- **Память**: LVGL+буферы в PSRAM; не переполнить внутреннюю RAM стеками задач (особенно NimBLE/LVGL/WS); мониторить `heap_caps_get_free_size` для внутренней и PSRAM в логах.
- **Ложные WoM**: вибрации стола; подобрать порог/blanking и короткий pre-armed таймаут; проверить на реальном столе с клавиатурой.
- **BLE (фаза 2)**: не включать в MVP, чтобы не рисковать сроками/питанием; если включать — проверить сосуществование с Wi-Fi во время потока.
