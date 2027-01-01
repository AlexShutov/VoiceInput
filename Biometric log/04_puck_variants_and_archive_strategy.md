# 04 — Two Puck Variants, Dual Archive Storage Strategy & Full Conflict Audit

Date: 2027-01-01. Status: user decisions applied to the consolidated plan (`02_plan.md`), new canonical README (`README.md`); this file is the detailed design + audit report for adding the AMOLED puck variant.

Sources: user message 2027-01-01 (dual strategy/capability/firmware flavors), `glm_review/user_decisions_2027-01-01.md` (earlier Q&A), `../hardware/ESP32-S3-Touch-AMOLED-1.75C/README.md`, `../firmware/docs/PINMAP_AMOLED-1.75C.md`, `../datasheets/README.md`, existing plans in `план работы/`.

---

## 1. Summary of the decision

There are now two puck variants:

| Variant | Display/touch/PMU/IMU | TF slot | Default archive storage |
|---|---|---|---|
| **LCD-1.85B** (existing) | ST77916 360×360 + CST816S, BQ27220/ETA6098, QMI8658A, PCF85063 | **yes** (SDMMC 4-bit, `/sdcard`) | Mac archive; **unless** card is ready AND user enabled «Хранить архив на шайбе» on the puck → switch to puck TF storage |
| **AMOLED-1.75C** (ordered) | CO5300 466×466 AMOLED + CST9217, AXP2101, QMI8658C, no PCF85063 | **no** | **Mac archive always**; connecting it never copies the archive to the puck; the puck settings row/toggle «Сохранять все записи» is **hidden entirely** (2027-01-01 user requirement; no TF slot) |

- The **Mac app/server is the default/full archive host** again (all prompts from all sources, as when no puck is connected).
- **Connecting any puck never triggers a whole-archive copy by itself.** Only an explicit enable action in the puck settings (or the dialog below) may switch storage and (per earlier decision, configurable) backfill the existing Mac archive.
- Electron/Android-free: new capability field tells the server whether archive storage is currently possible; Mac UI shows status and a dialog on false→true transition.

## 2. Capability field (`archive_storage`)

Puck reports an object (in `hello` capabilities, in every status change, and in HTTP `/api/v1/status` snapshot served by hub):

```json
"archive_storage": {
  "hardware": true,          // flavor has a TF slot: LCD=true, AMOLED=false
  "supported": true,         // TRUE only if: hardware && card_present && mounted(FAT32) && writable && free_bytes >= min_free_bytes
  "enabled": false,          // user setting stored in puck NVS («Хранить архив на шайбе»); default false
  "card_present": true,
  "mounted": true,
  "writable": true,
  "free_bytes": 30123456789,
  "total_bytes": 31914983424,
  "reason": "ok"             // ok | no_slot | no_card | mount_failed | unsupported_fs | not_writable | card_full
}
```

Rules:
- `supported=true` iff **all**: board has TF slot (`hardware`), card inserted, mounted as writable FAT32, write-probe succeeds (create+fsync+rename temp), and `free_bytes ≥` effective threshold (proposed default `max(archive.min_free_bytes=256 MiB, 5% of total_bytes)` — configurable; confirm; "не заполнена полностью").
- `supported=false` in all other cases: AMOLED (`hardware=false`, `reason:"no_slot"`), no card (`no_card`), mount/format fail, read-only, full (`card_full`).
- `enabled` is a user preference persisted on the puck (NVS) and only meaningful when `hardware && supported`; it can stay `true` while card is temporarily absent so storage resumes automatically when a valid card returns (no repeat dialog).
- AMOLED: capability always `{hardware:false, supported:false, enabled:false, reason:"no_slot"}`; **settings archive toggle hidden entirely** on the puck screen (no TF slot; 2027-01-01 user requirement; Mac pane may show informational line «нет слота карты — архив на Mac»).
- Puck probes/produces status on boot, card mount/insert/removal polling (awake, card-detect absent → poll every 1–2 s while awake or on settings/prompt/archive activity), free-space check on delivery, and after toggle; sends **new WS message `archive.storage.status {archive_storage:{...}}`** on any change.
- Hub stores latest capability per device; sends `archive.storage.set {enabled}` to puck when user toggles from Mac UI; puck applies NVS + replies status; toggling locally on puck settings directly sends status.

