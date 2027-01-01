# review_r2_pass1_v2.md — ROUND 2, PASS 1 (v2, независимый проход) — архитектурный ревью: README + PLAN §1–§7

- Дата: 2027-01-01. Ревьюер: Kilo (GLM 5.4, Reasoning Effort = Max), ведущий архитектор-ревьюер плана Voice Lock.
- Вход: `Biometric log/glm_review/round2_part1_decisions_plan_core.md` (Part 1/4: `Biometric log/README.md` + `02_plan.md` §1–§7). Независимый проход: другие отчёты ревью в папке не использовались (только шапка формата). Сверки с репозиторием — точечные, по проверяемым фактам (полный список в §9).
- Пометки уверенности: **[C]** — подтверждено кодом (файл:строки); **[D]** — подтверждено документом/планом/конфигом; **[A]** — предположение/оценка, требует проверки.
- Verdict: **OK-WITH-FIXES**.
- Сводка: blockers **6** / important **24** / contradictions **14** / simplifications **15** / open questions: обязательных к решению пользователем **13**, второстепенных **8**. Обязательные правки помечены «ОБЯЗАТЕЛЬНО», улучшения — «РЕКОМЕНДАЦИЯ»; «риск» — не блокер.
- Суть в одном абзаце: архитектура (вся биометрия на хабе, per-device ключи, сегментный гейт, серверный alignment телепромптера, порядок сервер→Mac→шайба) неизменяемым решениям пользователя не противоречит. Но по коду: (1) текущий сервер **игнорирует кнопку шайбы на USB** — прямое противоречие D-7; (2) enrollment на источнике с активным commands-потоком **нереализуем** при текущем контракте (одна сессия захвата на Mac-клиенте, один `current_stream` в `ws.rs`); (3) направления/authority `biometric.disabled*` и правило «ключ устройства авторитетен» для push `biometric.key` допускают **обход голосового подтверждения**; (4) в ядре гейта два несовместимых правила для `uncertain`. Все блокеры — уточнения контрактов и правки сервера, не смена архитектуры.

---

[PASS 1 — ARCHITECTURE REVIEW: README + PLAN §1–§7]

## 1. ARCHITECTURE VERDICT & KEY DECISIONS

1. Биометрия целиком на хабе (модель, реестр, политика, гейты, пороги, alignment, политика архива); клиенты — UI/аудио/ключ. Противоречий с неизменяемым решением 1 нет. Подтверждено по коду: сервер уже связывает источник с соединением (`SourceKey` из `hello`, `server/src/ws.rs:316–346, 645–655`), имеет таймлайн со сдвигом `shift`, `record_start_sample`/`record_end_sample`, live- и final-слова — для сегментного гейта новых аудио-полей не требуется [C].
2. Per-device ключи в NVS + push на хаб — принято; правило «ключ устройства авторитетен» (§6) требует ограничения (BL-4), иначе это обход проверки замены из B-D23.
3. Сегментный гейт (1.5 s / 1.0 s, prefix-blocking) — принят; в тексте два несовместимых правила для `uncertain` (BL-6), не определён бюджет задержки выдачи и правило выбора окна (CX-8).
4. Серверный alignment телепромптера (T1–T10) — принят; нужно зафиксировать, какие события ASR питают alignment (только `Commit`-слова, не дельты/`Replace`), формат прогресс-снапшотов и формат фикстур (IM-8).
5. Порядок разработки (B1→B2→B3→B4 → B5 + Gate G-Mac → B6 → B7) — подтверждён; измеримых критериев G-Mac в §1–§7/README нет (IM-19).
6. Несоответствия «план ↔ текущий код» (все проверены): USB-кнопка шайбы игнорируется сервером (BL-1); enrollment поверх commands-потока невозможен (BL-2); `Activation::Enrollment` без явной ветки попадёт в путь «создать промпт» (BL-2); live-ASR для enrollment-потока зависит от `preview_enabled` (BL-2); у кнопочных промптов нет автостопа по тишине (IM-15); `power_source` обновляется только в `hello` (IM-15).
7. Документальный дрейф: `знания/сервер.md:51` и `план работы/protocol/03-ws-messages.md:427` утверждают, что USB-кнопка с приоритетом кнопки уже реализована — код этого не делает (BL-1, IM-20).

## 2. BLOCKERS

**BL-1. Сервер игнорирует кнопочные жесты шайбы на USB — прямое противоречие D-7/B-D16/§7.2–7.3.**
- Раздел: §7.2 «Button priority on USB», §7.3, B-D15/B-D16, README D-7.
- Факты [C]: `server/src/engine/mod.rs:3005–3008` — `if power == PowerSource::Usb { return; }` (комментарий «USB puck button never starts/affects recording»); `:2097–2103` + `:2207–2210` — свежий `audio.begin{activation:'button'}` от шайбы на USB помечается `passive_button` и промпт **не создаёт**; `:3049–3057` — `Down` действует только при отсутствии активной записи (нет «нажатие во время ambient-промпта останавливает его», нет «следующее нажатие при toggle-latch останавливает»); `:3058–3079` — любой `Up` с совпавшим `press_id` останавливает запись; поля `gesture` в крейте нет (`protocol/rust/voiceinput-protocol/src/msg.rs:674–701`) и сервер его не читает. `03-ws-messages.md:426` («Для шайбы на USB кнопочный override не используется… кнопка запись не запускает») противоречит `:427`/`:176`. Ключа `button_talk_on_usb` в сервере нет — это поле NVS прошивки (`план работы/device_s3/03-power-sleep-wake.md:121`) [D].
- Правка (ОБЯЗАТЕЛЬНО, B1+B3):
  1. В §7.2/§7.3 добавить явный перечень серверных изменений: (a) убрать безусловный `return` для USB в `handle_button_inner`; (b) убрать `passive_button` для USB — свежий button-поток шайбы создаёт промпт немедленно, как на батарее (сценарий «USB, но commands-потока нет»: шайба не выбранный источник / `voice_commands=false`); (c) `Down` при активном промпте этого источника: `started_by == Commands` → немедленная финализация (`pending_end_sample`, как стоп-фраза), `started_by == ButtonOverride` (toggle-latch) → стоп; (d) `Up` останавливает только при `gesture:'push_to_talk'` (или `hold_ms ≥ threshold`), при `gesture:'toggle'` запись продолжается; (e) `Tap` остаётся toggle-эквивалентом.
  2. B1: добавить в `ButtonPayload` опциональное `gesture: Option<String>` (`toggle|push_to_talk`) и фикстуру `puck_to_server_button.json` (down / up+toggle / up+ptt).
  3. Исправить `03-ws-messages.md:426` и `знания/сервер.md:51`.
  4. В §7.3 зафиксировать маппинг на провод: `down{press_id}` → старт; `up{press_id,hold_ms,gesture:'toggle'}` → продолжать (latch); `up{…,gesture:'push_to_talk'}` → стоп; `down` при latch → стоп; `down` во время ambient-промпта → стоп промпта; на USB при активном commands-потоке — `button`-override в том же потоке, без commands-потока — свежий `audio.begin{activation:'button'}`.
- Тесты (mock_flows): «USB puck, commands-поток, `down` во время commands-промпта → `recording.finalized`»; «`down` при latch → стоп»; «`up{toggle}` не останавливает, `up{push_to_talk}` останавливает»; «USB puck без commands-потока: `audio.begin{button}` → `recording.started`».

**BL-2. Enrollment на источнике с активным commands-потоком нереализуем при текущем контракте; новый `activation:'enrollment'` без явной ветки создаёт промпт.**
- Раздел: §5.1 (T4, T7), B-D19, правка к протоколу 02.
- Факты [C]: Mac-клиент держит **одну** сессию захвата — `mac-client/src-tauri/src/capture.rs:525–532`: `start_stream` при открытой сессии шлёт `error unexpected_message` «поток уже открыт»; при активном commands-потоке хоткей идёт как `button`-override (`app.rs:733–757`), иначе свежий hotkey-поток (`app.rs:768–785`). Сервер: один `current_stream` на соединение — `audio.begin` перезаписывает его, бинарные кадры атрибутируются последнему `stream_id` (`server/src/ws.rs:462–467, 779–784, 490–514`); `reconcile_capture` через cooldown 2 c повторно шлёт `capture.start` выбранному источнику (`engine/mod.rs` ≈1708–1765, `:3195–3196`); `error audio_unavailable` от источника переключает хаб на резервный источник. Новый вариант `Activation::Enrollment` в `audio_begin` проходит проверки `==` и попадает в ветку «Fresh button/hotkey stream: create prompt immediately» (`engine/mod.rs:2211–2234`); live-ASR для не-commands потока создаётся только при `preview_enabled` (`:2143–2145`); `match` в `activation_str` исчерпывающий (`:4413–4419`). При включённом `voice_commands_on_builtin_mic=true` [D: `знания/сервер.md:63`] commands-поток на Mac активен постоянно — это основной сценарий T7.
- Правка (ОБЯЗАТЕЛЬНО): в T4/T7 зафиксировать протокол приостановки commands на время привязки:
  1. `enroll.begin` принят → хаб помечает источник `enrolling` и исключает его из `effective_desired_source` (без фолбэка на другой источник и без повторного `capture.start`), шлёт источнику `capture.stop{reason:'commands_disabled'}` (существующее значение, чтобы старые клиенты декодировали; новый `StopReason` не добавлять — IM-1).
  2. Источник шлёт `audio.end` commands-потока, затем `audio.begin{activation:'enrollment', pre_roll_ms:0, enroll_id?}` (новое опциональное поле `AudioBeginPayload`, сейчас отсутствует — `msg.rs:608–623`).
  3. Хоткей/кнопка на этом источнике во время сессии блокируются локально (HUD «Идёт привязка голоса»); входящие `button`/свежие hotkey-потоки этого источника → `error conflict` (`details.reason:'enroll_in_progress'`).
  4. После `enroll.done` (любой статус) хаб снимает исключение, `reconcile_capture` возобновляет commands; паузу ~2 c в голосовых командах из-за cooldown зафиксировать как допустимую или обойти.
  5. B3: в `audio_begin` явная ветка `Activation::Enrollment` **до** создания промпта: нет `recording.started`, строки в `prompts`, роутинга/`text`/`preview`-broadcast, архива промпта, `CommandsMatcher`; live-ASR создаётся **всегда** (независимо от `preview_enabled`); отдельный enrollment-буфер с лимитом `max_read_seconds`.
  6. Для шайбы на USB — та же схема; для источников без commands-потока — сразу свежий enrollment-поток.
