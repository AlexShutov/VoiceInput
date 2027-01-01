# Сервер 04 — Реестр клиентов/шайб, выбор цели и источника, доставка текста

> **Редакция 2027-01-01 (Voice Lock):** в **B3** — enrollment/test-сессии не участвуют в роутинге/доставке текста/архиве (`busy` во время промпта/финализации); владелец шаблона выбирается по `(owner, source_kind, device_id)`; self-contained ключ шайбы после `hello_ok` авторегистрируется для `puck`-источника нового хаба; доставка фильтрованного owner-text без изменений D20; `biometric.lock/state/result` — в puck/client статусы. Дизайн — `Biometric log/02_plan.md` §6–§7; аудит `05_audit_2027-01-01.md`.
>
> **Редакция 2027-01-01 (список приёмников для шайбы):** Hub формирует снимок известных клиентов-приёмников (`devices_snapshot`: `client_id,name,os,zone,online`) и отдаёт его шайбе в `hello_ok.devices` + broadcast `devices.list` при любом изменении состава/онлайна/имени/зоны/выбора (троттлинг ≤2 Гц); `pucks.selected_client_id` хранит выбор шайбы (БД/реестр); шайба выбирает приёмник через `select_target explicit` (причина pin `manual_puck_receiver`), сервер обновляет `puck.zone` по зоне клиента и рассылает `target`/`devices.list`; `zone.set` остаётся legacy. Ниже (§1–§2.1, §3, §5, §6, §7) добавлены правила выбора приёмника и устранено старое противоречие «pin автосбрасывается/остаётся pinned при офлайне»: автосброс таргета при офлайне (как в корневом PLAN), сохранённый выбор шайбы (`selected_client_id`) восстанавливает pin при возврате выбранного клиента.

## 1. Реестр соединений (`Hub`)

```rust
pub struct ClientConn {
    pub client_id: ClientId,
    pub conn_id: ConnectionId,
    pub boot_id: String,
    pub name: String,
    pub os: OsKind,             // Macos | Windows
    pub zone: Zone,             // "mac" | "win"
    pub app_version: String,
    pub capabilities: ClientCapabilities,
    pub tx: mpsc::Sender<ServerToClient>, // исходящая очередь WS
    pub connected_at_ms: u64,
    pub last_message_at_ms: u64,
    pub last_activity: Option<ActivityState>,
    pub capturing: Option<ActiveCapture>, // stream_id, activation
    pub delivery_pending: HashMap<PromptId, Instant>, // ожидание text.ack (без переотправки после реконнекта, D20)
}
pub struct PuckConn {
    pub device_id: DeviceId,
    pub conn_id: ConnectionId,
    pub boot_id: String,
    pub name: String,
    pub fw_version: String,
    pub zone: Zone,                      // производная от выбранного приёмника или legacy-зоны
    pub selected_client_id: Option<ClientId>, // сохранённый выбор приёмника ввода этой шайбой (NVS/БД)
    pub awake_reason: AwakeReason,
    pub power_state: String,
    pub battery: BatteryState,
    pub muted: bool,
    pub tx: mpsc::Sender<ServerToPuck>,
    pub connected_at_ms: u64,
    pub last_message_at_ms: u64,
    pub last_battery: BatteryState,
}
```

Поля БД (для истории/статуса): `clients(client_id PK, name, os, zone, app_version, first_seen_ms, last_seen_ms, last_ip)`, `pucks(device_id PK, name, fw_version, zone, selected_client_id, pin_on_return, first_seen_ms, last_seen_ms, last_battery_percent, last_ip, muted)`. Обновляются при hello/изменениях, не чаще 1 раза в секунду.

