# ОТЧЁТ ГЛМ5.4 — ревью плана всей системы VoiceInput (шайба, протокол, сервер, macOS, Windows)

Дата: 2027-01-01. База проверки: `main` = `5c1ccaf` («merge: ревью ГЛМ пула и план всей системы»), рабочее дерево чистое.

> Примечание (2027-01-01, после правок группы «А»): этот отчёт — исторический снимок ревью до правок. После внесения правок актуальные счётчики: protocol **26 passed** (17 unit + 6 proptest + 3 golden-фикстуры), server **93 passed** (70 unit + 2 http_limits + 17 mock_flows + 3 real_mlx + 1 supervisor, 1 ignored bench); mac-client **101 passed** (фокус-контроль и защита от рекурсии); язык шайбы — C++17/ООП/GoF; PINMAP — `device_s3/firmware/docs/PINMAP.md`. См. `plans/GLM5_FULL_SYSTEM_PLAN.md` и `HANDOFF.md`.
Входной документ: `plans/GLM5_FULL_SYSTEM_PLAN.md` (+ все планы, на которые он ссылается). Mac Studio не запускался; токены не читались и не печатались (реальный `config.toml` не открывался, только `config.example.toml`).

## 0. Что и как проверено

| Что | Как проверено | Результат |
|---|---|---|
| Тесты протокола | `cargo test --workspace` в `protocol/rust/voiceinput-protocol` | **21 passed** (15 unit + 6 proptest) |
| Тесты сервера | `cargo test` в `server` (порты `:0`, временные DATA; `real_mlx`/`supervisor` — против живого MLX 8731) | **77 passed, 1 ignored** = 61 unit + 2 http_limits + 10 mock_flows + 3 real_mlx + 1 supervisor |
| Тесты mac-клиента | `cargo test --lib` в `mac-client/src-tauri` | **90 passed** |
| fmt / clippy | `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (3 крейта) | всё зелёное (rc=0) |
| Схема платы | разбор текста `device_s3/datasheets/ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf` (pymupdf, координаты надписей) | разводка INT/зарядки/USB — §3.1 |
| Даташит IMU | `device_s3/datasheets/QMI8658A_datasheet.pdf`: §5.10 (CTRL9, стр. 43–46), §12 (WoM, стр. 67–69), стр. 34 | процедура WoM — §3.2 |
| BSP/драйверы Waveshare | `device_s3_samples/…` (rev `5a98b8d`), ESP-IDF **v5.5.4** (README) | пины, DMA, дефект WoM-функции |
| Код сервера | `server/src/{ws.rs,engine/mod.rs,engine/finalize.rs,main.rs,app.rs}` | стыковка с шайбой — §3.4/§4 |
| Крейт протокола | `protocol/rust/voiceinput-protocol/src/{msg.rs,audio.rs,error.rs}` | состав `PuckToServer`/`ServerToPuck` |
| Код mac-клиента | `mac-client/src-tauri/src/app.rs` | live-печать, resume, язык |

---

## 1. Вердикты

### 1.1 План шайбы `device_s3` (01–08)

**Условно готов к старту: после правок группы «А» (§8; в основном документы плюс три небольшие правки сервера/крейта) можно начинать P0.** Архитектура (кольца в PSRAM, resume через `resume_of_stream_id`, FSM, режимы D18) корректна и совместима с сервером в главных точках: fresh button-поток на батарее → сервер создаёт промпт; USB-кнопка сервером игнорируется; `capture.start` шайбе — только на USB или при `preferences.voice_commands=true`; resume на сервере реализован. Найдено 8 блокирующих/высоких дефектов:

1. **Языковое противоречие (блокер).** Планы шайбы требуют **C (C11)** и процедурные контракты (`plans/device_s3/PLAN.md:33`, `GLM5_FULL_SYSTEM_PLAN:93`, все `.h` в 02/03/05/06/08), а обязательная методология (`AGENTS.md` корня, «Рабочие правила»; `knowledge/methodology.md:37,41`; `HANDOFF.md`; `device_s3/GOLDEN_FEATURE.md`) требует **C++ с ООП и явными GoF-паттернами, без процедурного кода**. Любой вариант реализации нарушит одно из правил.
2. **Контракт «финал промпта» сломан.** План шайбы ждёт `text` (`08:27,36,37,40`, `05:48`), а сервер **никогда не шлёт `text` шайбе** (`server/src/engine/mod.rs:3424` — только целевому клиенту). Шайбе рассылаются `recording.started/finalized` (`mod.rs:2299/2430/2554/2765/3412`, `broadcast_both`), но их **нет ни в C-парсере (`05:128–129`), ни в фикстурах (`08:67`)**. Как написано, прошивка на каждом промпте попадёт в таймаут 20 с и покажет ложный тост «промпт не сохранён».
3. **Wake-пины: неопределённость снята схемой, планы об этом не знают.** По схеме Rev1.1 `QMI8658A.INT1 (pin 4) → цепь QMI_INT1 → R51 0Ω → GPIO8` (RTC GPIO), `INT2 (pin 9) → 3V3`, touch `INT → GPIO4` (RTC), `BOOT → GPIO0` (RTC), `RTC_INT → GPIO6`. Все wake-источники MVP — на RTC GPIO, то есть **deep sleep с пробуждением по кнопке/тачу/WoM реализуем на этом железе** (при условии, что R51 запаян — проверить на плате в P0). Планы (`01:45,57`; `03:30,54`; `08:97,113`; `GLM5_FULL_SYSTEM_PLAN:107,161`; `SAMPLES_ANALYSIS.md:131`) оставляют это «проверить по схеме»: проверка не была сделана, риск завышен, fallback-ветки лишние.
4. **Процедура WoM неполная и с ошибкой полярности.** Нет обязательного handshake CTRL9 (запись `0x08` в регистр CTRL9 `0x0A`, ожидание `STATUSINT.bit7`, подтверждение `0x00`); не указано перевести handshake на `STATUSINT.bit7` (`CTRL9_HandSha=1`), иначе сама постановка на WoM дёргает INT1/GPIO8 → мгновенное ложное пробуждение; пример «INT1 с начальным 0» (`03:52`) на ESP32-S3 (ext1 будит только по **низкому** уровню) даёт петлю мгновенных пробуждений — нужен начальный уровень **1**. Кроме того, INT2 на плате посажен на 3V3, а Waveshare-драйвер включает INT2 (`qmi8658.c:44`, `CTRL1=0x60`) при DRDY→INT2 по умолчанию — конфликт уровней.
5. **Waveshare `qmi8658_enable_wake_on_motion()` дефектен** (`waveshare__qmi8658/qmi8658.c:375–393`): пишет только `CAL1_L/CAL1_H` (0x0B/0x0C) и **не посылает команду CTRL9** — WoM не включается. Планы говорят «свои минимальные драйверы», но не предупреждают, что заводской API нельзя брать как эталон.
6. **Нет источника «USB или батарея».** На плате нет VBUS→GPIO; зарядник ETA6098 (U1) выводит STAT только на LED; единственный сигнал — знак тока BQ27220 (U13, шунт 0.01 Ω), **неоднозначный при полностью заряженной батарее** (ток ≈ 0 → шайба может «упасть» в батарейный режим и перестать слушать на USB, ломая D18). Спящая шайба **не просыпается при втыкании USB** (нет wake-источника). Планы (`03:33,85–87`; `01:62`; `GLM5_FULL_SYSTEM_PLAN:111`) это не решают.
7. **Противоречие MVP: WoM то «позже» (D18), то в приёмке MVP** (`GLM5_FULL_SYSTEM_PLAN:140–141`; `08:105`), и PRE_ARMED — базовое состояние FSM (`03 §5`, `08:34`).
8. **Контракт resume недоопределён:** (a) `puck_audio_read_unsent()` отдаёт готовые байты, но первый кадр после разрыва обязан получить `FIRST|DISCONTINUITY` (`02:23,76,101`; `05:65`) — заголовок надо формировать при выборке; (b) не определено поведение при **отказе** сервера в resume (грейс 90 с истёк, сервер перезапущен — graceful shutdown не реализован, WS просто рвётся); (c) не различаются потоки «анонсированные серверу» (нужен resume) и «не анонсированные» (нужен fresh `audio.begin`).

Дополнительно (среднее/низкое): DMA-буферы BSP 6×240 кадров, а не «по 20 мс» (`02:8`; `GLM5_FULL_SYSTEM_PLAN:97`); `pre_roll_ms:1000` после пробуждения кнопкой из deep sleep фиктивен (pre-roll пуст — PSRAM обесточен); токен в CLI эхо-ится (`01:64–77`; `05:70`); риск глубокого разряда при «≤5% → deep sleep до нажатия» (`03:86`); «буфер до 10 с» в приёмке против 60 с (`GLM5_FULL_SYSTEM_PLAN:140`); ODR «21–50 Гц» — у LP-режимов только 3/11/21/128 Гц (`03:48`; `GLM5_FULL_SYSTEM_PLAN:108`); RMS «−20…−10» vs «−20…−12» (`01:58` vs `02`).

### 1.2 План всей системы

**Достоверен и внутренне согласован на уровне инвариантов; код `main` подтверждает D18/D20/D21/pin-auto/архив.** Но раздел «состояние» содержит 4 скрытых расхождения кода с планом и около десятка устаревших утверждений:

- **Graceful shutdown не реализован** (`server/src/engine/mod.rs:1056` — `EngineCmd::Shutdown => {}`; `main.rs:314–321` — нет `with_graceful_shutdown`, нет close 4413, активная запись не финализируется), хотя план (`server/01:111`; `server/06:28,68`; `protocol/01:69`), RUNBOOK (`:33`) и `GLM5_FULL_SYSTEM_PLAN:37` считают его реализованным. Для шайбы: рестарт сервера = обрыв WS без 4413.
- **`PuckToServer` не имеет варианта `error`** (`msg.rs:1130–1140`): ответ шайбы `error audio_unavailable` (обязателен по `protocol/03:512`, `device_s3/05:43,190`) сервер декодирует как `unknown_type` и молча игнорирует (`ws.rs:731–733`); фолбэк на микрофон цели — только по таймауту `capture.start` 800 мс (`mod.rs:3495–3510`). Формулировка «сервер сразу берёт локальный микрофон цели» неточна; `ClientToServer::Error` есть, симметрии нет.
- **`hello_ok.activation_config` для шайбы — константы** (`mod.rs:1135–1139`: `button_enabled:true`, `screen_timeout_s:15`, `voice_listen_requires_usb:false`), сообщение `config` сервер не шлёт. Шайба не должна на них опираться (`04 §5`; `05:42,49`).
- **Клиентский resume не реализован ни одним клиентом** (`mac-client/src-tauri/src/app.rs:796` — `resume_of_stream_id: None`): обрыв WS на Mac во время hotkey-промпта через 10 с даёт `truncated/source_lost`, хотя протокол/сервер это поддерживают.
- Устаревания: серверные тесты «67 passed» (`HANDOFF.md:11`; `server/AGENTS.md:13`; `knowledge/server.md:53`) и «74 passed» (`HANDOFF.md:14`; `knowledge/server.md:71`; `GLM5_FULL_SYSTEM_PLAN:50`; `GLM5_MLX_POOL_REPORT.md`) — фактически **77**; `GLM5_FULL_SYSTEM_PLAN:63` жалуется на `HANDOFF.md:39`, который уже исправлен; корневой `AGENTS.md:27` и `knowledge/mac-client.md:49` всё ещё описывают шум микрофона после wake, устранённый перезагрузкой (`HANDOFF.md:38`); `knowledge/server.md:46`, `server/BENCH.md:34–35`, `server/docs/RUNBOOK.md:21,52`, `knowledge/testing.md:31` описывают старый live-путь `/v1/audio/transcriptions/realtime` как текущий — против `BENCH.md:29`, `RUNBOOK.md:54`, `knowledge/server.md:81–86`; `protocol/03:330` и `mac-client/04:103` («preview в документ не вставлять») противоречат реализованной live-печати (`app.rs:1273–1339`).

---

## 2. Реестр ошибок, противоречий и пропусков

Severities: **Б** — блокер до старта прошивки; **В** — высокое (до соответствующего этапа); **С** — среднее; **Н** — низкое.

| ID | S | Где (файл:строка / код) | Что не так | Последствие | Правка |
|---|---|---|---|---|---|
| Ш-01 | Б | `device_s3/PLAN.md:33`; `GLM5_FULL_SYSTEM_PLAN:93`; C-контракты 02/03/05/06/08 ↔ `AGENTS.md` (корень), `knowledge/methodology.md:37,41`, `device_s3/GOLDEN_FEATURE.md` | План: C (C11), процедурные функции. Методология: C++/ООП/GoF обязательно. | Любая реализация нарушает governing-правило; ревью по ЗОЛОТОЙ_ФИЧЕ невозможно. | Решить до P0. Рекомендация: следовать методологии — **C++17** (классы `AudioPipeline`, `NetClient`, `PowerController` (State), `AppController` (State), `UiController` (Observer), `ImuDriver`/`FuelGaugeDriver` (Adapter); тонкий C-интерфейс только на границе BSP). Переписать контракты как классы с GoF-ролями. Альтернатива — явно изменить `AGENTS.md`/методологию (менее предпочтительно). |
| Ш-02 | Б | `08:27,36,37,40,67`; `05:48,128–129,138`; `04 §4`; `GLM5_FULL_SYSTEM_PLAN:123` ↔ `server/src/engine/mod.rs:3424`, `2765/3412` | План ждёт `text`; сервер шайбе шлёт `recording.finalized` (с `text`, `status`), которого нет в C-парсере/фикстурах. | Ложный «промпт не сохранён» на каждом промпте; финальный текст не показывается. | Перевести FSM на `recording.finalized` (`status`, `text`, `error.code`, `delivery_status`) + `recording.started`; добавить `RECORDING_STARTED/FINALIZED`, `TARGET`, `LANGUAGE` в enum; `text` — пометить «не шлётся шайбе в MVP». Опционально — сервер шлёт `text` шайбе-источнику. |
| Ш-03 | Б | `01:45,57`; `03:30,54`; `08:97,113`; `GLM5_FULL_SYSTEM_PLAN:92,107,161`; `SAMPLES_ANALYSIS.md:131` | Wake-пины считаются неизвестными, ответ есть в схеме Rev1.1. | Лишние fallback-ветки, завышенный риск, задержка выбора deep sleep. | Зафиксировать PINMAP (§3.1) в P0; убрать fallback «light sleep, если INT не wake-capable»; оставить одну проверку на плате (R51 запаян, INT1 приходит на GPIO8). |
| Ш-04 | Б | `03:50–55`; `GLM5_FULL_SYSTEM_PLAN:108` | Нет handshake CTRL9, не указан `CTRL9_HandSha=1`, начальный уровень INT1 «0» (петля пробуждений на S3), не отключаются INT2/DRDY (INT2 на 3V3). | WoM либо не включается, либо будит мгновенно, либо конфликт уровней на INT2. | Дополнить `03 §3` полной последовательностью (§3.2 отчёта); начальный уровень INT1 = 1; ext1 ANY_LOW; все пины высокие перед сном. |
| Ш-05 | В | `waveshare__qmi8658/qmi8658.c:375–393, 44`; `GLM5_FULL_SYSTEM_PLAN:93` | Заводской WoM-API не посылает CTRL9-команду; включает INT2. | Если взять как эталон — WoM «не работает» без понятной причины. | В `01 §4`/`SAMPLES_ANALYSIS` пометить API как дефектный; свой драйвер по даташиту. |
| Ш-06 | Б | `03:33,85–87`; `01:62`; `GLM5_FULL_SYSTEM_PLAN:111` | Нет источника «USB/заряд»: VBUS на GPIO не разведён, STAT зарядника — только LED, знак тока BQ27220 неоднозначен при 100%. | Шайба на USB может переключиться в батарейный режим → перестаёт слушать (ломает D18); спящая шайба не просыпается при втыкании USB. | P1-эксперимент: (1) ток BQ27220 с гистерезисом и «липким» USB-режимом; (2) есть ли сигнал VBUS/enum у USB-Serial-JTAG в 5.5.4; (3) будит ли light sleep втыкание кабеля. Политика: USB-режим снимается только при отрицательном токе ≥60 с; в deep sleep втыкание USB будит только тачем/кнопкой — задокументировать. |
| Ш-07 | В | `GLM5_FULL_SYSTEM_PLAN:16` (D18) ↔ `GLM5_FULL_SYSTEM_PLAN:140–141`; `08:105`; `03 §4–5` | WoM одновременно «позже» и в приёмке MVP/этапе P4. | Размывание MVP, затягивание P4. | P4 → P4a (кнопка+тач wake, быстрый старт, буферы, замеры — MVP) и P4b (WoM/no-motion — после MVP). Убрать WoM из чек-листа MVP. |
| Ш-08 | Б | `02:23,76,101`; `05:63–66`; `GLM5_FULL_SYSTEM_PLAN:126`; `protocol/02:79` | (a) заголовок первого кадра resume не переписывается; (b) нет обработки отказа resume; (c) нет признака «поток анонсирован». | Нарушение контракта `FIRST\|DISCONTINUITY`; при отказе resume буфер теряется без диагностики; fresh-поток после обрыва может получить `unexpected_message`. | Хранить кадры с отдельными seq/flags и сериализовать заголовок при выборке; флаг `announced` в stream-контексте; при `error unexpected_message` на resume — тост «промпт не сохранён», лог, сброс буфера. |
| Ш-09 | В | `05:43,190`; `protocol/03:512` ↔ `msg.rs:1130–1140`; `ws.rs:731` | `error` от шайбы не парсится сервером. | Фолбэк только по таймауту 800 мс; «сразу» — неверно. | Добавить `PuckToServer::Error("error", ErrorPayload)` и обработку: при `audio_unavailable` сразу снимать `capture_requests`, ставить `source_unavailable_until`. |
| Ш-10 | С | `02:8`; `GLM5_FULL_SYSTEM_PLAN:97` ↔ BSP `BSP_AUDIO_DMA_DESCRIPTORS 6`, `BSP_AUDIO_DMA_FRAMES 240` | «DMA-буферы по 20 мс» — фактически 6×240 кадров (15 мс @16 кГц). | Ничего не ломает, но текст вводит в заблуждение. | Уточнить: формирователь кадров накапливает по сэмплам (240→320), не по чтениям DMA. |
| Ш-11 | С | `05:33` (`pre_roll_ms:1000`) | После wake кнопкой из deep sleep pre-roll пуст. | Сервер для fresh-потока это не использует, но поле ложно. | Слать фактическую длину pre-roll (0 после deep sleep, ~1000 после PRE_ARMED). |
| Ш-12 | С | `01:64–77`; `05:70`; `GLM5_FULL_SYSTEM_PLAN:140` | Токен вводится в CLI; эхо/история консоли не отключены явно. | Токен в терминале/логах. | Отключить эхо для аргумента-токена; не логировать строку команды. |
| Ш-13 | С | `03:86–87` | «≤5% → deep sleep до нажатия». | Глубокий разряд при простое (если у аккумулятора нет защиты). | Жёсткий порог (≤3%: не записывать, экран «зарядите»); проверить наличие protection-платы. |
| Ш-14 | Н | `GLM5_FULL_SYSTEM_PLAN:140` («буфер до 10 с») ↔ `02:23` (60 с) | Несогласованные числа в приёмке. | Путаница при приёмке. | В приёмке: unsent ring 60 с; `sleep_buffer_timeout_ms` 10 с — отдельный критерий. |
| Ш-15 | Н | `03:48`; `GLM5_FULL_SYSTEM_PLAN:108` | «21–50 Гц» — LP-режимы только 3/11/21/128 Гц. | Неверная настройка ODR. | Указать 21 или 128 Гц. |
| Ш-16 | Н | `01:58` (−20…−10) vs `02` (−20…−12) | Разные цели RMS. | Мелочь. | Синхронизировать. |
| Ш-17 | В | `03 §5`; `08:34` (PRE_ARMED — базовое состояние) ↔ D18 | PRE_ARMED (WoM) в MVP FSM. | Ложный объём работ в MVP. | В MVP: BOOT→ACTIVE (кнопка) или BOOT→AWAKE_DIM (USB); PRE_ARMED появляется в P4b. |
| С-01 | Б | `server/src/engine/mod.rs:1056`; `main.rs:314–321`; `app.rs` (нет `with_graceful_shutdown`) ↔ `server/01:111`; `server/06:28,68`; `protocol/01:69`; `RUNBOOK.md:33`; `GLM5_FULL_SYSTEM_PLAN:37` | Graceful shutdown/4413 не реализован. | Рестарт сервера рвёт WS без 4413; активная запись при SIGTERM теряется; шайба/клиенты не получают предвестие. | Реализовать: stop accept → финализация активной записи (2 с, `ready truncated=true`) → close 4413 всем WS → supervisor stop. Обновить RUNBOOK/ПЛАН. |
| С-02 | Б | `msg.rs:1130–1140`; `ws.rs:728–746` | Нет `PuckToServer::Error`. | См. Ш-09. | См. Ш-09. |
| С-03 | В | `mod.rs:1135–1139`; `config.example.toml` (нет `screen_timeout`) | `activation_config` — константы; `config` не шлётся. | Шайба не может ориентироваться на серверные `voice_listen_requires_usb`/`screen_timeout_s`. | Либо вынести в конфиг и слать честно, либо пометить в протоколе «информационные значения, источник истины — локальная политика шайбы». |
| С-04 | В | `protocol/03 §4.4 (523–530)` ↔ `msg.rs:1144–1157`; `mod.rs:2299/2765` | В спеке для шайбы нет `recording.started/finalized`, `target`, `language`; `text` — «опционально». | Спека и реализация расходятся. | Дополнить §4.4 и §3 (`error` от шайбы). |
| С-05 | С | `mac-client/src-tauri/src/app.rs:796`; `windows-client/04:74` | Клиентский resume не реализован/не определён. | Обрыв сети в hotkey-промпте Mac → усечение через 10 с. | Явно зафиксировать: «клиентский resume вне MVP» в планах обоих клиентов. |
| С-06 | С | `app.rs:322` (`en` разрешён) ↔ `config.example.toml` `allowed_languages=["en"]` (D21) | UI позволяет выбрать `en`, сервер вернёт `language_unsupported`. | Пользовательская ошибка. | Разрешать только `hello_ok.allowed_languages`. |
| С-07 | Н | `server/01` (пример конфига, `bind` дважды) | Дублирующийся ключ в примере. | Опечатка. | Убрать дубль. |
| С-08 | Н | `config.example.toml`: `button_long_press_ms` | Поле сервера не используется (long press — локальное дело источника). | Мёртвое поле. | Убрать/пометить. |
| W-01 | С | `windows-client/01:34` | `voice-input-server tokens show client` не существует (`main.rs:85–89`: только `generate`, `check`). | Пользователь ищет несуществующую команду. | Заменить на «config.toml на Mac / `tokens check`». |
| W-02 | С | `windows-client/04:74,103` | Не определена паритетная live-печать `preview` (на Mac реализована). | Разное поведение клиентов. | Зафиксировать: паритет (печать суффикса через SendInput-Unicode) или явно «HUD only». |
| W-03 | С | `windows-client/04:74` | «реконнект после close 4413» — сервер 4413 не шлёт (С-01). | Нет последствий после С-01. | Закрыть вместе с С-01. |
| W-04 | Н | `windows-client/01:34` (`ws://MacBook-Pro.local`) | mDNS `.local` на Windows без Bonjour ненадёжен. | Первичная настройка может не подключиться. | По умолчанию IP/подсказка; mDNS — опция. |
| W-05 | Н | `windows-client/01:43` | «язык — сообщение серверу» без учёта `allowed_languages`. | См. С-06. | UI из `hello_ok.allowed_languages`. |
| W-06 | С | `08:107` (P5 «сектор win при работе за Windows ПК») ↔ Windows не реализован | Этап шайбы зависит от несуществующего клиента. | P5 нельзя принять. | P5 → P5a (Mac) и P5b (Windows, после W0–W3). |
| Д-xx | — | §7 | Устаревшие документы относительно `main`. | — | См. §7. |

