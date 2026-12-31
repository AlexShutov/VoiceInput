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
- **Deep sleep**: BLE-радио выключено (ESP32-S3 в deep sleep не держит BLE); значит, BLE не может разбудить из deep sleep (если не использовать внешний чип). Пробуждение в deep sleep — кнопка GPIO0/тач GPIO4/WoM GPIO8 (см. `PINMAP.md`). BLE-пробуждение имеет смысл в **light sleep с сохранённой BLE-связью/рекламой** (радио и контроллер остаются активны в modem sleep): хаб шлёт команду/событие → шайба просыпается быстрее (десятки мс), но standby-ток выше (см. `03` §6).
- Рекомендуемая политика (фаза 2, если BLE включён):
  - на USB/ACTIVE или AWAKE_DIM: BLE advertising/connection включён параллельно Wi-Fi (управление/статус);
  - на батарее в PRE_ARMED (P4b)/ACTIVE: BLE включать только при необходимости (или выключен, чтобы не тратить батарею — приоритет WoM/кнопки);
  - deep sleep: BLE выключен, в `SLEEP` остаётся только WoM/кнопка/тач; после пробуждения BLE поднимается, если включена настройка.
- Настройка NVS `ble_enabled` (по умолчанию true только на USB / false на батарее или выкл. в MVP фазы 1).

## 5. Взаимодействие с протоколом Wi-Fi

- BLE-команды `set_zone`/`set_language`/`set_mute` на шайбе обрабатываются так же, как тач: обновить локально/NVS, отправить по WS `zone.set`/`set_language`/`mute.set` серверу (если WS готов; если нет — применить при подключении, как в `05` §4). Если команда пришла от BLE-моста мак-клиента, мост может сам отправить соответствующий WS-запрос серверу от имени пользователя (сервер применит pin зоны и разошлёт `zone.updated` шайбе по Wi-Fi, когда она подключится); шайба при получении `zone.updated` обновит UI/NVS.
- BLE-событие `motion_wake`/`button` — уведомление для хаба/клиента (например, чтобы заранее подготовить сессию/показать индикатор); аудио всё равно по Wi-Fi после пробуждения. Не считать BLE-событие заменой протокольного `button {action:"tap"|"down"|"up"}` (если шайба шлёт button по Wi-Fi после подключения — дубли в логе допустимы, сервер дедуплицирует по press_id/времени или игнорирует BLE-дубли).
- Двойной путь команд (Wi-Fi WS и BLE) должен быть идемпотентным по значению (zone/language/mute) — сервер применяет последнее значение, broadcast; конфликт маловероятен.

## 6. Контракт модуля `puck_ble` (C++17, классы и роли GoF, фаза 2)

Компонент `components/puck_ble/` (C++17). Роли: `BleController` — **State** (Disabled/Advertising/Connected/Sleeping), `IBleStack` — **Adapter** к NimBLE, `IBleObserver` — **Observer** (приложение получает команды через очередь, как тач/кнопка), `BleCommand` — типизированная **Command/Visitor**-модель разобранного JSON, `BleGattService` — **Facade** для GATT-характеристик. Никаких глобальных C-функций; C-интерфейс только на границе NimBLE.

```cpp
struct BleConfig {
    bool enabled = true;             // из NVS/политики (USB/батарея)
    uint16_t adv_interval_ms = 200;
    uint16_t conn_interval_ms = 100; // 100..500 предпочтительно
    std::string device_name = "VoiceInput-Puck";
    bool require_token = true;       // сверять puck_token в командах
};

enum class BleCmdKind { SetZone, SetLanguage, SetMute, WakeScreen, Sleep, Ping, Identify,
                        AudioStart, AudioStop, Unknown };

struct BleCommand {                  // Command: результат разбора; поля типизированы
    BleCmdKind kind = BleCmdKind::Unknown;
    std::string zone;                // mac|win
    std::string language;            // ru|en
    bool muted = false;
    bool audio_activation_commands = false;
    std::string token;               // не логировать
};

class IBleStack {                    // Adapter к NimBLE (GATT server + advertising)
public:
    virtual ~IBleStack() = default;
    virtual esp_err_t init(const BleConfig& cfg) = 0;
    virtual esp_err_t startAdvertising() = 0;
    virtual esp_err_t stop() = 0;
    virtual esp_err_t notifyStatus(const std::string& json) = 0;
    virtual esp_err_t notifyEvent(const std::string& json) = 0;
    virtual bool connected() const = 0;
};

class IBleObserver {                 // Observer: приложение кладёт команды в свою очередь
public:
    virtual ~IBleObserver() = default;
    virtual void onBleCommand(const BleCommand& cmd) = 0;
    virtual void onBleConnectionChanged(bool connected) = 0;
};

class BleController {                // State
public:
    BleController(const BleConfig& cfg, std::unique_ptr<IBleStack> stack,
                  IBleObserver& observer, ITokenStore& tokens);
    esp_err_t init();
    esp_err_t start();               // advertising + GATT
    esp_err_t stop();                // выключить радио (сон/батарея)
    esp_err_t notifyStatus(const StatusView& status); // Device Status notify
    esp_err_t notifyEvent(const EventView& event);    // Events notify
    bool connected() const;
    void onWriteCommand(const std::string& json);     // разбор/проверка токена → observer
};
```
- `BleController` не вызывает `NetClient`/`UiController` напрямую из BLE-колбэков: кладёт команды в очередь приложения (как тач/кнопка); обработка — в `AppController`/`net_task`. BLE-стек (NimBLE host task) имеет свой приоритет/стек; следить за RAM (NimBLE ~50–100 КБ+); JSON-обёртки cJSON — RAII.

## 7. Тесты BLE (фаза 2)

- Ручной скан с Mac (LightBlue/nRF Connect или тестовый скрипт CoreBluetooth): видно имя/сервис; чтение статуса; notify событий (кнопка/подъём/зона); запись команд (zone/language/mute/wake/identify) — шайба реагирует, сервер получает изменения по WS (если подключён).
- Проверка токена: команда без/с неверным токеном игнорируется/ошибка; с верным — применяется.
- Проверка питания: измерить средний ток с BLE advertising (USB/light sleep), с подключением (interval 100/500 мс), сравнить с выключенным BLE; убедиться, что deep sleep с выключенным BLE не хуже базового (WoM).
- Проверка, что BLE не мешает аудио/Wi-Fi (общий 2.4 ГГц радио: совместная работа Wi-Fi+BLe на ESP32 — сосуществование; проверить отсутствие потерь кадров при активном BLE notify/командах; при проблемах — выключать BLE во время записи/потока).
- Проверка поведения при отключении BLE-центра: шайба продолжает работать по Wi-Fi; переподключение BLE с backoff/новым advertising; bonding сохраняется в NVS.
