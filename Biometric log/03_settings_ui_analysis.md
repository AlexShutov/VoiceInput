# 03 — Settings / Configuration UI Analysis & Redesign Plan (macOS System Settings style)

> **Revision 2027-01-01 (later decisions applied — supersedes stale details below):** key transfer Mac→puck is removed (no «Перенести голос на устройство…», no transfer device list/approval lineage); per-device deletion replaces global unenroll (Mac pane «Удалить голос с этого Mac» direct; puck voice-confirmed disable/unbind on puck; future Mac pane deletes puck key); default advisory mode removed (enforcing immediately after binding; пробный режим only optional diagnostic); USB button priority and two puck variants apply. **New Archive storage controls (§9):** storage mode card `mac_local` (Mac full archive) vs `puck_card` (LCD-1.85B with ready TF card enabled in puck settings), capability/free-space status, enable dialog on `supported false→true`, fallback warning, AMOLED info row «нет слота карты — архив на Mac» in Mac pane, clear archive scoped to active storage, **puck settings toggle «Сохранять все записи» visible only on flavor with TF slot, hidden on AMOLED** (2027-01-01 user requirement). Puck three-screen UI spec: `план работы/device_s3/04-ui-touch-zones.md`. Detailed design/audit: `04_puck_variants_and_archive_strategy.md`.

Date: 2027-01-01. Status: research + task list, no UI code yet. Companion to [`README.md`](README.md), [`01_research_report.md`](01_research_report.md), [`02_plan.md`](02_plan.md).