---

## 3. Шайба `device_s3` — детали

### 3.1 Железо: что подтвердилось по схеме Rev1.1 и BSP (закрыть в PINMAP.md на P0)

Источники: `device_s3/datasheets/ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf` (текст по координатам надписей), BSP `examples/factory/components/esp32_s3_touch_lcd_1_85B/include/bsp/esp32_s3_touch_lcd_1_85B.h`.

| Сигнал | GPIO | RTC GPIO (wake из deep sleep) | Примечание |
|---|---|---|---|
| QMI8658A INT1 (pin 4) → `QMI_INT1` → **R51 0Ω** | **GPIO8** | да (0–21) | Надпись на схеме: «чтобы использовать GPIO8 иначе, убрать 0R» — значит R51 запаян; GPIO8 также выведен на гнездо J6 (pin 2). Проверить на плате в P0. |
| QMI8658A INT2 (pin 9) | — | — | **Посажен на 3V3** — не использовать; в драйвере отключить INT2 и DRDY→INT2. |
| QMI8658A I²C адрес | — | — | **0x6B** (SDO/SA0 на 3V3), CS не подключён. |
| CST816S INT (TP_INT) | GPIO4 | да | RST = GPIO1. |
| BOOT (Key2) | GPIO0 | да | Активный низкий, внешняя подтяжка 10 кОм; strapping-пин (не удерживать при сбросе). |
| PWR (Key1) | нет GPIO | — | Аппаратный latch ECJ23001 (`PWR_EN/PWR_N_EN`), прошивке недоступен. |
| PCF85063 INT | GPIO6 | да | Резерв для RTC-alarm wake (не в MVP). |
| LCD ST77916 (QSPI) | 40/46/45/42/41, CS 21, RST 3, BL 5 | нет (кроме 3/5) | TE = GPIO18. |
| I²C (общий) | SDA 11, SCL 10 | да | На схеме помечены «только I²C». |
| I²S (ES7210/ES8311) | MCLK 2, BCLK 48, LRCK 38, DIN 39, DOUT 47 | 2 — да | PA = GPIO9 (выключать при записи). |
| Зарядник | **ETA6098 (U1)**: VIN/PMID/STAT/ISET/SW/BATS | — | **STAT → только LED**, на MCU не разведён. |
| Fuel gauge | **BQ27220 (U13)**, шунт 0.01 Ω | — | Заряд/разряд — по знаку тока (как в заводском `battery_service`). |
| VBUS→GPIO | **нет** | — | Прямого определения USB нет (Ш-06). |