```rust
pub struct DeviceEntry { pub client_id: ClientId, pub name: String, pub os: OsKind, pub zone: Zone, pub online: bool }
pub struct DevicesSnapshot { pub revision: u64, pub selected_client_id: Option<ClientId>, pub devices: Vec<DeviceEntry> }
impl Hub {
    /// Известные клиенты-приёмники (онлайн и офлайн; онлайн первыми/last_seen desc); names без токенов.
    pub fn devices_snapshot(&self, puck_device_id: &DeviceId) -> DevicesSnapshot;
    /// Broadcast `devices.list` всем онлайн-шайбам (опц. клиентам) при register/unregister/rename/zone/selection changes;
    /// throttle <= 2 Гц (последний снимок), при подключении шайбы входит в `hello_ok.devices` (§4.1 protocol/03).
    pub async fn broadcast_devices(&self);
}
```
`selected_client_id` шайбы хранится в её записи NVS (приоритет локального выбора пользователя; при `hello` с пустым полем — взять из БД); при выборе с шайбы `select_target explicit` сервер валидирует известный `client_id` и пишет его в `pucks.selected_client_id`. Снимок не содержит токенов/приватных данных; при неизвестном/удалённом клиенте — запись остаётся в БД с `online:false` (или исключается по retention политике клиентов; имя-фолбэк `os`/короткий id).

Контракты `Hub` (полный набор — в `server/PLAN.md` §5; здесь детали поведения):

- `register_client(conn, hello) -> HelloOk`:
  - валидировать hello (обязательные поля, UUID, zone ∈ {mac,win}, os);
  - если уже есть соединение с тем же `client_id` — закрыть старое с 4403, заменить; лог;
  - сохранить/обновить запись в БД; вернуть текущий снимок состояния (`state`, `language`, `target`, `source`, `active_prompt_id`), `session_id`, серверное время, параметры heartbeat.
  - Broadcast `state`/`target`/`devices.list` при изменении online-состава/имени/зоны: `target` пересчитывается при подключении/отключении клиента (pin на офлайн автосбрасывается, §2.1); всем шайбам уходит обновлённый `devices.list` (online/selected). Если у шайбы есть `selected_client_id`, и этот клиент вернулся в онлайн после автосброса — сервер восстанавливает pin на него (`manual_puck_receiver`). В любом случае broadcast после регистрации/отключения, если изменился `TargetRef`/`DevicesSnapshot`.
- `unregister(conn_id, reason)`: удалить из реестра; если клиент был целью/источником — пересчитать цель (авто/фолбэк/другой клиент) и источник; если клиент захватывал микрофон в записи — завершить запись по `source_lost`; broadcast `state/target`.
- `register_puck(conn, hello)`: аналогично; обновить зону, `selected_client_id` (из hello или БД; если задан и клиент известен — применить выбор/pin при правиле приёмника), battery, muted, fw; закрыть дубликат (4403); вернуть `HelloOk` (включая `zone`, `target`, `muted`, `selected_client_id`, `devices`, `activation_config`); пересчитать источник для текущей цели (если шайба стала приоритетным источником и commands включены — отправить `capture.start` при соблюдении условий питания/политики); broadcast `devices.list` другим шайбам, если состав/выбор изменился.
- `send_to_client(client_id, msg)`: не блокировать async-задачу на медленном сокете; использовать ограниченную очередь (например, 64 сообщения; при переполнении — отбрасывать `preview`, но не `text`/`state`; для `text` попытаться дождаться; если очередь мертва — считать клиент офлайн). Возвращает `Sent | Offline | QueueFull`.
- `send_to_puck(device_id, msg)`: аналогично; шайба спит/офлайн — вернуть `Offline` (не ошибка; см. политику `capture.start`).
- Broadcast-ы: `broadcast_state`, `broadcast_target`, `broadcast_language`, `broadcast_preview` (троттлинг). Все сообщения имеют общий конверт v1.

## 2. Активность ввода и авто-выбор цели

