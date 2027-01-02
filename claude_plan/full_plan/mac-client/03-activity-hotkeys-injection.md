# macOS-клиент 03 — Активность ввода, горячие клавиши, вставка текста, разрешения

> **Редакция 2027-01-01 (Voice Lock):** в **B5** — сегментная фильтрация preview/text выполняется сервером (клиент печатает только owner-verified текст, пустой `ready` стирает черновик и не жмёт Enter); `biometric.state` управляет HUD/индикатором green/red/neutral; команды на встроенном микрофоне owner-gated сервером; локальный инференс в клиенте не делается. Дизайн — `Biometric log/02_plan.md` §7.5; аудит `05_audit_2027-01-01.md`.

## 1. Монитор активности ввода

Цель: раз в секунду сообщать серверу, сколько миллисекунд прошло с последнего ввода пользователя (клавиатура/мышь/тачпад), без содержимого нажатий.

```rust
// activity.rs
#[derive(Debug, Clone)]
pub struct ActivitySample {
    pub idle_ms: u32,
    pub last_input: InputKind,   // Keyboard|Mouse|Trackpad|Touch|Other|None
}
pub trait ActivityMonitor: Send {
    fn sample(&self) -> Result<ActivitySample, ActivityError>;
}
```
Реализация macOS:
- Основной вызов: `CGEventSourceSecondsSinceLastEventType(kCGEventSourceStateHIDSystemState, kCGAnyInputEventType)` (CoreGraphics) → `CFTimeInterval` секунд; `idle_ms = (seconds * 1000.0)` как u32 с насыщением (макс `u32::MAX`). Используется состояние `HIDSystemState` (только аппаратные события): собственные синтетические события вставки (Cmd+V, Unicode) не должны обнулять `idle_ms` и изображать «активность» для роутинга. Разрешений не требует (проверить на машине; при ошибке — пропускать отправку `activity` и ставить флаг недоступности в статусе, а не слать `idle_ms=0`).
- Тип последнего ввода: точный тип (keyboard/mouse) из этого API не получить. Два варианта:
  - если разрешён Input Monitoring/Accessibility и работает CGEventTap для хоткея — запоминать тип последнего события (`keyDown/keyUp/flagsChanged` → Keyboard; `mouseMoved/leftMouseDown/scrollWheel` → Mouse; иначе Other). Это дополнительный бонус, не обязателен для роутинга (сервер использует только `idle_ms`).
  - без tap — `last_input = Other` при `idle_ms < 1000`, иначе `None`.
- Heartbeat: tokio-задача каждые 1000 мс отправляет WS `activity {idle_ms, last_input}` (даже если значение не менялось — сервер использует heartbeat для отметки online; параметр `activity_heartbeat_timeout_ms=5000`). Отправка не блокирует UI; при отсутствии WS — пропустить (после реконнекта продолжить).
- При заблокированном экране/локскрине: по желанию отдавать `screen_locked=true` (можно проверить `CGSessionCopyCurrentDictionary` ключ `CGSSessionScreenIsLocked`; опционально, сервер в MVP не использует, только логирует).
- Приватность: только `idle_ms` и грубый тип; никаких символов, заголовков окон, имён приложений.

## 2. Глобальная горячая клавиша (PTT)

Требование: локальный PTT на Mac — по умолчанию **правый Option (⌥, keycode 61)**; удержание = запись пока держим; двойной тап (в пределах 350 мс) = старт/стоп без удержания; Esc отменяет запись. Комбинация/клавиша настраивается в окне настроек.

Реализация:
- `CGEventTap` listen-only: `CGEventTapCreate(kCGSessionEventTap, kCGHeadInsertEventTap, kCGEventTapOptionListenOnly, mask, callback, userInfo)`, mask = `(1 << kCGEventKeyDown) | (1 << kCGEventKeyUp) | (1 << kCGEventFlagsChanged)`; поместить в собственный `CFRunLoop` на отдельном потоке (или `CFRunLoopGetMain` — отдельный поток надёжнее, чтобы не зависеть от WebView).
  - Отключение tap: в callback обрабатывать `kCGEventTapDisabledByTimeout` и `kCGEventTapDisabledByUserInput` → `CGEventTapEnable(tap, true)`; после сна/пробуждения и при `CGEventTapCreate == NULL` — пересоздавать tap и логировать. Без этого хоткей молча умирает до перезапуска приложения.
