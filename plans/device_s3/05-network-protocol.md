# Шайба 05 — Wi-Fi, WebSocket-клиент, протокол, реконнект и провижининг

> **Редакция 2027-01-01 (Voice Lock + вторая шайба AMOLED-1.75C):** добавлен второй вариант шайбы (AMOLED 466×466 CO5300, CST9217, AXP2101, QMI8658C, 32 МБ Flash, **без TF-слота**) — другая ревизия платы, не только экран. Прошивка: один репозиторий, общие `board_api`/`app_core`/`ui_common` + две flavor-папки `flavors/lcd_1_85b/` и `flavors/amoled_1_75c/` (пины, драйверы, стратегии архива `TfCardArchiveStorage`/`NoTfArchiveStorage`), сборка `BOARD_FLAVOR`. Архив теперь **две стратегии**: по умолчанию весь архив хранит Mac (`mac_local`, как без шайбы; подключение шайбы не копирует архив); для LCD-1.85B с готовой TF-картой и включённым в настройках шайбы "Store archive on puck" — режим `puck_card` (push-back); поле capability `archive_storage{hardware,supported,enabled,...}` в hello/status + сообщения `archive.storage.status/set`; AMOLED всегда Mac, строка настроек недоступна/скрыта. Биометрия: per-device ключи (перенос Mac→шайба удалён), ключ в NVS `biometric.key`, замок сразу enforcing после привязки (advisory — только опциональная диагностика), per-device удаление/отключение (на шайбе голосом по телепромптеру), приоритет кнопки на USB. Полный дизайн, матрица состояний и **аудит конфликтов по файлам** — `Biometric log/04_puck_variants_and_archive_strategy.md`, консолидированный план — `Biometric log/02_plan.md`, README/решения — `Biometric log/README.md`. Пункты ниже с LCD-специфичными пинами/чипами/BSP и безусловным TF-архивом относятся к первой плате и подлежат flavor-параметризации в B1/P0.
>
> **Редакция 2027-01-01 (выбор приёмника с шайбы):** шайба получает список приёмников от сервера (`hello_ok.devices` и broadcast `devices.list`, поля `client_id,name,os,zone,online,selected`), отправляет выбор `select_target {mode:"explicit",target_client_id,source:"puck_touch"}` (вместо секторов зон; `zone.set` legacy), хранит `selected_client_id` в NVS; экранные действия/экраны — по `04-ui-touch-zones.md` (три экрана). Серверная часть — `server/04-routing-clients.md`, протокол — `protocol/03-ws-messages.md` (§1.3, §4.1, §4.5).


## 1. Wi-Fi STA

- ESP32-S3 поддерживает только 2.4 ГГц — сеть/точка доступа должны быть 2.4 ГГц (дома роутер обычно dual-band с общим SSID; проверить подключение).
- Инициализация: `nvs_flash`, `esp_netif`, `esp_event`, `esp_wifi` STA; credentials из NVS (`wifi_ssid`, `wifi_pass`). Подключение с таймаутом (например, 15 с), лог событий `WIFI_EVENT`/`IP_EVENT`; при отключении — переподключение с backoff (1 с → 2 с → 4 с → … → 30 с); после сна — новое подключение с нуля.
- Настройки питания Wi-Fi: при бодрствовании и активном потоке — `WIFI_PS_NONE` (низкая задержка) или `WIFI_PS_MIN_MODEM` (по умолчанию для экономии; проверить, что не растёт задержка/потери кадров; для аудио-потока допустим min modem с DTIM; при проблемах — NONE при записи). В light sleep — modem sleep; в deep sleep — Wi-Fi выключен.
- Сервер: адрес из NVS (`server_host` IP или hostname, `server_port=8720`). Если `server_host` — IP (рекомендуется для MVP; MacBook дома имеет статический DHCP-резерв/постоянный IP, проверить), mDNS не нужен. Если хочется hostname `.local` — подключить компонент `mdns` и резолвить `mdns_query_ptr`/`mdns_query_a` (или использовать IP; для простоты MVP — IP). При поездке MacBook меняет сеть — шайба дома остаётся в домашней сети; сервер дома обычно доступен по LAN-IP (если MacBook уехал, сервер недоступен — шайба показывает «нет сервера», можно использовать кнопку/WoM локально? без сервера диктовка не работает; экран показывает статус).
- RSSI/качество: читать `esp_wifi_sta_get_ap_info` для иконки; при слабом сигнале (< -80 dBm) — предупреждение в логе.