- Тесты: unit «`audio.begin{enrollment}` не создаёт промпт и не пишет в БД»; mock_flows «enroll на mac_mic при активном commands-потоке: `capture.stop` → `audio.end` → enrollment-поток → `enroll.done` → повторный `capture.start`»; «`button`/hotkey источника во время enrollment → `conflict`».

**BL-3. Направление/authority `biometric.disabled` (статус puck→hub) vs `biometric.disabled.set` (команда hub→puck): голосовое подтверждение отключаемо, нет reconciliation.**
- Раздел: §5.3, B-D24, README D-9, §7.6.
- Проблема [D]: в §5.3 переход хаба в `disabled_by_user` триггерится **сообщением шайбы** `biometric.disabled{disabled:true}`. Тогда любое `biometric.disabled{disabled:false}` (устаревший NVS, баг, спуф в LAN — `puck_token` общий, `device_id` самозаявлен в `hello` [C: `server/src/auth.rs:49–60`, `ws.rs:620–655`]) меняет состояние замка на хабе без фразы. Не определено, что авторитетно при расхождении реестр↔NVS (Mac-панель переключила замок шайбы, пока та офлайн; шайба при `hello` присылает старый флаг). В D-9 одно имя `biometric.disabled.set` используется и для действия Mac-панели (клиент→хаб), и для команды хаб→шайба.
- Правка (ОБЯЗАТЕЛЬНО):
  1. Авторитет гейтинга — реестр хаба; NVS шайбы — копия для экрана/офлайна.
  2. Отключение с экрана шайбы: puck→hub `biometric.test.begin{purpose:'disable_lock'}` → hub→puck `biometric.test.ready{enroll_id, phrase}` → шайба читает фразу → hub→puck `biometric.test.result{status:'ok'}` → **хаб** переводит источник в `disabled_by_user` и шлёт hub→puck `biometric.disabled.set{disabled:true, request_id}` → шайба пишет NVS и отвечает эхом puck→hub `biometric.disabled{disabled:true}` (только подтверждение, состояние хаба не меняет).
  3. Включение (ужесточение) принимать от шайбы без фразы: `biometric.disabled{disabled:false}` обрабатывается как запрос; `disabled:true` от шайбы принимается **только** при открытой/только что завершённой `ok` тест-сессии `disable_lock` этого устройства, иначе `error conflict{reason:'voice_confirmation_required'}`.
  4. Mac-панель: клиент→хаб — отдельное имя, например `biometric.lock.set{device_id?, disabled}` (для себя `device_id` опускается); хаб→шайба — `biometric.disabled.set`.
  5. Reconciliation при `hello`: хаб сравнивает реестр с отчётом шайбы (`hello.capabilities.biometric.disabled` или первый `biometric.disabled`) и при расхождении шлёт `biometric.disabled.set` со значением реестра.
- Тесты: «`biometric.disabled{disabled:true}` без подтверждённой тест-сессии → `conflict`, состояние не меняется»; «расхождение при `hello` → хаб шлёт `biometric.disabled.set`»; фикстуры `biometric_test_ready.json`, `biometric_disabled_set.json`.

**BL-4. Push `biometric.key` с иным checksum молча заменяет активный шаблон — обход проверки замены (B-D23).**
- Раздел: §6, B-D18, B-D23.
- Проблема [D]: §6: «device key is authoritative for puck source; hub updates/registers and logs the conflict (no Mac confirmation required)». Противоречит B-D23 (замена требует голосовой проверки или `enroll.approve`): замена шаблона достигается простым push ключа, минуя enrollment.
- Правка (ОБЯЗАТЕЛЬНО): в §6 зафиксировать правило приёма `biometric.key` для `(puck, device_id)`:
  - активной записи нет → auto-register (пороги = дефолты калибровки; `origin` — см. CX-3);
  - активная запись есть, checksum совпадает → идемпотентный no-op;
  - активная запись есть, checksum иной → принимается **только** если на этом соединении незадолго до push завершилась привязка (`enroll.done{status:'ok'}` с тем же `voiceprint_id`/checksum, окно напр. 60 c) или подтверждённый restore; иначе шаблон **не заменяется**, реестр без изменений, состояние замка `key_invalid` с `reason:'key_conflict'`, fail-open + уведомление «Голос на шайбе изменён — привяжите заново», лог.
- Тесты (mock_flows): «несанкционированный push ключа с иным checksum → реестр не изменился, `biometric.lock{state:'key_invalid'}`»; «push после `enroll.done ok` → замена»; «повторный push того же checksum → no-op».

**BL-5. `enroll.begin{session_id, source, device_id, replace}` — идентичность и `replace` задаются клиентом → cross-device привязка и обход проверки замены.**
- Раздел: §5.1 (T4), §5.2, B-D23.
- Проблема [D]: клиент/шайба сами указывают `source`, `device_id`, `replace`. Соединение с `client_token` может запросить привязку источника `puck`/чужого `device_id` (шаблон для чужого микрофона), а `replace:false` — обойти голосовую проверку замены. Сервер сегодня всегда берёт источник из соединения (`ws.rs:432–433, 748–749`) — новое сообщение не должно это нарушать.
- Правка (ОБЯЗАТЕЛЬНО): хаб проверяет `source`/`device_id` в payload на совпадение с `SourceKey` соединения (иначе `bad_message`); `replace` вычисляет **хаб** по реестру; `/ws/client` привязывает только `mac_mic`/`win_mic` себя, `/ws/puck` — только свой `puck`. Cross-device операции доверенного клиента — только белый список (IM-3).
- Тесты: «клиент шлёт `enroll.begin{source:'puck'}` → `bad_message`»; «`replace:false` при существующем шаблоне → проверка всё равно проводится».

**BL-6. Два несовместимых правила для `uncertain` в ядре гейта (B-D5 «prior=owner» vs §7.1 «foreign/uncertain words withheld»); не определены emission-правило и бюджет задержки.**
- Раздел: B-D5, §7.1, README D-6, §1 G3.
- Проблема [D]: §7.1: «window verdict owner / foreign / uncertain; prior = owner; 3 consecutive uncertain → 3 s window» и тут же «a word is emitted … only after its verdict is owner; foreign/uncertain words withheld». Реализуемо двумя противоположными способами: (i) uncertain разрешается по prior (после foreign-вердикта uncertain-слова удерживаются, в начале промпта выдаются) либо (ii) любые uncertain удерживаются. Исход для безопасности и полноты текста разный; «no hysteresis for text» противоречит наличию `prior`.
- Правка (ОБЯЗАТЕЛЬНО): записать точный алгоритм:
  1. `verdict(w) ∈ {owner, foreign, uncertain}`: `score ≥ threshold` → owner; `score < threshold − reject_margin` → foreign; иначе uncertain (имя `reject_margin` — как в §12).
  2. `resolved(w) = verdict(w)` при `verdict ≠ uncertain`, иначе `prior`; `prior` инициализируется `owner` на старте промпта и принимает значение последнего `resolved ≠ uncertain`. Тогда «uncertain words withheld» из §7.1 удалить: удерживаются только `resolved == foreign`.
  3. Emission (enforcing): слово выдаётся в `preview`/`text` только если `resolved == owner` и все ранее выданные слова предшествуют ему (prefix-blocking); удержанные слова повторно не выдаются, кроме final-ремаска граничных слов. В `advisory` выдаются все.
  4. Политика — явный параметр конфига `uncertain_policy = 'prior' | 'withhold'` (default `prior` по B-D5); запросить подтверждение пользователя (OQ-U1), т.к. `prior` после речи владельца пропускает чужую речь в «неуверенной» полосе (IM-24).
  5. Бюджет задержки выдачи: live-вердикт слова — по **первому завершённому** окну, покрывающему середину слова (CX-8); вердикт доступен не позднее `window_ms` после конца слова + 100 мс инференс; worst-case добавленной задержки preview ≤ 1.5 c. Зафиксировать в §7.1 и проверить тестом на тайминг-фикстурах.

## 3. IMPORTANT ISSUES / RISKS

