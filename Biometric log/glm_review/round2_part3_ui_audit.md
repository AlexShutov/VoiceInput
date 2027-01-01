ROUND 2 REVIEW INPUT — Voice Lock consolidated plan (2027-01-01, after audit; canonical files under `Biometric log/`).

Part 3/4: 03_settings_ui_analysis.md + 05_audit_2027-01-01.md.


===== FILE: Biometric log/03_settings_ui_analysis.md =====

# 03 — Settings / Configuration UI Analysis & Redesign Plan (macOS System Settings style)

> **Revision 2027-01-01 (later decisions applied — supersedes stale details below):** key transfer Mac→puck is removed (no «Перенести голос на устройство…», no transfer device list/approval lineage); per-device deletion replaces global unenroll (Mac pane «Удалить голос с этого Mac» direct; puck voice-confirmed disable/unbind on puck; future Mac pane deletes puck key); default advisory mode removed (enforcing immediately after binding; пробный режим only optional diagnostic); USB button priority and two puck variants apply. **New Archive storage controls (§9):** storage mode card `mac_local` (Mac full archive) vs `puck_card` (LCD-1.85B with ready TF card enabled in puck settings), capability/free-space status, enable dialog on `supported false→true`, fallback warning, AMOLED row «нет слота карты — архив на Mac», clear archive scoped to active storage, puck settings row «Хранить архив на шайбе» (disabled for AMOLED). Detailed design/audit: `04_puck_variants_and_archive_strategy.md`.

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
   - Row/toggle «Хранить архив на шайбе» mirroring puck NVS `archive_storage.enabled` (disabled when hardware=false/no card/full; helper «Вставьте карту памяти»); for AMOLED row disabled: «Недоступно в этой версии шайбы (нет слота карты)». Primary toggle is in puck settings; Mac pane mirrors it via `POST /api/v1/archive/storage/enable`.
   - Dialog (sheet) on capability transition `supported:false→true && enabled:false` for LCD puck: title «Карта памяти готова», text «Включить хранение архива на шайбе `<device_id>`?», buttons «Включить» / «Позже»; no dialog for AMOLED/no_slot. Warning banner when active puck_card loses card/becomes full: «Карта шайбы недоступна — новые записи сохраняются на Mac».
   - «Очистить архив» scoped: mac_local clears Mac archive/DB/texts; puck_card explains «Архив очищается на шайбе (работает офлайн в настройках шайбы)» + optional online trigger; confirmation sheet.
2. **Voice Lock pane** cleanup: remove transfer device list/buttons and approval-lineage sheet; `enroll.approve` row stays for puck re-binding; lock status strings without default advisory (пробный режим only if optional diagnostic toggle enabled); destructive group «Удалить голос с этого Mac» (per-device, confirmation sheet lists mac_mic template + local folder; archives untouched); hint Mac pane future delete-puck-key; puck settings row «Отключить замок голоса»/«Отвязать голос» use teleprompter confirmation phrases (puck UI, same card style).
3. **Puck settings screen**: add «Хранить архив на шайбе» row (LCD: switch enabled when card ready + free space; disabled hint when no card/full/format fail; AMOLED: disabled «Недоступно — нет слота карты»); confirmation-phrase screens for disable/unbind as previously specified.
4. **Sidebar/data**: «Архив» group includes storage mode, card capability/free, clear; Voice Lock status cards use lock state + mode; `archive_storage` capability drives badges (green ready, gray no slot, orange no card, red full/error).
5. **Tests**: capability transition dialog (LCD only), no dialog for AMOLED, toggle disable states, storage mode cards, fallback banner, clear confirmation scopes; remove tests for transfer/global unenroll/advisory default.


===== FILE: Biometric log/05_audit_2027-01-01.md =====

# 05 — Audit of the Consolidated Voice Lock Plan (2027-01-01, session 2)

Scope: full consistency audit of `README.md`, `02_plan.md`, `03_settings_ui_analysis.md`, `04_puck_variants_and_archive_strategy.md`, `01_research_report.md` against component plans (`план работы/{protocol,server,mac-client,device_s3}`), knowledge (`знания/*.md`) and user decisions (server-first order, teleprompter decomposition T1–T10, two puck variants, dual archive strategy, per-device keys, enforcing immediately, USB button priority, no global unenroll/transfer).

Result: **no blocking contradiction found**; 19 stale/inconsistent items fixed in docs/knowledge without changing user decisions. Remaining items are open defaults to confirm or B1 contract updates (already noted in `04` §5).

## Fixes applied in this audit

