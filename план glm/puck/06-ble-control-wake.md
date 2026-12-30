# Шайба 06 — BLE как канал управления/пробуждения (фаза 2, опционально)

## 1. Зачем и ограничения

- **BLE — только управление/пробуждение, не аудио.** ESP32-S3 поддерживает BLE 5.0 (extended advertising), но не LE Audio (изохронные каналы); сырой PCM16 stereo 16 кГц = 64 КБ/с — на пределе пропускной способности BLE GATT, потребовал бы сжатия (Opus/ADPCM), что противоречит «без lossy» и грузит S3. Аудио остаётся по Wi-Fi PCM.
- Полезные функции BLE (фаза 2):
  - быстрый канал событий/команд с хабом (MacBook или Windows-клиент с BLE): выбор зоны `mac`/`win`, язык `ru`/`en`, mute, кнопка (дублирует Wi-Fi события), батарея/статус, пробуждение/пробуждение экрана;
  - возможность управлять шайбой, когда Wi-Fi выключен/спит (в пределах радиуса BLE);
  - быстрый «wake»: если шайба в light sleep с сохранённой BLE-связью/рекламой, хаб может разбудить её по BLE (команда/событие) быстрее, чем Wi-Fi reconnect; в deep sleep BLE-радио выключено (см. §4), там пробуждение по WoM/кнопке.
- В MVP BLE можно не включать вовсе: Wi-Fi + кнопка/тач/WoM полностью закрывают сценарий. План фазы 2 — чтобы не ломать архитектуру и при желании добавить.

## 2. Стек и роль

- ESP-IDF NimBLE (рекомендуется, легче по RAM/Flash) или Bluedroid (больше, но привычнее). Выбрать NimBLE: периферийное устройство (GATT server), advertise имя `VoiceInput-Puck` + service UUID.
- На стороне хаба BLE-центральный может быть:
  - отдельный лёгкий BLE-модуль в сервере/клиенте macOS через CoreBluetooth (`btleplug` в Rust/objc2) и Windows через WinRT BLE (`windows` crate/`btleplug`); в MVP хаба на MacBook — CoreBluetooth центральный может быть в mac-клиенте или сервере (сервер — LaunchAgent без GUI; CoreBluetooth доступен из CLI/демона, но требует разрешения Bluetooth; проще добавить BLE-мост в mac-клиент, который передаёт события серверу по WS). В плане: BLE-мост — в mac-клиенте (фаза 2), сервер узнаёт о событиях шайбы через обычный WS клиента/шайбы; если шайба без Wi-Fi — мост пересылает серверу команды через свой WS.
- Связь BLE — вспомогательная; состояние/истина по-прежнему на сервере (зона, цель, язык, mute). BLE-события идут через сервер (не менять состояние локально в обход правил pin/auto), кроме локальных действий шайбы (экран/сон).

## 3. GATT-сервис и характеристики (контракт)

Service UUID (пример, зафиксировать при реализации): `5f0b0001-6c1e-4a7e-9b1a-7f3c5a2d1e01`
| Характеристика | UUID (суффикс) | Свойства | Формат/значение |
|---|---|---|---|
| Device Status | `…0002` | Read, Notify | JSON/компактный: `{device_id, fw, zone, language, muted, state, battery, charging, screen, wifi}` ≤ 128 байт (или поля в отдельных char) |
| Events | `…0003` | Notify | JSON `{type:"button|motion_wake|touch_wake|zone_selected|mute_toggled|battery_low", press_id?, zone?, ts?}`; уведомление при событиях (button, wake, zone) |
| Commands | `…0004` | Write (with/without response) | JSON `{cmd:"set_zone", zone:"mac|win"}` / `{cmd:"set_language", language:"ru|en"}` / `{cmd:"set_mute", muted:true}` / `{cmd:"wake_screen"}` / `{cmd:"sleep"}` / `{cmd:"ping"}` / `{cmd:"identify"}` (мигнуть экраном) |
| Audio Control | `…0005` | Write | Резерв (не аудио в MVP): `{cmd:"start|stop", activation:"commands|button"}` — команда шайбе начать/остановить Wi-Fi поток без серверного `capture.start` (например, если мост BLE хочет инициировать запись без WS; сервер всё равно должен получить audio.begin по Wi-Fi) |
| Token/Pairing | `…0006` | Write (auth) | Опционально: запись `puck_token`/pairing-кода при сопряжении (защита от чужих команд; в MVP — статический токен в прошивке/при записи, проверять в командах поле token или сопряжение с bonding) |

- Формат значений — компактный JSON (cJSON) или бинарный для статуса; максимум MTU с учётом negotiated MTU (по умолчанию 23 байта → negotiation to 247; длинные notify разбивать/использовать компактные поля). Для простоты MVP фазы 2: JSON ≤ 100 байт, MTU 247 (ESP32 и macOS поддерживают).
- Аутентификация: BLE pairing/bonding (LE Secure Connections) + проверка токена в командах либо только bonded-центральный допускается к записи. В плане: bonding + поле `token` в командах (сверять с NVS `puck_token`; не логировать); если не совпал — игнор/error.

## 4. Энергопотребление и режимы сна