## 2. WebSocket-клиент

- Библиотека: **`esp_websocket_client`** (ESP-IDF). URI: `ws://<server_host>:<server_port>/ws/puck`. Заголовок аутентификации: `Authorization: Bearer <puck_token>` (esp_websocket_client поддерживает `headers` в конфиге; проверить синтаксис строки заголовков; токен не логировать).
- Конфиг клиента: `url`, `headers`, `keep_alive_enable=true` (TCP keepalive или WS ping), `ping_interval_ms=15000` (esp_websocket_client умеет ping/pong), `reconnect_timeout_ms` (но лучше управлять реконнектом самим в `net_task`: клиент создаётся/уничтожается на каждую попытку — проще контролировать backoff и сон), `buffer_size` достаточный для JSON: **≥8192 байт, рекомендуется 16384** (Voice Lock: `biometric.key` envelope ~3.3 КБ, `hello`/`hello_ok` с capability до нескольких КБ; старый 4096 недостаточен; лимит JSON ≤16 KiB), `task_stack`/`task_prio` (WS внутренняя задача; отправка бинарных данных из нашей `net_task` — проверить потокобезопасность `esp_websocket_client_send_bin`; обычно можно звать из другой задачи — вызвать с мьютексом/только из одной задачи, чтобы не смешивать кадры).
- Все отправки (JSON и бинарные кадры) выполняются **из одной задачи** `net_task` (или под мьютексом), чтобы порядок «audio.begin → кадры → audio.end» и целостность кадров не нарушались. Другие задачи (кнопка, UI, power) кладут события/сообщения в очередь `net_event_queue` (FreeRTOS queue), `net_task` их обрабатывает и шлёт в WS. Аудио-кадры поступают в очередь кадров из `puck_audio`.
- Входящие WS-сообщения обрабатываются в WS-event callback или пересылаются в `net_task` через очередь (лучше: callback только копирует текст/данные в очередь/буфер, обработка JSON — в `net_task`, чтобы не блокировать внутреннюю WS-задачу). JSON разбирать cJSON; неизвестные типы игнорировать; ошибки парсинга логировать (не падать).
- Лимиты: бинарный кадр 1300 байт (≤4096); JSON ≤16 KiB; входящие `preview`/`state` маленькие.

## 3. Сообщения (по `protocol/03`)

Отправка шайбой (JSON-конверт `{v:1,type,ts_ms?,payload}`; `ts_ms` можно брать из `esp_timer_get_time()/1000 + epoch_offset`, epoch_offset получить из `server_time_ms` в `hello_ok` минус локальное время; для шайбы `ts_ms` не критичен — сервер использует своё время):