Выводы: (1) все wake-источники MVP — RTC GPIO → достаточно `esp_sleep_enable_ext1_wakeup_io(mask, ESP_EXT1_WAKEUP_ANY_LOW)`; `esp_deep_sleep_enable_gpio_wakeup()` на S3 не применим (API чипов с `SOC_GPIO_SUPPORT_DEEPSLEEP_WAKEUP` — C6/H2/P4/C5/C61; проверить в заголовках 5.5.4 и закрыть вопрос); (2) ext1 на S3 будит только по **низкому** уровню → все пины в маске до сна высокие, активные уровни низкие; внешних подтяжек BOOT/INT достаточно, RTC_PERIPH можно не держать; (3) DMA: BSP = 6 дескрипторов × 240 кадров — формирователь кадров должен быть сэмпл-аккумулирующим; (4) ES7210 0x80, BQ27220 0x55, PCF85063 0x51 — подтвердить сканом шины в P1.

### 3.2 WoM QMI8658A — корректная последовательность (внести в `03 §3`)

По даташиту (§5.10, §12): `CTRL9` = регистр **0x0A**, `CAL1_L` = **0x0B**, `CAL1_H` = **0x0C**; WoM-порог — в единицах **наклона** (1 мг на отсчёт), не угла.

Постановка на WoM:
1. `CTRL7[1:0]=0` — выключить сенсоры; `CTRL1.bit3=1` — разрешить INT1; `CTRL1.bit6=0` — **запретить INT2** (на плате 3V3); DRDY→INT2 отключить; `CTRL9_HandSha=1` (регистр 0x09, bit7) — handshake через `STATUSINT.bit7`, **не через INT1** (иначе постановка сама дёргает GPIO8).
2. `CTRL2`: ODR low-power **21 Гц**, full-scale ±4g (допустимо ±2g).
3. `CAL1_L` = порог (старт 100–150 мг; `0x00` = выключить WoM); `CAL1_H[7:6]` = **`10`** → INT1 с начальным уровнем **1** (для ext1 ANY_LOW); `CAL1_H[5:0]` = blanking (число отсчётов акселерометра; при 21 Гц 1 отсчёт ≈ 48 мс).
4. Записать `0x08` (`CTRL_CMD_WRITE_WOM_SETTING`) в CTRL9 (0x0A); дождаться `STATUSINT.bit7=1`; записать `0x00` (`CTRL_CMD_ACK`).
5. `CTRL7` — включить только акселерометр. Перед сном прочитать `STATUS1` (сбрасывает WoM-бит и возвращает INT1 к начальному уровню) и убедиться, что GPIO8 высокий.