- BLE-реклама (advertising interval 100–500 мс): ориентировочно единицы мА в среднем при активном advertising (проверить на плате; у ESP32-S3 BLE advertising ~ несколько мА пиково/доли мА среднее — измерить); BLE-соединение с длинным интервалом (connection interval 100–500 мс) — существенно меньше (сотни µA среднее, оценить).
- **Deep sleep**: BLE-радио выключено (ESP32-S3 в deep sleep не держит BLE); значит, BLE не может разбудить из deep sleep (если не использовать внешний чип). Пробуждение в deep sleep — WoM/кнопка/тач (уже мгновенное). BLE-пробуждение имеет смысл в **light sleep с сохранённой BLE-связью/рекламой** (радио и контроллер остаются активны в modem sleep): хаб шлёт команду/событие → шайба просыпается быстрее (десятки мс), но standby-ток выше (см. `03` §6).
- Рекомендуемая политика (фаза 2, если BLE включён):
  - на USB/ACTIVE или AWAKE_DIM: BLE advertising/connection включён параллельно Wi-Fi (управление/статус);
  - на батарее в PRE_ARMED/ACTIVE: BLE включать только при необходимости (или выключен, чтобы не тратить батарею — приоритет WoM/кнопки);
  - deep sleep: BLE выключен, в `SLEEP` остаётся только WoM/кнопка/тач; после пробуждения BLE поднимается, если включена настройка.
- Настройка NVS `ble_enabled` (по умолчанию true только на USB / false на батарее или выкл. в MVP фазы 1).

## 5. Взаимодействие с протоколом Wi-Fi

- BLE-команды `set_zone`/`set_language`/`set_mute` на шайбе обрабатываются так же, как тач: обновить локально/NVS, отправить по WS `zone.set`/`set_language`/`mute.set` серверу (если WS готов; если нет — применить при подключении, как в `05` §4). Если команда пришла от BLE-моста мак-клиента, мост может сам отправить соответствующий WS-запрос серверу от имени пользователя (сервер применит pin зоны и разошлёт `zone.updated` шайбе по Wi-Fi, когда она подключится); шайба при получении `zone.updated` обновит UI/NVS.
- BLE-событие `motion_wake`/`button` — уведомление для хаба/клиента (например, чтобы заранее подготовить сессию/показать индикатор); аудио всё равно по Wi-Fi после пробуждения. Не считать BLE-событие заменой протокольного `button {action:"tap"|"down"|"up"}` (если шайба шлёт button по Wi-Fi после подключения — дубли в логе допустимы, сервер дедуплицирует по press_id/времени или игнорирует BLE-дубли).
- Двойной путь команд (Wi-Fi WS и BLE) должен быть идемпотентным по значению (zone/language/mute) — сервер применяет последнее значение, broadcast; конфликт маловероятен.

## 6. Контракт модуля `puck_ble` (C, фаза 2)

```c
typedef struct {
    bool enabled;               // из NVS/policy (USB/батарея)
    uint16_t adv_interval_ms;   // 200
    uint16_t conn_interval_ms;  // 100..500 (предпочтительно)
    char device_name[24];       // "VoiceInput-Puck"
    bool require_token;         // проверять puck_token в командах
} puck_ble_cfg_t;

typedef enum {
    PUCK_BLE_CMD_SET_ZONE, PUCK_BLE_CMD_SET_LANGUAGE, PUCK_BLE_CMD_SET_MUTE,
    PUCK_BLE_CMD_WAKE_SCREEN, PUCK_BLE_CMD_SLEEP, PUCK_BLE_CMD_PING, PUCK_BLE_CMD_IDENTIFY,
    PUCK_BLE_CMD_AUDIO_START, PUCK_BLE_CMD_AUDIO_STOP, PUCK_BLE_CMD_UNKNOWN
} puck_ble_cmd_kind_t;

typedef struct {
    puck_ble_cmd_kind_t kind;
    char zone[8]; char language[4]; bool muted; bool audio_activation_commands;
} puck_ble_cmd_t;

typedef void (*puck_ble_cmd_cb_t)(const puck_ble_cmd_t *cmd, void *ctx);

esp_err_t puck_ble_init(const puck_ble_cfg_t *cfg);
esp_err_t puck_ble_start(void);          // advertising + GATT service
esp_err_t puck_ble_stop(void);           // выключить радио (сон/батарея)
esp_err_t puck_ble_notify_status(const char *status_json); // Device Status notify (если подключён)
esp_err_t puck_ble_notify_event(const char *event_json);   // Events notify
bool      puck_ble_is_connected(void);
void      puck_ble_set_cmd_cb(puck_ble_cmd_cb_t cb, void *ctx);
```
- `puck_ble` не вызывает `puck_net`/`puck_ui` напрямую из BLE-колбэков: кладёт команды в очередь приложения (как тач/кнопка); обработка — в `app`/`net_task`. BLE-стек (NimBLE host task) имеет свой приоритет/стек; следить за RAM (NimBLE ~50–100 КБ+).

## 7. Тесты BLE (фаза 2)

- Ручной скан с Mac (LightBlue/nRF Connect или тестовый скрипт CoreBluetooth): видно имя/сервис; чтение статуса; notify событий (кнопка/подъём/зона); запись команд (zone/language/mute/wake/identify) — шайба реагирует, сервер получает изменения по WS (если подключён).
- Проверка токена: команда без/с неверным токеном игнорируется/ошибка; с верным — применяется.
- Проверка питания: измерить средний ток с BLE advertising (USB/light sleep), с подключением (interval 100/500 мс), сравнить с выключенным BLE; убедиться, что deep sleep с выключенным BLE не хуже базового (WoM).
- Проверка, что BLE не мешает аудио/Wi-Fi (общий 2.4 ГГц радио: совместная работа Wi-Fi+BLe на ESP32 — сосуществование; проверить отсутствие потерь кадров при активном BLE notify/командах; при проблемах — выключать BLE во время записи/потока).
- Проверка поведения при отключении BLE-центра: шайба продолжает работать по Wi-Fi; переподключение BLE с backoff/новым advertising; bonding сохраняется в NVS.
