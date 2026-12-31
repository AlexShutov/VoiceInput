# Windows-клиент 03 — Активность ввода, хоткей, вставка текста, права/UIPI

## 1. Монитор активности ввода

Цель: раз в секунду сообщать серверу `idle_ms` (сколько миллисекунд прошло с последнего ввода пользователя — клавиатура/мышь), без содержимого нажатий.

```rust
// activity.rs
#[derive(Debug, Clone)]
pub struct ActivitySample { pub idle_ms: u32, pub last_input: InputKind } // InputKind: Keyboard|Mouse|Trackpad|Touch|Other|None
pub trait ActivityMonitor: Send { fn sample(&self) -> Result<ActivitySample, ActivityError>; }
```
Реализация Windows:
- Win32 `GetLastInputInfo(&LASTINPUTINFO { cbSize, dwTime })` из `user32.dll` (через крейт `windows`): `dwTime` — тик (мс) последнего ввода в текущей сессии; `idle_ms = GetTickCount().wrapping_sub(dwTime)` (32-битное вычитание устойчиво к переполнению счётчика раз в 49.7 дней; для `GetTickCount64` взять младшие 32 бита или использовать `GetTickCount` напрямую). Значение `idle_ms` насыщать `u32::MAX`. Точность ~10–15 мс (разрешение тиков), для роутинга достаточно.
- `GetLastInputInfo` учитывает клавиатуру и мышь всей сессии (включая тачпад), не требует прав; если вызов не удался — не отправлять `activity` (лог, флаг `activity_unavailable` в статусе), а не слать `idle_ms=0`: нулевой idle_ms сделал бы ПК вечно «активным» и перетянул бы авто-цель. Собственная вставка (`SendInput`) тоже обнуляет `GetLastInputInfo`: в LL-hook хоткея запоминается время последнего события без флага `LLMHF_INJECTED`, и `idle_ms` считается от него, если `GetLastInputInfo` даёт более «свежее» значение.
- Тип последнего ввода отдельно не получить (как и на Mac); если работает low-level hook хоткея — можно отслеживать тип последнего события (клавиатура/мышь), иначе `last_input = Other` при `idle_ms<1000` и `None` иначе. Сервер использует только `idle_ms`.
- Heartbeat каждые 1000 мс — WS `activity {idle_ms, last_input}` (даже без изменений; сервер считает клиент online по таймауту 5 с). При отсутствии WS — пропуск.
- RDP/несколько сессий: приложение работает в интерактивной сессии пользователя; если пользователь работает через RDP на этот ПК — `GetLastInputInfo` вернёт ввод удалённой сессии (обычно то, что нужно). При заблокированном экране ввод не идёт → idle растёт → авто-выбор может переключиться на другой ПК (ожидаемо). Опционально определять lock (WTSQuerySessionInformation/сессия) — вне MVP.

## 2. Глобальный хоткей (PTT)

Требование: по умолчанию **правый Ctrl (VK_RCONTROL = 0xA3)**; удержание — запись пока держим; двойной тап ≤350 мс — toggle старт/стоп; Esc отменяет запись; настраивается в окне настроек (как на Mac).

Реализация:
- **Низкоуровневый hook клавиатуры** `SetWindowsHookExW(WH_KEYBOARD_LL, proc, hInstance, 0)` на отдельном потоке с циклом сообщений (`GetMessage`/`PeekMessage`) — обязателен message pump; в callback обрабатывать `WM_KEYDOWN/WM_KEYUP/WM_SYSKEYDOWN/WM_SYSKEYUP` для выбранной клавиши/модификатора с учётом стороны (правый Ctrl различается по `vkCode == VK_RCONTROL`; левый/правый отличаются кодами; для обычных клавиш — по `vkCode` + состояние модификаторов `GetAsyncKeyState`/флаги). Callback должен быть быстрым (не блокировать, только вычисления и отправка в канал событий; никаких аллокаций/логов в callback).
  - Hook глобальный, не требует прав администратора; освобождать `UnhookWindowsHookEx` при выходе/переконфигурации.
  - Альтернатива для обычных комбинаций — `RegisterHotKey(hwnd, id, MOD_*, vk)` (не поддерживает одиночные модификаторы вроде правого Ctrl); поэтому основной механизм — WH_KEYBOARD_LL, а `RegisterHotKey` не нужен (или опция позже).