| Сообщение | Когда | Payload |
|---|---|---|
| `hello` | после каждого WS-подключения (и после пробуждения/нового соединения) | `device_id`, `name`, `hardware:"lcd_1_85b"|"amoled_1_75c"` (старая строка `waveshare_esp32s3_lcd185b` — алиас LCD по финальному контракту B1), `fw_version`, `boot_id` (новый на пробуждение/загрузку, хранить в RAM), `awake_reason` (`cold_boot|button|touch|motion|charging|manual|wifi_reconnect`), `zone` (legacy/производная от выбранного приёмника), `selected_client_id` (опционально; сохранённый выбор из NVS — сервер сверит с БД), `power_state` (`awake|pre_armed`), `language` (в MVP всегда `en`, D21; поле из NVS — future hook), `power_source` (`usb|battery`), `preferences {voice_commands:bool}` (разрешено ли режим ожидания голосовых команд (opt-in) по политике питания), `battery {percent, charging, voltage_mv}`, `capabilities {stereo:true, mic_channels:2, screen:true, touch:true, imu_wake:true, ble:false/true}`, `activation_caps:["commands","button"]` |
| `select_target` | тап по сектору приёмника на главном экране (новый UI) | `{mode:"explicit", target_client_id:"<uuid>", source:"puck_touch"}` — выбрать конкретный приёмник из `devices.list`; до подтверждения оптимистичный pending, при ошибке (`unknown_client`/сеть) откат; при offline-клиенте сервер сохраняет выбор и предупреждает; NVS `selected_client_id` обновляется локально сразу (источник истины выбора — пользователь) |
| `zone.set` | legacy/совместимость (старые прошивки/CLI; новый UI не использует) | `{zone, source:"touch_sector"}` |
| `button` | нажатие кнопки: press-down будит экран и сразу стартует запись; короткое нажатие (< `button_ptt_threshold_ms` ≈ 600 мс) — toggle (запись продолжается до следующего нажатия), долгое удержание — push-to-talk (стоп на отпускании). На батарее фразы не парсятся; на USB запись кнопкой — при `button_talk_on_usb=true` (подтверждено 2027-01-01), иначе кнопка только будит экран; приоритет кнопки: кнопочный промпт отключает фразы, кнопка в фоновый промпте останавливает его | `{action:"down"|"up"|"tap", press_id, hold_ms?, gesture?:"toggle"|"push_to_talk"}` — `down` старт из idle (или стоп при активном toggle), `up` с `gesture:"push_to_talk"` стоп, `up` с `gesture:"toggle"` продолжает запись (latch); старое правило долгого нажатия ≥2000 мс удалено; см. `protocol/03` §1.6a |
| `mute.set` | тап mute | `{muted:bool}` |
| `set_language` | опционально позже (в MVP язык всегда `en`, бейдж не обязателен) | `{language:"en"}` |
| `preferences.set` | изменение настройки voice-listen/политики питания (в т.ч. при смене USB↔батарея) | `{voice_commands:bool}` |
| `cancel` | явная отмена (Esc на клиенте/команда отмены); долгое нажатие кнопки больше не отменяет | `{prompt_id:null}` |
| `battery` | раз в 60 с в активном состоянии / при изменении/зарядке | `{percent, charging, voltage_mv}` |
| `audio.begin` | старт нового потока (по кнопке после пробуждения или по `capture.start`) | `{stream_id, activation:"button"|"commands", started_reason:"button"|"server_request"|"resume", channels:2, sample_rate:16000, frame_ms:20, pre_roll_ms:<фактическая длина 0..2000; 0 после deep sleep>, resume_of_stream_id?}` |
| `audio.end` | стоп потока | `{stream_id, reason:"button_released"|"sleep"|"muted"|"cancelled"|"error"|"server_request"}` |
| бинарные кадры | пока поток активен | заголовок 20 байт + 1280 байт PCM stereo |
| `error` | отказ `capture.start`/`audio.begin`: `audio_unavailable` (`details.reason:"battery_policy"`) на батарее без voice-listen, `muted` при mute, прочие ошибки локальной валидации | `{code, message, details}` — сервер декодирует `PuckToServer::Error` и при `audio_unavailable`/`muted` сразу снимает pending `capture.start` и берёт локальный микрофон цели (без таймаута 800 мс) |
| `ping` (JSON, опционально) | если не используем WS control ping | `{nonce}` |

Приём шайбой:

| Сообщение | Действие |
|---|---|
| `hello_ok` | сохранить `zone` (серверная/производная), `selected_client_id` и `devices[]` (список приёмников: `client_id,name,os,zone,online,selected`), `target`, `language`, `muted` (применить локально — источник истины), `server_time_ms` (int64); `activation_config` — **информационные** значения сервера (константы: `commands_enabled`, `button_enabled`, `screen_timeout_s`, `voice_listen_requires_usb`), источник истины локальной политики — NVS шайбы; если локальный `selected_client_id` из NVS отличается от серверного/списка — отправить `select_target explicit` с локальным выбором (приоритет пользователя; при отсутствии выбора — legacy `zone.set` при расхождении зоны); обновить кольцо приёмников/модель UI; при `state=recording`/`listening` учесть |
| `devices.list` | broadcast при изменении состава/онлайна/имени/зоны/выбора приёмников | `selected_client_id` (для этой шайбы), `revision`, `devices[] {client_id,name,os,zone,online,selected}`; обновить кольцо приёмников в `MainScreen`; выбранный/pending подсветить; offline-стиль; при возврате выбранного клиента сервер может прислать `target` (автопиновка); не пересоздавать LVGL-объекты лишний раз (обновить/перестроить только при изменении состава) |
| `capture.start {stream_id, activation:"commands", channels:2, sample_rate, frame_ms, language, pre_roll_ms}` | на USB шайба в режиме ожидания голосовых команд (opt-in) и держит commands-поток ожидания команд (запись по "start prompt"): сервер шлёт `capture.start` при старте/USB; запись стартует по фразе "start prompt" и стоп по "end prompt" (сервер режет по timestamps); если устройство бодрствует и не mute и не идёт локальная запись: открыть поток `audio.begin` с этим `stream_id` (эхо) и слать кадры непрерывно; если в этот момент идёт button-поток/запись — запомнить pending capture.start и применить после окончания записи (или отправить `error conflict`? лучше применить после). Если шайба спит — сервер не шлёт (или сообщение придёт при подключении после пробуждения). Если политика питания запрещает непрерывный поток (`power_source=="battery"` и `voice_listen_on_battery=false`) — ответить `error audio_unavailable {details.reason:"battery_policy"}` и не начинать поток (сервер по `PuckToServer::Error` сразу снимает pending и берёт локальный микрофон цели); при `muted` — ответить `error muted` |
| `capture.stop {stream_id, reason}` | если поток активен: остановить захват, отправить `audio.end {stream_id, reason:"server_request"}`; если идёт запись — отложить до её окончания; на батарее/по политике — перейти в сон/AWAKE_DIM |
| `zone.updated {zone, target_client_id, target_online, pinned}` | обновить UI (legacy/совместимость; подтверждение выбора приёмника/зоны; показать офлайн-предупреждение при `target_online=false`) |
| `target {target, changed_reason}` | обновить цель/выбранный приёмник в UI (источник/цель; предупреждение офлайн; подтверждение optimistic-выбора; `manual_puck_receiver` — выбор с шайбы) |
| `language {language, allowed}` | обновить язык/подсказку (в MVP `en`) |
| `state {state, prompt_id?, ...}` | обновить UI-состояние; при `recording` локально запустить таймер записи (если запись идёт с шайбы/команды); при `idle`/`listening` остановить таймер |
| `recording.started {prompt_id, stream_id, ...}` | запомнить `prompt_id`, показать состояние записи/таймер; участвовать в FSM `PROCESSING→RECORDING` |
| `recording.finalized {prompt_id, status, truncated, text, error.code, delivery_status, ...}` | **финал промпта для шайбы**: при `status=ready` показать `text` 3–5 с (обрезка ~120 символов); при `failed`/`cancelled` — экран ошибки/тост «промпт не сохранён»; снять таймер; сбросить ожидание финала (таймаут 20 с → тост/ошибка) |
| `preview {prompt_id, text}` | показать в центре экрана (≤2–5 Гц; обрезка) |
| `text {prompt_id, text, final}` | **в MVP шайбе не отправляется** (сервер шлёт `text` только целевому клиенту); парсер может принять как опцию для совместимости/будущего |
| `config {screen_timeout_s?, brightness?, commands_enabled?}` | сервер в MVP не отправляет (константы в `hello_ok.activation_config` — информационные); если придёт — применить как опцию, источник истины локальный NVS |
| `error {code, message}` | лог; для `conflict` показать «занято»; для `target_offline` — предупреждение на экране; для `muted`/`audio_unavailable` — иконка/подсказка; при `unexpected_message` на resume — тост «промпт не сохранён», сброс unsent ring; продолжить работу |
| `pong` | обновить offset времени (опционально) |

## 4. Жизненный цикл соединения и реконнект