- Callback для правого Option: событие `flagsChanged`, определять `keyCode == 61` и нажат ли правый Option по флагам (`CGEventGetFlags(ev)`: `kCGEventFlagMaskAlternate | kCGEventFlagMaskRightAlternate`? В CoreGraphics флаги не различают левый/правый Option; различие по keyCode в событиях `flagsChanged`: при нажатии правого Option приходит flagsChanged с keyCode 61 и флаг Alternate установлен; при отпускании — флаг снят. Проверить на реальной клавиатуре и использовать keyCode+флаги; аналогично для левых модификаторов).
- Логика `both` (по умолчанию):
  - нажатие (down) → запомнить `press_started`, `press_id`, состояние (если уже в tap-режиме — не начинать новое);
  - если клавиша отпущена раньше `hold_threshold_ms=200` → это «тап»: если предыдущий тап был ≤ `double_tap_ms=350` назад и запись не активна → **toggle start** (начать запись); если запись активна → **toggle stop** (завершить запись); иначе просто тап (одиночный тап ничего не делает; двойной тап может быть началом или концом);
  - если удержание ≥ 200 мс → это hold: в момент превышения порога (по таймеру, не дожидаясь отпускания) → **start** запись; при отпускании (up) → **stop** запись. Если во время hold запись уже была активна (например, toggle-режим) — не дублировать.
  - если до истечения порога 200 мс нажата любая другая клавиша или кнопка мыши — это ⌥-комбинация (⌥←/⌥→, ⌥-клик): hold не стартует, press помечается использованным.
  - Режимы настройки: `hold` (только удержание), `tap` (только двойной тап), `both` (по умолчанию). В активном commands-потоке при `both` одиночный короткий тап ничего не делает, двойной тап шлёт **один** `button {action:"tap"}` на старт и один на стоп; в режиме `toggle` одиночный тап шлёт `tap`.
  - Esc (keycode 53) при активной записи (в любом режиме, если tap получает события — либо локальный мониторинг через тот же tap) → отправить `cancel {prompt_id}` (если prompt_id известен из `recording.started`) и завершить локальный захват. Если tap не имеет разрешения, Esc обрабатывается только когда окно в фокусе (не критично; основное — шайба/кнопка).
- Настраиваемая клавиша: окно настроек перехватывает нажатие (через тот же event tap в режиме «захват хоткея» или локальный keyDown в WebView для обычных клавиш; для модификаторов — tap) и сохраняет `Hotkey { keycode: u16, modifiers: u32, label: String, is_modifier: bool, side: Option<Left/Right> }`. Поддержать одиночные модификаторы с учётом стороны (правый Option/правый Cmd/правый Ctrl/правый Shift/Fn), обычные клавиши с модификаторами и F-клавиши. Минимум: правый Option, правый Ctrl, правый Cmd, F13–F15, опционально любые.
- Взаимодействие с сервером (см. `protocol/03` §1.6/1.6a):
  - если у клиента **нет активного commands-потока** (микрофон не стримит непрерывно): при старте записи отправляем `audio.begin {stream_id: новый uuid, activation:"hotkey", started_reason:"hotkey", channels:1, sample_rate:16000, frame_ms:20, pre_roll_ms}` и сразу начинаем слать кадры (из локального pre-roll при тёплой стратегии AC, иначе с нуля); при стопе — останавливаем захват, отправляем `audio.end {stream_id, reason:"hotkey_released"}` (последний неполный кадр дополнить тишиной и пометить `LAST`).
  - если у клиента **есть активный commands-поток** (сервер прислал `capture.start`): при старте шлём `button {action:"tap", press_id, hold_ms}` (toggle) или `{action:"down", press_id}` (hold), при стопе — `{action:"tap", ...}` либо `{action:"up", press_id, hold_ms}`; сервер сам вырежет запись из потока (см. `protocol/03` §1.6a, `server/03` §4.4). Клиент не открывает новый поток.
  - если сервер вернул ошибку (`conflict` — идёт другой промпт/обработка) — показать статус «занято» (тост/меню), запись отменить (если свежий поток — закрыть/не слать).