## 3. Dual archive storage strategy (server/Mac)

### 3.1 Modes / policy

`archive.mode`:
- **`mac_local`** (default): Mac archive (`~/Documents/voice/input/...`) stores all prompt audio (all sources, current behavior restored); no push-back deliveries; reference recordings stay in `$DATA/biometric/ref`; AMOLED/no-puck/LCD-without-card/LCD-disabled all use this mode.
- **`puck_card`**: active only when a puck has `hardware=true && supported=true && enabled=true` and is reachable; server pushes finalized archives to that puck's TF card (existing queue/FLAC/ledger/ack rules) and, per earlier user decision/config, deletes local Mac audio after ack (`delete_local_after_puck_ack=true` default in this mode; set false to keep Mac copy as backup). All finalized prompts from all sources are delivered while this mode is active. Reference recording pushed to TF only in this mode (`pushback_include_ref=true`, conditional).
- **Fallback**: if the archive puck becomes offline, loses the card, card becomes unwritable/full (`supported` false) → new prompts use `mac_local` and stay on Mac; mode returns to `puck_card` when supported again. Existing audio already on the card stays there; no automatic re-copy/rehydration from card to Mac.
- **Multi-puck**: `archive_puck_id` = device on which the user enabled storage; other pucks connect without changing mode. Enabling is per-device; if another puck enables, explicit choice switches archive puck (UI confirmation).
- **No copy on connect**: connecting a puck (AMOLED or LCD, even with enabled flag) never copies the whole archive by itself. Copying happens only as explicit enable/backfill action in puck settings/dialog (`archive.backfill_on_enable=true` default per earlier Q5 decision; `backfill_background=true`, low priority; set false for strictly new-only). While mode switches back to `mac_local`, old car-only prompts are not auto-copied to Mac; Mac still has text/DB metadata.
- **Prompt storage while `mac_local`**: Mac archive full (same layout as today); for AMOLED this is permanent. Mac pane shows mode/status and «Очистить архив» for mac_local; when `puck_card`, clearing is done on the puck (local/offline) as decided earlier plus epoch sync, and Mac pane may duplicate the command when online.

### 3.2 Strategy architecture (GoF)
Server (`server/src/archive/`):
- `trait ArchiveStorageStrategy` → **Strategy**:
  - `LocalArchiveStrategy` (default): existing `ArchiveManager` writes FLAC/WAV to Mac archive, DB/FTS unchanged; no deliveries.
  - `PuckCardArchiveStrategy`: enqueues `puck_deliveries` (`archive` + conditional `ref`), serves `/api/v1/puck/deliveries/{id}/audio`, handles ack/ledger/retention, optional local cleanup after ack.
- `ArchiveStoragePolicy` (**State**): computes effective mode from latest capabilities + `archive_puck_id` + online state; emits events `archive.storage.changed {mode, puck_id, capability}` to WS clients/Mac UI; persisted `archive_puck_id`/mode in config/DB.
- `ArchiveCapabilityTracker` (**Repository/Observer**): consumes `hello`/`archive.storage.status`, maintains per-puck capability; exposes `/api/v1/status.archive`.
- `ArchiveManager` delegates finalize writes to selected strategy (no god-object; strategy chosen by policy).
Mac client: status card in Archive/Voice Lock pane; dialog manager reacting to capability transitions (`supported:false→true` while `enabled=false` for that device → show «Карта памяти готова. Включить хранение архива на шайбе?» [Включить]/[Позже]); enabling sends `archive.storage.set {enabled:true}`/HTTP and hub switches policy; on `supported:true→false` show non-blocking warning «Карта шайбы недоступна — новые записи сохраняются на Mac». AMOLED: no dialog; status «Архив: этот Mac (шайба AMOLED без слота карты)». Settings row for puck storage toggle is on the puck; Mac pane mirrors it for convenience.

