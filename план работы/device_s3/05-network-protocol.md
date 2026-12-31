# Шайба 05 — Wi-Fi, WebSocket-клиент, протокол, реконнект и провижининг

## 1. Wi-Fi STA

- ESP32-S3 поддерживает только 2.4 ГГц — сеть/точка доступа должны быть 2.4 ГГц (дома роутер обычно dual-band с общим SSID; проверить подключение).
- Инициализация: `nvs_flash`, `esp_netif`, `esp_event`, `esp_wifi` STA; credentials из NVS (`wifi_ssid`, `wifi_pass`). Подключение с таймаутом (например, 15 с), лог событий `WIFI_EVENT`/`IP_EVENT`; при отключении — переподключение с backoff (1 с → 2 с → 4 с → … → 30 с); после сна — новое подключение с нуля.
- Настройки питания Wi-Fi: при бодрствовании и активном потоке — `WIFI_PS_NONE` (низкая задержка) или `WIFI_PS_MIN_MODEM` (по умолчанию для экономии; проверить, что не растёт задержка/потери кадров; для аудио-потока допустим min modem с DTIM; при проблемах — NONE при записи). В light sleep — modem sleep; в deep sleep — Wi-Fi выключен.
- Сервер: адрес из NVS (`server_host` IP или hostname, `server_port=8720`). Если `server_host` — IP (рекомендуется для MVP; MacBook дома имеет статический DHCP-резерв/постоянный IP, проверить), mDNS не нужен. Если хочется hostname `.local` — подключить компонент `mdns` и резолвить `mdns_query_ptr`/`mdns_query_a` (или использовать IP; для простоты MVP — IP). При поездке MacBook меняет сеть — шайба дома остаётся в домашней сети; сервер дома обычно доступен по LAN-IP (если MacBook уехал, сервер недоступен — шайба показывает «нет сервера», можно использовать кнопку/WoM локально? без сервера диктовка не работает; экран показывает статус).
- RSSI/качество: читать `esp_wifi_sta_get_ap_info` для иконки; при слабом сигнале (< -80 dBm) — предупреждение в логе.

## 2. WebSocket-клиент

- Библиотека: **`esp_websocket_client`** (ESP-IDF). URI: `ws://<server_host>:<server_port>/ws/puck`. Заголовок аутентификации: `Authorization: Bearer <puck_token>` (esp_websocket_client поддерживает `headers` в конфиге; проверить синтаксис строки заголовков; токен не логировать).
- Конфиг клиента: `url`, `headers`, `keep_alive_enable=true` (TCP keepalive или WS ping), `ping_interval_ms=15000` (esp_websocket_client умеет ping/pong), `reconnect_timeout_ms` (но лучше управлять реконнектом самим в `net_task`: клиент создаётся/уничтожается на каждую попытку — проще контролировать backoff и сон), `buffer_size` достаточный для JSON (например, 2048–4096 байт; входящие сообщения большие? `preview` ≤ ~500 байт; поставить 4096), `task_stack`/`task_prio` (WS внутренняя задача; отправка бинарных данных из нашей `net_task` — проверить потокобезопасность `esp_websocket_client_send_bin`; обычно можно звать из другой задачи — вызвать с мьютексом/только из одной задачи, чтобы не смешивать кадры).
- Все отправки (JSON и бинарные кадры) выполняются **из одной задачи** `net_task` (или под мьютексом), чтобы порядок «audio.begin → кадры → audio.end» и целостность кадров не нарушались. Другие задачи (кнопка, UI, power) кладут события/сообщения в очередь `net_event_queue` (FreeRTOS queue), `net_task` их обрабатывает и шлёт в WS. Аудио-кадры поступают в очередь кадров из `puck_audio`.
- Входящие WS-сообщения обрабатываются в WS-event callback или пересылаются в `net_task` через очередь (лучше: callback только копирует текст/данные в очередь/буфер, обработка JSON — в `net_task`, чтобы не блокировать внутреннюю WS-задачу). JSON разбирать cJSON; неизвестные типы игнорировать; ошибки парсинга логировать (не падать).
- Лимиты: бинарный кадр 1300 байт (≤4096); JSON ≤16 KiB; входящие `preview`/`state` маленькие.