**IM-1. Совместимость со старым хабом и расширение enum'ов (закрыть в B1).**
- [C] Неизвестные `type` сервер **молча игнорирует** даже при наличии `request_id` (`server/src/ws.rs:414–416, 731–733`), хотя `05-errors-conventions.md:61` допускает ответ `unknown_type` по `request_id`. Новый клиент/шайба против хаба без Voice Lock «зависнет» на `enroll.begin`/`biometric.lock.set` без ошибки.
- [C] serde-enum'ы без `#[serde(other)]`: `Activation` (`msg.rs:115–121`), `StopReason` (`:181–190`), `StartedReason` (`:123–132`). Старый хаб на `audio.begin{activation:'enrollment'}` ответит `bad_message` (явный отказ — приемлемо); старый клиент на `capture.stop{reason:<новое>}` получит ошибку декода и не остановит поток → причину остановки commands при enrollment брать существующую `commands_disabled`.
- Правка (ОБЯЗАТЕЛЬНО, B1): (1) `hello_ok.server_caps.voice_lock: Option<bool>` (default false) + биометрический снимок в `hello_ok`; клиенты/шайба при `voice_lock != true` не начинают `enroll.*`/`biometric.*` и показывают «Сервер не поддерживает Voice Lock»; (2) клиентские таймауты 3 c на все request-сообщения без ответа; (3) сервер отвечает `error unknown_type` с эхом `request_id`, если он был (мелкая правка сервера, соответствует 05); (4) правило добавления значений enum: новые значения — только в направлении источник→сервер (старый хаб даёт явный `bad_message`) либо в сервер→источник после обновления получателя.

**IM-2. Матрица направлений/имён новых сообщений (в §1–§7 направления не заданы, часть имён смешивает команду и эхо).**
- `biometric.key`: puck→hub (после `hello_ok` до `audio.begin`, после каждого изменения) — верно; `biometric.key{present:false}` — puck→hub отчёт; `biometric.read`: hub→puck запрос (fallback 1 c) → ответ `biometric.key` или `biometric.key{present:false}`.
- `biometric.key.delete`: в mermaid §3 — hub→puck, но в §5.3 ключ удаляет сама шайба, Mac-инициированное удаление — «future» → в v1 команду hub→puck убрать, пометить «future» (CX-5). Запись «`biometric.key.delete/ack`» — не имя сообщения: заменить на явный отчёт `biometric.key{present:false}` с эхом `request_id`.
- `biometric.disabled`: puck→hub статус/эхо (не команда); `biometric.disabled.set`: hub→puck команда; для клиента→хаб ввести отдельное имя (`biometric.lock.set{device_id?, disabled}`) — сейчас D-9 называет действием клиента имя команды хаба (BL-3).
- `biometric.updated` — упомянут в `знания/протокол.md:21`, в плане не определён → удалить или определить (SIM-6).
- `biometric.lock`: hub→источник (снимок после проверки ключа и при изменении) + в `hello_ok`; `biometric.state`: hub→источник во время промпта; `biometric.result`: hub→источник + целевой клиент.
- `biometric.test.begin{purpose}`: источник→hub (шайба или клиент); `biometric.test.ready{enroll_id, purpose, phrase?}`: hub→источник; `biometric.test.result{status}`: hub→источник.
- `enroll.begin`: источник→hub; `enroll.text`/`enroll.progress`/`enroll.done`: hub→источник; `enroll.finish`: источник→hub (по tap); `enroll.approve_required`: hub→клиенты зоны шайбы; `enroll.approve{approve:bool}`: клиент→hub (WS или HTTP, `client_token`); `enroll.approved`: hub→шайба + эхо одобрившему клиенту. Добавить путь отказа (`approve:false` → `enroll.done{status:'aborted', reason:'rejected'}`) — в плане только одобрение.
- `archive.storage.status`: puck→hub отчёт и hub→clients событие; `archive.storage.set`: клиент→hub запрос `{device_id, enabled}`; команда hub→puck на включение NVS-флага — отдельное имя (`archive.storage.enable{enabled}`), не то же `set`; `archive.pending`: hub→puck уведомление об очереди; `archive.pending.ack{delivery_id, sha256, status}`: puck→hub.
- Правка (ОБЯЗАТЕЛЬНО, B1/§8.1): таблица «сообщение | направление | request_id | идемпотентность | таймаут | коды ошибок» для всех перечисленных; каждое имя — ровно одна роль (команда или эхо).

**IM-3. RBAC и source-binding для новых WS/HTTP (матрицы в §1–§7 нет).**
- Факты [C]: роль = токен, токены общие на все устройства роли (`server/src/auth.rs:49–60`); `device_id`/`client_id` самозаявлены в `hello`; `/api/v1/status` доступен роли puck (`http_api.rs:63`).
- Правка (ОБЯЗАТЕЛЬНО, B1), матрица:
  - `/ws/puck` (`puck_token`): только свой `SourceKey`; может `biometric.key`, `biometric.key{present:false}`, `biometric.disabled` (эхо/запрос на включение), `archive.storage.status`, `archive.pending.ack`, `enroll.begin`/`enroll.finish`, `biometric.test.begin`; **не может** `enroll.approve`, `biometric.lock.set`, `archive.storage.set`, читать/менять чужие шаблоны (этих вариантов просто нет в `PuckToServer`).
  - `/ws/client` (`client_token`): доверенный — свой enrollment, `enroll.approve`, `biometric.lock.set` для себя и любой шайбы, `archive.storage.set`, списки/удаления, `biometric.test.begin{purpose:'check'}`; `biometric.key` с клиента не принимается, кроме случая явного restore (OQ-U4).
  - HTTP: `POST /api/v1/biometric/enroll/approve` — client; `GET /api/v1/biometric/voiceprints` (список источников и состояний замка, **без эмбеддингов**) — client; `DELETE …/voiceprints/{id}`, `POST …/devices/{id}/unbind`, `POST …/devices/{id}/lock` — client; `POST /api/v1/archive/storage/set|enable`, `POST /api/v1/archive/clear`, `GET /api/v1/archive/pending` — client; «verify» — только WS (`biometric.test.begin`), HTTP-эндпоинта нет; puck по HTTP — только delivery-scoped загрузки архива (backfill/push-back, Range) и существующий `/status`; hermes — только существующие GET, биометрических эндпоинтов нет, в `/prompts` допустим только `biometric.status` без эмбеддингов/checksum.
  - Любой payload `device_id`/`source` сверяется с `SourceKey` соединения (BL-5).

**IM-4. Семантика ошибок и статусов новых сценариев (нужна единая таблица в B1).**
- [C] Кода `busy` в реестре нет — есть `asr_busy` и `conflict` (`protocol/rust/voiceinput-protocol/src/error.rs:28, 38`); `conflict` уже означает «another prompt is in progress» (`engine/mod.rs:2123–2135, 2474–2481`) → «busy during prompt/finalization» для `enroll.begin`/`audio.begin{enrollment}`/`biometric.test.begin` = `error{code:'conflict', details.reason:'busy'}`.
- `enroll.finish` до минимума речи: `error{code:'conflict', details:{reason:'min_speech_not_reached', speech_ms, min_speech_ms}}` — **мягкая** ошибка, сессия продолжается (корректно: `conflict` = «состояние не позволяет операцию», HTTP-аналог 409; `validation_failed` хуже — параметр не невалиден). `enroll.done{status:'insufficient_speech'}` — только **терминальный** исход (авто-финиш/таймаут/обрыв с недостатком речи).
- `enroll.done{status:'failed'}` сопровождать `error:{code:'enroll_failed'|'storage_error'|'internal_error'}`; отдельный `error` параллельно с `enroll.done` не слать (CX-2).
- `enroll.approve` вне состояния ожидания/после таймаута → `conflict`; повторный → идемпотентный успех.
- `biometric.test.result.status ∈ ok|phrase_mismatch|score_low|insufficient_speech|failed|aborted{reason: timeout|busy|source_lost}` — терминальный для тест-сессии; «timeout keeps lock» = `aborted{timeout}`.
- `biometric.disabled.set` при отказе записи NVS → puck→hub `error{code:'storage_error'}`; хаб сохраняет своё состояние.
- `archive.storage.set` при `supported=false`/офлайн → `archive_storage_unavailable` (мягкая).
- Пороги: `purpose:'check'` сравнивает с `threshold`; `disable_lock`/`unbind`/проверка замены — с `threshold_cmd` (зафиксировать).
- `insufficient_speech` — статус, не код ошибки (в протоколе 05 он так и перечислен).