### 3.3 Protocol/API additions
- WS puck→hub: `archive.storage.status {archive_storage:{...}}` (on changes); hub→puck: `archive.storage.set {enabled:bool}`; `hello` capabilities add `archive_storage` object; hub `hello_ok`/status may include current effective `archive.mode`/`archive_puck_id`.
- HTTP: `GET /api/v1/status` includes `archive:{mode, puck_id?, capability:{...}, enabled, reason}`; `POST /api/v1/archive/storage/enable {device_id, enabled}` (Client token; hub sends `archive.storage.set`); `POST /api/v1/archive/clear {scope:"mac_local"|"puck_card", device_id?}` (mac_local clears Mac archive/DB/texts; puck_card sends clear command/epoch; puck local clear remains offline); existing `GET /api/v1/puck/deliveries/{id}/audio` stays.
- DB: `archive_settings`/`archive_puck_id` persisted; prompts keep existing columns; deliveries only in puck_card mode; add `prompts.archive_location` (`mac|puck`) optional for UI clarity; no global biometric impact.

## 4. Firmware repository / flavor layout (one repo, two folders)

One firmware repository `device_s3/firmware/` (our C++17 app), **not** two copies:

```
device_s3/firmware/
  CMakeLists.txt                  # BOARD_FLAVOR=lcd_1_85b | amoled_1_75c (CMake var/Kconfig; build dirs build_lcd, build_amoled)
  sdkconfig.common.defaults
  sdkconfig.lcd_1_85b.defaults
  sdkconfig.amoled_1_75c.defaults
  components/
    board_api/                    # interfaces (Adapter/Strategy), no board code:
                                  # IDisplay (init/show/hide/setBrightness/sleep/wake/dirty rules/theme hints),
                                  # ITouch, IImu, IPowerMonitor, IArchiveStorage, IPins/IBoardInfo
    app_core/                     # shared C++17: AppController, AudioPipeline, NetClient, ProtocolCodec,
                                  # EnrollmentSession, TeleprompterModel, PromptAnimationController,
                                  # BiometricKeyStore, ArchiveSyncManager (uses IArchiveStorage),
                                  # SettingsModel, power/button state machines (board pins via IPins)
    ui_common/                    # три экрана/анимации синусоид/телепромптер/виджеты по 04-ui-touch-zones §8:
                                  # theme/, animations/{SineWaveField,SineWaveRenderer}, widgets/{BatteryArc,SectorButton,
                                  # ReceiverRing,BottomSectorButton}, screens/{ScreenRouter,MainScreen,SettingsScreen,
                                  # TeleprompterScreen}, teleprompter/WordFlowLayout, resources/{icons,fonts}
                                  # receives IDisplay + DisplayProfile/theme (arc ~23px LCD/31px AMOLED, fps, safe radii)
    flavors/
      lcd_1_85b/
        pins.h                    # old PINMAP (ST77916 QSPI, CST816S, QMI8658A, BQ27220/ETA6098, PCF85063, TF SDMMC)
        display/LcdSt77916Display.cpp  # IDisplay impl (BL_PWM GPIO6 LEDC, ST77916, 16-line buffers, wake)
        touch/TouchCst816s.cpp    # ITouch impl (GPIO4/1)
        power/PowerBq27220.cpp    # IPowerMonitor impl (USB hysteresis via current sign, battery %)
        imu/ImuQmi8658a.cpp
        archive/TfCardArchiveStorage.cpp  # IArchiveStorage: SDMMC 4-bit, FAT32 mount/probe/write/free; reports capability; Strategy
        bsp/                      # wrapper over legacy Waveshare BSP/SPIFFS samples
      amoled_1_75c/
        pins.h                    # new PINMAP_AMOLED-1.75C
        display/AmoledCo5300Display.cpp  # IDisplay impl (CO5300 QSPI, brightness 0x51, even-area, 50-line PSRAM buffers, SLPIN/DSTBON, dark theme/brightness profile)
        touch/TouchCst9217.cpp    # ITouch impl (INT GPIO11/RST GPIO2, mirror flags)
        power/PowerAxp2101.cpp     # IPowerMonitor impl (STATUS1 external power, percent 0xA4, VBAT/VBUS/VSYS ADC, ALDO1 MIC enable, charge config)
        imu/ImuQmi8658c.cpp       # INT1 GPIO21
        archive/NoTfArchiveStorage.cpp    # IArchiveStorage: hardware=false, supported=false, reason=no_slot; no TF writes
        bsp/                      # adapter over esp_board_manager components (esp_lcd_co5300, esp_lcd_touch_cst9217, qmi8658)
  main/                           # thin main: selects flavor via BOARD_FLAVOR, builds AppController
```

