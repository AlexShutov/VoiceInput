# План фоновой реализации VoiceInput после ревью Клода

Дата: 2027-01-02. Основание: `claude_plan_result/CLAUDE_REVIEW.md`, дельта-отчёт `CLAUDE_REVIEW_DELTA_RU.md` и все решения владельца, зафиксированные ниже. Все 15 блокеров и 32 вопроса OPEN QUESTIONS закрыты; фоновая работа ведётся без вопросов пользователю.

## 0. Реестр зафиксированных решений (источник истины для фоновых агентов)

### Блокеры

| ID | Решение владельца |
|---|---|
| MAC-01 | Состояние preview на каждый `prompt_id`; preview B удерживать до терминального исхода A (`text`/failed/cancelled); новый промпт начинает с пустого `inserted`, никогда не стирает чужой текст. |
| MAC-02 | Сброс состояния preview без Backspace на disconnect, wake, focus loss и любом terminal-статусе; на новом `prompt_id` ничего не стирать; хранить PID/время; поправить план 03 §3.5. |
| MAC-E1 | Полный фикс: `stream.pause()` в `close_raw` и `test_microphone`, `open_generation` в `RawChunk`, апгрейд cpal до ≥0.16. |
| HUB-1 + MAC-E2/E3/E5 | Один кусок: `replace_file(tmp,target)` (rename поверх, copy+rename fallback), legacy skip только для миграции; MAC-E2 — карта сэмплов по `stream_id`/сегменты до ухода из кольца/фиксация на StreamEnded; MAC-E3 — убрать upload всего кольца при ошибке среза (серверный 16 кГц остаётся); MAC-E5 — при `clipped` >~50 мс не грузить и `archive_ring_ms >= max_prompt_ms + pre_roll + 10 с`; плюс repair-pass расхождения хэша файла с `archive_sha256`. |
| ENG-01 | Overlap по таймштампам (~300 мс допуск) со span фразы; не удалять после полной фразы с этой стороны; тесты для финала и preview на все примеры. |
| VL-1 | До B3 замерить ошибку живых word timestamps (p50/p95 на размеченных WAV + delayed-delta mock 400 мс); использовать `transcribe_file` с `word_timestamps` на кольцевом срезе ~3 с для точного span-гейта и привязки слов к окнам. |
| VL-2 | `uncertain = hold`; резолв следующим окном или 3-секундным окном; если снова uncertain — политика по умолчанию `prior` (конфигурируемая `uncertain_policy`), prior в начале = owner, после чужого сегмента = foreign. |
| VL-3 | Хвостовое право-выровненное окно `[T−1.5, T]` на остановке; исход `insufficient` (промпты <1.5 с или речь < `min_speech_ms`) = **emit** со статусом `insufficient`; явно определить правило начала до первого окна; тесты T=0.6/1.4/2.49/10.49 с. |
| VL-4 | Единый гибрид: `enroll.begin` с опциональным `stream_id`; если поток открыт — временно отвести его под привязку; если потока нет — открыть обычный поток привязки. Общая логика ASR/прогресса, разные только обвязка жизненного цикла потока. |
| VL-5 | Хаб владеет `lock_enabled` на `(source_kind, device_id)` с `revision` в реестре/БД; шайба кэширует, шлёт флаг+revision в `hello`; побеждает старшая revision; тесты офлайн-переключения, рестарта хаба, обеих сторон. |
| VL-6 | Отложенное удаление на устройство: на `biometric.key` с удалённым `voiceprint_id` хаб отвечает `biometric.key.delete`, не регистрирует до ack; новый хаб без строки авторегистрирует. |
| VL-7 | Текст привязки 65–75 слов (4–5 коротких или 3 длинных предложения); пороги `min_speech_ms=15 с` / `min_read_seconds=20 с` из одной константы; конфиг-тест `words/3.0 >= min_speech_ms`; пилот с 3 читателями до B3; при `can_finish=true` активируется Done, остаток текста остаётся видимым. |
| PUCK-01 | Правило D-7: кнопка на USB работает и приоритетна над фразами; события кнопки шлются внутри открытого потока команд без второго `audio.begin`; убрать старые строки плана и USB early-return в хабе. |
| WIN-01 | Вариант (a): в режиме удержания правого Ctrl черновики показываются в HUD, печать в поле — после отпускания клавиши; живая печать остаётся для тапа/переключения. |
| WIN-02 | Перенести алгоритм Mac (`mark_submitted`, `effective_preview_text`, `take_for_final`, `sent_boundary_byte_index`) и его тесты в Windows-план/клиент. |