`net_task` (ядро 0, prio 8) — конечный автомат:
- `NET_IDLE` (Wi-Fi не подключён/спит) → при пробуждении: Wi-Fi connect → `NET_CONNECTING` → WS connect (TCP+upgrade с токеном) → отправить `hello` → ждать `hello_ok` (таймаут 3 с) → `NET_READY`.
- `NET_READY`: обрабатывать очередь событий и очереди аудио; heartbeat (WS ping или JSON ping каждые 15 с); при разрыве → `NET_RECONNECTING` с backoff 250 мс → 500 мс → 1 с → 2 с → 5 с → 10 с (+jitter); при получении close 4403 (duplicate) — переподключиться позже (маловероятно для одной шайбы); 4401 (auth) — не долбить: подождать 10 с, показать ошибку на экране (токен неверный — поправить в CLI).
- При пробуждении из deep sleep: новый `boot_id`, новое WS-соединение (старое сервер закроет по таймауту; новый hello с тем же `device_id` вытеснит старое — close 4403 на сервере, ок).
- Тайм-аут `hello_ok`: если сервер недоступен — показывать «нет сервера»; повторять с backoff; при записи по кнопке кадры копятся в буфере (до 60 с), при переполнении — drop oldest + `DISCONTINUITY`.
- При засыпании: перед `esp_deep_sleep_start` закрыть WS корректно (close/отправить `audio.end` если поток был), дождаться отправки буфера (см. `03` §2). Если сеть недоступна и буфер не пуст — политика: ждать до `sleep_buffer_timeout_ms` (10 с, поле `PowerConfig`), затем тост «Промпт не сохранён», лог и сон (буфер теряется — PSRAM обесточивается).
- Порядок отправки при свежем button-потоке, если WS ещё не готов:
  1. нажатие кнопки (`tap` в toggle / `down` в hold) → `AudioPipeline::streamBegin()` (seq=0, pre-roll в очередь);
  2. Wi-Fi/WS поднимается параллельно; после `hello_ok` отправить `button {action:"tap"|"down", press_id, hold_ms}` (событие уже произошло — отправляется сразу после hello_ok, до `audio.begin`; сервер создаёт промпт по `button`/`audio.begin activation:"button"`) → `audio.begin` → накопленные кадры из unsent ring (по порядку, первый с `FIRST`, pre-roll с `PRE_ROLL`) → далее свежие кадры. Если кнопку нажали повторно/отпустили до подключения — отправить второй `tap`/`up` после `audio.begin`, затем `audio.end {reason:"button_released"}`; кадры досылаются до конца, сервер финализирует.
- При обрыве WS во время активного потока: кадры продолжают писаться в unsent ring (метаданные seq/flags отдельно от payload, заголовок сериализуется при выборке); новые попытки подключения. `StreamContext::announced` показывает, знает ли сервер этот `stream_id` (был ли фактически отправлен `audio.begin`):
  - **поток анонсирован (`announced=true`)** — после реконнекта и `hello_ok` отправить `audio.begin {stream_id: новый uuid, resume_of_stream_id: старый stream_id, started_reason:"resume", ...}`; перед этим вызвать `AudioPipeline::streamResume(base_seq, base_first_sample)` — `seq`/`first_sample` продолжаются со старого потока (не сбрасываются в 0); сервер приклеивает кадры к тому же промпту и ждёт resume до 90 с (см. `server/03`, `protocol/03` §3.6); первый выданный кадр получает `FIRST|DISCONTINUITY` (заголовок сериализуется при выборке); затем досылка буфера и свежие кадры.
  - **поток не анонсирован (`announced=false`)** — кадры копились до первого `hello_ok`/`audio.begin`; после подключения отправить **свежий** `audio.begin` без `resume_of_stream_id` (`started_reason:"button"`/`"server_request"`), первый кадр `FIRST|PRE_ROLL` (или `FIRST`, если pre-roll пуст после deep sleep), затем досылка всего буфера и свежие кадры. Сервер не должен получить `resume_of_stream_id` для неизвестного ему потока.
  - если поток уже завершён локально (кнопка отпущена до реконнекта): для анонсированного — `audio.begin` с `resume_of_stream_id`, досылка оставшихся кадров, затем `audio.end` (сервер получит полный промпт в пределах буфера 60 с); для неанонсированного — свежий `audio.begin`, досылка, `audio.end`.
  - **отказ resume:** сервер отвечает `error {code:"unexpected_message", message:"resume_of_stream_id not found"|"stream is not suspended/resumable"}` (grace 90 с истёк / сервер перезапущен и поток удалён). `NetClient` логирует код, показывает тост «Промпт не сохранён» на экране, сбрасывает unsent ring и завершает локальный поток; повторный resume не долбить.