Каждый `activity` обновляет:
```rust
pub struct ActivityState {
    pub last_active_at: Instant, // вычислено: now - idle_ms (монотонное; ограничить [now-свежесть, now])
    pub idle_ms: u32,
    pub last_input: InputKind,
    pub received_at: Instant,
    pub screen_locked: Option<bool>,
}
```
Внимание: `idle_ms` от клиента может быть большим (часы простоя) — не переполнять; `last_active_at = now.saturating_sub(Duration::from_millis(idle_ms))`; если `idle_ms` > времени работы сервера — просто давнее время; главное — относительное сравнение клиентов.

### 2.1 Состояние цели (`TargetManager`)

```rust
pub struct TargetManager {
    pub mode: TargetMode,              // Auto | Pinned
    pub pinned_client_id: Option<ClientId>,
    pub pinned_reason: Option<PinReason>, // ManualSelf | ManualExplicit | PuckZone
    pub current_client_id: Option<ClientId>, // последняя выбранная (для возврата в Auto)
    pub cfg: RoutingConfig,
    pub clients: Arc<HubConnections>,
    pub debounce_until: Option<Instant>,
}
```
Правила:
- **Ручной выбор всегда перекрывает авто.** `select_target mode=self` → `mode=Pinned`, `pinned_client_id=caller`, `pinned_reason=ManualSelf`. Клик по Dock-иконке/Mac menu bar, клик по трею Windows, пункт меню «Use this computer» — шлют `select_target self` (через WS; HTTP `/api/v1/target` — отладочный дубликат).
- `select_target mode=auto` → `mode=Auto`, закрепление таргета ввода снимается; немедленно пересчитать цель по активности (или `default_zone`, если активности нет).
- **Выбор конкретного приёмника с шайбы** (`select_target {mode:"explicit", target_client_id, source:"puck_touch"}`, новый UI; см. protocol/03 §1.3): сервер проверяет клиент в реестре/БД (`unknown_client`); сохраняет `pucks.selected_client_id = target_client_id` (NVS шайбы + БД) и флаг `pucks.pin_on_return=true`; обновляет `puck.zone = client.zone`; если клиент онлайн → `mode=Pinned`, `pinned_client_id=target_client_id`, `pinned_reason=manual_puck_receiver`; если офлайн → выбор сохраняется как желаемый (`selected_client_id`), но по правилу автосброса закреплённого таргета цель в момент офлайна считается по авто-правилам/`target_offline` (шайба показывает выбранный приёмник как офлайн); при возврате выбранного клиента в онлайн сервер автоматически восстанавливает pin на него (`manual_puck_receiver`) и сбрасывает `pin_on_return`. При явном другом ручном выборе клиента (`select_target self/auto/explicit` с клиента) флаг `pin_on_return=false` и pin не восстанавливается автоматически (желаемый `selected_client_id` шайбы остаётся для UI до нового выбора с шайбы). При выборе другого приёмника с шайбы — перезаписать `selected_client_id`, `pin_on_return=true`, пересчитать цель/источник, разослать `target` + `devices.list` (selected=true) + совместимый `zone.updated`.
- **Автосброс закрепления при офлайне** (решение, корневой PLAN §4.1): при отключении закреплённого клиента сервер сам сбрасывает закрепление таргета (`mode=Auto`) и пересчитывает цель по авто-правилам; сохранённый `pucks.selected_client_id` при этом НЕ стирается (желание пользователя), и если `pin_on_return=true` (закрепление было поставлено выбором приёмника с шайбы и не переопределено вручную клиентом), при возврате клиента сервер восстанавливает pin на него (`manual_puck_receiver`); сон шайбы и активность на другой машине закрепление не снимают; TTL нет.
- Сектор `mac`/`win` на шайбе (`zone.set`, legacy): обновить зону шайбы; если клиент этой зоны онлайн → `mode=Pinned`, `pinned_client_id=этот клиент`, `pinned_reason=PuckZone`; если клиент зоны офлайн → `target_online=false`/предупреждение шайбе; при появлении клиента зоны — цель по правилам зоны. Определение клиента зоны при нескольких клиентах одной зоны: онлайн/последний активный; предупреждать в лог; новый UI использует явный `client_id` и не зависит от этого выбора. Конфиг `zones.mac_client_id`/`win_client_id` опционально жёстко закрепляет client_id за зоной (для legacy).
- **Авто-режим** (`mode=Auto`): пересчёт при каждом `activity`, подключении/отключении клиента, изменении языка/зоны. Алгоритм:
  1. Кандидаты: онлайн-клиенты с `received_at` не старше `activity_heartbeat_timeout_ms` (5 с) и (если известно) `screen_locked != Some(true)`? Блокировка экрана — не исключать жёстко (пользователь может разблокировать), но при выборе предпочитать не заблокированных; в MVP не учитывать `screen_locked` (только логировать).
  2. «Свежие»: клиенты с `now - last_active_at <= activity_fresh_ms` (5 с). Если свежих нет — оставить текущую цель, если она онлайн; иначе `default_zone`-клиент (онлайн); иначе любой онлайн; иначе `None` (`no_target`).
  3. Если текущая цель `None` → выбрать свежего с максимальным `last_active_at` (самый свежий ввод); при равенстве — приоритет зоны `default_zone`.
  4. Если текущая цель онлайн:
     - найти лучшего кандидата C: максимальный `last_active_at` среди свежих;
     - если C == текущая — ничего;
     - иначе переключиться на C, только если:
       * текущая цель простаивает: `now - T.last_active_at >= current_idle_before_switch_ms` (2 с), И
       * C свежее T на `switch_hysteresis_ms` (0.8 с): `C.last_active_at - T.last_active_at >= 800 мс` (или T вообще не имеет активности).
     - Дебаунс: после переключения не переключать снова в течение `debounce_ms` (0.5 с).
  5. Если текущая цель офлайн → выбрать лучшего свежего/онлайн-кандидата (логика выше без гистерезиса) или `default_zone`.