### Вопросы владельца

| ID | Решение |
|---|---|
| Q-01 | Закрыт через PUCK-01 (кнопка на USB по D-7). |
| Q-02 | Формат Клода: `down` / `up` с полем `gesture`; PTT — `down → up` без gesture; toggle — `down → up{gesture:"toggle"}` (no-op) → `down`; добавить `gesture` в `ButtonPayload` + фикстуру; старые `tap/tap` убрать. |
| Q-03 | `voice_listen_on_usb=false` по умолчанию; тумблер «Hands-free voice commands» в Settings шайбы шлёт `preferences.set`; явный `false` побеждает на любом питании; dim-индикатор микрофона при открытом потоке команд; слова про «local VAD» убрать или реализовать. |
| Q-04 | Офлайн-получателя сохранять без отката, помечать offline + предупреждение; при возвращении использовать его; хаб хранит `desired_client_id` отдельно от `pinned_client_id`; UI подтверждает по `selected_client_id`/ответу, откат только при ошибке/таймауте. |
| Q-05 | Пробуждение/hello шайбы только синхронизирует сохранённое желание и не меняет активную цель; цель меняет явный тап/выбор; resend после hello_ok только если локальный выбор новее (счётчик выбора) или действует `pin_on_return`. |
| Q-06 | Фиксированный порядок получателей по первой регистрации/`client_id`; online/offline не двигает сектора; модель шайбы тоже сортирует стабильно. |
| Q-07 | Закрыт через VL-2. |
| Q-08 | Замена ключа шайбы только после привязки/подтверждения: при смене `voiceprint_id` — `key_invalid{reason:"key_changed"}` + approve в панели Mac; при отсутствии ключа при активной строке — `superseded{reason:"device_key_absent"}` / `not_enrolled` + подтверждение для повторной привязки; чистая первая привязка без подтверждения. |
| Q-09 | Промпт без речи владельца: `ready` + пустой текст + `biometric.status="none"`; клиент очищает напечатанное превью (по finalized ready с пустым текстом или явному `text:""`); `live_fallback` только из owner-verified слов; архив сохраняется. |
| Q-10 | Как VL-5: хаб хранит желаемые `lock_enabled` и `archive_enabled` с ревизией в БД; шайба кэширует и отчитывается флагом+ревизией; старшая ревизия побеждает; переключатель в Mac работает при офлайн-шайбе. |
| Q-11 | Закрыт через VL-6. |
| Q-12 | Закрыт через VL-7. |
| Q-13 | При смене модели перевывести шаблоны из сохранённого `enroll.flac` на хабе, обновить реестр и дослать новый ключ шайбе с двухфазным подтверждением; старую модель держать до миграции всех источников; портативность «тот же хэш модели». |
| Q-14 | Полное удаление голоса везде: удалить `enroll.flac`, обнулить эмбеддинг/envelope в БД (оставить id и время), удалить копию с TF-карты (отложенно при офлайн-карте, как VL-6). У активного голоса запись хранится для Q-13. |
| Q-15 | Запись привязки копировать на карту **по умолчанию** (решение владельца); предупредить в диалоге; при отвязке/удалении голоса копию удалять. |
| Q-16 | Ack = запись+fsync+rename+read-back hash; Mac-копию удалять после проверки и **72 ч grace**; bulk-копии старых записей не удалять; диалог называет количество/объём и предлагает оставить копию; ack привязан к `sha256`; доставка ставится после upload оригинала/таймаута. |
| Q-17 | Дефолты: старые записи копировать только по явному запросу; тумблер архива на карту выключен; лимит свободного места `max(256 MiB, 5%)` + второй гистерезисный порог для возврата (например 7%). |
| Q-18 | Калибровка разово в разработке до G-Mac на открытых многоголосых датасетах (мужские/женские/похожие голоса), пороги прошиты дефолтами для всех Mac; пользователь делает только enrollment; числовые критерии G-Mac на датасетах. |
| Q-19 | Карта входит в G-Mac; добавить в B4 запускаемую CLI-утилиту `mock-puck` (эмулятор шайбы с виртуальной картой: вставлена/вынута/полна/недоступна) и использовать в G-Mac. |
| Q-20 | Строка «Clear archive» в Settings шайбы (видна только при `supported`, на LCD с картой), подтверждение удержанием, `onArchiveClear()`; очистка по epoch и списку доставок, не по часам шайбы. |
| Q-21 | Прочитанные слова — один светлый синий с контрастом ≥4.5:1 (например `#4F7DF0`, проверить расчётом), удалить `#1D4ED8`; текущее — самое яркое `#F2F6FF` + обязательное подчёркивание; непрочитанные `#9EDCFF`; юнит-тест WCAG в `ThemeProfile`. |
| Q-22 | Пока экран включён, движение акселерометра сбрасывает таймер бездействия (экран не гаснет, пока шайбу крутят в руках); гаснет после `screen_timeout` без движения/касаний/кнопки/речи; на батарее после погасания экрана сразу глубокий сон (`idle_sleep_timeout_ms` удалить); неподвижность на столе 2–5 с ускоряет экран-off; пороги калибруются на платах. |
| Q-23 | Версию ESP-IDF решить после сборки обеих плат на P0 и зафиксировать в одном месте (`idf_component.yml`/манифест), синхронизировать документацию. |
| Q-24 | Поддержать кириллицу в именах получателей: кириллический fallback-шрифт нужного размера для кольца; тест с русским именем. |
| Q-25 | При смене окна диктовку довести до конца без вставки в поле; текст положить в буфер обмена + уведомление; одно правило Mac/Windows. |
| Q-26 | Дельта-хвост на обеих ОС: финальная правка меняет только отличающийся хвост черновика; буфер/paste только для промптов без черновика; ack `unicode_typing`; тест «число Backspace = длине изменённого хвоста». |
| Q-27 | Windows-клиент делается последним, но сразу со всеми фичами, включая Voice Lock/W6: к его старту протоколы, сервер и Mac/puck готовы; отметку post-v1 не ставим. |
| HUB-18 | Кнопочный one-shot: выбранный онлайн → онлайн-клиент зоны шайбы → выбранный офлайн с предупреждением на шайбе перед записью; тесты трёх случаев. |
| HUB-20 | Выбор получателя на каждую шайбу (per-puck selection): маршрутизация учитывает выбранного этой шайбой; клиентские/глобальные правила связать с этим при проектировании; тест двух шайб с разными выборами. |
| MAC-52 | Замерить на Mac системный idle до/после синтетического нажатия; при подтверждённом сбросе вычитать собственные инъекции из активности пользователя. |
| VL-65 | U1 не блокирует старт B6; панели Voice Lock и Archive в B5 строить сразу на дизайн-токенах/компонентах U1. |
| PUCK-52 | Оставить название «Archive all dictations», добавить подпись двух состояний: «On: memory card in the puck. Off: this Mac». |

