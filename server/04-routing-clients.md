# Сервер 04 — Реестр клиентов/шайб, выбор цели и источника, доставка текста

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
    pub delivery_pending: HashMap<PromptId, Instant>, // ожидание text.ack
}
pub struct PuckConn {
    pub device_id: DeviceId,
    pub conn_id: ConnectionId,
    pub boot_id: String,
    pub name: String,
    pub fw_version: String,
    pub zone: Zone,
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

Поля БД (для истории/статуса): `clients(client_id PK, name, os, zone, app_version, first_seen_ms, last_seen_ms, last_ip)`, `pucks(device_id PK, name, fw_version, zone, first_seen_ms, last_seen_ms, last_battery_percent, last_ip, muted)`. Обновляются при hello/изменениях, не чаще 1 раза в секунду.

Контракты `Hub` (полный набор — в `server/PLAN.md` §5; здесь детали поведения):

- `register_client(conn, hello) -> HelloOk`:
  - валидировать hello (обязательные поля, UUID, zone ∈ {mac,win}, os);
  - если уже есть соединение с тем же `client_id` — закрыть старое с 4403, заменить; лог;
  - сохранить/обновить запись в БД; вернуть текущий снимок состояния (`state`, `language`, `target`, `source`, `active_prompt_id`), `session_id`, серверное время, параметры heartbeat.
  - Broadcast `state`/`target` при изменении online-состава? `target` пересчитывается при подключении клиента: если появился клиент выбранной зоны и pin стоит на офлайн-клиенте — см. правила ниже. В любом случае broadcast `target` после регистрации/отключения, если изменился `TargetRef`.
- `unregister(conn_id, reason)`: удалить из реестра; если клиент был целью/источником — пересчитать цель (авто/фолбэк/другой клиент) и источник; если клиент захватывал микрофон в записи — завершить запись по `source_lost`; broadcast `state/target`.
- `register_puck(conn, hello)`: аналогично; обновить зону, battery, muted, fw; закрыть дубликат (4403); вернуть `HelloOk` (включая `zone`, `target`, `muted`, `activation_config`); пересчитать источник для текущей цели (если шайба стала приоритетным источником и commands включены — отправить `capture.start` при соблюдении условий питания/политики).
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
- **Ручной выбор всегда перекрывает авто.** `select_target mode=self` → `mode=Pinned`, `pinned_client_id=caller`, `pinned_reason=ManualSelf`. Клик по Dock-иконке/Mac menu bar, клик по трею Windows, пункт меню «Use this computer» — шлют `select_target self` (через WS; HTTP `/api/v1/target` — альтернатива).
- `select_target mode=auto` → `mode=Auto`, pin снимается; немедленно пересчитать цель по активности (или `default_zone`, если активности нет).
- Сектор `mac`/`win` на шайбе (`zone.set`): обновить зону шайбы; если клиент этой зоны онлайн → `mode=Pinned`, `pinned_client_id=этот клиент`, `pinned_reason=PuckZone`; если клиент зоны офлайн → pin на его `client_id`? Лучше: `mode=Pinned`, `pinned_client_id=клиент зоны (известный по зоне/последний в этой зоне)` если известен, иначе `target=null` + error/предупреждение шайбе (`zone.updated target_online=false`); когда клиент появится — станет целью автоматически (если pin сохраняет зону/клиент). Определение клиента зоны: клиент, у которого `zone == zone`; при двух клиентах с одной зоной (маловероятно: Mac + Windows; зоны уникальны по смыслу) — выбирать онлайн/последний активный в этой зоне, предупреждать в лог. Конфиг: `zones.mac_client_id`/`win_client_id` опционально жёстко закрепить client_id за зоной; в MVP — поиск по полю `zone` среди клиентов, приоритет онлайн и последний активный.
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
- `snapshot_for_recording() -> RecordingTarget`: вызывается при старте записи (команда/кнопка/хоткей). Возвращает цель (client_id, zone, mode, source) и **фиксирует** её в `ActiveDictation`; последующие изменения target не влияют на доставку текущего промпта. Если цели нет (`None`) — запись всё равно может начаться с источником (шайба/локальный микрофон?) — правило: без онлайн-цели промпт записывается и архивируется, но текст не доставляется (`delivery_status="no_target"`, error `no_target`); лучше: если цель офлайн/нет — всё равно записать (пользователь может говорить) и сохранить в архиве, затем при подключении цели не автодоставлять. В `recording.started` `target_client_id` может быть null. Уточнить в тестах.
- `sources` (см. §3) выбирает источник по зафиксированной цели. Если в момент старта записи доступного источника нет — запись не начинается (для команд источник уже активен; для кнопки/хоткея источник сам инициирует поток — он и есть источник; цель просто фиксируется).

### 2.2 Проверка сценариев авто-выбора

- Пользователь печатает на MacBook: activity Mac (idle=0) приходит каждую секунду; Windows activity (idle=5000+) — свежих нет; цель Mac.
- Пользователь перешёл к Windows и печатает: Windows idle=0 → через 2 с простоя Mac + 0.8 с гистерезиса цель переключается на Windows; источник — Windows mic (или шайба, если зона win). Если пользователь в этот момент говорил в шайбу до переключения — запись уже зафиксировала старую цель (защита).
- Пользователь ничего не печатает 10 минут: свежих нет → цель остаётся последней онлайн-целью (не сбрасывается в default). При отключении цели → пересчёт.
- Ручной выбор на шайбе `win`: pin на клиент зоны win; дальнейшая активность на Mac не переключает (pin). Вернуть авто — через меню клиента «Auto» / `select_target auto` / (позже) на шайбе.
- Клик по Dock-иконке Mac (Reopen): mac-клиент шлёт `select_target self` → pin Mac; это ожидаемое поведение «переключатель в док-иконку».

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
1. **Шайба**: если есть онлайн-шайба (WS активен или недавно просыпалась; для сна — см. ниже), её `zone == Z_T`, `!muted`, и `prefer_puck_for_matching_zone=true` → источник = шайба. Несколько шайб с одной зоной — в MVP одна; при нескольких: последняя активная/онлайн, предупреждение в лог.
   - Если шайба в глубоком сне (нет WS) — она не источник, пока не проснётся; при пробуждении шлёт `hello`, и сервер пересчитывает источник (и при необходимости шлёт `capture.start`).
   - Шайба с зоной другой, чем Z_T, не используется для этой цели (даже если онлайн): это ключ к тому, чтобы шайба на столе Mac не ловила звук для Windows.
2. Иначе **локальный микрофон цели**: если T — mac-клиент → источник `mac_mic` (тот же клиент; отдельного соединения нет — клиент шлёт аудио в своём WS); если T — windows-клиент → `win_mic`. Клиент должен быть онлайн и `capabilities.audio_capture=true`; иначе источник отсутствует → error/`source_unavailable`, состояние Idle.
   - В дороге: шайба офлайн → mac-клиент локальный микрофон (правило 2).
3. `commands_enabled`: для шайбы — `true` по умолчанию (когда она источник и не спит/на USB или в pre-armed; на батарее шайба сама решает по своей политике, но если она прислала `hello awake` и сервер шлёт `capture.start`, она может стримить; при этом расход батареи — на усмотрение прошивки/настроек). Для клиентского микрофона — предпочтение клиента из `hello.preferences.voice_commands` (если поле передано), иначе `cfg.dictation.listen_when_no_puck_commands_enabled` (по умолчанию `false` для обоих клиентов; тогда активация — хоткей/кнопка). Если итог `true` — сервер шлёт клиенту `capture.start activation=commands`, клиент стримит непрерывно (оранжевая точка микрофона на Mac/Windows). Изменение галочки в меню клиента применяется при следующем `hello`/переподключении или отдельным сообщением (в MVP — при переподключении/сохранении настроек достаточно).
4. Действия при смене выбора:
   - старый источник: если у него активен серверный commands-поток (`ActiveCapture` с `activation=commands` и сервер его инициировал) → `capture.stop {stream_id, reason:"target_changed"|"puck_priority"}`; дождаться `audio.end` (таймаут 500 мс, затем принудительно закрыть поток/сессию); если идёт запись — она не прерывается (запись могла идти на старом источнике и цель зафиксирована; новый источник начинает слушать после завершения записи? В MVP запись продолжается на своём потоке; после финализации пересчёт источника и запуск listening на новом).
   - новый источник: если `commands_enabled` → `capture.start` (клиент) или `capture.start` (шайба, если WS онлайн и не спит), с `stream_id` сервера; источник отвечает `audio.begin`. Если источник уже имеет активный commands-поток с тем же stream_id — не дублировать.
   - Состояние `Listening` выставляется только когда есть активный commands-поток хотя бы одного источника, соответствующего текущей цели; иначе `Idle` (с PTT по кнопке/хоткею).
   - При `muted=true` у шайбы: если шайба выбрана источником, но mute — использовать локальный микрофон цели (или `source_unavailable` если клиент без микрофона); шайба может оставаться онлайн для PTT? Логика: mute отключает шайбу как источник вообще (сервер шлёт ей `capture.stop`; она не шлёт кадры).

5. Активный источник для **записи**: в момент старта записи фиксируется источник, который инициировал запись (поток, в котором пришёл старт); сервер не переключает его посреди записи. Для `commands`-режима запись идёт в том же потоке, что и listening. Для кнопки/хоткея — поток источника, приславшего `audio.begin`/`button.down`. Проверить, что этот источник соответствует зафиксированной цели? Если цель изменилась до старта — snapshot берёт текущую цель; источник может быть шайбой с зоной, отличной от зоны цели (например, пользователь нажал кнопку на шайбе с зоной mac, когда цель auto = windows): правило: кнопка на шайбе сама по себе подразумевает её зону → перед стартом записи сервер может принудительно применить зону шайбы как цель (pin по зоне шайбы) — это интуитивно («взял шайбу с зоной mac и нажал кнопку → текст на Mac»). Решение: при старте записи с шайбы (button/hotkey/команда в её потоке) сервер сначала применяет зону шайбы как выбор цели (как `zone.set`, pin по зоне), затем snapshot. Если цель уже была закреплена вручную на другой клиент — что важнее? Приоритет у явного действия на шайбе (кнопка) — выбрана зона шайбы; задокументировать. Для команд в потоке шайбы цель уже должна соответствовать её зоне (шайба — источник только для цели своей зоны), так что конфликта нет. Зафиксировать это правило в тестах.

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
- Если клиент офлайн/очередь переполнена → `delivery_status="failed"`, `error_code="target_offline"`; запись в БД; broadcast `recording.finalized` уже сообщает `delivery` статус? В `recording.finalized` добавить поле `delivery_status` (см. protocol обновить при необходимости; в MVP status обновится после ack; клиенты видят state).
- Ожидание `text.ack`: таймер 5 с (tokio sleep); при получении ack `ok=true` → `delivered`, `method` из ack; при `ok=false` → `failed` с `error` из ack (текст остаётся в архиве; клиент мог положить в буфер). При таймауте → `unknown` (не повторять автоматически; лог). Повторный `text.ack` обновляет статус идемпотентно (например, если клиент сначала не смог вставить, потом пользователь вставил вручную через кнопку — не обязательно).
- Сервер обновляет БД `delivery_status`, `delivery_error`, `delivered_at_ms`, `delivery_method`.
- Клиент обязан не вставлять один и тот же `prompt_id` дважды (идемпотентность по prompt_id в памяти клиента/в истории); сервер при реконнекте не переотправляет `text` автоматически (если только не реализован явный запрос истории).
- Отмена/ошибка финализации: `recording.finalized` со статусом failed/cancelled; `text` не шлётся.
- Что если целевой клиент переподключился во время processing? Он получит `recording.started`? Нет (он не был в сети при старте) — но получит `recording.finalized`/`text` после финализации, если уже онлайн; этого достаточно. Клиент не обязан знать prompt_id заранее для вставки; для archive upload ему нужен prompt_id — если клиент был источником и переподключился до финализации, он мог пропустить `recording.started`; в `recording.started` шлём broadcast всем клиентам, а не только источнику, чтобы целевой клиент (если онлайн) знал prompt_id для возможного upload (upload делает только источник-микрофон). Для шайбы архив строит сервер.

## 5. Поведение при отключениях/реконнектах

- Клиент отключился (WS закрыт/таймаут activity > heartbeat_timeout):
  - удалить из онлайн; если он был целью — пересчитать цель (Auto: другой свежий/онлайн, иначе default); если был pinned на него — pin сохраняется? При pin на офлайн-клиент: цель остаётся pinned на него (текст не доставится, `target_offline`), пока клиент не вернётся, ИЛИ фолбэк на default? Решение: при pin на офлайн — `TargetRef.client_id` остаётся, `source=null`, причина `target_offline`; запись/текст сохраняются с `target_offline`; при возврате клиента — снова цель. Пользователь может выбрать auto/другой клиент.
  - если клиент захватывал микрофон в записи — финализировать запись по `source_lost_timeout_ms` (см. `server/03`).
  - pending `text.ack` → failed.
  - broadcast `target`.
- Шайба отключилась (сон/обрыв):
  - помечается офлайн; если была активным источником commands → закрыть поток/сессию (state Idle/Listening по новому выбору); если шла запись с шайбы — финализировать по таймауту `source_lost_timeout_ms`; при реконнекте шайба шлёт `hello`; сервер пересчитывает источник (если её зона совпадает с целью и она снова онлайн — снова приоритетный источник; шлёт `capture.start` при подключении/пробуждении в соответствии с политикой питания шайбы).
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
- Шайба получает `target`/`zone.updated`: подсвечивает сектор зоны цели; при `zone.set` локально сразу переключает UI (оптимистично), ждёт `zone.updated`/ошибку.

## 7. Тесты роутинга/доставки

- Таблица сценариев активности (см. §2.2) как юнит-тесты `TargetManager` с управляемыми часами (`tokio::time::pause` или абстрактный clock).
- Pin/auto/puck zone; офлайн цели; две зоны; фолбэк шайба→локальный микрофон; приоритет шайбы только при совпадении зоны; mute шайбы; смена цели во время записи (цель зафиксирована); кнопка шайбы меняет цель на её зону.
- Доставка: ack ok/failed/timeout/повторный/офлайн; статусы в БД; клиент не вставляет дубль.
- Интеграция с фейковым WS-клиентом и фейковой шайбой (mock connections).