Пробуждение: `esp_sleep_get_wakeup_cause()==EXT1`; прочитать `STATUS1.bit2 (WoM)`. Линия **переключается** на каждое событие — уровень после пробуждения не интерпретировать как «есть/нет движения».
Выход из WoM: `CTRL7[1:0]=0` → `CAL1_L=0` → повторить команду `0x08` → перенастроить IMU как обычно.

### 3.3 Сон, PSRAM, буферы, тайминги

- PSRAM теряется в deep sleep — план прав; политика «не спать до отправки, но не дольше 10 с, иначе явный тост» корректна. После 90 с грейса сервер финализирует `truncated` и resume будет **отклонён** (`mod.rs:2003–2022`: нужен `!connected || suspended`) — обработать (Ш-08b).
- Бюджет wake→данные (оценка для P4a): wake→`app_main` 10–30 мс (с `CONFIG_BOOTLOADER_SKIP_VALIDATE_IN_DEEP_SLEEP`); I2S/ES7210 старт 30–80 мс → первый кадр ≤ ~100 мс; LCD init 150–250 мс (sleep-out 120 мс по ST77916) — «экран ≤300 мс» достижим, если сплэш рисуется прямым flush без ожидания LVGL-кадра; Wi-Fi init+ассоциация 0.3–1.5 с; WS+hello ≤ 200 мс → поток пошёл через 0.8–2.5 с, буфер 60 с покрывает с запасом. Замерить и записать в POWER.md.
- При активном потоке `WIFI_PS_NONE` (min-modem даёт джиттер до ~300 мс); NVS-записи (зона/mute) не делать во время выборки кадров из PSRAM (flash-операции глушат cache); консоль USB-Serial-JTAG после deep sleep пере-энумерируется — не блокироваться на записи логов.
- Brownout: Wi-Fi TX пики на маленьком аккумуляторе — проверить `CONFIG_ESP_BROWNOUT_DET` и поведение при ≤20% в P4a.