- При отсутствии разрешения Input Monitoring/Accessibility: хоткей не активен; в настройках показать предупреждение и кнопку запроса; меню может содержать пункт «Хоткей недоступен — выдать разрешение…». Показывать в лог причину (`CGEventTapCreate` вернул NULL).

Контракт:
```rust
// hotkey.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyMode { Hold, Tap, Both }
#[derive(Debug, Clone)]
pub struct HotkeyConfig {
    pub keycode: u16,          // 61 = правый Option по умолчанию
    pub is_modifier: bool,
    pub side: Option<ModifierSide>, // для модификаторов: Right по умолчанию
    pub label: String,
    pub mode: HotkeyMode,      // Both
    pub hold_threshold_ms: u32,// 200
    pub double_tap_ms: u32,    // 350
}
#[derive(Debug, Clone, Copy)]
pub enum HotkeyEvent { Start { press_id: u32 }, Stop { press_id: u32, hold_ms: u32 }, Cancel }
pub trait HotkeyService: Send {
    fn start(&mut self, tx: tokio::sync::mpsc::Sender<HotkeyEvent>) -> Result<(), HotkeyError>;
    fn stop(&mut self);
    fn update_config(&mut self, cfg: HotkeyConfig) -> Result<(), HotkeyError>;
    fn is_active(&self) -> bool;
}
```

## 3. Вставка текста в активное приложение

Получаем WS `text {prompt_id, transcript_id, text, language, final:true, inject:true, mode:"paste"|"type"}`.

### 3.1 Способ по умолчанию: буфер обмена + Cmd+V (`mode="paste"`)

Алгоритм (устойчивый, как в dictt):
1. Проверить `AXIsProcessTrusted()`; если нет — запросить разрешение (см. §4) и попытаться выполнить вставку после выдачи; если всё ещё нет — `delivery_method="clipboard_fallback"` (положить текст в буфер, `text.ack ok=false error="not_trusted"`? или `ok=true method=clipboard_fallback`? Контракт: `ok=false` с error `accessibility_not_trusted`, текст остаётся в буфере; пользователь вставит вручную. В плане: при отсутствии Accessibility текст кладём в буфер, ack `ok=false`, `method="clipboard_fallback"`, error `accessibility_not_trusted`). Если frontmost-приложение — сам VoiceInput (окно настроек в фокусе), вставку не выполнять: `ok=false error="focus_lost"`, текст оставить в буфере и показать уведомление (01 §2 возвращает фокус прежнему приложению после клика по Dock).
2. Сохранить текущее содержимое буфера обмена: `NSPasteboard.general` — прочитать `changeCount`, все items/типы (ограничить: если размер > 8 МиБ или слишком много типов — сохранить только строку/первые данные; для надёжности сохранять полный список items с типами и data до лимита). Сохранить `changeCount` до записи.
3. Записать текст: `clearContents`, `setString(text, .string)`; получить новый `changeCount`.
4. Отправить Cmd+V в активное приложение: два `CGEvent` (keycode `kVK_ANSI_V` = 9, flags `kCGEventFlagMaskCommand`), `CGEventPost(kCGHIDEventTap, ...)`; между keyDown/keyUp небольшая задержка (например, 1–5 мс); источник событий — `CGEventSourceCreate(kCGEventSourceStateHIDSystemState)` или приватный источник `kCGEventSourceStatePrivate` (как в dictt), чтобы не смешивать с физической клавиатурой.
5. Подождать `restore_delay_ms` (по умолчанию 300 мс, настраивается 200–800).
6. Восстановить буфер: прочитать текущий `changeCount`; если он равен нашему после записи (никто другой не менял буфер) → восстановить сохранённые items (или очистить, если сохранённого не было); если `changeCount` изменился (пользователь скопировал что-то в это время) → не перезаписывать (оставить новое содержимое).
7. Отправить `text.ack {prompt_id, ok:true, method:"clipboard_paste", error:null}` (если шаг 4/6 не дал исключения; ошибки CGEvent редко detectable — если AX trusted и события отправлены, считаем ok=true; при `IsSecureEventInputEnabled()` — см. ниже).