## 3. Сообщения (по `protocol/03`)

Отправка шайбой (JSON-конверт `{v:1,type,ts_ms?,payload}`; `ts_ms` можно брать из `esp_timer_get_time()/1000 + epoch_offset`, epoch_offset получить из `server_time_ms` в `hello_ok` минус локальное время; для шайбы `ts_ms` не критичен — сервер использует своё время):

| Сообщение | Когда | Payload |
|---|---|---|
| `hello` | после каждого WS-подключения (и после пробуждения/нового соединения) | `device_id`, `name`, `hardware:"waveshare_esp32s3_lcd185b"`, `fw_version`, `boot_id` (новый на пробуждение/загрузку, хранить в RAM), `awake_reason` (`cold_boot|button|touch|motion|charging|manual|wifi_reconnect`), `zone` (из NVS), `power_state` (`awake|pre_armed`), `language` (в MVP всегда `ru`, D21; поле из NVS — задел), `power_source` (`usb|battery`), `preferences {voice_commands:bool}` (разрешено ли непрерывное прослушивание по политике питания), `battery {percent, charging, voltage_mv}`, `capabilities {stereo:true, mic_channels:2, screen:true, touch:true, imu_wake:true, ble:false/true}`, `activation_caps:["commands","button"]` |
| `zone.set` | тап по сектору | `{zone, source:"touch_sector"}` |
| `button` | нажатие кнопки (батарея: toggle `tap` — первое старт записи + экран, повторное стоп; на USB запись кнопкой не стартует) | `{action:"tap"|"down"|"up", press_id, hold_ms?}` — toggle: `tap` старт/стоп записи; hold: опция, `down` при нажатии, `up` при отпускании; долгое нажатие не отменяет запись; см. `protocol/03` §1.6a |
| `mute.set` | тап mute | `{muted:bool}` |
| `set_language` | опционально позже (в MVP язык всегда `ru`, бейдж не обязателен) | `{language:"ru"|"en"}` |
| `preferences.set` | изменение настройки voice-listen/политики питания (в т.ч. при смене USB↔батарея) | `{voice_commands:bool}` |
| `cancel` | долгое нажатие кнопки во время записи | `{prompt_id:null}` |
| `battery` | раз в 60 с в активном состоянии / при изменении/зарядке | `{percent, charging, voltage_mv}` |
| `audio.begin` | старт нового потока (по кнопке после пробуждения или по `capture.start`) | `{stream_id, activation:"button"|"commands", started_reason:"button"|"server_request"|"resume", channels:2, sample_rate:16000, frame_ms:20, pre_roll_ms:1000, resume_of_stream_id?}` |
| `audio.end` | стоп потока | `{stream_id, reason:"button_released"|"sleep"|"muted"|"cancelled"|"error"|"server_request"}` |
| бинарные кадры | пока поток активен | заголовок 20 байт + 1280 байт PCM stereo |
| `ping` (JSON, опционально) | если не используем WS control ping | `{nonce}` |

Приём шайбой:

| Сообщение | Действие |
|---|---|
| `hello_ok` | сохранить `zone` (серверная), `target`, `language`, `muted` (применить локально — источник истины), `activation_config` (`commands_enabled`, `screen_timeout_s`, `voice_listen_requires_usb`), `server_time_ms` (int64); если серверная `zone` отличается от локальной — отправить `zone.set` с локальной (локальный выбор пользователя приоритетнее); обновить UI/модель; при `state=recording`/`listening` учесть |
| `capture.start {stream_id, activation:"commands", channels:2, sample_rate, frame_ms, language, pre_roll_ms}` | на USB шайба слушает всегда и держит continuous commands-поток: сервер шлёт `capture.start` при старте/USB; запись стартует по фразе «начало промпта» и стоп по «конец промпта» (сервер режет по timestamps); если устройство бодрствует и не mute и не идёт локальная запись: открыть поток `audio.begin` с этим `stream_id` (эхо) и слать кадры непрерывно; если в этот момент идёт button-поток/запись — запомнить pending capture.start и применить после окончания записи (или отправить `error conflict`? лучше применить после). Если шайба спит — сервер не шлёт (или сообщение придёт при подключении после пробуждения). Если политика питания запрещает непрерывный поток (`power_source=="battery"` и `voice_listen_on_battery=false`) — ответить `error audio_unavailable {details.reason:"battery_policy"}` и не начинать поток (сервер сразу берёт локальный микрофон цели); при `muted` — `error muted` |
| `capture.stop {stream_id, reason}` | если поток активен: остановить захват, отправить `audio.end {stream_id, reason:"server_request"}`; если идёт запись — отложить до её окончания; на батарее/по политике — перейти в сон/AWAKE_DIM |
| `zone.updated {zone, target_client_id, target_online, pinned}` | обновить UI (подтвердить сектор; показать офлайн-предупреждение при `target_online=false`) |
| `state {state, prompt_id?, ...}` | обновить UI-состояние; при `recording` локально запустить таймер записи (если запись идёт с шайбы/команды); при `idle`/`listening` остановить таймер |
| `preview {prompt_id, text}` | показать в центре экрана (≤2–5 Гц; обрезка) |
| `text {prompt_id, text, final}` | показать финальный текст 3–5 с (если экран on или запись инициирована шайбой) |
| `config {screen_timeout_s?, brightness?, commands_enabled?}` | применить и сохранить в NVS |
| `error {code, message}` | лог; для `conflict` показать «занято»; для `target_offline` — предупреждение на экране; для `muted`/`audio_unavailable` — иконка/подсказка; продолжить работу |
| `pong` | обновить offset времени (опционально) |

## 4. Жизненный цикл соединения и реконнект

`net_task` (ядро 0, prio 8) — конечный автомат:
- `NET_IDLE` (Wi-Fi не подключён/спит) → при пробуждении: Wi-Fi connect → `NET_CONNECTING` → WS connect (TCP+upgrade с токеном) → отправить `hello` → ждать `hello_ok` (таймаут 3 с) → `NET_READY`.
- `NET_READY`: обрабатывать очередь событий и очереди аудио; heartbeat (WS ping или JSON ping каждые 15 с); при разрыве → `NET_RECONNECTING` с backoff 250 мс → 500 мс → 1 с → 2 с → 5 с → 10 с (+jitter); при получении close 4403 (duplicate) — переподключиться позже (маловероятно для одной шайбы); 4401 (auth) — не долбить: подождать 10 с, показать ошибку на экране (токен неверный — поправить в CLI).
- При пробуждении из deep sleep: новый `boot_id`, новое WS-соединение (старое сервер закроет по таймауту; новый hello с тем же `device_id` вытеснит старое — close 4403 на сервере, ок).
- Тайм-аут `hello_ok`: если сервер недоступен — показывать «нет сервера»; повторять с backoff; при записи по кнопке кадры копятся в буфере (до 60 с), при переполнении — drop oldest + `DISCONTINUITY`.
- При засыпании: перед `esp_deep_sleep_start` закрыть WS корректно (close/отправить `audio.end` если поток был), дождаться отправки буфера (см. `03` §2). Если сеть недоступна и буфер не пуст — политика: ждать до `sleep_buffer_timeout_ms` (10 с, единое значение в `puck_pwr_cfg_t`), затем тост «Промпт не сохранён», лог и сон (буфер теряется — PSRAM обесточивается).
- Порядок отправки при свежем button-потоке, если WS ещё не готов:
  1. нажатие кнопки (`tap` в toggle / `down` в hold) → `puck_audio_stream_begin()` (seq=0, pre-roll в очередь);
  2. Wi-Fi/WS поднимается параллельно; после `hello_ok` отправить `button {action:"tap"|"down", press_id, hold_ms}` (событие уже произошло — отправляется сразу после hello_ok, до `audio.begin`; сервер создаёт промпт по `button`/`audio.begin activation:"button"`) → `audio.begin` → накопленные кадры из unsent ring (по порядку, первый с `FIRST`, pre-roll с `PRE_ROLL`) → далее свежие кадры. Если кнопку нажали повторно/отпустили до подключения — отправить второй `tap`/`up` после `audio.begin`, затем `audio.end {reason:"button_released"}`; кадры досылаются до конца, сервер финализирует.