### 3.4 Стыковка с сервером (проверено по коду `main`)

| Сценарий | Ожидание плана | Код сервера | Итог |
|---|---|---|---|
| USB-шайба, кнопка | запись не стартует | `mod.rs:2945–2948` — `power==Usb → return`; USB button-поток = passive (`2068–2074`, `2177–2180`) | ✅ |
| Батарея, toggle | fresh `audio.begin activation:"button"` → промпт | `2177–2204` → `start_recording_fresh` (route one-shot по зоне шайбы) | ✅ |
| Батарея, кнопка при commands-потоке (`voice_listen_on_battery=true`) | override | `2950–3020` (нужен активный commands-поток) | ✅ |
| `capture.start` на батарее без разрешения | отклонить | сервер не шлёт (`routing.rs:92–94`: Usb→true, Battery→pref) | ✅; typed-ответ шайбы игнорируется (Ш-09) |
| `capture.start` без ответа | фолбэк | таймаут 800 мс → `source_unavailable_until` 5 с → микрофон цели, только если у клиента `voice_commands=true` (`mod.rs:1600–1625`) | ✅ (уточнить «сразу») |
| Обрыв WS во время записи | grace 90 с, resume | `1938–1940`, `2003–2057` (алиас stream_id, `feed.mark_restart()`) | ✅; отказ после grace не описан (Ш-08b) |
| `text`/финал | `text` шайбе | только клиенту (`3424`) | ❌ Ш-02 |
| `preview` | шайбе ≤2 Гц | `3915–3927` — клиенту и шайбе-источнику | ✅ |
| `zone.set` при офлайне цели | `target_online=false` | `3198` | ✅ |
| `mute.set` / `preferences.set` | как в спеке | `3202…`, `1495–1510` | ✅ |
| Рестарт сервера | 4413 | нет (С-01) | ❌ |

### 3.5 Тесты (08 §3) — что добавить

- Фикстуры JSON генерировать **крейтом** (serde), а не руками: golden-файлы для `hello_ok`, `capture.start/stop`, `state`, `preview`, `recording.started/finalized`, `zone.updated`, `error`, `target`, `language` — гарантия побайтового совпадения с сервером.
- В `server/tests/mock_flows.rs` (уже есть эмулятор шайбы) добавить: финал шайбе содержит `text`; `error` от шайбы → немедленный фолбэк (после С-02); resume после >90 с → `unexpected_message`; USB-кнопка не создаёт промпт; fresh button на батарее → промпт с `pre_roll_ms` шайбы.
- Host-тесты FSM: таблица переходов с `recording.finalized` (не `text`), таймаут 20 с, `status=failed` → экран ошибки.
- На плате (P4a): уснул → кнопка → wake_cause=EXT1 (GPIO0 низкий); уснул → тач → EXT1 (GPIO4); уснул → движение → EXT1 (GPIO8) + `STATUS1.WoM=1`; отсутствие мгновенных повторных пробуждений (лог wake_cause за ночь).

### 3.6 Порядок этапов — корректировки

- **P0**: PINMAP по схеме (§3.1), решение по языку (Ш-01), проверка R51 на плате, среда 5.5.4 (как у Waveshare), пустой проект.
- **P1**: bring-up с обязательными шагами: I²C-скан; `06_mic_test` (16 кГц stereo, MIC1/MIC2 не перепутаны); INT QMI на GPIO8 (прерывание по движению в обычном режиме); wake по GPIO0/GPIO4/GPIO8 из deep sleep; BQ27220 (ток/напряжение/знак при USB); USB-детект (Ш-06); LCD/тач.
- **P2**: как в плане + contract-тесты на golden-фикстурах; resume с переписыванием заголовка и обработкой отказа.
- **P3**: как в плане; UI финала по `recording.finalized`.
- **P4a** (MVP): кнопка/тач wake, быстрый старт, unsent ring, замеры токов; **P4b** (после MVP): WoM/no-motion.
- **P5a**: сквозные сценарии с Mac; **P5b**: сектор `win` с Windows-клиентом (после W0–W3).
- **P6**: как в плане; soak с реальным сервером, включая рестарт сервера (после С-01 — 4413).