- Common core has no `#ifdef BOARD_...` in logic; board selection only instantiates concrete adapters/strategies (factory per flavor). UI/animation common; each display adapter provides `theme_profile` (AMOLED dark background/limited brightness; LCD may use same dark theme for consistency) and timing constraints.
- Storage strategy lives in each flavor folder as requested: LCD = `TfCardArchiveStorage` (runtime capability/probe, enabled toggle handled by common settings/puck protocol), AMOLED = `NoTfArchiveStorage` (**archive toggle hidden in settings**, no row). Capability status is produced by `IArchiveStorage::status()` and sent via common protocol.
- Both flavors share protocol/codec and host tests; build commands documented per flavor; builds produce separate binaries (`voiceinput-puck-lcd`, `voiceinput-puck-amoled`) from same source tree. OTA/device_id distinguishes flavor (`device_id: puck-lcd-01`/`puck-amoled-01`, `hardware` field).
- IDF/toolchain conflict: old LCD plan pinned ESP-IDF 5.5.4; AMOLED Waveshare examples require 5.5.5/6.0.2 and esp_board_manager/LVGL adapter 0.8.0. Preferred: common ESP-IDF 5.5.5 for both (verify legacy LCD BSP compiles in P0); fallback: per-flavor IDF versions/toolchain (document in CI/build matrix). No code duplication.

## 5. Full conflict / inaccuracy audit for adding the new puck variant

Statuses: **FIXED** = updated in this revision or the 2027-01-01 session-2 audit (`05_audit_2027-01-01.md`), including consolidated `02_plan.md`/`README.md`/`03`/knowledge/plan notes; **OPEN** = must be updated in B1/implementation or needs user confirmation.