**IM-5. Каноническая форма `voiceprint.json` определена не до конца.**
- Раздел: §4.1, B-D22.
- Зафиксировать (ОБЯЗАТЕЛЬНО, B1 + тест-векторы Rust/C++): (1) `payload` — строка без пробелов, ключи в фиксированном порядке как в примере (или лексикографическом — выбрать одно), только ASCII, числа целые, без `\u`-эскейпов, `/` не экранируется; checksum = SHA-256 над **байтами UTF-8 строки payload после ровно одного JSON-разэскейпа** (serde_json экранирует только `"`, `\` и control-символы — C++-парсер должен дать тот же результат; шайба хранит конверт как есть и не пересериализует payload); (2) `audio_sha256` — что хешируется: декодированный PCM (моно 16 кГц s16le) эталонной записи, а не байты FLAC (энкодер не байт-стабилен между версиями/уровнями сжатия); массив или скаляр — выбрать одно (сейчас массив в примере, скаляр в B-D22 — CX-6); (3) `voiceprint_id` — формат (напр. `vp_<uuid v7 без дефисов>`), новый при каждой привязке; (4) форма `source` для Mac (`{kind:'mac_mic', device_id:<client_id>, hardware:null}`); (5) допуск нормы `|‖x‖−1| ≤ 1e-3`, конечность всех 512 компонент; (6) размер: 2048 B → base64 2732 символа; конверт ≈3.2–3.4 КБ < `MAX_JSON_MESSAGE_BYTES` 16 КиБ [C: `lib.rs:38`] — влезает.
- Тест: золотой вектор `protocol/fixtures/v1/voiceprint_key.json` + контрольные checksum в `tests/fixtures.rs` и в C++ host-тесте шайбы.

**IM-6. `hardware`, валидация модели на шайбе, CMVN.**
- `PuckHello.hardware` — свободная строка, текущее значение `waveshare_esp32s3_lcd185b` (`03-ws-messages.md:392`, `device_s3/05-network-protocol.md:28`) [D]; новый enum `lcd_1_85b|amoled_1_75c` (правка 01) — маппинг не зафиксирован. Правка (B1): таблица маппинга `waveshare_esp32s3_lcd185b` → `lcd_1_85b`, `waveshare_esp32s3_touch_amoled_1_75c`/BSP `esp32_s3_touch_amoled_1_75c` → `amoled_1_75c`; неизвестное → `archive_storage.hardware=false, reason:'unknown_hardware'`, hello не отклонять; `hardware` в ключе — информационное, не часть идентичности.
- «Puck validates … model» (§4.1, B-D22): шайба модели не знает — проверять только структуру (`dim == 512`, поля непустые), **не** имя/версию, иначе обновление модели на хабе «окирпичит» шайбы до перепрошивки (CX-11).
- `model.sha256` должен покрывать и CMVN-матрицу (kaldi `global_cmvn`), иначе смена препроцессинга не детектируется; строки `preprocessing:'fbank80_kaldi+cmvn'` недостаточно.

**IM-7. Пробелы жизненного цикла enrollment-сессии (T4/T5/T7).**
- «finish by tap or 1.5 s silence» (B-D19): пауза 1.5 c между предложениями естественна → преждевременный финиш `insufficient_speech`. Правка: авто-финиш по тишине только когда гейт уже выполним (≥ `min_speech_total_ms` и все 3 предложения `done`); иначе тишина > `enroll.stall_ms` (напр. 8 c) → подсказка «Продолжайте чтение», > `enroll.abort_silence_ms` → `aborted{reason:'stalled'}`.
- Таймауты: нет кадров > `enroll.inactivity_ms` → `aborted{reason:'source_lost'}`; общий лимит `max_read_seconds` есть (§12); обрыв WS → сессия чистится по таймауту, клиент локально считает её прерванной.
- Проверка замены (§5.2): в T1–T10 задачи нет — добавить T5a «replacement voice check первых ~5 c»; пока ждёт approval, пользователь **дочитывает** все предложения (без паузы на 5 c); при `enroll.finish` с неподтверждённым approval → состояние `AwaitingApproval`, таймаут 60 c → `aborted{reason:'approve_timeout'}`.
- Активация ключа: `enroll.done` → шайба пишет NVS → push `biometric.key` с тем же checksum; при отказе записи шайба шлёт `error voiceprint_invalid`/`biometric.key{present:false}` — определить реакцию хаба (`key_invalid` + «Голос не сохранён на шайбе», шаблон не откатывать — хаб авторитетен).
- Ресурсы: лимит live-ASR `max_live_sessions=2` [C: `config.rs`, `default_max_live_sessions`] — enrollment + один commands-поток укладываются; промпты других источников во время enrollment разрешить, того же источника — `conflict` (BL-2).
- `min_read_seconds=20` и `min_speech_ms=15000` — два разных минимума; «Готово» включается при `speech ≥ min_speech_total_ms && все предложения done` (CX-9).

**IM-8. Вход alignment и контракт прогресс-снапшотов/фикстур.**
- [C] `live_words` — append-only committed-слова (на `Commit`, `engine/mod.rs:3937–3946`, дренаж после 2000), `partial_words` заменяются на каждый `Partial` **и** `Replace` (`:3998–4004`); таймстемпы — оценки по контрольным точкам с компенсацией ~0.6 c и клампом к текущей позиции (`:4392–4411`) [D: `знания/сервер.md:85`].
- Правка (ОБЯЗАТЕЛЬНО, B1/B3): T3 питается только `Commit`-словами (опционально авторитетными снимками `Partial{preview_only:false}` для «current word»); `Replace`/дельты никогда не двигают счётчик прочитанных слов назад; `enroll.progress` — абсолютный монотонный снапшот `{enroll_id, sentence_index, words_read, current_word, sentence_done}` (не дельта), ≤10 Гц; редьюсер отбрасывает события с меньшим `words_read`/предложением.
- Фикстуры (B1): `protocol/fixtures/v1/enroll/text.json` + `enroll/progress_<case>.jsonl` (последовательность событий → ожидаемое состояние редьюсера) для кейсов T3 (нормальный темп, быстро/медленно, пропуск/повтор слова, ошибки ASR, ручной финиш); генерируются крейтом (`examples/gen_fixtures.rs`), используются TS- и C++-тестами (T9).

**IM-9. Спецификация quality gate неполная.**
- Зафиксировать: сегментацию речи (energy+ASR VAD → сегменты, склейка/нарезка на куски 1.5–5 c — с перекрытием или без, выбрать), `centroid = normalize(Σ dur_i·e_i)`, `self-consistency = cos(e_i, centroid)` по каждому куску (leave-one-out или нет — уточнить), порог `chunk_min_cos=0.55` для ≥90% кусков, иначе `inconsistent_speech`; защиту от вырожденного центроида (`‖Σ‖ > ε`). Тест: синтетические эмбеддинги → детерминированные `centroid`/`consistency` (unit + fixture).

**IM-10. Точность live-таймстемпов слов vs «guard ≤100 ms» для exact-span командного гейта.**
- [C]+[D]: live-слова — оценки (компенсация 0.6 c, кламп, склейенные токены вроде `промптатест` с пропорциональной границей — `знания/сервер.md:61, 85`); «± guard ≤100 ms not crossing neighbouring speech» (B-D6) на таких таймстемпах невыполним → span режет фразу или захватывает соседнюю речь → ложные отказы владельца в старте/стопе (основной UX на USB) либо пропуск чужой команды.
- Правка: для командного гейта span `[phrase.start − pad, phrase.end + pad]` с `pad = biometric.cmd_pad_ms` (напр. 200 мс), обрезанный по соседней речи, минимум `cmd_min_speech_ms=500`; логировать score; B7 — отдельная калибровка `threshold_cmd` на коротких span (вход 0.9–1.6 c vs окно 1.5 c); критерий: на replay-фикстурах владелец ≥99% принятых стартов, чужой старт 100% отклонён.

**IM-11. Снимок состояния замка на промпт, истечение `pending`, реестр при отсутствии ключа.**
- Не определено, что происходит при изменении состояния **во время** промпта (push ключа, отключение из Mac-панели, падение worker'а). Правка: при `recording.started` фиксируется snapshot `{state, mode, voiceprint_id, checksum}`; изменения применяются к следующему промпту; падение worker'а mid-prompt → остаток промпта fail-open, `biometric.result{status:'error'}`; `biometric.result` включает snapshot для аудита.
- `pending` истёк, ключ не пришёл: для этого промпта fail-open без изменения реестра, повтор `biometric.read`; состояние замка — `error{reason:'key_pending_expired'}` до получения ключа (CX-10).
- Шайба сообщает «ключа нет», а в реестре есть активная запись (после USB-wipe): правило отсутствует. Рекомендация: хаб деактивирует запись (`superseded`, `reason:'device_key_absent'`), состояние `not_enrolled`; подтвердить — OQ-U2/OQ-U13.

**IM-12. Исход «нет речи владельца», отменённые промпты, соответствие live- и final-слов.**
- Сегодня пустой транскрипт → `failed` («empty transcript») с маркером `[не распознано: …]`; слова без таймстемпов синтезируются пропорционально (`engine/finalize.rs:438–449, 264–266`), при сбое финала — live-fallback (`:165–174, 208–243`) [C]. План требует `status none`, пустой текст, маркер `[нет речи владельца]`, архив сохранён — но не задаёт `PromptStatus`/поведение Hermes/клиента (OQ-U3). Рекомендация: `status:'ready'`, `text` пустой/null, `metadata.biometric.status='none'`, `text`-сообщение не шлётся, пустой текст в FTS не пишется; Mac-клиент показывает нейтральный HUD.
- Отменённые/`empty_audio` (<150 мс [C: `config.rs:45–47`]) промпты: `biometric.result` не шлётся — зафиксировать.
- Final-ремаск: final-слова отличаются от live (beam=4 vs greedy) — задать правило наследования по перекрытию времени с окнами-вердиктами + prefix-правило; при синтезированных словах/`live_fallback` — оставить live-маску (в плане только «>40 segments»).

**IM-13. Область доставки биометрических событий.**
- [C] `state`/`recording.*`/`target` рассылаются всем клиентам и шайбам (`broadcast_both`, `engine/mod.rs:929–932`). `biometric.state/result/lock` и `enroll.*` слать «всем» нельзя: прогресс привязки и owner/foreign-состояние микрофона Mac не нужны другим шайбам. Правка: `enroll.*`, `biometric.state` — только соединению источника; `biometric.result` — источник + целевой клиент; `biometric.lock` — источник (для панели Mac — через HTTP-список, IM-3); `enroll.approve_required` — клиенты зоны шайбы.

**IM-14. Схема БД и миграция 002 (до кодирования B2/B4).**
- Факты [C]: `schema_migrations`, `pucks.hardware TEXT`, `prompts.metadata_json/warnings_json`, KV `settings`, FTS `prompts_fts(text)` (`server/src/db/migrations/001_init.sql`).
- Правки: `voiceprints` — добавить `disabled`/`enabled` (состояние `disabled_by_user` ≠ `active=0`, который означает superseded), `created_at_ms/updated_at_ms`; **частичный уникальный индекс** `(source_kind, source_id) WHERE active=1` для инварианта B-D3 «ровно один активный»; `origin` — либо убрать (CX-3), либо enum `enrollment|device_key|restore`; при удалении обнулять `embedding` (приватность), строку оставить для аудита. `puck_deliveries` — `UNIQUE(prompt_id, asset)`, `attempts`, `last_error`, `created_at_ms/acked_at_ms`, лимит очереди (IM-18). `archive_settings` → существующий KV `settings` (SIM-3). `prompts.archive_location` и биометрическая сводка → `metadata_json` (SIM-4). Миграция `002_biometric.sql` + тест `schema_version()==2` и апгрейд рабочей БД.

**IM-15. Кнопка/питание: рантайм-пробелы и владение настройками.**
- [C] Автостоп по тишине (`auto_stop_on_silence_ms`) применяется только к `StartedBy::Commands` (`engine/mod.rs:3637–3651`) — кнопочный toggle-промпт без остановки живёт до 5 минут. §7.3 «Max duration/silence limits apply (values TODO)»: определить `button_auto_stop_silence_ms` (напр. 60 c) и зафиксировать, что для `Fresh`/`ButtonOverride` его нужно добавить.
- [C] `power_source` обновляется только в `hello` (`engine/mod.rs:1388, 1410`); `BatteryState` без `power_source` (`msg.rs:373–380`) — переход USB↔батарея без реконнекта для хаба невидим, хотя от него зависят `passive_button` и политика `capture.start`. Правка: опциональное `power_source` в `battery` (или отдельный статус) и обновление записи шайбы.
- §12 `[button] ptt_threshold_ms/button_talk_on_usb` размещены в **серверном** конфиге, хотя это настройки NVS прошивки; серверу они не нужны (он обрабатывает события) → убрать из серверного конфига или пометить «документация дефолтов NVS»; серверный `dictation.button_long_press_ms` (`config.rs:485, 512`) удалить как устаревший (B-D17; `знания/сервер.md:55` уже называет его устаревшим).

**IM-16. Полнота §12 относительно параметров, упомянутых в §1–§7, и коллизии имён.**
- Отсутствуют в §12: длинное окно 3 c (`long_window_ms`) и `uncertain_streak=3` (B-D5); `uncertain_policy` (BL-6); лимит сегментов для ремаска (40); `cmd_guard_ms`, `cmd_min_speech_ms=500`, `cmd_pad_ms` (B-D6/IM-10); `replace_check_ms≈5000`, `approve_timeout_ms=60000` (§5.2); длительности «Проверить голос» 5–8 c и таймаут тест-сессии; `finish_silence_ms=1500`, stall/abort-таймауты (IM-7); `read_fallback_ms=1000`, `pending_deadline_ms≈1500` (B-D4); троттлинг `biometric.state`; `[biometric.model] path/sha256/threads=1` (B-D2); допуски `norm_eps/dim` (можно константами).
- Коллизии: `min_speech_ms` в `[biometric]` (800) и в `[biometric.enrollment]` (15000) — переименовать enrollment-ключ в `min_speech_total_ms`; `threshold/reject_margin/threshold_cmd` одновременно в конфиге и в реестре per-voiceprint — задать приоритет (строка реестра инициализируется из конфига при привязке; B7 обновляет конфиг-дефолты и существующие строки — либо упростить, SIM-2).
- Прочее: `archive.mode='auto'` — третье значение vs `mac_local|puck_card` (CX-7); `strict_segment_gate` + `diagnostic_advisory` — два переключателя одной семантики (SIM-12).

**IM-17. Приватность эталонов и тест-аудио.**
- Эталонная запись владельца (фиксированные фразы) хранится в `$DATA/biometric/ref/…` и в `puck_card` на TF; при «Удалить голос»/unbind не сказано, удаляются ли эталоны (хаб + TF + записи очереди). Аудио сессий `disable_lock`/`unbind` — готовый материал для replay (anti-spoofing — non-goal, но хранить его не нужно). Правка (ОБЯЗАТЕЛЬНО): эталоны удаляются вместе с шаблоном везде (включая delivery-запись на удаление в `puck_deliveries`); аудио тест-сессий отключения/отвязки не архивируется и не пишется в ref (транзиентно); права 0600 на `voiceprint.json`, ref-файлы и БД.

**IM-18. `archive_storage.supported`: кто вычисляет; рост очереди `puck_deliveries`.**
- B-D26/D-10: `supported` = hardware && card && writable FAT32 && probe && free ≥ min; порог `min_free_bytes` лежит в серверном конфиге (§12), а факты знает шайба. Правка: шайба репортит факты (`hardware, card_present, mount_ok, writable, fs, free_bytes, total_bytes, probe_ok`), `supported` вычисляет **хаб** (либо хаб передаёт порог шайбе) — выбрать одно; диалог «supported false→true» инициируется хабом по факту изменения.
- В `puck_card` «all sources queued»: промпты с Mac-микрофона копятся, пока шайба офлайн → нужны `archive.max_pending_bytes`/`max_pending_items` и политика при превышении (остаться в `mac_local` для новых / выбросить старейшие с warning) — иначе бесконтрольный рост.

**IM-19. Gate G-Mac без измеримых критериев.**
- В README критерий один («замок проверен end-to-end на микрофоне Mac»). Правка: чек-лист: enrollment через телепромптер ≥15 c речи; владелец ≥95% слов выдано, добавленная задержка preview ≤ бюджета (BL-6); чужой голос ≥90% слов удержано, `status none|partial`; смешанная речь: чужой → red, владелец возобновил → green + текст продолжается; старт/стоп владельца ≥19/20, чужие 0/20; disable/delete per-device; fail-open при отсутствии модели; архив-режим и fallback; старый хаб без `voice_lock` → корректное сообщение.

**IM-20. Документальный дрейф для синхронизации в B1.**
- `знания/сервер.md:51` (USB-кнопка «реализована» — нет); `03-ws-messages.md:426` vs `:427/:176`; `05-errors-conventions.md:3` (список B1-кодов не совпадает с планом: `voiceprint_required` — future, `enroll_failed` — уточнить применение); `знания/протокол.md:21` (список сообщений: `biometric.updated`, `archive.storage.changed`, `archive.cleared` в §1–§7 не определены); `знания/сервер.md:55` (`button_long_press_ms` устарел, но принят конфигом).

**IM-21. Идемпотентность, таймауты, корреляция новых сообщений.**
- [C] Ошибки движка не эхируют `request_id` (`send_error_to_source`, `engine/mod.rs:934–938`; команды в engine — fire-and-forget `:382–408`). Правка (ОБЯЗАТЕЛЬНО, B1): для request-сообщений либо протянуть `request_id` в `EngineCmd`, либо коррелировать через `details.enroll_id`; таблица идемпотентности: `enroll.begin` с тем же `enroll_id` → вернуть текущее состояние без рестарта, с иным при активной сессии → `conflict`; `enroll.finish` после `done` → игнор; `enroll.approve` повторно → успех; `biometric.key` тот же checksum → no-op; `biometric.disabled.set`/`archive.storage.set` идемпотентны по значению (как `mute.set` в 05 §5).
- `session_id` в `enroll.begin`/`audio.begin` конфликтует по имени с `hello_ok.session_id` (идентификатор WS-соединения) → переименовать в `enroll_id`; идентификатор генерирует источник (UUID v4), хаб проверяет уникальность.

**IM-22. Планирование ONNX-worker'а и бюджет задержек (риск).**
- B-D2: один worker, 1 поток. Пакетное эмбеддингирование кусков enrollment (~40 кусков × 28 мс ≈ 1.1 c [A]) может задержать командный гейт (старт-фраза → старт промпта). Правка: приоритеты очереди worker'а: командный гейт > сегментный гейт > enrollment/тест; куски enrollment обрабатывать инкрементально по мере речи; бюджеты: командный вердикт ≤150 мс, сегментный ≤100 мс после закрытия окна; метрики в `/status`.

**IM-23. Политика обновления модели (риск, не блокер).**
- При смене модели/препроцессинга все ключи → `model_mismatch` → fail-open для всех устройств и повторная привязка. Мультиверсии моделей — улучшение (не блокер); зафиксировать: манифест модели с sha256 (ONNX + CMVN), `model.version` в ключе, документированная процедура «обновление модели = re-enroll всех устройств», уведомление на панелях.

**IM-24. Смешанная речь, окно 3 c, `prior` (риск для B7).**
- Окно 1.5 c с речью владельца и чужой одновременно даёт промежуточный score → `uncertain` → при `prior=owner` чужая речь сразу после владельца может быть выдана (утечка), при `withhold` теряются слова владельца после чужого. Окно 3 c имеет другое распределение score → свой порог или усреднение двух 1.5-окон. Правка: B7 обязан включить тесты смешанной речи/перекрёстных разговоров для обоих микрофонов; результаты — в `BENCH.md`; решение по `uncertain_policy` — за пользователем (OQ-U1).

## 4. CONTRADICTIONS / UNSUPPORTED ASSUMPTIONS

- **CX-1.** B-D21/README D-5: «thresholds (`threshold`, `threshold_cmd`) … Placeholders 0.40/0.05» читается как `threshold_cmd=0.05` (гейт фактически выключен). §12 [D] даёт `threshold=0.40, reject_margin=0.05, threshold_cmd=0.40`; §7.1 использует безымянный `margin`. Правка: в B-D21 и D-5 перечислить все три значения и имя `reject_margin`; инвариант `threshold_cmd ≥ threshold`.
- **CX-2.** `busy` одновременно статус `enroll.done` (B-D19, T4) и отказ «busy during prompt/finalization»; протокол 05 добавляет код `enroll_failed` при статусе `failed`. Правка: убрать `busy` из статусов `enroll.done`; отказ — только `error conflict{reason:'busy'}`; если промпт начался во время сессии — `aborted{reason:'prompt_started'}`; `enroll_failed` — только внутри `enroll.done.failed.error`/HTTP (IM-4).
- **CX-3.** §6 использует `origin:'device_key'`, тогда как B-D18 удалил `origin/parent/transferred_*` lineage, а §4.4 не имеет колонки `origin`. Правка: либо убрать `origin` полностью, либо оставить минимальный enum `enrollment|device_key|restore` как диагностический (не lineage).
- **CX-4.** «Self-contained and cryptographically validated» (D-3, B-D18), «any hub validates cryptographic envelope» — SHA-256 checksum даёт целостность, не подлинность (ключ можно подделать); защита опирается на доверенную LAN + токены. Правка: переформулировать; в non-goals явно добавить «подпись/аутентификацию ключа».
- **CX-5.** Mermaid §3: `WS -->|biometric.key.delete| PK` (hub→puck) — в v1 не существует: §5.3 ключ удаляет шайба, Mac-инициированное удаление — future. Правка: убрать стрелку или пометить «future (B6+)»; отчёт шайбы — `biometric.key{present:false}`.
- **CX-6.** B-D22: `audio_sha256` (скаляр) vs пример §4.1 с массивом; объект хеширования не назван. Правка: одно значение — sha256 декодированного PCM эталона (IM-5).
- **CX-7.** Имена режимов: §4.2 `prompts.archive_location` (`mac|puck`), B-D26/§4.4 `mac_local|puck_card`, §12 `archive.mode='auto'`. Правка: один enum эффективного режима (`mac_local|puck_card`); `auto` — только значение политики в конфиге; `archive_location` — те же значения.
- **CX-8.** §7.1 «choose **latest** window covering word midpoint»: для live-выдачи «latest» неизвестен, пока не закроются следующие окна (перекрытие 500 мс) → +1 c задержки. Фраза «shifted full-length until first window» не раскрывает head/tail. Правка: live — первое завершённое окно, покрывающее середину слова; final-ремаск — последнее; окна `W_k=[t0+k·hop, t0+k·hop+1500)`, `k=0..K`, `K=floor((T−1500)/hop)`; если последний регулярный window не доходит до `T` — хвостовое окно `[T−1500, T)`; при `T<1500` — одно короткое окно при `speech ≥ min_speech_ms`, иначе `insufficient`. Здесь `t0 = rec.record_start_sample`, `T = record_end_sample` (существуют: `engine/mod.rs:2428, 2554, 2663–2664, 2810–2811` [C]); pre-roll = первые `pre_roll_ms` записи (`audio.begin.pre_roll_ms`/`cfg pre_roll_ms_*`; флаг `PRE_ROLL` сервером не используется [C]) — новых полей протокола не требуется; опционально добавить `pre_roll_ms` в `recording.finalized` для отладки клиентов.
- **CX-9.** «≥15 s speech» (D-4/B-D19) vs §12 `min_read_seconds=20` + `min_speech_ms=15000`; T6 «Готово after min time» — какой минимум? Правка: одно условие «Готово»: `speech_ms ≥ min_speech_total_ms && все предложения done`; `min_read_seconds` убрать (SIM-13).
- **CX-10.** B-D4 «pending … then fail-open **error** if none» vs §6 «no key → fail-open» vs §7.6 (состояния `not_enrolled`/`error`/`key_invalid`): какое состояние после дедлайна? Правка: после дедлайна — `error{reason:'key_pending_expired'}` (fail-open), реестр не меняется; при отчёте «ключа нет» — `not_enrolled` (+ правило IM-11); при невалидном ключе — `key_invalid`.
- **CX-11.** §4.1/B-D22 «puck validates … model» — шайба не располагает моделью и не может проверить имя/версию/препроцессинг. Правка: см. IM-6 (только структурная проверка).
- **CX-12.** §4.2 «DB/FTS/Hermes unchanged» — неверно: §4.4 добавляет таблицы/колонки, B-D25 меняет семантику текста для Hermes (фильтрованный текст, маркеры). Правка: «схема промптов не меняется (биометрия — в `metadata_json`); текст для Hermes = отфильтрованный текст владельца, `biometric.status` в DTO».
- **CX-13.** Дефолтные фразы (§12, 34 слова) при чтении «once» дают оценочно 11–17 c речи [A] — на границе `min_speech_ms=15000`; быстрый чтец → `insufficient_speech`. Правка: удлинить фразы до ≥45–50 слов или снизить минимум до 12 c; проверить на 3 реальных чтениях в B3 до G-Mac.
- **CX-14.** T4 «Idle→Reading→SentenceDone→Finishing→Done/Error/Aborted» vs B-D19 (`failed`, не `Error`; 3 предложения, а `SentenceDone` одно; нет состояния ожидания approval из §5.2). Правка: `Idle → Reading ↔ SentenceDone(i) → Finishing → (AwaitingApproval) → Done|Aborted`; `failed` — атрибут `Done`, не состояние.

## 5. OVERENGINEERING / SIMPLIFICATIONS

- SIM-1. `purpose?` (опционален, но значение одно — `biometric_key`) и двойной `schema` (конверт + payload): оставить один `schema` в payload, `purpose` сделать обязательным с одним значением или убрать.
- SIM-2. Пороги per-voiceprint в реестре для одного владельца и ≤3 типов источников избыточны: хранить `threshold/reject_margin/threshold_cmd` per `source_kind` в конфиге, в реестре — только nullable-override.
- SIM-3. Таблица `archive_settings` → существующий KV `settings` (`001_init.sql`).
- SIM-4. `prompts.archive_location` и биометрическая сводка → `metadata_json` (без `ALTER TABLE`).
- SIM-5. NVS-флаг `enrolled` избыточен (наличие blob `biometric.key` = enrolled) — убрать.
- SIM-6. `biometric.updated`, `archive.storage.changed` как отдельные события не нужны: достаточно `biometric.lock`/`archive.storage.status` (hub→clients) и снимка в `hello_ok`.
- SIM-7. `biometric.key.delete/ack` → один отчёт `biometric.key{present:false}` с `request_id`; hub→puck `biometric.key.delete` — future.
- SIM-8. Проверка замены (§5.2), disable/unbind (§5.3) и «Проверить голос» — один сервис фраз-тестов хаба (`biometric.test` + сегментный верификатор), без отдельного кода «первых 5 c».
- SIM-9 (альтернатива BL-2, решить до B1). Для источников с активным commands-потоком enrollment можно вести **внутри** того же потока (сессия по диапазону времени, отдельный буфер) — без `capture.stop`/`audio.end`/cooldown/повторного `capture.start`; свежий `audio.begin{activation:'enrollment'}` оставить источникам без commands-потока. Меняет правку протокола 02.
- SIM-10. `hello.capabilities.biometric` — минимально `{key_present: bool, disabled: bool}`; checksum в hello не нужен (его несёт `biometric.key`).
- SIM-11. Локальный `voiceprint.json` на Mac — резервная копия без restore-пути в v1 (явный non-goal): тогда `/ws/client` не принимает `biometric.key`, меньше контрактов (OQ-U4).
- SIM-12. `strict_segment_gate` и `diagnostic_advisory` — один переключатель `mode` (`enforcing|advisory`), как в B-D20.
- SIM-13. Убрать `min_read_seconds` (достаточно `min_speech_total_ms` + `max_read_seconds`).
- SIM-14. Новые коды ошибок — только `voiceprint_invalid` и `archive_storage_unavailable`; `busy`/`insufficient_speech` кодами не делать, `enroll_failed` — только внутри `enroll.done.failed.error`.
- SIM-15. Не вводить `HubState::Enrolling` и новый `StopReason`: enrollment — per-source сессия вне `state` хаба, остановка commands — существующим `commands_disabled`.

## 6. OPEN QUESTIONS

**Обязательные к решению пользователем (до/во время B1):**
- OQ-U1. Политика для `uncertain`: оставить `prior=owner` (B-D5, риск пропуска чужой речи после владельца) или `withhold` по умолчанию (BL-6, IM-24)?
- OQ-U2. Правило приёма push `biometric.key` с иным checksum: принять предложение BL-4 (замена только после `enroll.done ok`/restore, иначе `key_invalid{key_conflict}`)? И что делает реестр, когда шайба сообщает «ключа нет» при активной записи (IM-11: деактивировать)?
- OQ-U3. Исход промпта без речи владельца: `status:'ready'` с пустым текстом + `metadata.biometric.status='none'` (рекомендация) или `status:'failed'` + новый код `no_owner_speech`? Влияет на Hermes/курсоры и Mac-клиент (IM-12).
- OQ-U4. Разрешён ли в v1 явный restore ключа Mac из папки `voiceprint.json` (тогда `/ws/client` принимает `biometric.key` с проверками) или backup только информационный (SIM-11)?
- OQ-U5. Политика обновления модели: принять «смена модели = `model_mismatch` и re-enroll всех устройств» как риск v1 (IM-23)?
- OQ-U6. Значения (README Q6): автостоп тишины для кнопочных промптов, макс. длительность toggle-промпта, таймаут PRE_ARMED, таймаут остановки кнопки, порог PTT (IM-15).
- OQ-U7. Правило авто-финиша enrollment по тишине (только после выполнимого гейта; stall/abort) и единый минимум для «Готово» (IM-7, CX-9) — подтвердить.
- OQ-U8. Не хранить аудио тест-сессий disable/unbind и удалять эталоны при unbind везде (IM-17) — подтвердить.
- OQ-U9. Грейс-период перед удалением Mac-аудио после ack шайбы (README Q2): 0 (сразу) или 24–72 ч?
- OQ-U10. Дев-калибровка порогов на микрофоне Mac до G-Mac (рекомендация, не блокер): делать ли обязательным шагом B3/B5?
- OQ-U11. Удалять ли эталонные записи на TF-карте при unbind через очередь доставок (нужны delete-записи в ledger `04`)?
- OQ-U12. Кто авторитетен для `archive_storage.enabled`, когда Mac-панель меняет его при офлайн-шайбе: hub-хранимое «желаемое» vs NVS шайбы (решение 5 — NVS); подтвердить, что Mac-панель меняет флаг только при онлайн-шайбе.
- OQ-U13. Привязка после USB-wipe ключа, когда в реестре остался шаблон: свободная привязка (нет ключа → нет проверки) или проверка замены? (зависит от OQ-U2).

**Второстепенные:**
- OQ-S1. Формат `voiceprint_id` (предложение: `vp_<uuid v7 без дефисов>`).
- OQ-S2. Расширяемость enum `hardware`: значение `unknown`/`other` для будущих плат.
- OQ-S3. Значения таймаутов enrollment-сессии (inactivity/stall/abort).
- OQ-S4. Показывает ли Mac-клиент биометрическое состояние промптов шайбы (HUD) или только сама шайба.
- OQ-S5. Определение метрики `coverage` в `biometric.result`.
- OQ-S6. Формат `enroll.text`: индексы токенов, отображение пунктуации/«ё».
- OQ-S7. Достаточен ли размер NVS-раздела BSP для blob ~3.3 КБ рядом с учётными данными Wi-Fi — проверка в P0 (B6).
- OQ-S8. Добавлять ли `pre_roll_ms` в `recording.finalized` (CX-8) — только для отладки клиентов.

## 7. VERDICT

**OK-WITH-FIXES.** Архитектура принята; до начала B1/B3 необходимо внести в план 6 блокеров (BL-1…BL-6) и обязательные правки IM-1…IM-6, IM-13, IM-14, IM-17, IM-21 (контракты, RBAC, форматы), до B3/B5 — IM-7…IM-12, IM-15, IM-16, IM-18…IM-20. Риски IM-22…IM-24 и CX-13 учитываются в B7/G-Mac и не блокируют старт. Неизменяемые решения пользователя менять не требуется.

## 8. ARCHITECT HANDOFF FOR PASS 2

**A. Что проверено в Pass 1 (v2).** README (D-0…D-12, порядок разработки, open questions 1–10) и `02_plan.md` §1–§7 целиком; выборочно §12 плана (только полнота параметров, упомянутых в §1–§7). Сверки с кодом/документами: `server/src/{ws.rs,engine/mod.rs,engine/finalize.rs,asr/mod.rs,config.rs,auth.rs,http_api.rs}`, `server/src/db/migrations/001_init.sql`, `protocol/rust/voiceinput-protocol/src/{msg.rs,audio.rs,error.rs,lib.rs,ids.rs,http.rs}`, `mac-client/src-tauri/src/{capture.rs,app.rs}`, `план работы/protocol/{01,02,03,04,05}.md`, `знания/{протокол,сервер}.md`, `план работы/device_s3/03-power-sleep-wake.md` (строка 121). Независимый проход: другие отчёты ревью не читались.

**B. Подтверждённые инварианты (не менять без причины).**
- Вся биометрия на хабе; per-device ключи `(owner, source_kind, device_id)`, без переноса; шайба хранит ключ в NVS и не инференсит.
- Сервер уже привязывает источник к соединению (`SourceKey` из `hello`, `ws.rs:316–346, 645–655`); таймлайн/`record_start_sample`/`record_end_sample`/слова существуют (`engine/mod.rs:2428, 2554, 2663–2664, 2810–2811`) — сегментному гейту новые аудио-поля не нужны.
- `MAX_JSON_MESSAGE_BYTES`=16 КиБ — ключ ~3.3 КБ влезает; `ErrorCode` имеет `conflict`/`asr_busy`, без `busy`; unknown `type` сервер игнорирует молча (`ws.rs:414–416, 731–733`); роль = общий токен, `device_id` самозаявлен (`auth.rs:49–60`).
- Порядок разработки и неизменяемые решения 1–6 подтверждены.

**C. Обязательные правки (перенести в план/§8/`04`).**
- BL-1 (§7.2/§7.3, B1+B3): сервер сейчас игнорирует `button` шайбы на USB (`engine/mod.rs:3005–3008`), fresh button-поток на USB `passive_button` без промпта (`:2097–2103, 2207–2210`), `Down`/`Up` без семантики latch/stop-ambient (`:3049–3079`), `gesture` отсутствует в `ButtonPayload`. Исправить код + `03-ws-messages.md:426` + `знания/сервер.md:51`; зафиксировать маппинг жестов на провод; фикстура `puck_to_server_button.json`.
- BL-2 (§5.1 T4/T7): enrollment при активном commands-потоке — протокол приостановки (`enroll.begin` → источник исключается из `effective_desired_source`, `capture.stop{commands_disabled}` → `audio.end` → `audio.begin{enrollment}`; после `enroll.done` возобновление); явная ветка `Activation::Enrollment` до создания промпта (`engine/mod.rs:2211–2234`); live-ASR всегда (`:2143–2145`); блокировка хоткея/кнопки источника; `enroll_id` в `AudioBeginPayload`. Mac-клиент: одна сессия захвата (`capture.rs:525–532`).
- BL-3 (§5.3, D-9): хаб — авторитет состояния замка; `biometric.disabled` (puck→hub) — только эхо/запрос на включение; `disabled:true` от шайбы принимается только после `biometric.test ok`; hub→puck `biometric.disabled.set`; клиент→хаб — `biometric.lock.set{device_id?, disabled}`; reconciliation при `hello`.
- BL-4 (§6): push `biometric.key` с иным checksum принимается только после `enroll.done ok` на этом соединении или restore; иначе `key_invalid{key_conflict}` без замены шаблона.
- BL-5 (§5.1/§5.2): `source`/`device_id` — из соединения, `replace` вычисляет хаб; `/ws/client` привязывает только свой mic, `/ws/puck` — свой `puck`.
- BL-6 (B-D5/§7.1): точный алгоритм `verdict/resolved/prior`, emission только `resolved==owner` (prefix-blocking), `uncertain_policy` в конфиге, бюджет задержки (первое завершённое окно, ≤ `window_ms` + 100 мс).
- IM-1: `hello_ok.server_caps.voice_lock` + снимок, таймауты клиентов 3 c, `error unknown_type` с `request_id`, правило для новых значений enum; остановку commands делать `commands_disabled`.
- IM-2/IM-3: матрица «сообщение | направление | request_id | идемпотентность | таймаут | ошибки» и RBAC-матрица (puck — только свой `SourceKey`; client — доверенный белый список; hermes — только GET без биометрии; `biometric.key.delete` hub→puck — future; `biometric.updated` убрать/определить).
- IM-4: `conflict{reason:'busy'}` для отказов; `enroll.finish` до минимума — мягкий `conflict`, сессия живёт; `enroll.done` — только терминальные статусы; `enroll_failed` — внутри `enroll.done.failed.error`; `check` → `threshold`, `disable_lock`/`unbind`/замена → `threshold_cmd`.
- IM-5/IM-6: канонический payload (порядок ключей, ASCII, checksum после одного разэскейпа), `audio_sha256` = sha256 PCM эталона (скаляр), формат `voiceprint_id`, форма `source` для Mac, допуск нормы 1e-3; маппинг `hardware` (`waveshare_esp32s3_lcd185b` → `lcd_1_85b` и т.д.), шайба проверяет только структуру model; CMVN в `model.sha256`.
- IM-7…IM-12, IM-13, IM-14, IM-15, IM-16, IM-17, IM-18, IM-20, IM-21: жизненный цикл enrollment (авто-финиш, таймауты, approval + deny, T5a, активация ключа), вход alignment (`Commit`-слова, монотонные снапшоты, фикстуры `enroll/progress_*.jsonl`), quality gate, span-командного гейта с pad и калибровкой `threshold_cmd`, snapshot замка на промпт + `pending`-истечение + реестр при отсутствии ключа, исход «нет речи владельца» (OQ-U3) + final-ремаск, область доставки (`broadcast_both` нельзя), миграция 002 (`disabled`, частичный уникальный индекс, `puck_deliveries` UNIQUE/лимит, `settings` KV, `metadata_json`), кнопка/питание (автостоп тишину для button-промптов, `power_source` в `battery`, убрать `[button]` из серверного конфига и `button_long_press_ms`), полнота §12 (перечень отсутствующих ключей, коллизия `min_speech_ms`), приватность (удалять эталоны, не хранить тест-аудио), `archive_storage.supported` вычисляет хаб + лимит очереди, дрейф доков, идемпотентность/корреляция (`enroll_id` вместо `session_id`).
- CX-1…CX-14: перечислить три порога в B-D21/D-5; убрать `busy` из статусов; решить `origin`; переформулировать «cryptographically validated»; убрать `biometric.key.delete` из v1-mermaid; скалярный `audio_sha256`; единый enum режимов; правило окон (первое завершённое / последнее для ремаска, `W_k`, хвостовое окно, `T<1500`); единый минимум «Готово»; состояние после `pending`-дедлайна; «puck validates model» → структурная проверка; «DB/FTS/Hermes unchanged» → уточнить; фразы ≥45–50 слов или минимум 12 c; машина состояний T4 с `AwaitingApproval`.

**D. Риски/рекомендации (не блокеры).** IM-22 приоритеты ONNX-worker'а; IM-23 политика обновления модели; IM-24 смешанная речь/окно 3 c для B7; SIM-1…SIM-15 (в т.ч. SIM-9 — альтернатива enrollment внутри commands-потока; SIM-11 backup без restore; SIM-14 минимум новых кодов; SIM-15 без `HubState::Enrolling`).

**E. Открытые вопросы пользователя.** OQ-U1…OQ-U13 и OQ-S1…OQ-S8 (раздел 6).

**F. Что Pass 2 должен проверить в §8–§15 и `04`.**
1. §8.1 WS: свести каждое сообщение с матрицей IM-2/BL-3/BL-5 (направления, `request_id`, идемпотентность, таймауты), presence `gesture`, `enroll_id`, `server_caps.voice_lock`, `biometric.lock` снимок в `hello_ok`; `archive.pending/ack/cleared`, `archive.storage.*` — кто шлёт команду, кто эхо.
2. §8.2 HTTP: RBAC-матрица IM-3 (roles для `approve`, `voiceprints/*`, `devices/*/lock|unbind`, `archive/storage/*`, `archive/clear`, `archive/pending`), отсутствие эндпоинта `verify` по HTTP, отсутствие эмбеддингов в ответах, delivery-scoped доступ шайбы к архиву (Range, idempotency по sha256).
3. §8.3 DB: миграция 002 (IM-14), частичный уникальный индекс, `disabled`-колонка, лимит `puck_deliveries`, удаление эталонов (IM-17), `metadata_json` vs новые колонки.
4. §9 и `04`: `supported`/`enabled`/effective mode (кто вычисляет, reconciliation при офлайне — OQ-U12), fallback при offline/full, `delete_local_after_puck_ack` + грейс (OQ-U9), backfill RBAC/лимиты, `min_free` формула, очистка архива per-scope, ledger/`.part`/`.archive.json` идемпотентность, AMOLED `NoTfArchiveStorage`.
5. §10 прошивка: NVS blob/флаги (SIM-5), `hardware` enum для flavor, `button`/WoM/PRE_ARMED (BL-1, IM-15, OQ-U6), `gesture` в `button`, порядок сообщений после `hello_ok` (key → статус → `audio.begin`).
6. §11 Mac: одна сессия захвата и подавление хоткея при enrollment (BL-2), HUD для `status none`, пустой финал (IM-12), телепромптер-редьюсер на фикстурах (IM-8), диалог approval с deny, Trusted-client операции (IM-3), U1 vs B5 порядок.
7. §12 конфиг: полный список отсутствующих ключей (IM-16), коллизии имён, приоритет конфиг↔реестр (SIM-2), убрать `[button]` из серверного конфига, `archive.mode='auto'` (CX-7), один `mode` (SIM-12).
8. §12.1/§13/§14: порядок и Gate G-Mac с измеримыми критериями (IM-19), B7 — смешанная речь и калибровка `threshold_cmd` (IM-10/IM-24), тесты на BL-1…BL-6; §15 — риски IM-22/IM-23, CX-13.
9. Сверить `05_audit_2027-01-01.md` OPEN rows с этим списком; подтвердить/опровергнуть каждый пункт HANDOFF по коду.

## 9. COVERAGE

Проверено полностью (по тексту, с точечными сверками):
- README: шапка/таблица Documents — замечаний нет; D-0 ✓; D-1 ✓ (прошивка — вне Pass 1); D-2 ✓; D-3 → CX-4; D-4 → CX-9, CX-13; D-5 → CX-1; D-6 → BL-6; D-7 → BL-1; D-8 ✓; D-9 → BL-3; D-10 → IM-18; D-11 ✓ (вне Pass 1); D-12 ✓ (вне Pass 1); Development order 1–4 ✓ (G-Mac → IM-19); Open questions 1–5 (архив — Pass 2/`04`; Q2 → OQ-U9), 6 → OQ-U6, 7 ✓ (вне Pass 1), 8 → IM-20, 9 ✓, 10 → OQ-U10.
- §1: G1–G10 ✓ (G3 → BL-6, G4 → BL-1, G5 ✓, G6 — числа [A]); Non-goals ✓ (+ пополнить: подпись ключа, мультиверсии моделей — CX-4/IM-23).
- §2: B-D1 ✓; B-D2 [A] числа; B-D3 → IM-14; B-D4 → CX-10; B-D5 → BL-6; B-D6 → IM-10; B-D15/B-D16 → BL-1; B-D17 → IM-15; B-D18 → CX-3, CX-4; B-D19 → CX-2, CX-9, CX-13, CX-14, IM-7; B-D20 → CX-10, IM-11; B-D21 → CX-1, SIM-2; B-D22 → IM-5, IM-6, CX-6, CX-11; B-D23 → BL-4, BL-5, IM-3; B-D24 → BL-3; B-D25 → IM-12, CX-12; B-D26 → CX-7, IM-18; B-D27 ✓ (вне Pass 1); B-D28 ✓ (вне Pass 1).
- §3: mermaid → CX-5 (biometric.key.delete), IM-13 (область доставки); остальное ✓.
- §4: 4.1 → IM-5, IM-6, CX-6, CX-11; 4.2 → CX-7, CX-12, SIM-4; 4.3 ✓ (+SIM-5, OQ-S7); 4.4 → IM-14, CX-3, SIM-3.
- §5: 5.1 (T1–T10) → BL-2, BL-5, IM-7, IM-8, IM-9, CX-9, CX-14; T1 ✓, T2 ✓, T10 ✓; 5.2 → BL-4, BL-5, IM-7 (approval/deny), IM-3; 5.3 → BL-3, IM-4, IM-17.
- §6 → BL-4, CX-3, CX-4, CX-10, IM-11.
- §7: 7.1 → BL-6, CX-8, IM-10, IM-12, IM-22, IM-24; 7.2 → BL-1, IM-10; 7.3 → BL-1, IM-15; 7.4 → IM-15 (power_source); 7.5 → BL-2, IM-12; 7.6 → CX-10, IM-11.
- Выборочно §12 плана (только наличие параметров §1–§7) → IM-16, CX-1, CX-7, CX-9, CX-13, SIM-12, SIM-13.

Файлы репозитория (что проверено): `server/src/ws.rs` — привязка источника, один `current_stream`, игнорирование unknown type, размеры сообщений; `server/src/engine/mod.rs` — `audio_begin` (conflict/passive_button/live-ASR/создание промпта), `handle_button_inner`, `start_override`/record_start, auto-stop, `reconcile_capture`/cooldown, `register_puck` (power_source), live-события (`Commit`/`Partial`/`Replace`, `map_word`), `broadcast_both`, ошибки без `request_id`; `server/src/engine/finalize.rs` — пустой транскрипт, placeholder-слова, live-fallback; `server/src/asr/mod.rs` — `AsrEvent`/`Word`; `server/src/config.rs` — `dictation.*` (pre_roll, min_prompt, button_*, auto_stop, preview_enabled, max_live_sessions); `server/src/auth.rs`, `http_api.rs` — роли; `server/src/db/migrations/001_init.sql`, `db/mod.rs` — схема/миграции; `protocol/rust/voiceinput-protocol/src/{msg,audio,error,lib,ids,http}.rs` — enum'ы, payload'ы, флаги кадров, коды ошибок, лимиты; `mac-client/src-tauri/src/capture.rs`, `app.rs` — одна сессия захвата, хоткей vs commands-поток; `план работы/protocol/{01,02,03,04,05}.md`; `знания/{протокол,сервер}.md`; `план работы/device_s3/03-power-sleep-wake.md:121`.

Не проверялось (вне Part 1): §8–§15 плана, `01_research_report.md`, `03_settings_ui_analysis.md`, `04_puck_variants_and_archive_strategy.md`, `05_audit_2027-01-01.md`, прошивка `device_s3` (кроме указанной строки), `план работы/server/*`, `routing.rs`, `power.rs`, тесты сервера/клиента (содержимое), реальное поведение MLX word timestamps (только по документации).

