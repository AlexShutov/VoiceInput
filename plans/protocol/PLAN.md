# Протокол VoiceInput — обзор

> **Редакция 2027-01-01 (Voice Lock + AMOLED-1.75C):** контракты Voice Lock/dual archive (capability `archive_storage`, сообщения `archive.storage.*`/`archive.pending/ack/cleared`, `biometric.*`, `enroll.*`, `biometric.test.*`, gesture кнопки; удаление `biometric.transfer.*`) добавляются в **B1** как optional поля/сообщения с golden-фикстурами; до B1 действуют инварианты v1 ниже. Дизайн — `Biometric log/02_plan.md` §8, `04_puck_variants_and_archive_strategy.md`; аудит — `05_audit_2027-01-01.md`.

Этот каталог — **единый контракт** между сервером (`server/`), macOS-клиентом (`mac-client/`), Windows-клиентом (`windows-client/`), прошивкой шайбы (`device_s3/`) и будущим агентом Hermes. Сервер — единственный владелец состояния (источники, цели, сессии, архив); клиенты и шайба — «тонкие» участники.

Документ описывает принципы. Конкретные контракты — в файлах:

- `01-transport-auth.md` — транспорт, порты, аутентификация, discovery, таймауты, время.
- `02-audio-frames.md` — бинарный формат аудио-кадров и таймлайн.
- `03-ws-messages.md` — все JSON-сообщения WebSocket (`/ws/client`, `/ws/puck`).
- `04-http-api.md` — HTTP API для статуса, архива промптов, Hermes и загрузки исходного аудио.
- `05-errors-conventions.md` — коды ошибок, идентификаторы, таймстампы, идемпотентность, лимиты.

## 1. Роли и соединения

| Роль | Транспорт | Аутентификация | Кто инициирует соединение |
|---|---|---|---|
| Сервер (`voice-input-server`) | слушает `0.0.0.0:8720` | — | — |
| macOS-клиент | WS `/ws/client`, HTTP | `Authorization: Bearer <client_token>` | клиент → сервер |
| Windows-клиент | WS `/ws/client`, HTTP | `Authorization: Bearer <client_token>` | клиент → сервер |
| Шайба (ESP32-S3) | WS `/ws/puck`, HTTP (архив не загружает) | `Authorization: Bearer <puck_token>` | шайба → сервер |
| Hermes (будущий агент) | HTTP | `Authorization: Bearer <hermes_token>` | Hermes → сервер |

Все соединения исходящие от клиентов/шайбы к серверу (не нужно открывать порты на ноутбуках/шайбе и обходить Windows Firewall на клиенте). На сервере один порт **8720** (TCP) для WS и HTTP; порт настраивается в `config.toml`.

## 2. Инварианты протокола (обязательны для всех компонентов)