Особые случаи:
- **Secure Input включён** (поле пароля, некоторые приложения): `IsSecureEventInputEnabled()` (Carbon/HIToolbox) == true — синтетические Cmd+V/CGEvent могут не дойти до активного приложения (события не доставляются в защищённые поля). Проверить перед вставкой; если secure input — использовать способ `type` (может тоже не сработать в защищённых полях) или вернуть `ok=false error="secure_input_enabled"` и оставить текст в буфере; пользователь вставит вручную. Лучше: попробовать вставить; ack `ok=true`, если secure не обнаружен; при secure — `ok=false` + текст в буфере.
- Терминалы: Cmd+V обычно работает (вставка bracketed paste); если нет — пользователь может выбрать способ «печать Unicode».
- Приложения с собственной обработкой буфера: восстановление работает по changeCount; не восстанавливать, если фокус сменился? Фокус проверять (решение MAC-51: контроль фокуса обязателен) — по AX `AXFocusedWindow`/`AXFocusedUIElement` и PID цели (MAC-30); при смене окна продолжение печатается только после проверки, чужой ввод/клик прекращает коррекцию превью (MAC-31); если не хотим менять буфер пользователя — восстанавливаем через задержку; опция «не восстанавливать буфер» (оставить текст в буфере) в настройках.
- Дубликаты: хранить последние `N=16` обработанных `prompt_id` **в памяти** (без диска; D20), повторный `text` с тем же id игнорировать, но ответить ack идемпотентно. Повторная доставка после реконнекта сервером не делается.

### 3.2 Альтернативный способ: печать Unicode (`mode="type"`, настройка)

- Для каждого символа/графемного кластера текста создать пару `CGEventCreateKeyboardEvent(NULL, 0, true/false)` + `CGEventKeyboardSetUnicodeString(event, len, utf16_units)` + `CGEventPost(kCGHIDEventTap, ...)`; маленькая задержка между символами (0.5–2 мс; для больших текстов — батчи). Ключ keycode 0 игнорируется при заданной Unicode-строке (так работает dictt live.rs). Требует Accessibility; layout-независимо, буфер обмена не трогается. Ограничения: некоторые приложения (Electron/игры) могут не принимать synthetic Unicode; медленнее для длинных текстов (5 мин промпта = тысячи символов: ~2–5 с при 1 мс/символ — приемлемо после стопа, но лучше по умолчанию paste). При ошибке/если ничего не напечаталось — определить нельзя; оставлять как есть; выбирать paste по умолчанию.
- В MVP реализовать оба способа; переключатель в настройках + поле `mode` от сервера учитывать (сервер шлёт `mode:"paste"` по умолчанию; клиент может использовать свой настроенный способ, если `mode` не задан/настройка override? Контракт: `mode` в `text` — рекомендация сервера (`paste`); клиент использует `paste` по умолчанию; если в настройках выбран `type`, использовать `type`; в ack вернуть фактический `method`).

### 3.3 Контракт вставки

```rust
// injection.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InjectMethod { ClipboardPaste, UnicodeTyping }
#[derive(Debug, Clone)]
pub struct InjectOptions {
    pub method: InjectMethod,
    pub restore_clipboard: bool,
    pub restore_delay_ms: u32,
}
#[derive(Debug, Clone)]
pub struct InjectReport {
    pub ok: bool,
    pub method_used: String,   // "clipboard_paste"|"unicode_typing"|"clipboard_fallback"
    pub error: Option<String>, // "accessibility_not_trusted"|"secure_input_enabled"|"paste_failed"|...
}
pub trait TextInjector: Send + Sync {
    fn inject(&self, text: &str, opts: &InjectOptions) -> InjectReport;
    fn has_accessibility(&self) -> bool;
}
```
Вставка выполняется в blocking-потоке (не в tokio-потоке UI/WS), чтобы задержка восстановления буфера (300 мс) и печать не блокировали обработку WS. Очередь вставок последовательная (не вставлять два текста одновременно).