Дополнительно из PUCK-05/VL-58/VL-59/etc.: hands-free по Q-03; порог фразы disable с ключевым словом; fail-open notice; per-source lock display; `input_device` в `audio.begin`; карта `card_id` и ack по sha; модель и пороги per-source — см. соответствующие ID в CLAUDE_REVIEW.md.

## 1. Модель фоновой работы

- Один общий интеграционный поток от `main`; на каждый поток — отдельный git-worktree/ветка `agent/2027-01-02-<stream>`.
- Фоновые агенты работают автономно: вопросов владельцу не задают; спорные мелочи решают по реестру решений консервативно и записывают в отчёт.
- На каждую находку — отдельный коммит с ID в сообщении (`fix(server): ... (HUB-1)`), тест сначала падает, затем проходит; после изменения прогоняются все тесты компонента.
- Правило слияния: протокол/контракты → сервер → Mac → шайба → Windows; после каждого слияния интеграционный агент прогоняет общий набор тестов и синхронизацию плана.
- Файлы плана: канонический источник — `plans/**`; `claude_plan/full_plan/**` обновляется скриптом синхронизации/проверки (SIM-02), чтобы копии не расходились. Все решения выше внести в план до кода.
- Без секретов в логах/коммитах; конфиги менять с бэкапом; ничего не удалять из пользовательских данных.
- Команды проверки: `protocol` — cargo test крейта; `server` — `cargo test`; `mac-client` — `cargo test` в `src-tauri` и `npm test`/`npm run build`; шайба — host-тесты `tests/ui_host` и сборка IDF на обеих платах; Windows — тесты pure-logic + Windows CI.