- При обрыве WS во время активного потока: кадры продолжают писаться в unsent ring; новые попытки подключения. После реконнекта и `hello_ok`:
  - если поток ещё «тот же» (запись/команды продолжаются): отправить `audio.begin {stream_id: новый uuid?, resume_of_stream_id: старый stream_id, started_reason:"resume", ...}` — контракт: новый stream_id для нового WS-сеанса, `resume_of_stream_id` указывает старый; перед этим вызвать `puck_audio_stream_resume(base_seq, base_first_sample)` — `seq`/`first_sample` продолжаются со старого потока (не сбрасываются в 0); сервер приклеивает кадры к тому же промпту и ждёт resume до 90 с (см. `server/03` §4.5, `protocol/03` §3.6); первый кадр после разрыва — `FIRST|DISCONTINUITY`; затем досылка буфера и свежие кадры.
  - если поток уже завершён локально (кнопка отпущена до реконнекта): отправить `audio.begin` с `resume_of_stream_id` и `started_reason:"resume"`, досылать оставшиеся кадры, затем `audio.end` — сервер получит полный промпт даже после обрыва (в пределах буфера 60 с).

## 5. Провижининг Wi-Fi и сервера (MVP)

- Через USB-консоль (REPL в `idf.py monitor`/любой serial terminal на скорости из sdkconfig): команды `wifi set <ssid> <pass>`, `server set <host> <port> <token>`, `zone set mac|win`, `lang set ru|en`, `status`, `reboot`, `sleep`, `factory` (сброс настроек кроме device_id). Реализация — простая задача `cli_task`, читающая строки из stdin (USB Serial/JTAG или UART0 по консоли); пароль/токен не эхоить в лог (маскировать).
- Хранение в NVS: `wifi_ssid`, `wifi_pass`, `server_host`, `server_port`, `puck_token`, `zone`, `language`, `muted`, `device_id` (генерируется при первом запуске: `puck-` + 8 hex из MAC/random и сохраняется; можно задать `puck-01` вручную).
- После `wifi set` — перезапуск подключения (без перезагрузки, если возможно; проще — перезагрузка по команде/авто).
- Безопасность: токен в NVS (шифрование NVS не обязательно в MVP), не логировать; Wi-Fi пароль маскировать.
- Альтернативы позже: BLE provisioning (`wifi_provisioning` от Espressif через приложение) и/или экранная клавиатура на тачскрине; в MVP — CLI (просто и надёжно). Указать в README шаги.

## 6. Контракты модулей `puck_proto` и `puck_net` (C)