- Любое изменение цели возвращает `TargetChange { old, new, reason }` → Hub рассылает `target` всем клиентам/шайбе, при необходимости переключает захват источников (см. §3).
- При старте сервера: `mode=Auto` (если `auto_enabled_default=true`); цель = клиент зоны `default_zone`, если онлайн, иначе любой онлайн, иначе None. `target.reason="fallback_default"`.
- `snapshot_for_recording(trigger) -> RecordingTarget`: вызывается при старте записи. Для старта по команде в commands-потоке цель — текущая (маршрут совпадает с зоной источника). Для локального триггера цель задаёт триггер (**one-shot**, `cfg.routing.trigger_target_one_shot`): кнопка шайбы → выбранный приёмник шайбы (`selected_client_id`, если онлайн/известен), иначе клиент её зоны (онлайн или последний известный в этой зоне; если нет — `target_client_id=null`), хоткей клиента → этот клиент; режим `TargetManager` (pin/auto) не меняется. Возвращает цель (client_id, zone, mode, source, `target_reason: current|trigger`) и **фиксирует** её в `ActiveDictation`; последующие изменения target не влияют на доставку текущего промпта. Если цели нет (`None`) — запись всё равно начинается с источником (шайба/локальный микрофон), промпт записывается и архивируется, но текст не доставляется (`delivery_status="no_target"`, error `no_target`); если цель офлайн или появилась позже — не автодоставлять (D20). В `recording.started` `target_client_id` может быть null. Покрыть тестами.
- `sources` (см. §3) выбирает источник по зафиксированной цели. Если в момент старта записи доступного источника нет — запись не начинается (для команд источник уже активен; для кнопки/хоткея источник сам инициирует поток — он и есть источник; цель просто фиксируется).

### 2.2 Проверка сценариев авто-выбора