| # | Finding | Fix |
|---|---|---|
| 1 | Calibration milestone inconsistent: B7 in development order/milestones, but B8 in README D-5/open#10, `02` B-D21/§7.6/config comments, knowledge, `01` §13 | Normalized to **B7** everywhere (historical B8 noted in `01`/audit) |
| 2 | `03` §4–§7 still had inline transfer buttons/global unenroll/advisory and Mac-only archive pane despite revision note | Inline edits: Voice Lock pane (enrollment/teleprompter, test, per-device delete/disable, `enroll.approve`, no transfer), Archive pane dual storage (mode/capability/dialog/fallback/clear/AMOLED), R-UI-1, tasks, tests, acceptance |
| 3 | `план работы/PLAN.md` stale: «кнопка на USB запись не запускает», «предложено/уточняется», Dock focus restore, TF-only MVP item, IDF 5.5.4 | Updated §4.2, D18, M0, §8.11 Dock (now shows window, committed `9036c3d`), §9.15/§9.17 USB button priority confirmed, revision note extended |
| 4 | `mac-client/PLAN.md` claimed Dock click returns focus to previous app; `mac-client/01` UI revision still mentioned «перенос ключа» | Fixed both; added concise 2027-01-01 revision notes to all previously missing protocol/server/mac-client plan files (protocol `PLAN,01,02,05`; server `PLAN,01,02,03,04,06`; mac-client `PLAN,02,03,04`) |
| 5 | Knowledge stale: USB button «предложено/уточняется» (`сервер`, `шайба`, `обзор`), Dock «не закоммичен» (`обзор`), B8 calibration, typo in `сервер` archive clear, missing Voice Lock dev-order/contract notes | Updated `знания/{обзор_проекта,сервер,шайба,mac-клиент,протокол}.md` (confirmed USB priority, B7, Dock committed `9036c3d`, server-first order + Gate G-Mac, protocol B1 note) |
| 6 | `protocol/03` §1.6a still said USB button gestures «предложено/уточняется», no button priority; `device_s3/03` same | Confirmed `button_talk_on_usb=true`; documented button priority (button-started prompt disables phrases; button press stops ambient prompt; phrases resume after) |
| 7 | `device_s3/05` WS RX buffer 2048–4096 insufficient for 3.3 KB `biometric.key`/expanded hello | Raised to ≥8192, recommended 16384 (JSON limit ≤16 KiB) |
| 8 | IDF 5.5.4 hardcoded in `PLAN.md` M0, `device_s3/PLAN.md`, `device_s3/01`, `device_s3/08`, `device_s3/03` vs AMOLED examples 5.5.5/6.0.2 | Proposed common 5.5.5 for both flavors with P0 LCD-BSP check; documented fallback separate toolchains (marked pending confirmation, README open#7) |
| 9 | Message naming mismatch: `biometric.test` vs `test.begin/ready/result`; enrollment approve set | Standardized **`biometric.test.begin/ready/result`** and **`enroll.approve_required` / `enroll.approve` (WS or HTTP) / `enroll.approved`** in `02` B-D24/T4/T10/§5.1/§5.3/§8.1 |
| 10 | Ambiguity: puck lock disable requires voice phrase on puck, but `biometric.disabled.set` came «from Mac pane» | Clarified: Mac pane as trusted client may toggle puck lock/enable directly via `biometric.disabled.set`; voice phrase required for operations initiated on the puck screen; enable always no phrase (README D-9, `02` B-D24/§5.3/§8.2) |
| 11 | §6 key conflict left open question «or flags conflict requiring Mac confirm?» | Resolved as default: device key authoritative, hub registers/updates and logs conflict, no Mac confirmation |
| 12 | Enrollment sentences config had placeholder `[3 Russian sentences as before]` with no actual text | Added 3 proposed Russian sentences in `02` §12 (marked proposed default for T1/B3, confirm wording) |
| 13 | `min_free_bytes` described ambiguously as «256 MiB or 5%» | Proposed effective threshold `max(256 MiB, 5% of total_bytes)` (configurable) in README/`02`/`04`; marked pending confirmation |
| 14 | Acceptance demanded T1–T10 tested at Gate G-Mac, impossible for C++ T8/T9 before puck B6 | Staged acceptance: T1–T5 server + T6/T7/T10(Mac) at G-Mac; T8/T9 C++ parity/T10(puck) in B6 |
| 15 | B6 prerequisite wording implied both boards validated before flavors; U1 said then/parallel inconsistently | B6: LCD P0/flavor first, AMOLED flavor second; U1: after B5 functional, may overlap |
| 16 | Dock fix marked uncommitted in README D-12, `02` §11, knowledge | Updated to committed `9036c3d` |
| 17 | `01_research_report.md` stale inline claims (LittleFS, `biometric.key.set`, read-every-connect, unconditional TF, USB pending, §13 transfer, Mac folder reference, B8) | Expanded revision note; updated exec summary items 2/5/6/8, R3–R5/R9, §5.3/§6.1/§6.3/§6.4/§6.5/§7/§8.1/§13 headings/paths; marked §9 historical and §13 OBSOLETE |
| 18 | `glm_review/user_decisions_2027-01-01.md` item 6 (TF archive single source of truth) looked unconditional | Added historical note: superseded by dual-storage decision (`mac_local` default, `puck_card` conditional); other items integrated |
| 19 | `04` firmware tree typo `LcdSt77916Display.#` / `AmoledCo5300Display.#`; audit statuses outdated; README D-10 typo «1.5s» | Fixed to `.cpp`; `04` audit statuses updated (rows 3,4,6,21 fixed; row 22 OPEN B1 with revision notes); README «1.5 s card polling»; document index updated with `05` and round-2 review files |

## Open defaults / decisions to confirm (not changed, proposals)

1. `archive.backfill_on_enable = true` — explicit enable copies existing Mac archive to card; never on mere connect. Proposed default: **true**.
2. `archive.delete_local_after_puck_ack = true` — in `puck_card` mode delete Mac audio after puck ack (texts/DB remain). Proposed default: **true**.
3. `archive_storage.enabled = false` by default on LCD puck until user enables via dialog/settings on puck. Proposed default: **false**.
4. `archive.min_free_bytes` threshold — proposed effective **`max(256 MiB, 5% of card total)`**, configurable; card polling `1500 ms` while awake. Proposed default: as stated.
5. Card-ready dialog location — proposed **Mac UI dialog first** ([Включить]/[Позже]); optional puck-screen prompt later.
6. Common ESP-IDF version — proposed **5.5.5 for both flavors**; verify legacy LCD BSP compiles in P0; fallback separate toolchains (LCD examples historically 5.5.4, AMOLED 5.5.5/6.0.2).
7. Enrollment text wording — proposed 3 Russian sentences in `02` §12 (T1/B3 can adjust without contract change).
8. Still open low-priority (unchanged): touch-wake screen behavior on battery; `button_ptt_threshold_ms`/button stop timeout tuning; multi-puck `archive_puck_id` explicit switch confirmation; `archive_puck_id` conflict UI.

## Remaining B1 contract work (tracked, not contradictions)

- Protocol crate/spec updates with golden fixtures: `archive_storage` capability in hello/status, `archive.storage.status/set/changed`, `archive.pending/ack/cleared`, `biometric.*` (key/read/delete/lock/state/result/disabled/updated), `enroll.*`, `biometric.test.begin/ready/result`, `button` gesture + USB priority, error codes/reasons; removal of `biometric.transfer.*`; C++ parity spec.
- Server canonical plans §B1–B4 (already have revision notes): config sections, biometric module, gates, dual archive policy/tracker/strategies/endpoints/DB migrations.
- Mac-client B5/U1 contracts (revision notes added): teleprompter reducer fixture tests, Voice Lock/Archive panes, HUD, per-device delete/disable, dialog/fallback.
- Device_s3 B6/P0: flavor build matrix, pin/board adaptation, WS RX buffer 8–16 KB, no-TF strategy (AMOLED), archive settings row, teleprompter/confirmation UI.

## GLM 5.4 Max review round 2 (prepared this session)

- `glm_review/PROMPTS.md` rewritten for new sessions: portable `ARCHITECT HANDOFF` slot in every prompt (previous handoff pasted into next prompt), token-disciplined reasoning, final pass reads whole plan and writes fully rewritten files into `glm_review/final/`. Ready-to-send first message: `glm_review/ROUND2_FIRST_MESSAGE.md`.
- Review parts (sizes ~15–20k tokens; actual bytes): `round2_part1_decisions_plan_core.md` (README + `02` §1–§7, ~41 KB), `round2_part2_plan_rest_archive.md` (`02` §8–§15 + `04`, ~49 KB), `round2_part3_ui_audit.md` (`03` + `05`, ~30 KB), `round2_part4_research.md` (`01`, ~54 KB), `round2_final_full_plan.md` (README + full `02` + `03` + `04`, ~113 KB, final pass).
- Old round-1 artifacts preserved: `PROMPTS_pass1_3_2027-01-01.md`, `review_pass1/2.md`, old parts, and old `final/` moved to `glm_review/archive_pass1_3/final/`; `final/` is empty for round-2 output.