## 2. Волна 0 — контракты, план, схема БД (блокирующая, один поток)

Задачи:
1. **Реестр решений и план.** Внести все решения раздела 0 в `plans/**` (и синхронизировать `claude_plan/full_plan/**`): исправить противоречия MAC-51/E70/E71/E73/E74, VL-2..VL-7/VL-8..12/VL-23/24/25/26/27/29/31/33/37/38/39/42/46/47/50/54/55/56/58/59/60/63/70..75, PUCK-01/02/05/06/09/13/14/15/16/17/18/19/20/21/22/23/24/25/26/27/28/29/30/31/32/33/34/35/36/37/38/39/.../52/56/82, WIN-01/02/03/04/07/08/09/10/11/12/13/14/16/17/20/21/22/23/25/26/27/28/30/31/32/37/39/40/42/43/46/47/48/49/53/67 etc. (полный перечень — в CLAUDE_REVIEW.md). Добавить скрипт проверки синхронности копий плана и тест.
2. **Протокольный крейт `protocol/`.** Добавить:
   - `#[serde(other)] Unknown` в серверные enum (`TargetReason`, `StopReason`, `Activation`, `SourceKind`, `DeliveryStatus`), `ErrorCode::Unknown` + `UnknownClient` (404), причины `manual_explicit`, `manual_puck_receiver`, `puck_priority`;
   - `PuckToServer::SelectTarget` с `source`, `server_caps.receiver_select`, таймаут pending 3 с (контракт);
   - `DeviceEntry`/`DevicesListPayload`, `devices`/`selected_client_id` в `hello_ok` puck, `selected` убрать, `revision` + scope `session_id`;
   - `muted`+`muted_changed_at`/revision в PuckHello; `power_source` в `battery`; `ButtonPayload.gesture` (`toggle`/`push_to_talk`), `hardware` как `HardwareKind` с legacy alias и `has_slot`;
   - `preview` с `revision` и `stable_chars`/`stable_words`; контракт `prompt.segment {prompt_id, revision}` (или эквивалент) для Enter посреди диктовки;
   - `input_device {id,name,transport}` в `audio.begin`; `enroll.text/progress` полные поля + `can_finish` + `enroll.cancel`, `enroll.approve{approved:false}`, `biometric.key.delete/deleted`, `archive.storage.*`/`archive.pending/ack` (payload `{delivery_id, sha256, size}`), `DELETE /api/v1/clients/{id}`, `GET /api/v1/devices`, роли чтения биометрии;
   - фикстуры на каждый тип/направление сообщений (включая `select_target`, `button`, `mute.set`, `battery`, `text.ack`, `activity`, `preferences.set`, `hello_ok` с devices, `enroll.*`, `archive.*`, ошибки) + тест «у варианта нет фикстуры»; фикстуры перегенерировать на `en` с одним UTF-8 примером.
3. **Схема БД/миграции (сервер, B1).** Упорядоченный раннер миграций (`MIGRATIONS: &[(u32, &str)]`, транзакции, отказ на более новой версии, бэкап перед миграцией): колонки `pucks.selected_client_id/pin_on_return/pinned_by/selection_counter`, `lock_enabled`/`archive_enabled` с ревизиями, `voiceprints` с envelope/моделью/порогами, `prompts` с `archive_path`/`asr_audio_path`/`processing`/gaps, `settings.layout_migrated`, данные карт/доставок (`card_id`), пороги per-source.
4. **Контракт mock-puck CLI** (описать в плане/сообщениях): эмулятор шайбы с виртуальной картой для G-Mac и тестов хаба.
5. **Согласовать тесты и команды**; gate волны: крейт протокола и фикстуры зелёные, миграции проходят на v1-фикстуре БД, тест синхронности плана зелёный, все решения отражены в плане.

## 3. Волна 1 — ядро продукта и новые блокеры (параллельные потоки после волны 0)