- Пользователь печатает на MacBook: activity Mac (idle=0) приходит каждую секунду; Windows activity (idle=5000+) — свежих нет; цель Mac.
- Пользователь перешёл к Windows и печатает: Windows idle=0 → через 2 с простоя Mac + 0.8 с гистерезиса цель переключается на Windows; источник — Windows mic (или шайба, если зона win). Если пользователь в этот момент говорил в шайбу до переключения — запись уже зафиксировала старую цель (защита).
- Пользователь ничего не печатает 10 минут: свежих нет → цель остаётся последней онлайн-целью (не сбрасывается в default). При отключении цели → пересчёт.
- Ручной выбор на шайбе `win`: закреплённый таргет ввода на клиента зоны win; дальнейшая активность на Mac не переключает. Вернуть авто — через меню клиента «Auto» / `select_target auto`; при офлайне закреплённого клиента закрепление снимается автоматически.
- Клик по Dock-иконке Mac (Reopen): mac-клиент шлёт `select_target self` → закреплённый таргет ввода Mac; это ожидаемое поведение «переключатель в док-иконку»; при офлайне Mac закрепление автосбрасывается.
- Кнопка шайбы (зона `mac`) при auto-цели Windows: промпт получает цель Mac (one-shot), но режим цели остаётся Auto — следующий авто-выбор снова по активности; закрепление не появляется.
- Хоткей на Windows при активном commands-потоке шайбы (зона `mac`): текст доставляется Windows-клиенту (цель от триггера), маршрут не меняется.

## 3. Выбор активного источника для цели

```rust
pub struct SourceSelection {
    pub source: Option<SourceKey>,   // source kind + id
    pub reason: SourceSelectReason,  // PuckZoneMatch | ClientLocalMic | NoSource | ...
    pub commands_enabled: bool,      // включать ли непрерывный listening на этом источнике
}
pub fn select_source(target: &RecordingTarget, registry: &SourceRegistry, cfg: &Config) -> SourceSelection;
```
Правила по приоритету для цели T (клиент с зоной Z_T):
1. **Шайба**: если есть онлайн-шайба (WS активен или недавно просыпалась; для сна — см. ниже), её зона совпадает с зоной цели (`puck.zone == Z_T`; при явном выборе приёмника `puck.zone` обновлён сервером по зоне выбранного клиента, поэтому правило сохраняется даже при нескольких клиентах одной зоны), `!muted`, и `prefer_puck_for_matching_zone=true` → источник = шайба. Для явной цели `target_client_id` доставка идёт точному выбранному клиенту (не «любому в зоне»). Несколько шайб с одной зоной — в MVP одна; при нескольких: последняя активная/онлайн, предупреждение в лог.
   - Если шайба в глубоком сне (нет WS) — она не источник, пока не проснётся; при пробуждении шлёт `hello`, и сервер пересчитывает источник (и при необходимости шлёт `capture.start`).
   - Шайба с зоной другой, чем Z_T, не используется для этой цели (даже если онлайн): это ключ к тому, чтобы шайба на столе Mac не ловила звук для Windows.
2. Иначе **локальный микрофон цели**: если T — mac-клиент → источник `mac_mic` (тот же клиент; отдельного соединения нет — клиент шлёт аудио в своём WS); если T — windows-клиент → `win_mic`. Клиент должен быть онлайн и `capabilities.audio_capture=true`; иначе источник отсутствует → error/`source_unavailable`, состояние Idle.
   - В дороге: шайба офлайн → mac-клиент локальный микрофон (правило 2).