### 3.4 Live-preview, контроль фокуса, Enter после preview и auto-Enter (2027-01-01)

- **Live-preview и фокус**: клиент запоминает `FocusSnapshot { pid, bundle_id }` на старте диктовки (хоткей в момент нажатия; commands — при `recording.started` промпта цели self; button-override — на нажатии). Перед каждым `preview`/финальным `text`/очисткой проверяется frontmost PID (`InjectionEnv::frontmost_pid`, `InjectOptions.expected_focus_pid`, `TextInjector::replace_live(..., expected_focus_pid)`); при переключении в другое приложение промпт отменяется (`cancel`), в чужое окно ничего не печатается (финал — clipboard-fallback `focus_lost`), `clear_live_preview` при смене фокуса не шлёт бэкспейсы в чужой процесс; проактивная проверка в housekeeping 100 мс; тост «Фокус сменился — диктовка отменена». Промпты с `targets_self=false` не контролируются.
- **Enter во время preview (подавление дубля и продолжение)**: глобальный event tap сообщает `HotkeyEvent::Submit` на Enter/Return (keycode 36/76 без Shift/Ctrl/Option/Cmd). Если в поле был вставлен непустой `preview` текущего промпта, клиент помечает отправленную часть (`LivePreviewState.submitted`, `sent_text`), очищает черновик и продолжает печатать последующие preview как суффикс после отправленного текста (граница: точный префикс, иначе словесное выравнивание с правками ASR); финальный `text` вставляет только непустое продолжение после той же границы (`after_submit=true`), иначе не вставляется повторно и уходит `text.ack ok=true method="unicode_typing"` (лог `preview.submitted` / `text.delivered method=preview_submitted`). Повторный Enter сдвигает отправленную границу; чтение и сброс состояния preview для финала атомарны (`take_for_final` под `inject_lock`), поэтому быстрый Enter не приводит к повторной вставке того же промпта.
- **Голосовая команда "end prompt and enter" (`text.auto_enter=true`)**: сервер присылает `text.auto_enter=true` (см. `protocol/03` §2.6, серверный FSM команд), если промпт завершён фразой с суффиксом «и ввод»/«ввод». После успешной вставки финала клиент нажимает Return (keycode 36) через `TextInjector::press_enter(expected_focus_pid)` (только Accessibility разрешён, не Secure Input, frontmost PID совпадает с FocusSnapshot); лог `text.delivered … auto_enter=true pressed`, при неудаче — `text.auto_enter_failed` + тост «Текст вставлен, но Enter не нажат». Если пользователь сам нажал Enter во время preview (`submitted`) — финал без нового продолжения не вставляется и дополнительный Enter не жмётся; при наличии продолжения оно вставляется, затем Enter нажимается по `auto_enter`.
- Контракт вставки дополнен: `InjectOptions.expected_focus_pid: Option<i32>`, `InjectOptions.auto_enter` не нужен (передаётся отдельно по `TextPayload`), `TextInjector::press_enter(expected_focus_pid) -> bool`, `InjectionEnv::frontmost_pid()/press_enter()`.

## 4. Разрешения macOS (TCC) и онбординг

| Разрешение | Зачем | Проверка | Запрос/открытие настроек |
|---|---|---|---|
| Микрофон | захват встроенного микрофона | `AVCaptureDevice.authorizationStatus(for: .audio)` (или CoreAudio после попытки) | `AVCaptureDevice.requestAccess(for: .audio)` (первый раз); открыть `x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone` |
| Универсальный доступ (Accessibility) | синтетические события Cmd+V / Unicode, (часто) event tap | `AXIsProcessTrusted()` | `AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt: true])` + открыть `Privacy_Accessibility` |
| Мониторинг ввода (Input Monitoring) | CGEventTap listen-only для глобального хоткея | `CGPreflightListenEventAccess()` | `CGRequestListenEventAccess()` + открыть `Privacy_ListenEvent` |