## 5. Провижининг Wi-Fi и сервера (MVP)

- Через USB-консоль (REPL в `idf.py monitor`/любой serial terminal на скорости из sdkconfig): команды `wifi set <ssid> <pass>`, `server set <host> <port> <token>`, `receiver list` (показать известные/онлайн приёмники из сохранённого снимка/после подключения), `receiver select <client_id|index>` (локально `selected_client_id` + `select_target explicit`), `zone set mac|win` (legacy), `lang set en`, `status`, `reboot`, `sleep`, `factory` (сброс настроек кроме device_id/калибровок). Реализация — задача `cli_task`, читающая строки из stdin (USB Serial/JTAG или UART0 по консоли); **эхо ввода для аргумента-токена отключено** (скрытый ввод без отображения), пароль/токен маскируются в логах, строку команды с токеном не логировать и не печатать в истории терминала.
- Хранение в NVS: `wifi_ssid`, `wifi_pass`, `server_host`, `server_port`, `puck_token`, `selected_client_id` (выбор приёмника; при отсутствии — legacy `zone`), `zone`, `language`, `muted`, `device_id` (генерируется при первом запуске: `puck-` + 8 hex из MAC/random и сохраняется; можно задать `puck-01` вручную), `archive_storage_enabled`, `biometric.key` (см. Voice Lock).
- После `wifi set` — перезапуск подключения (без перезагрузки, если возможно; проще — перезагрузка по команде/авто).
- Безопасность: токен в NVS (шифрование NVS не обязательно в MVP), не логировать; Wi-Fi пароль маскировать.
- Альтернативы позже: BLE provisioning (`wifi_provisioning` от Espressif через приложение) и/или экранная клавиатура на тачскрине; в MVP — CLI (просто и надёжно). Указать в README шаги.

## 6. Контракты модулей `puck_proto` и `puck_net` (C++17, классы и роли GoF)

Компоненты `components/puck_proto/` и `components/puck_net/` (C++17): `AudioFrameCodec` (**Builder/Adapter**: побайтовая LE-сериализация заголовка и кадра при выборке), `MessageCodec` (**Adapter** к cJSON: сборка исходящих/разбор входящих в типизированные события), `NetClient` (**State**: NET_IDLE → CONNECTING → READY → RECONNECTING → SLEEPING), `INetTransport` (**Adapter** к `esp_websocket_client`), `INetObserver` (**Observer** для `AppController`/UI), `AudioQueue`/`UnsentSource` (**Adapter** к `AudioPipeline::readUnsent`). Никаких глобальных C-функций; тонкий C-интерфейс допустим только на границе ESP-IDF/cJSON.