Scope note: as agreed, the search for a separate previously-seen server application window is dropped. This file analyses the **configuration UI that exists in the repository** — the `VoiceInput.app` settings window (`mac-client/index.html`, `mac-client/src/styles.css`, `mac-client/src/main.ts`) — which is the current configuration app for server/client settings (server URL/token/port-like fields, microphone, hotkey, injection, permissions, general), and specifies the redesign in the style of macOS **System Settings** (Apple's own settings app). The same design system can later be reused if a standalone server-control app is built.

---

## 1. What exists today (audit)

Files: `mac-client/index.html` (143 lines), `mac-client/src/styles.css` (40 lines), `mac-client/src/main.ts` (521 lines), window config in `mac-client/src-tauri/tauri.conf.json` (window `settings`, 520×700, min 460×560, title `VoiceInput`, `visible:false`, `resizable:true`).

Current structure:
- Header `.topbar` with title + connection text + hub-state badge.
- Status card `.card` with rows (Цель / Источник / Запись / Последний текст / Ошибка).
- **Navigation: `<nav class="tabs">` containing six `<button data-tab="...">` elements** (Сервер, Микрофон, Хоткей, Вставка, Права, Общие) styled as pill buttons; JS toggles `hidden` on `<section class="tab">` blocks.
- Each section is a flat vertical stack of `<label>field name<input/select></label>` with full-width inputs, `label` above control (iOS-like), plus `.actions` rows of generic buttons.
- No sidebar, no grouped rounded sections, no SF Symbols/icons, no toolbar/titlebar integration, no window toolbar/tab semantics, no search/selection model; window is small and narrow; destructive/primary actions visually similar; no field-level validation/layout consistency; no Voice Lock tab yet.
- Visual tokens: system font `-apple-system`, light/dark `color-scheme`, CSS variables-like colors (`#0a84ff`, `#8e8e93`), 13 px body; no macOS materials/vibrancy; no native control styling.

Key problem stated by user: **buttons used instead of tabs** ("вместо табов там использовались просто кнопки") and a "колхозный" (clunky) look instead of a coherent, native-feeling settings app.

## 2. What macOS System Settings looks like (design reference)

Reference: Apple's **System Settings** app on macOS 13–15+ (Ventura/Sonoma/Sequoia/Tahoe), Apple HIG "Settings" page, and native SwiftUI settings apps.

Core conventions:
1. **Window chrome**: unified toolbar/titlebar; left sidebar + right detail pane; traffic-light buttons integrated in sidebar/titlebar; resizable window with minimum size; remembers last selected pane/size; Cmd+, opens Settings.
2. **Sidebar** (`NavigationSplitView` / `List` with `.listStyle(.sidebar)`):
   - translucent sidebar material (`NSVisualEffectView` material `.sidebar` / Tauri `window-vibrancy` "sidebar");
   - items grouped under section headers (small uppercase/secondary labels); each item = SF Symbol icon in a rounded colored tile + label;
   - selection = rounded accent pill; search field at top (optional);
   - width ~215–230 pt; collapsible on narrow widths.
3. **Detail pane**:
   - pane header with large SF Symbol icon/title/subtitle (optional);
   - grouped rounded cards (`Form { Section { ... } }.formStyle(.grouped)`), each card = 1+ rows; row = label leading (13 pt, primary) + control trailing (switch/toggle green accent, popup menu, text field, secure field, stepper, button); secondary helper text below label; separators inset and aligned with text;
   - disclosure groups for advanced options; popovers/sheets for extra info; destructive actions red text/button; status badges with semantic colors (green/blue/orange/red);
   - generous whitespace, consistent alignment grid, no full-width stacked labels-above-inputs unless narrow; no pill-button nav bars.
4. **Controls**: native `Toggle` (switch), `Picker` (menu/pop-up), `TextField`, `SecureField`, `Button`, `LabeledContent`, `ToolbarItem`; SF Symbols; keyboard navigation/accessibility; light/dark automatic; reduced motion respected; Russian localization (product UI Russian).
5. **Information architecture**: sidebar sections grouping functions; each detail pane one coherent task; settings apply immediately or via explicit Save only when needed; inline validation; confirmation dialogs for destructive/irreversible actions.

## 3. Candidate technologies / "apps made specifically for macOS"

| Option | Description | Pros | Cons | Verdict |
|---|---|---|---|---|
| **A. Native SwiftUI/AppKit app** ("VoiceInput Server.app" / rebuilt settings window) | Native macOS app using SwiftUI: `Settings` scene or `Window`, `NavigationSplitView` sidebar, `Form(.grouped)`, `Toggle/Picker/SecureField`, SF Symbols, `NSVisualEffectView` sidebar. Helpers: **SettingsAccess** (orchetect, MIT, ~157★) for `SettingsLink`/opening Settings scene on macOS 13+; **SidebarSettingsKit** (MIT, System Settings-style sidebar prefs windows) as reference/template; Apple HIG Settings. Integrate with hub via local HTTP admin API/CLI/config files. | Authentic System Settings look and feel, native controls/accessibility/vibrancy/animations, true "made for macOS" app; no webview quirks. | New Swift toolchain/package/app bundle & signing in repo; separate UI codebase from Rust server; state fetched via API/CLI; longer implementation/prototype time. | **Best for a truly native settings app**; recommended if the goal is System Settings fidelity and a standalone server-control app. |
| **B. Tauri 2 redesigned settings window** (existing app) | Rewrite `index.html`/`styles.css` to a sidebar + detail layout (`grid: 216px 1fr`), grouped cards with macOS-style rows (label left, control right), SF-like inline SVG icons, `hiddenTitleBar`/overlay traffic lights, window-vibrancy sidebar material (`tauri-apps/window-vibrancy`, MIT, ~1k★) or Tauri window effects, save-on-change, grouped sections, Voice Lock tab integrated. | Reuses existing Rust/TS code, Tauri commands/config, one build, direct server state; fastest to ship; fixes buttons-as-tabs immediately; consistent with existing client design. | WebView UI not truly AppKit-native; must carefully emulate materials/typography/focus behavior; no real native sidebar list semantics (can use ARIA listbox though). | **Recommended pragmatic path** for the existing repo config UI; yields "System Settings-like" appearance with low risk. |
| **C. Web admin served by hub** | Browser page from server (`http://127.0.0.1:8720/admin`) with same sidebar CSS. | Zero app packaging; headless-friendly. | Browser tab, not a macOS app; no window chrome/tray integration; least "native". | Fallback/diagnostic only. |
| **D. Hybrid** | SwiftUI shell hosting WKWebView content. | Native chrome + web content. | Complexity; awkward state bridge; no clear win. | Not recommended. |

**Recommendation:**
- **Primary**: redesign the existing `VoiceInput.app` settings window with **Option B** (Tauri 2) into a System Settings-style sidebar + grouped detail cards, including the new Voice Lock tab; ship as the actual config UI users see.
- **Research/prototype decision gate**: build a small SwiftUI prototype (Option A) using `NavigationSplitView` + `Form(.grouped)` + SettingsAccess pattern (optionally SidebarSettingsKit as MIT reference) to evaluate whether a dedicated native SwiftUI "VoiceInput Server" settings app is worth adopting for server administration; if yes, share information architecture/labels and hub HTTP admin API with Option B.
- Either way, **no buttons-as-tabs**: navigation is a sidebar list (or native tab view/toolbar if ever horizontal), not pill buttons.

## 4. Proposed information architecture (sidebar groups)

Russian UI labels (product), code/docs English. Sidebar sections, each with SF-symbol-style icon:

1. **Обзор** — состояние хаба (подключён/слушает/запись), сервер версия/protocol, быстрые действия (проверить подключение, выбрать цель, авто/этот Mac, язык).
2. **Подключение / Сервер** — WS URL, HTTP base, порт, токен клиента (secure field + reveal/copy), имя клиента, зона, client_id (read-only + copy), проверка соединения.
3. **Голос и ввод**:
   - Микрофон: устройство, тест уровня, политика прогрева, pre-roll, архивное кольцо, команды на встроенном микрофоне.
   - Хоткей: режим (both/hold/tap), порог удержания, двойной тап, изменение клавиши, Esc-отмена.
   - Вставка: способ (clipboard/unicode), задержки, восстановление буфера, логирование текстов.
4. **Голосовая блокировка (Voice Lock)** (new): статус замка/шаблона/режима, привязка (телепромптер 3 предложения с подсветкой слов), тест голоса («Проверить голос»), порог/чувствительность, отключение замка на этом Mac, удаление голоса с этого Mac (per-device); одобрение перепривязки шайбы (`enroll.approve`); без переноса ключа между устройствами.
5. **Архив** — загрузка исходного качества (48 кГц FLAC), размер буфера/последняя загрузка, очистка временных файлов, путь архива (reveal); режим хранения (`mac_local` полный архив на Mac / `puck_card` — карта шайбы LCD когда готова и включена), доступность карты/free space, диалог включения при `supported false→true`, предупреждение fallback, AMOLED — нет слота карты; очистка архива по активному режиму.
6. **Права** — Микрофон / Универсальный доступ / Мониторинг ввода: статус-бейдж + кнопки «Запросить»/«Открыть настройки»/«Перепроверить»; подсказки.
7. **Общие** — автозапуск, показ в Dock, иконка в строке меню, язык (ru/en задел), звуковые подтверждения, частицы/анимации настроек.
8. **Диагностика / О программе** — версии сервера/клиента/protocol, логи, папки данных, «Открыть папку данных», сведения о лицензиях моделей.

Layout examples:
- Row: `[SF icon] Показывать в Dock            [Toggle ● ]` + helper text below label.
- Grouped card "Сервер": secure field row with trailing eye/copy buttons; "Проверить подключение" as secondary button row with status badge.
- Destructive "Удалить эталон голоса" in a separated group, red text button with confirmation sheet.
- Status card at top of "Обзор" using large rounded card + semantic badges (as in System Settings → Network/Wi-Fi style).

## 5. Research tasks (to answer before/during implementation)

| ID | Research question | Output |
|---|---|---|
| R-UI-1 | Inventory every field/action currently in `mac-client/index.html` + planned Voice Lock/Archive storage fields (no transfer fields); group according to §4; detect redundant/missing settings | Field inventory + IA table |
| R-UI-2 | Study macOS System Settings/HIG details: sidebar width/materials, card radii/paddings, row heights/typography, toggle/popup/secure field behavior, dark mode colors; capture reference measurements/screenshots | Design tokens (spacing/radius/colors/typography) |
| R-UI-3 | Evaluate SwiftUI prototype vs Tauri restyle: `NavigationSplitView`, `Form(.grouped)`, SettingsAccess/SidebarSettingsKit; Tauri `window-vibrancy`/window effects, `hiddenTitleBar`/overlay traffic lights; accessibility (VoiceOver labels, focus order) | Prototype report + recommendation |
| R-UI-4 | Decide whether to build a dedicated native SwiftUI server settings app now, or restyle existing Tauri window first and defer native app; define hub admin API/CLI surface needed by each | Decision + API list |
| R-UI-5 | Check window sizing/behavior (default 760×560, min 680×480; sidebar collapsible), restore last pane/size, Cmd+, shortcut, single-instance behavior | UX spec |
| R-UI-6 | Typography/localization: Russian copy consistency, label casing, helper texts, error messages; SF Symbols availability vs inline SVG set | Copy deck + icon set |

## 6. Implementation task list

**UI design foundation**
1. Build token set (sidebar width 216–224 px, material/vibrancy, card radius 10–12 px, row min-height 36–40 px, label/helper typography, accent/status colors, dark/light) and shared CSS/components.
2. Replace `<nav class="tabs"><button>` with an accessible **sidebar list** (`role="listbox"/navigation`, selected item state) + detail pane; remove pill-button tabs completely. Keep URL/hash/deep-link to pane for tests.
3. Window chrome: configure Tauri window (`titleBarStyle`/hiddenTitleBar overlay, traffic lights inset), sidebar vibrancy via `window-vibrancy` or Tauri effects, window size/restore, Cmd+, opens settings; verify dark/light and reduced motion.
4. Convert every existing section to grouped cards/rows (label leading, control trailing, helper text, section headers); align controls grid; replace inline action buttons with row-level actions/status where appropriate; secure token field with reveal/copy icons; permission rows with semantic badges.
5. Add **Voice Lock** pane: status card (lock state/mode/voiceprint), teleprompter enrollment with per-word highlight (spans bound to `enroll.progress`), test voice score, template folder reveal, per-device delete/re-enroll («Удалить голос с этого Mac»), disable lock on this Mac, enrollment replacement approval row (`enroll.approve`); no key-transfer list/buttons. Archive pane adds dual storage status/controls per §9.
6. Add **Обзор** pane (status + quick actions) and **Диагностика** pane (versions, data folder reveal, logs); move server check/language there or group logically.
7. Feedback/validation: inline errors, dirty/saved indicator, disabled/enabled states, destructive confirmation sheets, loading/empty states, toasts consistent with System Settings style.
8. Accessibility & keyboard: focus order, VoiceOver labels, Escape/enter handling, full keyboard navigation; ensure text contrast/dark mode.
9. Tests: extend UI/main.ts state tests (pane selection, save triggers, Voice Lock teleprompter progress fixture replay, per-device delete/disable controls, Archive storage mode/capability dialog/fallback banner, clear scopes); snapshot/screenshot comparison (light/dark) against reference System Settings style; keep existing Rust client tests (101) and `npm run build` green; manual visual review on macOS hardware.
10. Docs/knowledge: update `план работы/mac-client/01-app-ui-dock-tray.md`, `знания/mac-клиент.md`, session memory; record final tokens/screenshots.

**Optional native SwiftUI track (if R-UI-3/R-UI-4 approves)**
11. Swift Package prototype: `NavigationSplitView` sidebar + `Form(.grouped)` detail; SettingsAccess/SidebarSettingsKit evaluation; connect to hub local admin API/CLI; compare screenshots; decision gate before committing to a separate `.app` build/signing pipeline.

## 7. Acceptance criteria for the UI redesign

- No buttons-as-tabs anywhere: navigation is a sidebar with grouped sections, icons, selection highlight (or native tabs if ever horizontal); keyboard/VoiceOver accessible.
- Visual/structural match to macOS System Settings conventions (sidebar material, grouped rounded cards, label-left/control-right rows, native-looking switches/menus, semantic badges, restrained primary actions); consistent in light/dark mode.
- All existing settings and actions remain reachable and functional; Save/apply semantics preserved; token never logged.
- Voice Lock pane supports enrollment, teleprompter highlight, test, per-device delete and lock toggle (no key transfer); Archive pane matches §9 (dual storage mode, card capability, enable dialog, fallback warning, scoped clear, AMOLED unavailable row); layout holds at default/min window sizes and with long Russian labels.
- Existing tests plus new UI tests green; `npm run build` succeeds; manual review on macOS passes.

## 8. References

- Apple Human Interface Guidelines — Settings: https://developer.apple.com/design/human-interface-guidelines/settings
- SwiftUI `Settings` scene documentation: https://developer.apple.com/documentation/swiftui/settings
- `SettingsAccess` (SwiftUI Settings scene access, MIT): https://github.com/orchetect/SettingsAccess
- `SidebarSettingsKit` (System Settings–style sidebar prefs windows, MIT): https://github.com/chengzi-io/SidebarSettingsKit
- `window-vibrancy` (Tauri/tauri-apps window materials incl. sidebar, MIT): https://github.com/tauri-apps/window-vibrancy
- Current UI evidence in repo: `mac-client/index.html` lines 26–31 (button nav), `mac-client/src/styles.css`, `mac-client/src/main.ts`, `mac-client/src-tauri/tauri.conf.json` window `settings`.


## 9. Revision 2027-01-01 — UI changes for user decisions and AMOLED variant

1. **Archive pane**: replace single-card «Карта шайбы» block with:
   - Storage mode card: «Архив: этот Mac (полный)» (mac_local, default incl. AMOLED/no puck/LCD card not ready/disabled) or «Архив: карта шайбы `<device_id>`» (puck_card); secondary text: card capability status, free/total, last delivery.
   - Row/toggle «Хранить архив на шайбе» mirroring puck NVS `archive_storage.enabled` (disabled when no card/full; helper «Вставьте карту памяти»); for AMOLED Mac pane shows informational line «Недоступно в этой версии шайбы (нет слота карты)» (the puck's own settings toggle is hidden entirely on AMOLED). Primary toggle is in puck settings; Mac pane mirrors it via `POST /api/v1/archive/storage/enable`.
   - Dialog (sheet) on capability transition `supported:false→true && enabled:false` for LCD puck: title «Карта памяти готова», text «Включить хранение архива на шайбе `<device_id>`?», buttons «Включить» / «Позже»; no dialog for AMOLED/no_slot. Warning banner when active puck_card loses card/becomes full: «Карта шайбы недоступна — новые записи сохраняются на Mac».
   - «Очистить архив» scoped: mac_local clears Mac archive/DB/texts; puck_card explains «Архив очищается на шайбе (работает офлайн в настройках шайбы)» + optional online trigger; confirmation sheet.
2. **Voice Lock pane** cleanup: remove transfer device list/buttons and approval-lineage sheet; `enroll.approve` row stays for puck re-binding; lock status strings without default advisory (пробный режим only if optional diagnostic toggle enabled); destructive group «Удалить голос с этого Mac» (per-device, confirmation sheet lists mac_mic template + local folder; archives untouched); hint Mac pane future delete-puck-key; puck settings row «Отключить замок голоса»/«Отвязать голос» use teleprompter confirmation phrases (puck UI, same card style).
3. **Puck settings screen**: add toggle «Сохранять все записи» / «Хранить архив на шайбе» row (LCD: switch enabled when card ready + free space; disabled hint when no card/full/format fail; **AMOLED: row hidden entirely**); plus Voice Lock bind/unbind buttons and canonical disable/enable + mute; confirmation-phrase screens for disable/unbind via teleprompter as previously specified. Full layout/polar controls: `план работы/device_s3/04-ui-touch-zones.md` §5.
4. **Sidebar/data**: «Архив» group includes storage mode, card capability/free, clear; Voice Lock status cards use lock state + mode; `archive_storage` capability drives badges (green ready, gray no slot, orange no card, red full/error).
5. **Tests**: capability transition dialog (LCD only), no dialog for AMOLED, toggle disable states, storage mode cards, fallback banner, clear confirmation scopes; remove tests for transfer/global unenroll/advisory default.