3. `commands_enabled`: для шайбы — `true` по умолчанию, но `capture.start` ей шлётся только если `power_source=="usb"` или шайба сообщила `preferences.voice_commands=true` (hello/`preferences.set`; иначе шайба ответит `audio_unavailable` и сервер сразу берёт локальный микрофон цели — protocol/03 §4.2). Для клиентского микрофона — явное предпочтение клиента (`hello.preferences.voice_commands` или `preferences.set`) приоритетнее конфиг-дефолта `cfg.dictation.listen_when_no_puck_commands_enabled` (по умолчанию `false`; тогда активация — хоткей/кнопка). Если итог `true` — сервер шлёт клиенту `capture.start activation=commands`, клиент стримит непрерывно (оранжевая точка микрофона на Mac/Windows). `preferences.set` применяется сразу: `voice_commands=true` → `capture.start` (если клиент — выбранный источник), `false` → `capture.stop {reason:"commands_disabled"}` (не во время записи).
4. Действия при смене выбора:
    - старый источник: если у него активен серверный commands-поток и **на нём нет активной записи** → `capture.stop {stream_id, reason:"target_changed"|"puck_priority"}`; дождаться `audio.end` (таймаут 500 мс, затем принудительно закрыть поток/сессию). Если на потоке идёт запись — `capture.stop` не шлётся: запись продолжается на своём потоке (цель зафиксирована), остановка откладывается до `recording.finalized`, после чего пересчёт источника и запуск listening на новом.
   - новый источник: если `commands_enabled` → `capture.start` (клиент) или `capture.start` (шайба, если WS онлайн и не спит), с `stream_id` сервера; источник отвечает `audio.begin`. Если источник уже имеет активный commands-поток с тем же stream_id — не дублировать.
   - Состояние `Listening` выставляется только когда есть активный commands-поток хотя бы одного источника, соответствующего текущей цели; иначе `Idle` (с PTT по кнопке/хоткею).
    - При `muted=true` у шайбы: использовать локальный микрофон цели (или `source_unavailable` если клиент без микрофона); mute отключает шайбу как источник вообще: сервер шлёт ей `capture.stop {reason:"muted"}`, она не шлёт кадры, `audio.begin` от muted-шайбы отклоняется `error muted`, кнопка запись не стартует (семантика — `protocol/03` §3.4). `mute.set false` возвращает шайбу в кандидаты (при необходимости `capture.start`).

5. Активный источник и цель для **записи**: в момент старта записи фиксируются источник (поток, в котором пришёл старт) и цель; сервер не переключает их посреди записи. Для `commands`-режима запись идёт в том же потоке, что и listening, и цель — текущая (шайба — источник только для цели своей зоны, поэтому конфликта нет). Для локального триггера (кнопка шайбы `tap`/`down`, хоткей клиента) цель задаёт триггер — **one-shot, без изменения режима pin/auto** (D12, `cfg.routing.trigger_target_one_shot`): кнопка шайбы → выбранный приёмник шайбы (`selected_client_id`, если онлайн/известен), иначе клиент зоны шайбы (онлайн или последний известный в этой зоне; если нет — `target_client_id=null`, промпт сохраняется с `delivery_status="no_target"`), хоткей клиента → сам клиент (даже если текущая цель/источник — шайба или другой ПК). Закреплённый таргет ввода на другом клиенте триггером не снимается: после промпта маршрут остаётся прежним (автосброс закрепления — только при офлайне закреплённого клиента). Зафиксировать правило в тестах (включая случай: commands-поток шайбы идёт, пользователь нажал хоткей на Windows → текст на Windows).

## 4. Доставка текста (`Delivery`)