```cpp
// puck_proto: AudioFrameCodec + MessageCodec
struct AudioFrameHeader { // логическое описание; на проводе — побайтовая LE-сериализация
    uint32_t magic = 0x31414956u; // 'V','I','A','1' на проводе
    uint16_t version = 1;
    uint8_t  channels = 2;
    uint8_t  flags = 0;           // FIRST|DISCONTINUITY|PRE_ROLL|LAST
    uint32_t seq = 0;
    uint64_t first_sample = 0;    // u64 по смещению 12, без невыровненного доступа
};

class AudioFrameCodec { // Builder/Adapter
public:
    static constexpr size_t kHeaderLen = 20;
    static constexpr size_t kFrameBytes = 1300; // 20 + 320*2*2
    static void writeHeader(uint8_t out[kHeaderLen], const AudioFrameHeader& h);
    static bool readHeader(const uint8_t in[kHeaderLen], AudioFrameHeader& out);
    static size_t buildFrame(uint8_t* out, size_t cap, const AudioFrameHeader& h,
                             const int16_t* interleaved_lr, size_t samples_per_channel); // 1300
};

enum class ClientMessageKind { Hello, ZoneSet, Button, MuteSet, Battery, PreferencesSet,
                               AudioBegin, AudioEnd, SetLanguage, Cancel, Error, Ping };
enum class ServerMessageKind { HelloOk, Target, State, RecordingStarted, RecordingFinalized,
                               Preview, CaptureStart, CaptureStop, ZoneUpdated, Language,
                               Config, Error, Pong, Text /* не шлётся шайбе в MVP */, Unknown };

struct ServerEvent { // единый типизированный результат разбора (без char-буферов)
    ServerMessageKind kind = ServerMessageKind::Unknown;
    std::string stream_id;
    std::string activation;
    std::string state;         // idle|listening|recording|processing
    std::string prompt_id;
    std::string text;          // обрезка до ~512 символов для экрана (полный текст не нужен)
    std::string zone;
    std::string language;
    std::string error_code;
    std::string error_message;
    std::string status;        // recording.finalized: ready|failed|cancelled
    std::string delivery_status;
    bool target_online = false;
    bool muted = false;
    bool truncated = false;
    int64_t server_time_ms = 0; // epoch UTC, мс — не помещается в uint32
    uint32_t screen_timeout_s = 0;
    bool commands_enabled = false;
};

class MessageCodec { // Adapter к cJSON; RAII-обёртка cJSON_Delete
public:
    std::string buildHello(const PuckIdentity& id, const PuckHelloState& st) const;
    std::string buildZoneSet(const std::string& zone) const;
    std::string buildButton(const std::string& action, uint32_t press_id, uint32_t hold_ms) const;
    std::string buildMuteSet(bool muted) const;
    std::string buildBattery(const BatteryState& b) const;
    std::string buildAudioBegin(const AudioBeginData& d) const; // pre_roll_ms фактический (0 после deep sleep)
    std::string buildAudioEnd(const std::string& stream_id, const std::string& reason) const;
    std::string buildError(const std::string& code, const std::string& message,
                           const std::string& reason) const; // audio_unavailable/muted
    bool parseServerMessage(const std::string& json, ServerEvent& out) const; // Unknown → true
};

// puck_net: NetClient (State) + Adapter транспорта
enum class NetState { Idle, Connecting, Ready, Reconnecting, Sleeping };
enum class NetEventKind { Button, Cancel, ZoneSelect, LanguageToggle, PreferencesSet,
                          MuteToggle, Battery, StreamBegin, StreamResume, StreamEnd,
                          ServerMsg, Wake, SleepPrepare };

struct NetEvent { NetEventKind kind; /* типизированные поля или ServerEvent */ };

class INetTransport { // Adapter к esp_websocket_client
public:
    virtual ~INetTransport() = default;
    virtual esp_err_t connect(const std::string& url, const std::string& bearer) = 0;
    virtual esp_err_t sendText(const std::string& json) = 0;
    virtual esp_err_t sendBinary(const uint8_t* data, size_t len) = 0;
    virtual void close() = 0;
};

class INetObserver { // Observer для AppController/UI
public:
    virtual ~INetObserver() = default;
    virtual void onNetState(NetState st) = 0;
    virtual void onServerEvent(const ServerEvent& ev) = 0;
};

class NetClient { // State
public:
    NetClient(const NetConfig& cfg, INetTransport& transport, AudioPipeline& audio,
              MessageCodec& codec, INetObserver& observer);
    esp_err_t start(WakeReason wake_reason); // Wi-Fi connect + WS + hello
    void stop();                             // корректно закрыть WS/Wi-Fi (перед сном)
    NetState state() const;
    void post(const NetEvent& ev);           // потокобезопасно: очередь net_task
    esp_err_t sendAudioFrame(const AudioFrameMeta& meta, const int16_t* pcm); // через audio-очередь/net_task
    bool isReady() const;
};
```