### Поток S1 — хаб, архив, HTTP, маршрутизация, конфиг, установка
- HUB-1 (серверная часть: `replace_file`, legacy skip, repair-pass) — вместе с клиентской частью MAC-E2/E3/E5 в потоке S3.
- HUB-2..HUB-8: миграция по `layout_migrated`, путь upload из `archive_path`, `processing`+пути до ASR, recovery/переочередь, ожидание фоновых финализаций в shutdown, tmp-дамп при ошибке архива, курсор Hermes.
- HUB-9..HUB-12, HUB-13..HUB-23: retention дневного файла, enum-фолбэк, `UnknownClient`, receiver-list, `select_target`/devices per-puck, `power_source`, per-puck selection (HUB-20), Q-04/Q-05/Q-06, HUB-18 (приоритет кнопочного one-shot), `voice_commands:false` побеждает (HUB-23), `pin_on_return`/desired/pinned, zone.reset, request_id, text.ack, disconnect-before-ack, pongs, bad_message, очереди/переполнение, conn_id, puck_priority, capabilities, языки, фикстуры, логи, path_rel, Range/If-None-Match, ошибки наружу, tmp upload, retention/cleanup, DB read/write pool, keep_awake, models fetch/hash, plist data dir, cursor fix, final DB fail, gaps metadata.
- HUB-28/29/30/31/32: дефолты `en`/фразы/`allowed_languages ["en"]`, миграция конфига по версии, install.sh (venv, pinned mlx-audio, patch, model, doctor), проверка TCC Docs/doctor, mDNS-сервис `_voiceinput._tcp`, WAV→FLAC нормализация (HUB-65), `/api/v1/devices`, endpoints B4 из biometric/02 в protocol/04.
- Убрать мёртвые ключи или реализовать (HUB-59), обновить runbook/scripts.
- Тесты: mock_flows/http_limits/migrations/config/install/doctor, интеграция с протоколом.

### Поток S2 — ASR-движок и команды (server engine/asr/audio)
- ENG-01 (overlap по timestamps) + ENG-02..ENG-13, ENG-15, ENG-19, ENG-22, ENG-23, ENG-29/30 (revision/stable, prompt.segment), ENG-31..ENG-65 по списку important→minor.
- `live_words + partial_words` snapshot для live fallback и shutdown; retry после рестарта MLX; формула таймаута `max(10s, duration/5)`; FSM Idle на FinalizeStarted; владение deadline; source_lost ветки; refresh по словам и watchdog по кадрам; `cmd_cursor_sample` advance и очистка окна; exact матчер без ложных английских срабатываний; сессия ротации/дисконтинуити; пустая запись → `cancelled empty_audio`; `tinyasr_cpu` reject/mock только явно; пример конфига на `en`; супервизор startup grace, not kill during job, restart limit, lsof, ротация логов, `notify_one`, adopted PID kill; `beamform` select/keep/interpolation/hysteresis; English WAV-фикстуры; тесты preview/`fail_final:true`/shutdown partial.
- Обновить `server/BENCH.md` и тесты при изменениях.

### Поток S3 — Mac-клиент: ядро (mac-client)
- Блокеры MAC-01/02 (состояние preview per prompt, удержание B, сброс без Backspace, PID/time, правка плана уже сделана в W0).
- MAC-E1 полностью (`pause`, `open_generation`, cpal≥0.16).
- MAC-E2/E3/E5 клиентская часть архива в связке с серверным HUB-1 (stream_id в карте, StreamEnded срез, отсутствие fallback всего кольца, clipped>50 мс, ring ≥ max_prompt+pre_roll+10с); MAC-E4 ограничение кольца idle pre-roll и очистка сегмента.
- MAC-03..MAC-15, MAC-17..MAC-28, MAC-30..MAC-40, MAC-43..MAC-52, MAC-E6..E16, MAC-E21..E23, MAC-E26..E29, MAC-E31..E73 по списку (important→minor): hotkey FSM/биты/собственные события/CaptureCancel/валидация/tap, pазные клавиши, Enter-listener независимо от хоткея, границы слов, last_target после инъекции, clipboard snapshot/типы/transient/лимиты, delta final, AX window/element focus, инъекция в отдельном worker, захват (error туда же в engine, default device listener, device change compare, permission check, transport Bluetooth, UID, post-roll/drain/flush, один ресемплер, delay_native 0/2), конфиг (миграции, неизвестные поля, токен trim/кириллица, один адрес ws→http_base, дефолт `en`, autostart проверка пути, single mutex, validate limits), ws (hello deadline, idle timeout, backoff, коды закрытия, reconnect при смене конфига, invalid UTF-8 бэкап), UI на английском, CSP/capabilities, logger/recent events, onboarding/permissions, archive retry cache, quit wait upload, autostart, HUD/menubar checkboxes, mic test, Range UI.
- Тесты: unit/mock WS/mock HTTP/инъекции с fake injector, замена cpal/бэкенд по MAC-E29.