```rust
pub struct Delivery {
    pub hub: Arc<Hub>,
    pub db: Arc<Db>,
    pub pending: Mutex<HashMap<PromptId, PendingDelivery>>, // клиент → ожидание ack
}
pub struct PendingDelivery { pub target_client_id: ClientId, pub sent_at: Instant, pub attempts: u8 }
impl Delivery {
    pub async fn deliver_text(&self, prompt_id: PromptId, target: Option<ClientId>, text: &str, transcript_id: TranscriptId, language: Language) -> DeliveryResult;
    pub async fn on_text_ack(&self, client_id: ClientId, ack: TextAck);
    pub async fn on_client_offline(&self, client_id: ClientId); // пометить pending как failed
}
```
Правила:
- Если `target_client_id` = None → `delivery_status="no_target"` (промпт сохранён, текст в архиве).
- Отправка: `Hub::send_to_client(target, ServerToClient::Text { prompt_id, transcript_id, text, language, final:true, inject:true, mode:"paste", created_at_ms })`.
- Если клиент офлайн/очередь переполнена → `delivery_status="failed"`, `delivery_error="target_offline"`; запись в БД; `recording.finalized` содержит `delivery_status` (protocol/03 §2.5).
- Ожидание `text.ack`: таймер 5 с (tokio sleep); при получении ack `ok=true` → `delivered`, `method` из ack; при `ok=false` → `failed` с `delivery_error` = код из ack (текст остаётся в архиве; клиент мог положить в буфер). При таймауте → `unknown` (не повторять вслепую; лог). Повторный `text.ack` обновляет статус идемпотентно. Каждое изменение `delivery_status` меняет `updated_seq` промпта.
- Сервер обновляет БД `delivery_status`, `delivery_error`, `delivered_at_ms`, `delivery_method`.
- Клиент обязан не вставлять один и тот же `prompt_id` дважды (дедупликация по prompt_id в памяти; на повтор — ack `ok:true, duplicate:true`). **Повторная доставка после реконнекта не выполняется (D20):** при `hello_ok` сервер не шлёт старые `text` (ни `pending`, ни `unknown`); при офлайне цели — `failed target_offline`; промпт доступен через API/архив.
- Отмена/ошибка финализации: `recording.finalized` со статусом failed/cancelled; `text` не шлётся.
- Что если целевой клиент переподключился во время processing? Он получит `recording.started`? Нет (он не был в сети при старте) — но получит `recording.finalized`/`text` после финализации, если уже онлайн; этого достаточно. Клиент не обязан знать prompt_id заранее для вставки; для archive upload ему нужен prompt_id — если клиент был источником и переподключился до финализации, он мог пропустить `recording.started`; в `recording.started` шлём broadcast всем клиентам, а не только источнику, чтобы целевой клиент (если онлайн) знал prompt_id для возможного upload (upload делает только источник-микрофон). Для шайбы архив строит сервер.

## 5. Поведение при отключениях/реконнектах

- После рестарта сервера (crash/kill -9): при старте промпты в `recording` помечаются `failed` (`error_code=server_restart`), `processing` — финализируются по сохранённому аудио или `failed`, `delivery_status=pending` → `unknown` (`delivery_error=server_restart`) — server/05 §2.1.

- Клиент отключился (WS закрыт/таймаут activity > heartbeat_timeout):
  - удалить из онлайн; если он был целью — пересчитать цель: закрепление автосбрасывается в `mode=Auto` и цель выбирается по авто-правилам (свежий/онлайн, иначе default, иначе None); если у шайбы сохранён `selected_client_id == этот client_id`, желание сохраняется, и при возврате клиента сервер автоматически восстановит pin на него (`manual_puck_receiver`); если выбранный клиент офлайн в момент выбора с шайбы — та же логика (pin не держим на офлайн, цель auto/предупреждение, но выбор сохранён). Это устраняет старое противоречие §2.1/§5. Пользователь может выбрать другой приёмник/авто. Broadcast `devices.list` (online:false) обязателен.
  - если клиент захватывал микрофон в записи — запись в `source_lost`, ожидание resume до `source_lost_grace_ms_client` (10 с), затем финализация с `truncated=true` (см. `server/03` §4.5).
  - pending `text.ack` → failed.
  - broadcast `target`.
- Шайба отключилась (сон/обрыв):
  - помечается офлайн; если была активным источником commands → закрыть поток/сессию (state Idle/Listening по новому выбору); если шла запись с шайбы — `source_lost` с ожиданием resume до `source_lost_grace_ms_puck` (90 с; шайба досылает буфер через `resume_of_stream_id`), затем финализация с `truncated=true`; при реконнекте шайба шлёт `hello`; сервер пересчитывает источник (если её зона совпадает с целью и она снова онлайн — снова приоритетный источник; шлёт `capture.start` при подключении/пробуждении в соответствии с политикой питания шайбы).
  - шайба в состоянии сна не получает `capture.start`; если сервер отправил `capture.start`, а шайба не отвечает `audio.begin` за 800 мс → сервер считает источником локальный микрофон цели (если online) и не ждёт шайбу (фолбэк), при этом `state` может стать Idle/Listening локально.