| # | Location | Conflict / inaccuracy | Resolution |
|---|---|---|---|
| 1 | `Biometric log/02_plan.md` (revised) §1–§17, B-D10/B-D12/B-D13/B-D22/B-D23/B-D19/20, §5.6, §9, tests/milestones B9 | Assumed TF archive is always the single source of truth for all pucks; `pushback_backfill_days=0`; local Mac audio always deleted; global unenroll; advisory default; transfer Mac→puck; keyportability depended on hub registry (`template_mismatch`) | **FIXED** in new consolidated `Biometric log/02_plan.md`: dual strategy `mac_local` default / `puck_card` optional, capability field, conditional push-back/backfill/ref/delete/clear; no transfer; per-device delete; enforcing immediately after binding; puck key self-contained accepted by any hub. |
| 2 | `Biometric log/README.md` (old) Q12 key transfer, Q5/Q6 TF archive, Q7 authoritative policy, R1 defaults | Transfer, advisory, global unenroll, unconditional TF archive | **FIXED** by rewritten README. |
| 3 | `Biometric log/03_settings_ui_analysis.md` | Voice Lock pane has transfer buttons/global unenroll/advisory strings; Archive pane assumes puck TF only; no dual storage status/dialog/AMOLED unavailable row | **FIXED** via revision note + inline edits in §4–§7 (transfer/global unenroll/advisory removed; archive §9 dual storage; U1 implementation later). |
| 4 | `Biometric log/01_research_report.md` | Older research statements: threshold in template, request key read, LittleFS key, transfer §13, advisory/TF-for-all assumptions | **FIXED** (revision note expanded + obsolete sections marked: NVS key, push-after-hello key flow, dual storage conditional, USB button priority, §13 obsolete, B7). |
| 5 | `Biometric log/glm_review/final/02_plan.md` & `final/{README,03...}.md` (old round 1) | Reviewed baseline before later decisions (advisory, transfer, global unenroll, TF all prompts) | **HISTORICAL** (old `final/` moved to `glm_review/archive_pass1_3/final/`; `final/` reserved for round-2 review output; canonical files updated). |
| 6 | `Biometric log/glm_review/user_decisions_2027-01-01.md` | Earlier Q5/Q6 decisions say all prompts on TF + backfill existing + delete local copies + local clear — unconditional | **FIXED** (revision note added: Q6 superseded by dual strategy in `04`; applies conditionally only in `puck_card` mode). |
| 7 | `знания/шайба.md` | Single LCD-1.85B hardware; TF archive unconditional; key as LittleFS `/biometric/owner.vp` (final uses NVS blob); old pins/wake; no AMOLED variant initially (variant bullet added, but archive/key bullets stale) | **FIXED** (updated archive/key/flavor bullets + links to 04/PINMAP_AMOLED). |
| 8 | `знания/обзор_проекта.md` | Voice Lock summary bullets: LittleFS key, TF all prompts/backfill, Q12 transfer, advisory, B9; old D18 | **FIXED** (consolidated decisions, dual strategy, no transfer, per-device delete, AMOLED variant/flavors). |
| 9 | `знания/сервер.md` | Says server owns archive; no explicit strategy/mode/capability; old global unenroll/transfer references in knowledge elsewhere; button old rule (partially already fixed) | **FIXED** revision note + strategy; verify B1 for API docs. |
| 10 | `знания/mac-клиент.md` | Dock Reopen description outdated ("без показа окна и с возвратом фокуса") — code fixed 2027-01-01 | **FIXED** (knowledge updated to show/focus window); archive UI/dual strategy note added. |
| 11 | `знания/протокол.md` | No `archive_storage` capability/messages; no storage mode; button gesture updates need B1 sync | **OPEN** B1 protocol contract update. |
| 12 | `план работы/PLAN.md` | D18/архив/без TF in MVP; hardware list only LCD; archive section assumes Mac only (actually aligns with new default but lacks strategy/capability/AMOLED variant) | **FIXED** revision note + D22/D23 rows (dual variants/storage). |
| 13 | `план работы/device_s3/01-hardware-bringup-toolchain.md` | Single board/pins/BSP; IDF 5.5.4 vs AMOLED examples 5.5.5/6.0.2; only 16MB flash; no AMOLED boards/components | **OPEN** (revision note added): flavor build matrix, IDF compatibility check, board folders. |
| 14 | `план работы/device_s3/02-audio-pipeline.md` | Hardcoded LCD audio pins (MCLK2/BCLK48/LRCK38/DIN39/DOUT47/PA9) and DMA assumptions; new board pins differ (MCLK16/BCLK9/LRCK45/DIN10/DOUT8/PA46); ES7210 channel labels RE/FR/FL differ | **OPEN**: move pins to `IPins`/flavor, verify mic channels/AEC on AMOLED P0. |
| 15 | `план работы/device_s3/03-power-sleep-wake.md` | Assumes BQ27220/ETA6098 USB hysteresis, PCF85063 RTC, touch GPIO4, IMU GPIO8, LCD backlight/PWM; AMOLED has AXP2101 (STATUS1 bit5, percent 0xA4, charge config, ALDO1 MIC), QMI8658C INT1 GPIO21, CST9217 INT GPIO11, no PCF85063 (AXP RTC), CO5300 brightness/sleep/init delays | **OPEN** (revision note): flavor split `IPowerMonitor`/`IPins`; wake mask per flavor; battery policy/AXP rails P0. |
| 16 | `план работы/device_s3/04-ui-touch-zones.md` | LCD-only: ST77916, BL_PWM LEDC brightness/off, CST816S touch, 16-line buffers; AMOLED needs CO5300 brightness reg 0x51/ACL, SLPIN/DSTBON, even coordinates, 50-line PSRAM buffers, CST9217 mirror, dark animation profile, cold-init delay | **FIXED/REVISED 2027-01-01:** файл переписан под три экрана + живые синусоиды (canvas/LUT/glow, бюджет кадра, 30/60 fps) + дуга батареи ~3 мм через `DisplayProfile` (23px LCD/31px AMOLED) + кольцо приёмников (`devices.list`/`select_target explicit`) + настройки (Voice Lock bind/unbind, TF-only archive toggle hidden AMOLED, mute) + телепромптер (слова sky→dark blue, WordFlowLayout); ST77916/CO5300/CST/GDMA остаются в flavor adapters `IDisplay`, проверить на плате (P3/P6). |
| 17 | `план работы/device_s3/05-network-protocol.md` | WS RX buffer 4096 vs new 3.3KB messages need ≥8192; no `archive_storage` capability/status/set; TF archive/backfill/clear assumed unconditional; button semantics updated earlier need final USB priority | **OPEN** (revision note): buffer 8–16KB, add messages, conditional archive; USB priority rule. |
| 18 | `план работы/device_s3/08-contracts-tests-milestones.md` | Board-specific state machine/BSP references; one board build; tests one flavor; button hold old rule already fixed; no archive strategy interface/no-TF variant | **OPEN** (revision note): common interfaces + two flavor test matrix; host tests for both storage strategies. |
| 19 | `план работы/device_s3/{06-ble,07-ambient}.md` | Generic mostly; touch/IMU pins referenced indirectly; variant ID absent | **OPEN low**: ensure per-flavor pins/capability in BLE/WoM tests. |
| 20 | `план работы/server/05-archive-db-hermes.md`, `PLAN.md`, `03-audio-pipeline-commands.md` | Mac archive is canonical (still correct default) but no dual mode/policy/capability/switch/fallback/local clear vs puck clear; references to TF single source elsewhere | **OPEN** (revision note added): add `ArchiveStorageStrategy`/policy tracker, `/api/v1/status.archive`, endpoints, tests. |
| 21 | `план работы/mac-client/01-app-ui-dock-tray.md`, `PLAN.md` | Archive UI assumed only Mac local upload; no storage mode status/dialog/card capability/AMOLED unavailable; Dock click clause already fixed | **FIXED** revision notes + stale transfer/Dock-focus clauses corrected (audit `05`); archive pane storage UI/per-device delete contract remains B5 implementation. |
| 22 | `план работы/protocol/03-ws-messages.md`, `04-http-api.md`, `05-errors-conventions.md` | `hello` capabilities lack `archive_storage`; no `archive.storage.status/set`; keys/DB/API assume TF-only archive; button gesture done; global unenroll endpoints not added yet; new reasons codes needed (`no_slot`,`no_card`, `card_full`,...); `archive_storage` added B1 | **OPEN (B1):** revision notes added in protocol plans (audit `05`); contract updates + golden fixtures happen in B1. |
| 23 | `план работы/windows-client/*` | No conflict for archive default (Mac hub default storage); future Windows mic prompts go to Mac unless puck_card mode active (all sources queued) | **OPEN low**: note in B1. |
| 24 | `план работы/ОТЧЁТ_ГЛМ5_*, ПЛАН_ВСЕЙ_СИСТЕМЫ_ДЛЯ_ГЛМ5.md`, «уточнение плана» | Historical planning docs mention LCD-only board, TF-only archive, old button rule, single board repo | **OPEN/historical**: treat as archive; new `02_plan.md`/04 are source of truth. |