- Все отправки (JSON и бинарные кадры) идут из одной задачи `net_task` (prio 8): порядок `hello → audio.begin → кадры → audio.end` не нарушается; другие задачи только кладут `NetEvent` в очередь. Входящие WS-сообщения callback только копирует в очередь; разбор `MessageCodec::parseServerMessage` — в `net_task`.
- Обработка `capture.start`: если `activation=="commands"` и можно стримить сейчас → `AudioPipeline::streamBegin()`, отправить `audio.begin` (stream_id сервера), после фактической отправки `AudioPipeline::markAnnounced()`, слать кадры. Если идёт button-поток → сохранить pending до его окончания. Если политика батареи запрещает (`power_source=="battery"` и `voice_listen_on_battery=false`) → отправить `error audio_unavailable {details.reason:"battery_policy"}`, не начинать; при `muted` — `error muted`. При `muted` или спит (WS нет) — не начинать.
- При `error unexpected_message` после отправки resume (отказ сервера) — `NetClient::handleResumeRejected()`: лог, событие UI «промпт не сохранён», `AudioPipeline::discardUnsent()`, завершение локального потока.
- `rust`-крейт `voiceinput-protocol` — эталон типов/полей; при изменениях протокола синхронизировать C++-кодек и тесты с общим набором golden-фикстур `protocol/fixtures/v1/*.json` (генерируются крейтом `examples/gen_fixtures.rs`, проверяются `tests/fixtures.rs`; можно использовать в host-тестах C++-кода).

## 7. Тесты сети/протокола

- Host-тесты C++ на Mac (clang++/g++, GoogleTest/Unity): сборка каждого JSON совпадает с ожидаемым (поля/значения), разбор всех серверных сообщений из golden-фикстур `protocol/fixtures/v1/*.json` (`hello_ok`, `target`, `state`, `recording.started`, `recording.finalized`, `preview`, `capture.start`, `capture.stop`, `zone.updated`, `language`, `config`, `error`, `pong`; `text` — опция), неизвестные типы, отсутствующие поля, лимиты буфера (обрезание text), заголовок кадра (побайтовая LE-сериализация/парсинг: все поля, u64 по смещению 12 без невыровненного доступа), размеры; сериализация заголовка при выборке из unsent ring (первый кадр после разрыва `FIRST|DISCONTINUITY`).
- On-device тест с тестовым WS-сервером на Mac (Python/Rust): подключение с токеном, hello/hello_ok, capture.start → audio.begin → кадры валидны по заголовкам/размерам → capture.stop → audio.end; на батарее без `preferences.voice_commands` — `error audio_unavailable`; приём state/target/language/preview/recording.started/recording.finalized/zone.updated/error; финал UI по `recording.finalized` (не ждёт `text`).
- Неверный токен → сервер закрывает 4401: шайба не долбит, показывает ошибку, повтор через 10 с.
- Обрыв Wi-Fi/сервера во время потока: кадры в буфере, реконнект, `audio.begin resume_of_stream_id`, досылка, порядок/непрерывность таймлайна (проверить на сервере по длительности/таймстемпам); `seq`/`first_sample` после resume продолжаются (нет сброса в 0) — проверить на эмуляторе сервера.
- Пробуждение после deep sleep: новый boot_id/WS/hello с `awake_reason`; сервер корректно регистрирует новый conn (старое соединение закрывается 4403 при hello).
- Проверка порядка отправки при быстрой кнопке до готовности Wi-Fi: hello → audio.begin → кадры из буфера (первый FIRST/PRE_ROLL) → свежие; сервер получает весь промпт.
- Проверка лимита буфера: отключение на >60 с → drop oldest + DISCONTINUITY, лог, отсутствие падения.
- Провижининг CLI: `wifi set/server set/receiver list|select/zone set (legacy)`, перезагрузка, сохранение в NVS, маскирование пароля/токена в логах; `devices.list`/`select_target explicit` покрыты host-тестами.