- Переподключение клиента с тем же client_id: закрыть старое соединение 4403; восстановить `zone` из hello (может измениться? клиентский zone фиксирован в настройках; если изменился — обновить БД, пересчитать); отправить `hello_ok` со свежим снимком.
- Несколько соединений одного устройства: только последнее живёт.

## 6. UI-семантика target для клиентов

- Каждый клиент получает `target` broadcast и `hello_ok.target`. Отображает:
  - `mode=pinned` и `target.client_id == self` → «Этот компьютер выбран» (иконка активна/подсвечена);
  - `mode=auto` и `target.client_id == self` → «Авто: этот компьютер»;
  - `target.client_id != self` → «Цель: <name/zone>» (серый значок);
  - `source_kind` → «микрофон: шайба/этот ПК» и т.п.
- Клик по Dock/menu bar/tray шлёт `select_target {mode:"self"}`; пункт «Авто» — `{mode:"auto"}`.
- Шайба получает `hello_ok.devices` + `devices.list`, `target`/`zone.updated`: кольцо приёмников в `MainScreen` показывает список устройств (`online/selected`) и подсвечивает выбранный приёмник; при тапе локально сразу оптимистично переключает выбор и шлёт `select_target explicit`, ждёт подтверждения `target`/`devices.list` или ошибки (`unknown_client` → откат и тост); `zone.set` (legacy) обновляет зону/таргет по старой семантике. Клиенты по-прежнему отображают `target` как раньше.
- Выбор шайбы не меняет режим других клиентов (кнопка/хоткей на клиенте по-прежнему one-shot self); ручной выбор с шайбы — pin на выбранный приёмник (`manual_puck_receiver`), пока клиент онлайн; автосброс при офлайне/возврат — см. §2.1. Клик/меню клиента «Авто/Этот компьютер» может переопределить таргет как раньше (pin одного глобального TargetManager; `selected_client_id` шайбы остаётся её сохранённым предпочтением и восстановится при следующем выборе шайбы/возврате? — при явном `select_target auto` клиента pin снимается; `selected_client_id` не форсирует pin до нового явного выбора шайбы или возврата offline-клиента; зафиксировать в тестах).

## 7. Тесты роутинга/доставки

- Таблица сценариев активности (см. §2.2) как юнит-тесты `TargetManager` с управляемыми часами (`tokio::time::pause` или абстрактный clock).
- Pin/auto/puck zone; офлайн цели; две зоны; фолбэк шайба→локальный микрофон; приоритет шайбы только при совпадении зоны; mute шайбы; смена цели во время записи (цель зафиксирована); кнопка шайбы меняет цель на выбранный приёмник (или её зону, если выбор не задан).
- Доставка: ack ok/failed/timeout/повторный/офлайн; статусы в БД; клиент не вставляет дубль (дедуп в памяти); повторной доставки после реконнекта нет (D20); при офлайне — `failed target_offline`. Автосброс закрепления при офлайне закреплённого клиента; триггер one-shot не меняет закрепление/авто.
- Интеграция с фейковым WS-клиентом и фейковой шайбой (mock connections).
- Список приёмников/выбор шайбы: `devices_snapshot` (online/offline, имена, порядок, без токенов); `hello_ok.devices` при подключении шайбы; broadcast `devices.list` при register/unregister/rename/zone/selection (throttle ≤2 Гц); `select_target explicit` с шайбы: online → pin `manual_puck_receiver`, offline → сохранён `selected_client_id` + `pin_on_return=true`, авто-таргет + offline-бейдж, возврат клиента → автопиновка; явный ручной выбор клиента (`self/auto/explicit`) сбрасывает `pin_on_return` и не даёт автопиновки; `zone.set` legacy; несколько клиентов; неизвестный `client_id` → `unknown_client` и откат; кнопка шайбы → выбранный приёмник one-shot.