1. **Один источник диктовки на цель**: сервер решает, какой источник активен; клиент/шайба не начинают аудио-поток без разрешения сервера, кроме локального PTT-триггера (кнопка шайбы, хоткей клиента): он сразу шлёт `button`/`audio.begin` и буферизует первые кадры до ответа сервера; сервер обязан принять поток и связать его с целью триггера (инвариант 5). Commands-поток (`activation:"commands"`) открывается источником **только** по `capture.start` сервера.
2. **Аудио — только сырой PCM16 little-endian 16 кГц** в потоке диктовки. Никаких Opus/MP3/ADPCM в v1. Моно для клиентских микрофонов; стерео (L=MIC1, R=MIC2) для шайбы. Сервер сам делает моно-даунмикс/лучеформирование для TinyASR.
3. **Архив — только lossless** (FLAC или WAV), загружается отдельно от потока распознавания; поток 16 кГц не является «архивом хорошего качества», если клиент может приложить исходное качество (48 кГц и оригинальные каналы).
4. **Сервер — источник истины**: выбор цели, pin/auto, зоны шайбы, состояние (`idle|listening|recording|processing`), язык, тексты. Клиенты отображают состояние из сервера и не пытаются его угадывать.
5. **Цель фиксируется на старте записи** (кнопка/хоткей/команда "start prompt"); последующая активность клавиатуры не меняет получателя текущего промпта. Для записи, начатой локальным триггером, цель задаёт триггер (**one-shot**): кнопка шайбы → клиент зоны шайбы, хоткей клиента → этот клиент; режим pin/auto при этом не меняется.
6. **Идемпотентность**: все сущности с ID (client_id, device_id, prompt_id, stream_id); повторное сообщение с тем же ID не создаёт дубликат; загрузка архива идемпотентна по `prompt_id` + `sha256`.
7. **Версия протокола**: поле `"v": 1` в каждом JSON-сообщении (кроме бинарных кадров, где версия в заголовке). Несовпадение мажорной версии → `error` с кодом `protocol_version_unsupported` и закрытие соединения с кодом **4402**.
8. **Время**: сервер выдаёт `ts_ms` (Unix epoch UTC, миллисекунды) в сообщениях и в `hello_ok`; источник аудио использует монотонный `first_sample` (номер сэмпла на канал от начала потока). Сопоставление: `sample_time_s = first_sample / 16000.0`; при старте потока сервер запоминает `stream_t0_epoch_ms` и далее все таймстампы слов переводятся в абсолютные.
9. **Единый набор кодов ошибок** — `05-errors-conventions.md`; ошибка всегда имеет машиночитаемый `code` и человекочитаемый `message`.
10. **Секреты не логируются**: токены только в заголовке/конфиге, в логах — redacted.
11. **Вход аудио без потерь**: на входе сервера валидные кадры всегда попадают в записывающую/архивную ветку потока; отбрасывать аудио (drop-oldest + `DISCONTINUITY`) разрешено только в очереди потребителя ASR.
12. **`truncated` — флаг, а не статус**: статус промпта — `recording|processing|ready|failed|cancelled`; усечение (`source_lost`, лимит длины) отражается полем `truncated=true` и `error_code`.

## 3. Именование сущностей

| Сущность | Формат | Где хранится |
|---|---|---|
| `client_id` | UUID v4/v7 строка, генерируется клиентом при первом запуске | конфиг клиента (app data), сервер помнит в БД |
| `device_id` (шайба) | `puck-<8 hex>` или фиксированный из NVS | NVS шайбы; сервер в БД |
| `stream_id` | UUID v4 строка на один сеанс захвата/подключения аудио | генерирует источник при `audio.begin` |
| `prompt_id` | UUID v7 строка (сортируемая по времени), генерирует сервер при старте записи/промпта | сервер (БД, имя папки аудио) |
| `zone` | строка `mac` или `win` (в будущем добавится `room`) | конфиг клиента / NVS шайбы / сервер |
| `language` | BCP-47-подобный код TinyASR: `en` (в пакете `en-ru-uk` есть ещё `uk`) | сервер (текущий), настройки клиента/шайбы |
| `seq` (БД) | монотонный `INTEGER PRIMARY KEY AUTOINCREMENT` в таблице `prompts` | SQLite сервера; курсор Hermes |
| `updated_seq` (БД) | монотонный счётчик изменений промпта (после создания) | SQLite сервера; курсор обновлений Hermes |

## 4. Стек и структура общего крейта

Создать Rust-крейт в `protocol/rust/voiceinput-protocol` (имя пакета `voiceinput-protocol`), используемый сервером и обоими клиентами; прошивка реализует ту же спеку на **C++17** вручную (без Rust на ESP32; C-интерфейс только на границе ESP-IDF/BSP/LVGL). Крейт содержит только типы/сериализацию/валидацию, без сетевой логики и без зависимостей на TinyASR/Tauri:

```rust
// voiceinput-protocol/src/lib.rs (контракт верхнего уровня)
pub const PROTOCOL_VERSION: u16 = 1;
pub const AUDIO_MAGIC: u32 = 0x3141_4956; // bytes on wire: 'V' 'I' 'A' '1'
pub const SAMPLE_RATE_HZ: u32 = 16_000;
pub const FRAME_MS: u16 = 20;
pub const SAMPLES_PER_FRAME: usize = 320;
pub const AUDIO_HEADER_LEN: usize = 20;

pub mod audio;   // AudioFrameHeader, AudioFrame, encode/decode, PCM s16le <-> f32
pub mod msg;     // ClientToServer, ServerToClient, PuckToServer, ServerToPuck (serde tagged)
pub mod http;    // DTO для HTTP API (PromptDto, PromptPage, ErrorBody, ...)
pub mod ids;     // NewId (UUID v7), validation
pub mod error;   // ProtocolError, ErrorCode (string enum)

pub trait Validate { fn validate(&self) -> Result<(), ProtocolError>; }
```