- Логика `both` (по умолчанию), полностью аналогична macOS (`mac-client/03` §2):
  - keyDown: запомнить время/press_id; если запись уже активна в tap-режиме — не начинать вторую;
  - keyUp раньше `hold_threshold_ms=200` → «тап»: если предыдущий тап ≤ `double_tap_ms=350` назад и запись не активна → toggle start; если запись активна → toggle stop; одиночный тап ничего не меняет;
  - удержание ≥200 мс → в момент порога (по таймеру/тику) start; на keyUp → stop (если запись была начата этим hold); повторные события автоповтора клавиши игнорировать (проверять, что клавиша была отпущена/флаги repeat).
  - Режимы настройки: `hold`, `tap`, `both`.
  - Esc (`VK_ESCAPE=0x1B`) при активной записи: hook видит keyDown Esc → отправить `cancel {prompt_id}` и остановить локальный захват; если запись инициирована шайбой, а не этим клиентом — Esc на Windows нажмёт пользователь на Windows-клавиатуре; сервер обработает cancel для активного промпта (в `cancel` можно не указывать prompt_id — сервер отменит активный промпт цели? Контракт `cancel` с `prompt_id` опционально; клиент шлёт `cancel {prompt_id: known or null}`; сервер отменяет активную запись, если она есть). В MVP: cancel от клиента отменяет активную запись хаба (если есть), независимо от источника — удобно; зафиксировать в серверном плане.
- Захват нового хоткея в настройках: окно включает режим «запишите клавишу», hook перехватывает следующее нажатие (для модификаторов — keyDown с ожиданием подтверждения отпускания или просто keyDown правого/левого модификатора), возвращает `Hotkey` в UI; сохранить в конфиг.
- Взаимодействие с сервером (то же, что в macOS-клиенте):
  - нет активного commands-потока: шлём `audio.begin {stream_id: новый uuid, activation:"hotkey", started_reason:"hotkey", channels:1, sample_rate:16000, frame_ms:20, pre_roll_ms}` + кадры; стоп → `audio.end {reason:"hotkey_released"}`;
  - есть активный commands-поток: шлём `button {action:"down", press_id}` / `button {action:"up", press_id, hold_ms}`; сервер вырезает запись из потока.
  - при ошибке сервера `conflict`/нет WS — показать статус «Занято»/«Нет сервера», запись не начинать/отменить.
- Конфликты хоткея с другими программами (например, правый Ctrl в игре/IDE) — hook видит событие глобально, но не блокирует его (не возвращать 1 из callback, чтобы не «съедать» клавишу у других приложений; в режиме захвата хоткея в настройках можно блокировать только в окне настроек). Предупредить пользователя в UI, что правый Ctrl может использоваться и другими программами; при желании выбрать другую клавишу.

Контракт:
```rust
// hotkey.rs
pub enum HotkeyMode { Hold, Tap, Both }
pub struct HotkeyConfig { pub vk: u16, pub is_modifier: bool, pub side: Option<ModifierSide>, pub label: String, pub mode: HotkeyMode, pub hold_threshold_ms: u32, pub double_tap_ms: u32 }
pub enum HotkeyEvent { Start { press_id: u32 }, Stop { press_id: u32, hold_ms: u32 }, Cancel }
pub trait HotkeyService: Send {
    fn start(&mut self, tx: tokio::sync::mpsc::Sender<HotkeyEvent>) -> Result<(), HotkeyError>;
    fn stop(&mut self);
    fn update_config(&mut self, cfg: HotkeyConfig) -> Result<(), HotkeyError>;
}
```

## 3. Вставка текста в активное окно

Получаем WS `text {prompt_id, transcript_id, text, language, final:true, inject:true, mode:"paste"|"type"}`.

### 3.1 Способ по умолчанию: буфер обмена + Ctrl+V (`paste`)