Additional non-document conflicts to resolve in implementation:
- Current `voice-input-server` HTTP roles: `/api/v1/prompts/{id}/audio` is Client|Hermes — puck needs new `/api/v1/puck/deliveries/{id}/audio` (already in plan B-D26) only when `puck_card` mode; default `mac_local` has no puck audio endpoint needs.
- Current protocol crate has no `archive_storage`, `archive.storage.status/set`, `biometric.lock/key` etc.; B1 must add versioned optional fields with fixtures; old hub unknown message behavior `unknown_type/bad_message`.
- Existing macOS client stores archive locally via `archive_ring`/archive upload; that is the correct **mac_local** default; adding `puck_card` mode requires server-side policy and UI only (client upload continues; server routes/deletes). Keep upload original 48k/16k behavior intact.
- Dock click: code now selects this Mac and shows settings window (no focus restore); committed in `9036c3d`; docs/plans/knowledge aligned (audit `05`).
- Firmware currently absent (`device_s3/firmware` only docs); flavor layout must be created before P0; BSP libraries differ: LCD legacy Waveshare BSP vs AMOLED esp_board_manager (`esp_lcd_co5300`, `esp_lcd_touch_cst9217`, `waveshare/qmi8658`), IDF version compatibility must be checked.
- `знания/шайба.md` and plans previously referred to `LittleFS /biometric/owner.vp`; consolidated plan uses NVS blob `biometric.key` (aligned in knowledge and `01` research note; remaining protocol/device plan clauses update in B1).
- New AMOLED screenshot/UI: same LVGL UI can be shared (three screens per `план работы/device_s3/04-ui-touch-zones.md`: Main sine waves/battery arc/receiver ring/gear, Settings Voice Lock + TF-only archive toggle + mute, Teleprompter text/colors/«Готово»); dark theme/higher brightness limit/temperature/burn-in considerations per flavor; no functional UI difference for Voice Lock except archive settings row **hidden** on AMOLED; sine-wave animation profile per flavor (DisplayProfile arc thickness ~31px, fps cap, safe radius).
- Boot/sleep timing: AMOLED panel init has 600+600 ms vendor delays + SLPOUT 120 ms; audio starts at button press independently; first frame may lag; test and optimize in B7.
- Battery/fuel gauge difference changes battery threshold logic (`≤20% warning, ≤3% no write`) — old BQ27220 current percentages vs AXP2101 0xA4; verify accuracy in P0 and per-flavor policy.