---

## 4. Сервер / протокол

### 4.1 Подтверждённые инварианты (код)

D18 (USB-кнопка игнорируется, батарея — fresh button-поток), D20 (`delivery_ack_timeout` → `unknown`, без переотправки — `mod.rs:3346`), D21 (`allowed_languages=["en"]`), pin/auto (`lock_target_on_recording`, `trigger_target_one_shot`, автосброс закрепления при офлайне), архив (FLAC/WAV upload, tmp+rename), pre-roll шайбы 1000 мс, grace 90/10 с, `max_live_sessions`/`mdns_enabled` — мёртвые поля (как и заявлено в `GLM5_FULL_SYSTEM_PLAN:63`).

### 4.2 Правки до P5

1. С-01 graceful shutdown + 4413 (сервер).
2. С-02/Ш-09 `PuckToServer::Error`.
3. Ш-02 — либо сервер шлёт `text` шайбе-источнику, либо план/фикстуры переводятся на `recording.finalized` (рекомендуется второе: сообщение уже рассылается).
4. С-04 — дополнить `protocol/03 §3/§4.4`.
5. С-03 — либо конфиг/реальная отправка `activation_config`/`config`, либо пометка «информационное».

### 4.3 Системные замечания (не блокеры)

- USB-режим шайбы = постоянная live-сессия `/v1/realtime` (50 кадров/с в MLX). Этап 0 плана пула (`GLM5_MLX_POOL_PLAN.md`) обязателен до P5: замер финала во время непрерывного live; при деградации — VAD-гейтинг на сервере или пул.
- `effective_desired_source` (`mod.rs:1600–1625`): фолбэк на микрофон цели после отказа шайбы работает **только** если у клиента включены голосовые команды; на Mac включено, для Windows по умолчанию выключено → после отказа шайбы источник пропадает (Idle). Задокументировать в планах Windows/протокола.

---

## 5. macOS-клиент

Реализация соответствует плану и системным инвариантам; расхождений с D18/D20/D21 нет. Замечания:

- С-05: клиентский resume не реализован (`app.rs:796`) — зафиксировать как «вне MVP» в `mac-client/04` и учитывать в Windows-плане.
- С-06: `set_language("en")` разрешён клиентом (`app.rs:322`), сервер вернёт `language_unsupported` — UI должен строиться из `hello_ok.allowed_languages`.
- `mac-client/04:103` («preview не вставлять в документ») устарел: live-печать реализована (`app.rs:1273–1339`).
- `mac-client/03` всё ещё описывает Input Monitoring как обязательное — фактически хоткей работает через Accessibility (отклонение зафиксировано в `GLM5_FULL_SYSTEM_PLAN:80`, но не в плане компонента).

---

## 6. Windows-клиент (будущий компонент)

План полный и совместимый с протоколом/сервером по главным контрактам: `os:"windows"` → `SourceKind::WinMic` (`engine/mod.rs:472–479`), `zone:"win"`, `preferences.voice_commands=false` по умолчанию (совпадает с `listen_when_no_puck_commands_enabled=false`), `cancel` без `prompt_id` отменяет активный промпт (`mod.rs:2786–2800`), FLAC-upload принимается сервером (`audio/flac`), `flacenc` уже используется сервером. Технически корректные решения: `WH_KEYBOARD_LL` вместо `RegisterHotKey` (одиночные модификаторы не регистрируются — `03:27`), UIPI/integrity-проверка, snapshot/restore буфера по sequence number, `GetLastInputInfo` без `idle_ms=0` при ошибке, проверка WebView2.

Правки (не блокируют шайбу, нужны до W0): W-01 (`tokens show` не существует), W-02 (решить паритет live-печати), W-03 (4413 — вместе с С-01), W-04 (mDNS), W-05 (язык из `allowed_languages`), W-06 (P5b шайбы зависит от Windows W0–W3); плюс зафиксировать «клиентский resume вне MVP» (С-05) и фолбэк-семантику §4.3.

---

## 7. Устаревшие документы/утверждения относительно `main` (5c1ccaf)

| Файл:строка | Утверждение | Актуально (main) |
|---|---|---|
| `HANDOFF.md:11` | server 67 passed (51 unit) | **77 passed** (61 unit + 2 + 10 + 3 + 1), 1 ignored |
| `HANDOFF.md:14` | серверные тесты 74 passed | 77 passed |
| `server/AGENTS.md:13` | протестирован (67 passed) | 77 passed |
| `knowledge/server.md:53` | 51 unit … = 67 passed | 61 unit … = 77 passed |
| `knowledge/server.md:71` | 58 unit … = 74 passed | 77 passed |
| `plans/GLM5_FULL_SYSTEM_PLAN.md:50` | «по HANDOFF 74 passed» | 77 passed (61 unit) |
| `plans/GLM5_MLX_POOL_REPORT.md` (раздел о состоянии) | server 74 passed | 77 passed |
| `GLM5_FULL_SYSTEM_PLAN:63` | «`HANDOFF.md:39` описывает старый partial-патч» | `HANDOFF.md:39` уже помечен как исторический и корректен — жалоба устарела |
| `GLM5_FULL_SYSTEM_PLAN:37`; `server/docs/RUNBOOK.md:33` | graceful shutdown / `capture.stop server_shutdown` реализованы | не реализовано (`engine/mod.rs:1056`; `main.rs:314–321`; нет 4413) |
| `server/docs/RUNBOOK.md:21, 52` | live = `/v1/audio/transcriptions/realtime`, `patch_mlx_partials` применять | live = `/v1/realtime` (`patch_mlx_realtime_language.py`); `:54` верно, `:21/:52` противоречат ему внутри одного файла |
| `server/BENCH.md:34–35` | Live через `/v1/audio/transcriptions/realtime`; `/v1/realtime` «не используется» | `/v1/realtime` — текущий live-путь (`BENCH.md:29` верно; §«Фактические API» противоречит) |
| `knowledge/server.md:46` | live — `/v1/audio/transcriptions/realtime`, команды по complete | `/v1/realtime`, авторитетные снимки ~260 мс (`:81–86` верно) |
| `knowledge/testing.md:31` | патч partial для live-пути | устарел, живого пути не касается |
| `knowledge/protocol.md:27` | enum-обёртки «со всеми сообщениями 03» | `PuckToServer` без `error`; `ServerToPuck::Text` не отправляется |
| `knowledge/project-overview.md:24, 52` | TinyASR CPU-only, M5 Pro, «GPU не используется», ~31.9 MiB | MLX/Metal на M1 Pro, пак 33.4 МБ (`BENCH.md`) |
| `knowledge/project-overview.md:62` | «Осталось: ручные шаги TCC…» | TCC выданы, вставка проверена (`HANDOFF.md:13,38`) |
| `knowledge/project-overview.md:49` | «Pre-roll ~250 мс» | у шайбы 1000 мс (`pre_roll_ms_puck`) |
| `AGENTS.md:27` (корень) | микрофон после wake шумит — нужна перезагрузка | устранено перезагрузкой 2026-12-31 ~18:10 (`HANDOFF.md:38`) |
| `AGENTS.md:27` (корень) | «решения D1–D11» | актуальны D1–D21 |
| `knowledge/mac-client.md:49` | шум микрофона после пробуждения | устранено (`HANDOFF.md:38`) |
| `plans/protocol/03-ws-messages.md:330` | preview в документ не вставлять («вне MVP») | live-печать реализована (`app.rs:1273–1339`) |
| `plans/mac-client/04-contracts-tests.md:103` | `preview` — не вставлять в документ | реализована live-печать |
| `plans/protocol/03-ws-messages.md:512` | «сервер сразу использует локальный микрофон цели» после `error audio_unavailable` | ответ шайбы не парсится; фолбэк по таймауту 800 мс |
| `plans/protocol/03 §4.4 (523–530)` | для шайбы `text` «опционально», нет `recording.*` | шайбе рассылаются `recording.started/finalized`, `target`, `language`; `text` не шлётся |
| `plans/device_s3/01…:45,57`; `03…:30,54`; `08…:97,113`; `GLM5_FULL_SYSTEM_PLAN:107,161`; `device_s3/SAMPLES_ANALYSIS.md:131` | INT-пины шайбы «проверить по схеме» | по схеме Rev1.1: INT1→GPIO8 (RTC), INT2→3V3, touch INT→GPIO4, BOOT→GPIO0 (§3.1) |
| `plans/device_s3/03…:52` | пример «INT1 с начальным 0» | для ext1-ANY_LOW на S3 нужен начальный уровень 1 |
| `plans/device_s3/02…:8`; `GLM5_FULL_SYSTEM_PLAN:97` | DMA-буферы по 20 мс | BSP: 6×240 кадров |
| `plans/device_s3/05…:48,128–129,138`; `08…:27,36,37,40,67` | шайба ждёт `text`, в парсере нет `recording.*` | сервер шлёт шайбе `recording.finalized` с текстом |
| `AGENTS.md` (корень); `knowledge/methodology.md:37,41` | шайба — C++/ООП/GoF | планы шайбы (`device_s3/PLAN.md:33`; `GLM5_FULL_SYSTEM_PLAN:93`) требуют C (C11) — противоречие не разрешено |
| `plans/windows-client/01…:34` | `voice-input-server tokens show client` | команды нет (`main.rs:85–89`) |
| `plans/server/01-runtime-launchd-config.md` (пример конфига) | `bind` указан дважды | опечатка примера |