Алгоритм:
1. Снимок буфера обмена: открыть буфер (`OpenClipboard(NULL)` с retry — буфер часто занят другими процессами: до 10 попыток по 50 мс, только затем `clipboard_failed`), получить `GetClipboardSequenceNumber()` до/после; перечислить форматы (`EnumClipboardFormats`), сохранить данные выбранных форматов (как минимум `CF_UNICODETEXT`, а также по возможности `CF_TEXT`, `CF_HTML`, `CF_DIB`/`CF_BITMAP`, `CF_HDROP`, `CF_RTF` — с лимитом суммарного размера, например 8–16 МиБ; слишком большие/экзотические форматы пропустить с логом; для `CF_BITMAP`/GDI-объекты — аккуратно копировать через `CopyImage`/`GetDIBits`, можно ограничиться текстом+DIB). В MVP обязательны `CF_UNICODETEXT` (и `CF_TEXT`), остальные — best-effort; если снимок полного буфера не удался, сохранить хотя бы текст. Закрыть буфер.
2. Записать текст: `OpenClipboard`, `EmptyClipboard`, `GlobalAlloc(GMEM_MOVEABLE, (utf16_len+1)*2)`, скопировать UTF-16 (с завершающим нулём), `SetClipboardData(CF_UNICODETEXT, h)`, при желании также `CF_TEXT` (ANSI, с заменой не-ANSI на `?` — необязательно), закрыть буфер. Запомнить `seq_after = GetClipboardSequenceNumber()`.
3. Перед отправкой убедиться, что пользователь не держит Ctrl/Alt/Shift/Win (`GetAsyncKeyState` для VK_CONTROL/VK_MENU/VK_SHIFT/VK_LWIN/VK_RWIN; подождать до 300 мс, иначе `ok=false error="modifiers_held"`, текст в буфере). Отправить Ctrl+V в активное окно через `SendInput`: массив из 4 `INPUT` (`KEYBDINPUT`): Ctrl down, V down, V up, Ctrl up; `wVk = VK_CONTROL / 'V' (0x56)`; при желании маленькие задержки между событиями (1–5 мс). Использовать скан-коды (`MapVirtualKeyW(vk, MAPVK_VK_TO_VSC)`) для совместимости с приложениями, чувствительными к scan code (некоторые игры/редакторы). Ждать `restore_delay_ms` (300 мс по умолчанию).
4. Восстановление буфера: прочитать `GetClipboardSequenceNumber()`; если он равен `seq_after` (никто не менял буфер после нас) → восстановить сохранённые форматы (`OpenClipboard`, `EmptyClipboard`, `SetClipboardData` для каждого формата с новыми `GlobalAlloc`/копиями; для GDI-форматов — `CopyImage`/`SetClipboardData` с передачей владения); если sequence изменился — не восстанавливать (пользователь скопировал что-то новое). Закрыть буфер.
5. Проверить UIPI перед вставкой (см. §3.3): если активное окно принадлежит процессу с более высокими правами (elevated), чем наш клиент → `SendInput` не доставит события (или доставит с ограничениями); вернуть `ok=false error="uipi_blocked"` и оставить текст в буфере (пользователь вставит вручную Ctrl+V). Если окно обычное — `ok=true method="clipboard_paste"`.
6. Отправить `text.ack {prompt_id, ok, method, error}`. Дедупликация по `prompt_id` (последние 16, в памяти, без диска) — повторный `text` не вставлять дважды, ответить ack идемпотентно; переотправки после реконнекта нет (D20).

Особенности:
- Восстановление буфера может не сработать для приложений с отложенным рендерингом (`SetClipboardData` с NULL и последующей обработкой `WM_RENDERFORMAT`) — при снимке таких форматов данные могут быть недоступны без открытия буфера из другого процесса; MVP: сохраняем то, что отдал буфер; при неудаче снимка — не восстанавливаем (оставляем текст промпта в буфере) и логируем `clipboard_snapshot_partial`, чтобы не затереть пользовательский буфер пустым. Настройка «Восстанавливать буфер обмена» (вкл. по умолчанию) и «Не восстанавливать» (оставить текст).
- Большие тексты промптов (до 5 мин речи ~ несколько КБ) — буфер ок.
- Приложения-терминалы (Windows Terminal, cmd, PowerShell, VS Code terminal): Ctrl+V обычно работает; если нет — переключиться на способ `type`.

### 3.2 Альтернатива: печать Unicode (`type`)

- `SendInput` с `INPUT_KEYBOARD` + `KEYEVENTF_UNICODE`: на каждый UTF-16 код-юнит текста два события (keyDown + keyUp) с `wScan = code_unit`, `wVk = 0`; суррогатные пары отправлять двумя последовательными code unit'ами (эмодзи; некоторые приложения могут не принять — приемлемо, по умолчанию paste). Небольшая задержка между символами (`unicode_char_delay_ms=1`, для больших текстов батчить по несколько событий без задержки? SendInput принимает массив; можно отправлять пачками по 16–64 события с паузой 1 мс; проверить, что не теряются символы). Перед печатью — та же проверка модификаторов (зажатый Ctrl/Alt превращает символы в сочетания клавиш). Не трогает буфер обмена; требует, чтобы активное окно принимало synthetic keyboard input (UIPI-ограничение то же).
- Выбор способа: настройка `injection.method` (`clipboard_paste` по умолчанию / `unicode_typing`); поле `mode` от сервера — рекомендация, клиент может использовать свой настроенный способ, в ack вернуть фактический `method`.
- Вставка выполняется в blocking-потоке (не в tokio/WS-задаче), очередь вставок последовательная; восстановление буфера (300 мс) не блокирует приём WS.

### 3.3 UIPI (целостность процессов)