```c
/* puck_proto.h */
#define VI_PROTO_VERSION 1
#define VI_AUDIO_MAGIC 0x31414956u
#define VI_AUDIO_HDR_LEN 20
#define VI_SAMPLE_RATE 16000
#define VI_FRAME_MS 20
#define VI_SAMPLES_PER_FRAME 320

typedef struct {           // логическое описание заголовка; на проводе — побайтовая LE-сериализация
    uint32_t magic;        // 0x31414956 ('V','I','A','1' на проводе)
    uint16_t version;      // 1
    uint8_t  channels;     // 2
    uint8_t  flags;        // FIRST|DISCONTINUITY|PRE_ROLL|LAST
    uint32_t seq;
    uint64_t first_sample;
} vi_audio_hdr_t;          // 20 байт на проводе, little-endian

/* Сериализация/парсинг заголовка побайтово (memcpy по полям со сдвигом), без packed-структур и
   невыровненного доступа к u64 по смещению 12 — так же, как to_le_bytes/from_le_bytes в Rust-крейте. */
void vi_audio_hdr_write(uint8_t out[VI_AUDIO_HDR_LEN], const vi_audio_hdr_t *hdr);
bool vi_audio_hdr_read(vi_audio_hdr_t *out, const uint8_t in[VI_AUDIO_HDR_LEN]);

/* Собрать бинарный кадр: header + interleaved stereo i16 (320*2 сэмплов). Возвращает длину (1300). */
size_t vi_build_audio_frame(uint8_t *out, size_t out_cap, const vi_audio_hdr_t *hdr,
                            const int16_t *interleaved_lr, size_t samples_per_channel);

/* Построить JSON-сообщение в out (cJSON внутри) */
typedef enum {
    VI_MSG_HELLO, VI_MSG_ZONE_SET, VI_MSG_BUTTON, VI_MSG_MUTE_SET, VI_MSG_BATTERY,
    VI_MSG_AUDIO_BEGIN, VI_MSG_AUDIO_END, VI_MSG_PING
} vi_msg_kind_t;

/* Универсальная сборка сообщений — отдельные функции по типам: */
size_t vi_msg_hello(char *out, size_t cap, const char *device_id, const char *name,
                    const char *fw_version, const char *boot_id, const char *awake_reason,
                    const char *zone, const char *power_state,
                    int battery_percent, bool charging, int voltage_mv);
size_t vi_msg_audio_begin(char *out, size_t cap, const char *stream_id,
                          const char *activation, const char *started_reason,
                          uint8_t channels, uint32_t sample_rate, uint16_t frame_ms,
                          uint32_t pre_roll_ms, const char *resume_of_stream_id);
size_t vi_msg_audio_end(char *out, size_t cap, const char *stream_id, const char *reason);
size_t vi_msg_button(char *out, size_t cap, const char *action, uint32_t press_id, uint32_t hold_ms);
size_t vi_msg_zone_set(char *out, size_t cap, const char *zone);
size_t vi_msg_mute_set(char *out, size_t cap, bool muted);
size_t vi_msg_battery(char *out, size_t cap, int percent, bool charging, int voltage_mv);

/* Разбор входящего JSON: тип + payload (для простоты — callback/структура) */
typedef enum {
    VI_SRV_HELLO_OK, VI_SRV_CAPTURE_START, VI_SRV_CAPTURE_STOP, VI_SRV_ZONE_UPDATED,
    VI_SRV_STATE, VI_SRV_PREVIEW, VI_SRV_TEXT, VI_SRV_CONFIG, VI_SRV_ERROR, VI_SRV_PONG, VI_SRV_UNKNOWN
} vi_srv_msg_kind_t;

typedef struct {
    vi_srv_msg_kind_t kind;
    char stream_id[40];
    char activation[16];
    char state[16];            // idle|listening|recording|processing
    char prompt_id[40];
    char text[512];            // обрезано для экрана (полный текст не нужен)
    char zone[8];
    bool target_online;
    bool muted;
    char language[4];
    char error_code[32];
    int64_t  server_time_ms;   // epoch UTC, мс — не помещается в uint32
    uint32_t screen_timeout_s;
    bool commands_enabled;
} vi_srv_event_t;

/* Возвращает true, если JSON распознан (заполняет out). Неизвестные type → kind=UNKNOWN, true. */
bool vi_parse_server_msg(const char *json, size_t len, vi_srv_event_t *out);
```