### Поток S4 — Mac UI-панели (стартует после стабилизации ядра S3, или отдельный агент на ветке с rebase)
- Панели Voice Lock и Archive сразу на токенах U1 (VL-65), редизайн U1; teleprompter UI/reducer на фикстурах; enrollment orchestration (гибридный поток VL-4) и HUD-индикаторы; 72ч/read-back, диалог архива (Q-16), mock-puck интеграция позже (совместно с G-Mac); пустой ready стирает превью (Q-09); язык `en`.
- Вместе с потоком Voice Lock сервера — Gate G-Mac (см. волну 2).

## 4. Волна 2 — Voice Lock сервер B2–B4, Mac B5 и Gate G-Mac

Зависимость: волна 1 (server + Mac), контракты волны 0. Внутри волны можно параллелить измерение/датасеты и UI.

### Поток VL-сервер
- VL-1 замер ошибки и `transcribe_file` 3 с (`word_timestamps`) для span-гейта/окон; тест delayed-delta 400 мс.
- Гейтинг по решению VL-2/VL-3: hold→prior по умолчанию, 3.5 с резолв, хвост `[T−1.5,T]`, insufficient emit, правило начала, nearest-centre окно (VL-8), низкоречевые окна (VL-10), anchor на первой voiced фразе/pre-roll (VL-11), финальный remask (VL-12), PendingVerify (VL-16), команды threshold_cmd/min_speech (VL-17), auto-enter suffix (VL-18), latency budget/quick Enter (VL-19), live fallback owner-only и empty ready (VL-14/15), result fields/state checking (VL-21/22).
- Enrollment B3: текст 65–75 слов, пороги из константы, can_finish, AwaitingApproval/approve:false, cancel, таймауты/дисконнект, leave-one-out чанки, fuzzy-правила телепромптера, ASR worker независимо от preview, гибридный поток (`stream_id?`/два режима), pending_store, key_changed/approval, source_mismatch, envelope как TEXT, key absence, delete everywhere (ref+embedding+card copy), model update re-derive, registry thresholds per-source, disable phrase key word, fail-open notice, per-source lock display, input_device, card_id/epoch/ack.
- Архив B4: обе стратегии, push-back очередь (Q-16/Q-17/Q-19), лимит `max(256MiB,5%)` + гистерезис, диалог/fallback, backfill opt-in, Q-15 default copy ref (владелец), `mock-puck` CLI, HTTP endpoints, retention.
- Калибровка B3.5: скачать открытые голосовые датасеты (стриминг на диск, контроль RSS/swap), собрать тестовый набор (мужские/женские/похожие голоса), прогнать на Mac-микрофоне/модели/шумовых условиях, зафиксировать предварительные Mac-пороги и числовые критерии G-Mac (потеря owner-слов ≤3%, чужих пропущено ≤5%, команды ≥95% из 60); пользовательская калибровка не нужна. B7-план FAR/FRR (выборки/дистанции/шум).
- Тесты: mock flows owner/stranger, enrollment fixtures, disabled/delete/approve, archive strategies, race upload/delivery, thresholds.

### Поток G-Mac
- Собрать Mac B5 панели на токенах U1 + Архив + mock-puck; прогнать Gate G-Mac: живой сервер+модель на Mac-микрофоне, enrollment → enforcing, owner typed/foreign filtered, команды owner-gated, delete/disable, archive dialog/fallback через mock-puck. Ручные проверки Mac (микрофон, хоткей, вставка) — отдельный чек-лист для пользователя после фоновой работы.

## 5. Волна 3 — прошивка шайбы (P0–P8)