- `SendInput` не доставляет ввод в окна процессов с более высоким integrity level (elevated/admin), если наш процесс не elevated. Определение: `GetForegroundWindow()` → `GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` → `OpenProcessToken` → `GetTokenInformation(TokenIntegrityLevel)` → сравнить SID integrity: High/System выше Medium. Если foreground elevated, а наш процесс Medium → `uipi_blocked`. Если наш процесс тоже elevated (запущен от админа) — ввод проходит; но тогда хоткей/hook работает, а обычные окна тоже получают ввод (ок). В MVP: клиент запускается обычным (Medium); при `uipi_blocked` — текст остаётся в буфере, ack ok=false, уведомление «Окно запущено от администратора — нажмите Ctrl+V»; то же ограничение действует на `WH_KEYBOARD_LL`: при фокусе elevated-окна не-elevated клиент не получает клавиши — хоткей молча не срабатывает, в UI/логе подсказка «окно от администратора» (вариант — запуск клиента от администратора); в настройках подсказка «Запускать VoiceInput от имени администратора» (ярлык/свойства совместимости) для тех, кому часто нужно вставлять в admin-окна. Не пытаться автоматически повышать права (UAC prompt на каждый запуск нежелателен).
- Secure input аналога как на macOS нет; исключение — окна login/UAC (неактивны для клиента).

### 3.4 Контракт вставки

```rust
// injection.rs
pub enum InjectMethod { ClipboardPaste, UnicodeTyping }
pub struct InjectOptions { pub method: InjectMethod, pub restore_clipboard: bool, pub restore_delay_ms: u32, pub unicode_char_delay_ms: u32 }
pub struct InjectReport { pub ok: bool, pub method_used: String, pub error: Option<String> } // errors: uipi_blocked|clipboard_failed|sendinput_failed|accessibility_not_trusted(нет на win)|...
pub trait TextInjector: Send + Sync { fn inject(&self, text: &str, opts: &InjectOptions) -> InjectReport; }
```

## 4. Доступ к микрофону (Windows Privacy)

- Windows 10/11: параметры «Конфиденциальность → Микрофон» → «Разрешить приложениям доступ к микрофону». Для Win32-приложений отдельного разрешения в манифесте нет; если доступ выключен — WASAPI вернёт ошибку/тишину. В настройках клиента показать статус (по попытке открыть поток/чтению реестра `HKCU\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone` → `Value == Allow`, и `NonPackaged` для классических приложений) и кнопку «Открыть параметры микрофона» (`ms-settings:privacy-microphone`). При ошибке захвата — сообщение и подсказка.
- Микрофонный индикатор в трее Windows загорается при активном захвате (стандартно); при выключенных голосовых командах захват только на хоткей/кнопку (если источник — ПК).
- Антивирус/брандмауэр: клиент только исходящие соединения; при блокировке исходящих — статус «Нет сервера»; подсказка в настройках.
- WebView2 Runtime обязателен для Tauri на Windows (предустановлен в Windows 11 и большинстве Windows 10); portable exe на чистой Windows 10 без WebView2 не стартует — при первом запуске проверять наличие и предлагать установку (Evergreen Bootstrapper); NSIS-установщик подключает загрузчик WebView2 (04 §6).

## 5. Тесты

- Юнит (без реального Win32 через абстракции/или с моками): логика хоткея (последовательности keyDown/keyUp, hold/tap/both, автоповтор, Esc, press_id); логика снимка/восстановления буфера на модели (sequence number, форматы, отказ восстановления при внешнем изменении, частичный снимок); определение elevated (функция сравнения integrity); дедупликация prompt_id; Unicode-печать разбиение на code units/суррогаты.
- Ручные на реальном Windows ПК: `GetLastInputInfo` — idle растёт в тишине, сбрасывается при печати/мыши; хоткей правый Ctrl: hold/tap, двойной тап, Esc отмена, конфликт с другими приложениями не ломает их; вставка в Блокнот, браузер (Chrome/Edge), VS Code, Windows Terminal, Telegram/Telegram Desktop, Word; восстановление буфера (скопировать текст A, вставить промпт, проверить что в буфере снова A); приложение запущено от админа (ярлык) — вставка в elevated окно (например, PowerShell от админа) работает; обычный клиент в elevated окно → `ok=false uipi_blocked`, текст в буфере; отключённый доступ к микрофону → ошибка + кнопка настроек; после включения — работает.
- Интеграция с сервером по LAN: подключение к `ws://MacBook-Pro.local:8720`, hello/hello_ok, activity, capture.start → поток с микрофона ПК, хоткей fresh/override, text → вставка → ack; finalized → upload FLAC 48 кГц на сервер.
- Проверка сна/пробуждения ПК и смены сети: переподключение с backoff; при выключенном MacBook — статус, после включения — восстановление.
- Нагрузка: в простое CPU < 1%, память < 150 МиБ (плюс архивное кольцо до ~70 МиБ при stereo 48 кГц); 2 ч soak без утечек.