---

## 8. Приоритетный список правок и шагов

### Группа «А» — до старта прошивки (документы + 3 небольшие правки кода; ~1 день)

1. **А1 (Ш-01)** Решить вопрос языка. Рекомендация: C++17 + GoF, как требует `AGENTS.md`/методология; переписать контракты 02/03/05/06/08 как классы с ролями (`AudioPipeline`, `NetClient`, `PowerController`, `AppController`, `UiController`, драйверы-адаптеры); C-интерфейс — только на границе BSP. Альтернатива — явно изменить `AGENTS.md`/методологию, если C11 принципиален.
2. **А2 (Ш-02/С-04)** Перевести финал на шайбе на `recording.finalized` + `recording.started`; убрать `text` из входящих шайбы (или пометить «не шлётся в MVP»); дополнить `protocol/03 §3` (`error` от шайбы) и §4.4 (`recording.*`, `target`, `language`); фикстуры — генерировать крейтом.
3. **А3 (Ш-09/С-02)** Добавить `PuckToServer::Error` + обработку `audio_unavailable` (сразу снимать pending `capture.start`, ставить `source_unavailable_until`); тест в `mock_flows`.
4. **(С-01)** Реализовать graceful shutdown + 4413 (stop accept → финализация 2 с → close 4413 → supervisor stop); обновить RUNBOOK/`GLM5_FULL_SYSTEM_PLAN:37`.
5. **(С-03)** `activation_config` из конфига или пометка «информационное»; `config` — либо слать, либо удалить из плана шайбы.
6. **(опция, Ш-02)** Сервер шлёт `text` шайбе-источнику (`send_env_to_source` рядом с `mod.rs:3424`) — небольшое изменение, необязательное после А2.

### Группа «Б» — до P5 (интеграция с реальным сервером)

7. **(Ш-03)** PINMAP по схеме (таблица §3.1) в `device_s3/firmware/docs/PINMAP.md`; закрыть вопрос deep-sleep wake для S3 в заголовках 5.5.4 (ext1 ANY_LOW, RTC GPIO0–21).
8. **(Ш-04/05)** Переписать `03 §3` (WoM) по §3.2 отчёта; пометить заводской WoM-API как дефектный.
9. **(Ш-06)** USB-детект: ток BQ27220 с гистерезисом + «липкий» USB-режим; эксперименты с сигналом USB-Serial-JTAG и light-sleep-wake при втыкании кабеля; политика низкого заряда (Ш-13).
10. **(Ш-07/17)** Развести MVP/WoM: P4a/P4b; убрать WoM из приёмки MVP; PRE_ARMED — вне MVP.
11. **(Ш-08)** resume-контракт: флаг `announced`, сериализация заголовка при выборке из unsent ring, обработка отказа resume.
12. **(Ш-10/11/12/14/15/16)** мелочи: DMA 6×240, фактический `pre_roll_ms`, CLI-токен без эха, RMS/ODR, «буфер 10 с» vs 60 с, INT2 на 3V3.
13. **(W-01…W-06)** Windows-план: `tokens show` → config/`tokens check`; live-печать — паритет или «HUD only»; 4413; mDNS; язык; P5b-зависимость от W0–W3; client resume — «вне MVP».
14. **(§7)** Обновить счётчики тестов, RUNBOOK/BENCH/knowledge по live-пути, убрать жалобу на `HANDOFF.md:39`, убрать шум микрофона, отразить live-печать в планах protocol/mac-client.

**Отложить (после MVP шайбы):** WoM/no-motion (P4b) и подбор порога «взял в руки»; light sleep с сохранённой Wi-Fi-ассоциацией; RTC-alarm wake (GPIO6) для периодического отчёта о батарее; клиентский resume; mDNS-анонс; `config`-сообщение; BLE (06); ambient (07); OTA-разметка; 24-бит/48 кГц архив шайбы; beamform-калибровка; Windows W4–W5 (после W3).

**Ограничение процесса:** работа по шайбе идёт через строгий gate `device_s3/AGENTS.md:18–27` (Espressif-IDE → пересборка и прошивка всех примеров → своё приложение; ручное ревью пользователя после каждого изменения). Формально это конфликтует с автономным режимом (`AGENTS.md` корня: не ждать ревью), поэтому старт P0 требует присутствия пользователя — планировать на онлайн-сессию.

---

## 9. Критерии приёмки по этапам