- Info.plist обязан содержать `NSMicrophoneUsageDescription` (текст: «VoiceInput записывает голос с микрофона для локальной транскрибации промптов»); для Accessibility отдельного Info.plist ключа нет.
- Разрешения применяются при первом реальном использовании; кнопки в окне настроек вызывают запрос/открывают панель. После выдачи Accessibility/Input Monitoring может потребоваться перезапуск приложения (macOS иногда кэширует решение) — показывать подсказку «Если хоткей/вставка не заработали, перезапустите VoiceInput».
- Проверка статусов — периодически в окне настроек и при действиях; при смене статуса обновлять UI.
- При первом запуске онбординг ведёт по шагам; разрешения можно выдать позже.
- В логах не писать содержимое буфера/тексты; фиксировать только факты ошибок.

## 5. Обработка ошибок и статусы

- Нет сервера/WS: хоткей нажимается — показываем «Сервер недоступен» (тост/меню), захват не стартует (или стартует и буферизует? В MVP: если WS не подключён — не начинать захват, статус ошибки; после реконнекта хоткей работает). Для надёжности можно буферизовать короткий промпт при обрыве WS — вне MVP (см. риски; сервер и клиент на одном Mac обычно).
- Сервер вернул `conflict` на старт записи (идёт другой промпт/обработка): показать статус «Занято», не падать; повторное нажатие после завершения.
- Вставка не удалась: текст остаётся в буфере; показать уведомление/статус в меню («Текст скопирован в буфер — нажмите Cmd+V»); в `text.ack` — `ok=false` с кодом.
- `mic_unavailable`: показать ошибку с кнопкой разрешений.
- Все ошибки логируются с кодом и контекстом (без текстов и токенов).

## 6. Тесты

- Юнит (без GUI, с внедряемыми/абстрагированными вызовами): логика хоткея (hold/tap/both, двойной тап, пороги, start/stop/cancel, press_id) — на таблице последовательностей событий; сохранение/восстановление буфера — абстрактный pasteboard (изменение changeCount, лимиты, отказ от восстановления при внешнем изменении); `InjectReport` коды; дедупликация prompt_id.
- Ручные тесты на Mac: хоткей правый Option в TextEdit/Terminal/браузере/Slack/Telegram; вставка с буфером (проверить восстановление прежнего текста); Secure Input (поле пароля) — корректный ack/фолбэк; отсутствие Accessibility — фолбэк в буфер; событие Esc отменяет запись; клик по Dock-иконке переключает цель и не открывает окно настроек.
- Проверка TCC: чистая установка → первый захват микрофона вызывает системный запрос; после отказа — понятная ошибка и кнопка настроек; хоткей до выдачи Input Monitoring не работает и показывает подсказку; после выдачи — работает.
- Проверка активности: `activity.idle_ms` растёт в тишине и сбрасывается при печати/движении мыши (сверить с секундомером ±200 мс).
- Тест интеграции с сервером: последовательность `capture.start` → `audio.begin` → кадры → `capture.stop`/`audio.end`; хоткей в commands-потоке шлёт `button {action:"tap"|"down"|"up"}`; `text` → вставка → `text.ack` ok.


### 3.5 Минимальный diff live-preview (2027-01-01)

- `preview` содержит накопительный текст; при росте промпта ASR может исправлять уже показанный хвост/пунктуацию. Раньше клиент при несовпадении префикса удалял весь `inserted` и печатал весь `target` заново — видимое «стирание и повторное появление» и квадратичная задержка печати. Теперь `live_preview_delta(old, target)` находит общий префикс по символам и удаляет/печатает только различающийся суффикс (`post_backspaces(delete_chars)` + `post_unicode(insert_suffix)`); состояние `inserted` живёт **на каждый `prompt_id`** (MAC-01) и сбрасывается **без Backspace** при disconnect, wake, focus loss и любом terminal-статусе (`text`/failed/cancelled) (MAC-02), храня PID и время; на новом `prompt_id` старое состояние не стирается и новый промпт начинает с пустого `inserted` (никогда не трогает чужой/предыдущий текст). Превью нового промпта B удерживается до терминального исхода предыдущего A. Вставка обновляет `inserted = target`; пустой `preview` игнорируется; пустой `ready` финал очищает напечатанное превью этого промпта (Q-09).