Сериализация JSON — `serde_json`, стиль полей — `snake_case`, неизвестные поля игнорируются (forward compatibility), отсутствие обязательных — ошибка `bad_message`. Для бинарных заголовков — явные `to_le_bytes`/`from_le_bytes`, без `repr(C)`-зависимостей (то же правило действует и для C++-реализации прошивки: поля заголовка сериализуются побайтово в `AudioFrameCodec`).

## 5. Версионирование и совместимость

- Мажорная версия в `"v"` (`1`). Сервер принимает только `v == 1` в MVP; при другом значении шлёт `error` (`protocol_version_unsupported`) и закрывает WS с кодом **4402**.
- Новые необязательные поля можно добавлять без смены версии; старые участники их игнорируют. Удаление/смена смысла поля — только с новой версией.
- Новые типы сообщений: получатель обязан игнорировать неизвестный `type` (кроме случая, когда это ответ на его запрос — тогда таймаут/ошибка).
- Расширения (ambient-хаб, TLS, BLE) резервируют поля/типы, но в MVP не реализуются; см. `protocol/03-ws-messages.md` §8.

## 6. Что НЕ входит в протокол MVP

- Передача файлов/аудио по BLE (BLE — только управление/пробуждение, см. `device_s3/06-ble-control-wake.md`).
- TLS/wss (домашняя доверенная LAN; предусмотреть флаг `tls` в конфиге на будущее).
- Непрерывная запись ambient-узлов и ленивая пакетная обработка (будущий Pi 5 хаб) — резервируем `zone=room`, `activation=ambient`, `prompt.kind=ambient` и API архива.
- Синхронизация нескольких серверов/шардинг БД — не нужна в MVP (в будущем MacBook ↔ Pi 5 sync через тот же HTTP API архива).

## Решения владельца 2027-01-02 и новые контракты B1