| Этап | Критерии приёмки (проверяемые) |
|---|---|
| Сервер/протокол (до P5) | `cargo test` зелёный (базовая линия 77 + новые тесты); `PuckToServer::Error` декодируется, `error audio_unavailable` от шайбы снимает `capture.start` без ожидания 800 мс (тест в `mock_flows`); SIGTERM при активной записи → запись `ready truncated=true`, WS закрыты 4413 (тест); `recording.finalized` шайбе содержит `text`; спека `protocol/03 §3/§4.4` обновлена |
| P0 | Решение по языку зафиксировано; PINMAP.md заполнен по схеме и подтверждён на плате (R51 запаян, INT1 → GPIO8); ESP-IDF 5.5.4 + BSP собирают и прошивают пустой проект; `esptool flash_id` ок |
| P1 | I²C-скан: 0x6B (QMI), 0x80 (ES7210), 0x55 (BQ27220), 0x51 (PCF85063), тач; `06_mic_test`: 16 кГц stereo, MIC1 слева/MIC2 справы, RMS речи в цели, без клиппинга; INT1 QMI виден на GPIO8; wake из deep sleep по GPIO0, GPIO4, GPIO8 с корректным `wakeup_cause`; BQ27220: напряжение/ток/знак при USB и от батареи; решение по USB-детекту зафиксировано в `03` |
| P2 | Golden-фикстуры (сгенерированы крейтом) проходят host-тесты; с тестовым WS-сервером: hello/hello_ok, `capture.start` → валидные кадры (заголовок 20 Б побайтно, 1300 Б/кадр), `capture.stop` → `audio.end`; на батарее без `preferences.voice_commands` → `error audio_unavailable`; resume: `seq/first_sample` продолжаются, первый кадр `FIRST\|DISCONTINUITY`, отказ resume обработан тостом |
| P3 | UI: сектора mac/win, `zone.set`/`zone.updated` (в т.ч. `target_online=false`), mute (`hello_ok.muted` — истина), финал по `recording.finalized` показан 3–5 с, `status=failed` → экран ошибки; таймаут экрана 15 с |
| P4a (MVP) | Кнопка из deep sleep: полный промпт без потери начала, экран ≤300 мс, первый кадр ≤100 мс, WS готов ≤2.5 с (замеры в POWER.md); unsent ring 60 с (обрыв Wi-Fi 30 с при записи → промпт склеен, `gaps` корректен); при переполнении — drop-oldest + `DISCONTINUITY`; `sleep_buffer_timeout_ms` 10 с → тост «Промпт не сохранён»; ток: deep sleep < 1 мА (цель), замеры по состояниям; нет watchdog/перезагрузок за ночь; PSRAM свободно ≥2 МБ; dropped=0 при нормальной сети |
| P4b (после MVP) | WoM: подъём будит (EXT1 GPIO8, `STATUS1.WoM=1`), ложных пробуждений от печати/ходьбы нет за сутки, порог зафиксирован; no-motion → экран off → сон |
| P5a | Сквозные сценарии с реальным сервером и Mac: USB — команды «start prompt…end prompt», вставка в TextEdit, архив stereo FLAC; батарея — toggle, полный промпт; рестарт сервера — шайба корректно переподключается (4413/обрыв), отказ resume обработан |
| P5b | Сектор `win` + Windows-клиент: цель one-shot — Windows ПК, вставка, архив `win_mic` |
| P6 | Soak 24 ч на USB (нет утечек RSS/PSRAM, нет разрывов потока без причины), 50 циклов сон/пробуждение на батарее; RUNBOOK/POWER.md/PINMAP.md/knowledge обновлены |
| Windows W0–W5 | По `windows-client/04 §5` после правок W-01…W-06 |

---

## 10. Риски и что проверять первым на реальном железе

Топ-риски (по убыванию): (1) **USB-детект** без VBUS GPIO — может ломать D18 на заряженной батарее; (2) **wake-пины/R51** — если R51 не запаян, WoM-wake недоступен (кнопка/тач остаются); (3) **PSRAM в deep sleep** — потеря буфера при засыпании (политика 10 с уже в плане); (4) **токи платы** — цель <1 мА может быть недостижима из-за утечек (ETA6098, BQ27220, LCD); (5) **нагрузка на MacBook** от постоянного live-потока USB-шайбы (этап 0 пула); (6) **brownout** на Wi-Fi TX при низком заряде; (7) **контракт финала** (Ш-02) — до правки каждый промпт будет «потерен» на экране; (8) **рестарт сервера без 4413** — до правки С-01 шайба видит только обрыв.

Чек-лист bring-up (порядок):
1. P0: визуально/прозвонкой проверить R51 (0Ω) между QMI_INT1 и GPIO8; зафиксировать.
2. P1-1: I²C-скан; прочитать `WHO_AM_I` QMI8658A (0x0A → RevisionID 0x00? ожидаемый ID в регистре 0x00 = 0x05) — убедиться, что адрес 0x6B.
3. P1-2: `06_mic_test` — записать 5 с, выгрузить, проверить каналы/уровень/отсутствие клиппинга; измерить RMS речи на 0.3–1 м.
4. P1-3: обычный режим IMU, Any-Motion на INT1 → подтвердить прерывание на GPIO8; проверить, что INT2 не мешает (посадка на 3V3).
5. P1-4: deep sleep → wake по GPIO0 (кнопка) → `ESP_SLEEP_WAKEUP_EXT1`; повторить для GPIO4 (тач) и GPIO8 (Any-Motion, затем WoM по §3.2); убедиться в отсутствии мгновенных повторных пробуждений.
6. P1-5: BQ27220 — ток/напряжение при USB (положительный ток) и от батареи (отрицательный); при 100% заряда — проверить неоднозначность (Ш-06); протестировать USB-Serial-JTAG как индикатор USB-present.
7. P1-6: тайминги wake→экран, wake→первый кадр, wake→WS ready (записать в POWER.md).
8. P2: contract-тесты на golden-фикстурах; эмулятор сервера: fresh button → промпт; resume после обрыва; отказ resume.
9. P4a: замеры токов по состояниям; ночь в deep sleep (log wake_cause); brownout при ≤20%.

---

## 11. Результаты прогонов (факты `main` 5c1ccaf)

- `protocol/rust/voiceinput-protocol`: `cargo test --workspace` → 21 passed; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` → rc=0.
- `server`: `cargo test` → 61 unit + 2 http_limits + 10 mock_flows + 3 real_mlx + 1 supervisor = **77 passed, 1 ignored** (bench); fmt/clippy rc=0. Тесты запускались на портах `:0` с временными DATA; `real_mlx`/`supervisor` — против живого `mlx-audio.server` 127.0.0.1:8731 (только инференс, без перезапусков).
- `mac-client/src-tauri`: `cargo test --lib` → 90 passed; fmt/clippy rc=0.
- Живой сервер: `/health` на 127.0.0.1:8720 отвечает (`ok:true`, uptime ~2.4 ч); MLX `/v1/models` — 200.
- Схема/даташит/BSP: см. §0 и §3.1–3.2; Mac Studio не использовался; токены не читались и не печатались.