## 6. UI changes summary (for `03_settings_ui_analysis.md` / U1)

- **Archive pane** (Mac settings): storage mode card «Хранить архив: этот Mac (полный)» / «Карта шайбы `<id>`»; card capability/status/free space; toggle «Хранить архив на шайбе» (mirror of puck setting, disabled when unsupported); «Очистить архив» scoped to active storage; «Показать папку архива».
- **Dialog** when an LCD puck reports transition `archive_storage.supported false→true` while `enabled=false`: «Карта памяти готова. Включить хранение архива на шайбе?» buttons «Включить» / «Позже»; never for AMOLED (`no_slot`); re-show only on new false→true transition (or once per card mount).
- **Puck settings** (future screen): row «Хранить архив на шайбе» — LCD: switch enabled when `supported=true`, disabled hint «Вставьте карту памяти» when no card/full; AMOLED: disabled «Недоступно — нет слота карты»; hint free space. Toggle stored in NVS and sent `archive.storage.status`.
- **Voice Lock pane**: remove «Перенести голос на устройство…» and transfer UI; «Удалить голос» = delete this device's template only (Mac direct; puck via voice-confirmed phrase on puck; Mac pane future delete-puck-key); keep «Отключить замок» voice-confirmed on puck; no advisory string by default (`Замок активен`, пробный режим only if diagnostic toggle on).
- **Status strings**: archive fallback notice «Карта шайбы недоступна — новые записи сохраняются на Mac»; AMOLED puck settings toggle hidden; Mac pane informational line «Шайба AMOLED (нет слота карты) — архив на Mac».

## 7. Open items to confirm (proposed defaults)

1. `archive.backfill_on_enable`: on explicit enable in puck settings, copy existing Mac archive to card (earlier Q5 decision) vs only new prompts; default proposed **true** (never on mere connect).
2. In `puck_card` mode: delete Mac audio after ack (`delete_local_after_puck_ack=true`, earlier decision) vs keep Mac as backup; proposed **true**.
3. Default `archive_storage.enabled` on LCD puck: **false** until user enables/dialog (proposed); settings toggle on puck.
4. Multi-puck archive owner: proposed `archive_puck_id` = device where enabled; if two attempt, explicit UI confirmation.
5. `min_free_bytes` threshold: proposed effective threshold `max(256 MiB, 5% of total_bytes)` configurable (confirm).
6. IDF version for both flavors: prefer common 5.5.5; fallback separate toolchains if LCD BSP incompatible.
7. Card insertion dialog location: Mac UI dialog + puck screen prompt? Proposed Mac UI dialog first (puck settings shows row), add puck screen prompt later.