Стартовать после волны 0 (UI/каркас и часть железа могут начинаться параллельно серверным потокам, интеграция с сервером — после волны 2).
- Взять ветку `agent/2027-01-02-claude-review` с 102 файлами Part B (проверить наличие/получить из remote или восстановить по CLAUDE_REVIEW PART B); прогнать `tests/ui_host` (57 unit + 12 render) и адаптировать под решения: палитра Q-21, телепромптер PUCK-19, preview_text PUCK-21, раздельные состояния PUCK-22, `Clear archive` Q-20, подпись архива PUCK-52, кириллический fallback Q-24, изогнутые подписи PUCK-18, stable order PUCK-16/17, бит-фиксы железа.
- P0 — поднятие плат LCD-1.85B и AMOLED-1.75C: ESP-IDF (решить сборкой, один манифест), `partitions.csv` (NVS 64KB), pinmap-фиксы (GPIO5 подсветка, mic slot maps, QMI8658A CTRL1/CTRL7 биты, TE-пины при необходимости), сборка/прошивка, fake-I2C register тесты.
- P1 — аудио: ES7210/I2S stereo 16 кГц, gain 24 дБ по умолчанию, pre-roll, очередь, PSRAM кольцо с бюджетом (AMOLED таблица + XIP), partial display буферы, first sample ≤300 мс от GPIO0, замеры токов/кадров.
- P2 — сеть/протокол: WS клиент (`uri`, `ping_interval_sec=15`, `pingpong_timeout_sec=10`, reconnect off/manual), сообщения Q-02/PUCK-01/06/07/08/09/10/11/13/14/15/16/17..., `button` down/up+gesture, `select_target` per-puck, `devices.list`, mute/power_source, enroll/archive/biometric, 60 с backlog/ack, `resume_from_sample`, conflict retry.
- P3 — UI: MainScreen (волны, батарейный арк, кольцо получателей, gear), Settings (Voice Lock, archive toggle + подпись, Clear archive hold, mute, hands-free toggle Q-03, Back), Teleprompter (раскладка 22/28px, цвета Q-21, кириллица, Done по can_finish, Cancel/Retry секторы), ScreenRouter (запись из любого экрана → Main), `AppState::Enrolling`, BOOT на телепромптере = Done/ignore, preview_text 2 Гц под волнами, состояния lock/voice раздельно.
- P4 — питание/сон: движение держит экран (Q-22), один таймер экран→сон на батарее (удалить `idle_sleep_timeout_ms`), no-motion 2–5 с, кнопочный wake/экран/захват, AMOLED ≤1.5 с экран/аудио ≤300 мс, PRE_ARMED/WoM, короткие NVS-ключи ≤15, BLE без puck_token (bonding), батарея optional, AXP2101 external_power, BSSID/IP в RTC, `ui_task` на core 1, NVS commit вне активного стрима, gain/rms mapping, sdkconfig.
- P5 — Voice Lock на шайбе: enrollment гибридный поток, телепромптер, запись ключа в NVS 64KB с двухфазным подтверждением/очисткой, disable/unbind фразами, pending delete, Q-15 копия ref на карту по умолчанию, кириллица имён.
- P6 — карточный архив: state machine скачивания/записи temp→fsync→rename→read-back hash→ack `{delivery_id,sha256,size}`, ledger, card_id, clear по epoch/доставкам, лимиты/hysteresis, пауза во время промпта, `TfCardArchiveStorage`/`NoTfArchiveStorage`, 09-archive-card.md.
- P7 — AMOLED-плата: отдельный flavor, DisplayProfile, драйверы CO5300/CST9217/AXP2101/QMI8658C, TE, яркость арка 30–40% после 3с, no TF (скрытая строка архива), сборка/тесты.
- P8 — интеграция/приёмка: два flavor, host-тесты, soak (память/PSRAM/fps/без утечек), энергозамеры, все acceptance с числами (fps, PSRAM/internal RAM, ложные пробуждения, токи), PUCK-85 критерии, ручные проверки плат для пользователя.

Зависимости: P2/P5/P6 требуют контрактов волны 0 и серверных B1/B3/B4; UI/host-тесты можно делать раньше.

## 6. Волна 4 — Windows-клиент (последним, сразу все фичи)