- **Совместимость enum (HUB-10)**: в серверных enum `TargetReason`, `StopReason`, `Activation`, `SourceKind`, `DeliveryStatus` добавлен `#[serde(other)] Unknown`; новый reason/значение не ломает декодирование у старых клиентов. `ErrorCode` получил `#[serde(other)] Unknown`, а также `UnknownClient` (HTTP 404), `EnrollFailed` (409), `PuckOffline` (409). Новые причины `TargetReason::ManualExplicit`, `TargetReason::ManualPuckReceiver`.
- **Выбор получателя (HUB-13/14/20, Q-04..06)**: `PuckToServer::SelectTarget` (`mode`, `target_client_id`, опц. `source`) разрешён с шайбы только как `explicit` (self/auto → `bad_message`, неизвестный id → `unknown_client`), `server_caps.receiver_select:true`; pending-подтверждение на шайбе 3 с с откатом. `DeviceEntry {client_id,name,os,zone?,online,last_seen_ms?}` и `DevicesListPayload {devices,selected_client_id?,revision,session_id?}` в крейте; `hello_ok` шайбы несёт `devices`, `selected_client_id`, `revision` (scope = `session_id`), поле `selected` у записи убрано. Порядок получателей стабильный по первой регистрации/`client_id`; online/offline не двигает сектора. `GET /api/v1/devices` возвращает те же `DeviceEntry` без `selected`.
- **Кнопка (PUCK-01/Q-02)**: на USB кнопка работает и приоритетна над фразами, события `button` шлются внутри открытого commands-потока без второго `audio.begin`; проводной формат `down` / `up` с полем `gesture` (`toggle`/`push_to_talk`); PTT: `down → up` без gesture; toggle: `down → up{gesture:"toggle"}` (no-op) → `down`; старые `tap/tap` удалены. `ButtonPayload.gesture` добавлен в крейт и фикстуры.
- **Hello шайбы (PUCK-06/27, VL-5, Q-10)**: `hardware` — `HardwareKind` (`lcd_1_85b`/`amoled_1_75c`/`computer`/`unknown`, legacy-строки через alias), `has_slot` в capabilities; `battery` optional; `power_source` также в `battery` (пересчёт маршрутизации и `reconcile_capture`); `muted` + `muted_changed_at_ms` + `muted_revision`; `selected_client_id`; `lock_enabled`/`lock_revision`, `archive_enabled`/`archive_revision`, `archive_storage` — при конфликте побеждает старшая revision; хаб владеет состоянием на `(source_kind, device_id)`, шайба кэширует.
- **Preview/сегменты (ENG-29/30)**: `preview` получил `revision` (монотонно на промпт), `stable_chars`, `stable_words`; новый `prompt.segment {prompt_id, revision}` — Enter посреди диктовки режет запись по сэмплу.
- **Аудио (VL-54)**: `audio.begin.input_device {id, name?, transport?}` и опц. `session_id` для enrollment-потока (`activation:"enrollment"`).
- **Voice Lock/enrollment (VL-2..7, Q-08..15)**: добавлены сообщения `enroll.begin{session_id,source?,device_id?,replace,stream_id?,mode?}` (гибридный поток: при открытом потоке временно отвести его, иначе открыть обычный), `enroll.text{session_id,text,words,revision?}`, `enroll.progress{session_id,read_words,current_word,speech_ms,marked_words,can_finish}`, `enroll.finish`, `enroll.cancel`, `enroll.done{session_id,status,reason?,voiceprint?,error?}`, `enroll.approve_required`, `enroll.approve{session_id,approved}` (включая `approved:false`), `enroll.approved`; `biometric.key{present,voiceprint?,device_id?}`, `biometric.read`, `biometric.key.delete{voiceprint_id}`, `biometric.key.deleted{voiceprint_id,ok,error?}`, `biometric.disabled`, `biometric.disabled.set`, `biometric.lock{state,reason?,voiceprint_id?,checksum?,mode?}`, `biometric.state{state,score?,prompt_id?}`, `biometric.result{prompt_id,status,coverage?,foreign_ms?,mean_score?}`; `biometric.test.begin/ready/result`. `VoiceprintEnvelope{schema,purpose?,payload,checksum_sha256}`. Роли чтения биометрии: `client`/`hermes` — чтение статуса/шаблонов без секретов, запись/удаление — `client` токен своего источника или явный approve; `puck` — только свои сообщения ключа/теста.
- **Архив карты (Q-15..Q-20, VL-73..75)**: `archive.storage.status{device_id?,archive_storage{supported,enabled,has_slot?,reason?,free_bytes?,total_bytes?,card_id?,epoch?,mode?}}`, `archive.storage.set{enabled,revision?}`, `archive.storage.changed{mode,device_id?,archive_storage?}`, `archive.pending{delivery_id,prompt_id?,sha256,size,path?}`, `archive.ack{delivery_id,sha256,size,ok?}` (ack = запись+fsync+rename+read-back hash), `archive.cleared{epoch,cleared_at_ms,device_id?}`.
- **HTTP**: `DELETE /api/v1/clients/{id}`, `GET /api/v1/devices`; таблица endpoints B4 (biometric/archive storage/clear) перенесена в protocol/04; `text.ack.method` допускает `preview_submitted` (WIN-03).
- **Язык**: крейт валидирует только формат языкового тега; допустимость значения проверяет хаб по `allowed_languages` (HUB-55). Дефолт хаба — `en`.
- **Фикстуры**: на каждый вариант каждого из 4 направлений есть golden-fixture (`protocol/fixtures/v1/`), тест падает при отсутствии фикстуры для варианта; один UTF-8 пример (`server_to_client_text_utf8.json`), остальные на `en`.
- **mock-puck CLI (B4, Q-19)**: запускаемая утилита-эмулятор шайбы для G-Mac и тестов хаба; подключается к хабу как `/ws/puck` с виртуальной TF-картой; команды/состояния карты: вставлена/вынута/полна/недоступна, `archive.storage.status`, приём `archive.pending`, скачивание по HTTP Range, запись temp→fsync→rename→read-back hash, `archive.ack{delivery_id,sha256,size}`, локальный `archive.cleared{epoch}`/clear по epoch и списку доставок, импорт/экспорт ledger. Контракт CLI описан в `plans/biometric/02_plan.md` (приложение 2027-01-02).