```c
/* puck_net.h */
typedef enum { NET_IDLE, NET_CONNECTING, NET_READY, NET_RECONNECTING, NET_SLEEPING } puck_net_state_t;
typedef enum {
    NET_EV_BUTTON /* action:"tap"|"down"|"up" */, NET_EV_CANCEL /* долгое нажатие во время записи */,
    NET_EV_ZONE_SELECT, NET_EV_LANGUAGE_TOGGLE, NET_EV_PREFERENCES_SET,
    NET_EV_MUTE_TOGGLE, NET_EV_BATTERY, NET_EV_STREAM_BEGIN, NET_EV_STREAM_RESUME, NET_EV_STREAM_END,
    NET_EV_SERVER_MSG /* разобранное vi_srv_event_t */, NET_EV_WAKE, NET_EV_SLEEP_PREPARE
} puck_net_in_kind_t;

typedef struct {
    puck_net_in_kind_t kind;
    union {
        struct { char action[5]; uint32_t press_id; uint32_t hold_ms; } button;
        struct { char zone[8]; } zone;
        struct { char language[4]; } lang;
        struct { bool muted; } mute;
        struct { bool voice_commands; } prefs;
        struct { int percent; bool charging; int voltage_mv; } battery;
        struct { char stream_id[40]; char activation[16]; char started_reason[16];
                 uint32_t pre_roll_ms; char resume_of_stream_id[40]; } stream;
        vi_srv_event_t srv;
    } u;
} puck_net_in_t;

esp_err_t puck_net_init(const char *server_host, uint16_t port, const char *token,
                        const char *device_id, const char *fw_version, const char *zone);
esp_err_t puck_net_start(puck_wake_reason_t wake_reason);  // Wi-Fi connect + WS + hello
void      puck_net_stop(void);                             // корректно закрыть WS/Wi-Fi (перед сном)
puck_net_state_t puck_net_state(void);
esp_err_t puck_net_post(const puck_net_in_t *ev, TickType_t timeout); // потокобезопасно: в очередь net_task
esp_err_t puck_net_send_audio_frame(const uint8_t *frame, size_t len); // вызывает net_task/аудио-очередь
bool      puck_net_is_ready(void);
void      puck_net_set_callbacks(void (*on_srv_msg)(const vi_srv_event_t *ev),
                                 void (*on_state_change)(puck_net_state_t st));
```
- `puck_net_post` и `puck_net_send_audio_frame` вызываются из других задач (кнопка, UI, power, audio); внутри — очереди; реальная отправка в `net_task` (одна задача для порядка сообщений/кадров). Перед уходом в сон `puck_net_stop` должен вернуть информацию, пуст ли буфер (`puck_audio_has_unsent`) и при необходимости подождать его отправку (таймаут задаёт `puck_power`).
- Обработка `capture.start`: если `activation=="commands"` и можно стримить сейчас → `puck_audio_stream_begin()`, отправить `audio.begin` (stream_id сервера), слать кадры. Если идёт button-поток → сохранить pending до его окончания. Если политика батареи запрещает (`power_source=="battery"` и `voice_listen_on_battery=false`) → отправить `error audio_unavailable`, не начинать; при `muted` — `error muted`. Если `muted` или спит (WS нет — сообщение не придёт) — не начинать.
- `rust`-крейт `voiceinput-protocol` — эталон типов/полей; при изменениях протокола синхронизировать C-парсер и тесты (общий набор JSON-примеров/фикстур в `protocol/tests/` можно использовать в host-тестах C-кода).

## 7. Тесты сети/протокола

- Host-тесты C (компиляция `puck_proto.c`/`puck_net` логики на Mac gcc/clang или через Unity/Ceedling): сборка каждого JSON совпадает с ожидаемым (поля/значения), разбор всех серверных сообщений из фикстур `protocol/03`, неизвестные типы, отсутствующие поля, лимиты буфера (обрезание text), заголовок кадра (побайтовая LE-сериализация/парсинг: все поля, u64 по смещению 12 без невыровненного доступа), размеры.
- On-device тест с тестовым WS-сервером на Mac (Python/Rust): подключение с токеном, hello/hello_ok, capture.start → audio.begin → кадры валидны по заголовкам/размерам → capture.stop → audio.end; на батарее без `preferences.voice_commands` — `error audio_unavailable`; приём state/preview/text/zone.updated/config/error.
- Неверный токен → сервер закрывает 4401: шайба не долбит, показывает ошибку, повтор через 10 с.
- Обрыв Wi-Fi/сервера во время потока: кадры в буфере, реконнект, `audio.begin resume_of_stream_id`, досылка, порядок/непрерывность таймлайна (проверить на сервере по длительности/таймстемпам); `seq`/`first_sample` после resume продолжаются (нет сброса в 0) — проверить на эмуляторе сервера.
- Пробуждение после deep sleep: новый boot_id/WS/hello с `awake_reason`; сервер корректно регистрирует новый conn (старое соединение закрывается 4403 при hello).
- Проверка порядка отправки при быстрой кнопке до готовности Wi-Fi: hello → audio.begin → кадры из буфера (первый FIRST/PRE_ROLL) → свежие; сервер получает весь промпт.
- Проверка лимита буфера: отключение на >60 с → drop oldest + DISCONTINUITY, лог, отсутствие падения.
- Провижининг CLI: `wifi set/server set/zone set`, перезагрузка, сохранение в NVS, маскирование пароля/токена в логах.