Старт после готовности Mac+puck+server/протоколов и G-Mac/G-Puck (по решению Q-27 — полный набор фич).
- W0 скелет/трей/настройки: английские строки, `cfg(windows)` split чистой логики, Windows CI/машина сборки, WebView2 проверка до окна, NSIS/портативная сборка решение, `client_id` в `%LOCALAPPDATA%` (не roaming), DPAPI для токена, автозапуск.
- W1 WS/состояние/активность: все контракты волны 0 (enum/ошибки/pong/timeout/backoff/4403 и т.д.), две очереди control/audio (control never dropped), activity; решение MAC-52 для Windows не нужно.
- W2 WASAPI COM: event-driven shared mode, таблица HRESULT→CaptureError, смена/потеря устройства (commands: audio.end→ждать capture.start; hotkey отдельный stream_id), Bluetooth cold, warm policy/power requests, `pre_roll_ms=250` для commands `audio.begin`, MMCSS, watchdog/hotplug.
- W3 хоткей/фокус/live preview/инъекция: WIN-01 вариант (a) черновик в HUD до отпускания, WIN-02 алгоритм Mac для Enter, Q-26 дельта-хвост, Q-25 завершение без вставки+буфер при смене окна, свой marker `dwExtraInfo` для LLKHF_INJECTED, HWND/root+owner focus snapshot, HUD focusable:false/click-through, shell-окна исключить, clipboard allow-list/exclusion форматы (Win+V/облако), UIPI/OpenProcess правила, `press_id/hold_ms/tap/gesture` (Q-02), `GetTickCount64` wrap, COM RAII, один monotonic clock, WM_QUERYENDSESSION/logoff, Smart App Control подпись/документация.
- W4 архив: нативный формат до 2 каналов/96 кГц (downmix/resample), кольцо с cap и картой по stream/base/pre-roll/delay, upload latest/tail с заголовками X-Audio-Sha256/X-Client-Id и флагами archive_upload_expected/requested, retry кэша при старте, Q-16/Q-17 совместимость с хабом, лимиты.
- W5 UI/настройки/полировка: английские строки, тумблеры, архивная панель, тесты; WIN-16/17/20/26/28/31/32/35/36/37/38/39/40/42/43/44/46/47/48/49/51/53/59/67/... все defects/gaps/risks important→minor.
- W6 Voice Lock (полностью, т.к. Q-27): teleprompter reducer на общих фикстурах, гибридный enrollment, HUD-состояния lock/voice, удаление/отключение `win_mic`, archive UI, пороги per-source, обработка ошибок/cancel/approve.
- W7 приёмка: две Windows PC, RDP, Win+L/UAC, Bluetooth, два монитора/окна, Smart App Control, тесты с mock-сервером и Windows CI; ручные проверки Windows для пользователя.

## 7. Волна 5 — интеграция, регресс, документация

- Интеграционный агент после каждого merge: прогон всех тестов (protocol/server/Mac/ui_host/Windows CI), `replay_history` на английских фикстурах и реальной истории, проверка plan-sync, отсутствие секретов.
- Финальные ворота: G-Mac (с mock-puck), G-Puck (обе платы), G-Win; чек-лист ручных проверок пользователю (микрофон/хоткей/вставка на Mac, Windows; платы/карта/кнопка/экран на шайбе).
- Обновить `knowledge/*.md`, `SESSION_MEMORY.md`, `plans/PLAN.md`/решения, отчёты компонентов; слить ветки в `main` и push по методологии, короткие коммиты с ID находок.

## 8. Порядок запуска фоновых потоков

1. **Сразу:** W0 (контракты+план+миграции) — один агент; параллельно можно готовить датасеты/замер VL-1 (скрипты не зависят от кода).
2. **После W0:** S1 (хаб/архив), S2 (ASR/команды), S3 (ядро Mac) в отдельных worktree; S3 начинает с MAC-01/02 и MAC-E1, затем архивная связка с S1; S1/S2 не трогают чужие файлы, конфликты решает интеграционный агент.
3. **После слияния S1+S2+S3:** VL-сервер B2–B4 и Mac UI S4 (U1-токены) параллельно; G-Mac после обоих (mock-puck из B4).
4. **Параллельно с волной 2:** подготовка шайбы — ветка Part B, host-тесты, P0/P1; полная интеграция шайбы после стабильных контрактов B1/B3/B4.
5. **Последним:** Windows-агент W0–W7 после готовности Mac/puck/server; к нему приложить реестр решений и фикстуры.
6. **Постоянно:** QA/интеграционный агент и docs-агент; финальные ворота и отчёт.

Грубая оценка для фонового прогона: W0 — 1–2 дня; волна 1 — 2–4 дня параллельно; волна 2 (VL+Mac UI+G-Mac) — 4–7 дней; шайба — 5–10 дней (зависит от железа/плат); Windows — 4–7 дней; интеграция/документация — 1–2 дня. Оценки условные; главное — порядок зависимостей и независимые потоки.
