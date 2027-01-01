ROUND 2 REVIEW INPUT — Voice Lock consolidated plan (2027-01-01, after audit; canonical files under `Biometric log/`).

Part 2/4: 02_plan.md §8–§15 (continuation) + 04_puck_variants_and_archive_strategy.md.


===== FILE: Biometric log/02_plan.md (§8–§15) =====

## 8. Protocol, HTTP API, DB additions (v1 optional extensions)

### 8.1 WS messages (summary; full contracts in B1)
- `hello` capabilities (puck/client): `biometric{supported,enrolled,voiceprint_id,scheme,dim,checksum}`, `archive_storage{hardware,supported,enabled,card_present,mounted,writable,free_bytes,total_bytes,reason}`, `hardware:"lcd_1_85b"|"amoled_1_75c"`. `hello_ok`: lock state/mode, archive mode, config info.
- `biometric.key` (puck→hub push), `biometric.read` (fallback), `biometric.key.delete` (hub→puck, per device), `biometric.updated`.
- `biometric.lock {state, reason?, voiceprint_id?, checksum?, mode}` server→puck/clients on change; `biometric.state` live window state; `biometric.result` final summary.
- `biometric.disabled` (puck→hub toggle status), `biometric.disabled.set` (hub→puck from Mac pane); `biometric.key.delete`/ack for per-device unbind.
- Enrollment: `enroll.begin{session_id,source,device_id,replace}`, `enroll.text`, `audio.begin{activation:"enrollment",session_id}`, `enroll.progress`, `enroll.finish`, `enroll.done{status, voiceprint?}`, `enroll.approve_required`, `enroll.approve` (Mac→hub WS or HTTP), `enroll.approved` (hub→puck).
- `biometric.test` unified (`biometric.test.begin/ready/result`): `biometric.test.begin{session_id,purpose:"check"|"disable_lock"|"unbind",source,device_id,voiceprint_id?}` → `biometric.test.ready{hint,phrase?,min_speech_ms?}` → enrollment-activation audio → `biometric.test.result{status,score,threshold,phrase_match?,voiceprint_id?}`.
- Button: `button{action:"down"|"up"|"tap", press_id, hold_ms?, gesture?:"toggle"|"push_to_talk"}`; button priority semantics above; no `cancel` on long press; long-press local action removed.
- Archive storage: `archive.storage.status{archive_storage{...}}` puck→hub on any change; `archive.storage.set{enabled}` hub→puck; `archive.storage.changed{mode,puck_id?,capability?}` hub→clients optional/status; `archive.pending/ack` for push-back (puck_card only); `archive.cleared{epoch,cleared_at_ms}`.
- Removed: all `biometric.transfer.*` messages/offer flow.
- Errors: add `voiceprint_invalid`, `voiceprint_required` (future), `archive_storage_unavailable`, reasons codes (`no_slot/no_card/mount_failed/unsupported_fs/not_writable/card_full`), `enroll_failed`, `unsupported` absent (old hub uses unknown_type/bad_message). Button long-press clause removed.

### 8.2 HTTP API
| Method/Path | Purpose |
|---|---|
| `GET /api/v1/biometric/config` | enrollment sentences, model/policy defaults, confirmation phrases (Russian) |
| `GET/DELETE /api/v1/biometric/voiceprints/{id}` | get/backup; delete per-device template (only that source; not global) |
| `PUT /api/v1/biometric/voiceprints/{id}` | explicit restore client backup if none active for source (no tombstone across devices) |
| `GET /api/v1/biometric/voiceprints/{id}/reference` | reference audio (puck_card push-back/ref asset) |
| `POST /api/v1/biometric/enroll/approve` | approve puck re-binding/replacement (60 s) |
| `POST /api/v1/biometric/verify` | test WAV → score/verdict |
| `POST /api/v1/biometric/devices/{device_id}/lock` | disable/enable lock on device (template kept; trusted client direct; puck-screen disable requires voice phrase; enable no phrase) |
| `POST /api/v1/biometric/devices/{device_id}/unbind` | future: delete device voice (Mac pane; puck local phrase primary) |
| `POST /api/v1/archive/storage/enable {device_id, enabled}` | set puck `archive_storage_enabled` (hub sends `archive.storage.set`) |
| `POST /api/v1/archive/clear {scope:"mac_local"|"puck_card", device_id?}` | clear active archive (mac_local clears Mac archive/DB/texts; puck_card local clear/epoch) |
| `GET /api/v1/puck/deliveries/{id}/audio` | puck delivery download (Range/ETag, puck_token, puck_card mode); `/api/v1/prompts/{id}/audio` remains Client\|Hermes |
| `/api/v1/status` | `biometric`, `archive{mode,puck_id?,capability{},enabled,reason}` |
| Removed | `/api/v1/biometric/transfer`, `/transfers`, `/adapt` |

### 8.3 DB migrations
- `voiceprints`: as §4.4; `prompts`: biometric_status/coverage/score/foreign_ms/archive_location; `puck_deliveries`; `archive_settings` (mode, archive_puck_id, backfill flags); no `transfers`.

---

## 9. Dual archive storage strategy (summary; full details `04`)

- Effective mode from `ArchiveStoragePolicy`: `puck_card` iff configured `archive_puck_id` puck has `hardware && supported && enabled` and reachable; otherwise `mac_local`. `supported` = TF hardware && card present && writable FAT32 mount && write-probe && free ≥ effective threshold (`max(archive.min_free_bytes=256 MiB, 5% of total_bytes)` proposed default, confirm); false incl. AMOLED no slot, no card, invalid fs, read-only, full.
- `mac_local` (`LocalArchiveStrategy`): Mac archive stores all prompts all sources; no deliveries; reference hub only. AMOLED/no puck/LCD without card/disabled all use this. Full Mac archive behavior restored.
- `puck_card` (`PuckCardArchiveStrategy`): all finalized prompts all sources queued; FLAC lossless layout/ledger/sha/ack/Range; optional explicit-enable backfill of existing Mac archive (`archive.backfill_on_enable=true` default; never on mere connect); optional delete local Mac audio after ack (`delete_local_after_puck_ack=true`); reference pushed to TF (`pushback_include_ref=true`); local offline clear on puck with epoch sync; retention until ack; pause during prompt; multi-puck via `archive_puck_id`.
- Fallback: card removed/invalid/full/disabled/offline → switch `mac_local` for new prompts; old card-only audio remains on card (no auto rehydration), Mac DB/text remains; status/notice. On valid card return & enabled=true → resume `puck_card` (no repeated dialog).
- Dialog/capability: capability false→true while `enabled=false` → Mac UI dialog «Карта памяти готова. Включить хранение архива на шайбе?» [Включить]/[Позже]; enabling stored on puck NVS; puck settings row primary; AMOLED row disabled «Недоступно — нет слота карты»; no dialog for AMOLED/no_slot.
- Clear archive: `mac_local` → Mac pane clear removes Mac audio/text/DB entries; `puck_card` → puck settings local offline clear `/voiceinput/archive/*` + epoch; Mac pane may mirror online. Voice key/template not touched by archive clear.

---

## 10. Puck firmware architecture (flavors & GoF)

- Repo layout per `04` §4: `device_s3/firmware/{board_api,app_core,ui_common,flavors/lcd_1_85b,flavors/amoled_1_75c,main}`; CMake `BOARD_FLAVOR` selects flavor; builds `voiceinput-puck-lcd` and `voiceinput-puck-amoled`.
- Common `app_core`: AppController, AudioPipeline (ES7210 stereo 16k, frames 20 ms), NetClient/WS codec, EnrollmentSession/TeleprompterModel/Ui (shared LVGL), PromptAnimationController (`IDisplay` theme profile; dark AMOLED animations), BiometricKeyStore (NVS envelope validation), ArchiveSyncManager (used only when strategy `TfCardArchiveStorage` reports supported+enabled), SettingsModel/power/button FSM per interfaces. No board `#ifdef` in common logic.
- `board_api` interfaces (**Adapter/Strategy**): `IDisplay` (init/show/hide/brightness/sleep/wake/even-area contract/theme profile), `ITouch`, `IImu` (WoM), `IPowerMonitor`, `IArchiveStorage` (`status()` capability, mount/probe/write/delete/ledger), `IPins`.
- `lcd_1_85b`: old PINMAP; `TfCardArchiveStorage` (SDMMC 4-bit, FAT32 probe, free space, write/read ledger); ST77916/CST816S/BQ27220/ETA6098/PCF85063/QMI8658A adapters. `archive_storage.hardware=true`; runtime supported depends card.
- `amoled_1_75c`: PINMAP_AMOLED; CO5300 display (brightness 0x51, ACL, even coordinates, 50-line PSRAM double buffer, dark theme, brightness limit, SLPIN/DSTBON, init delays 600+600 ms/SLPOUT 120 ms—audio starts before screen), CST9217 touch (GPIO11/2 mirror), AXP2101 power (STATUS1 bit5 USB detect, percent 0xA4, VBAT/VBUS/VSYS, ALDO1 MIC, charge config), QMI8658C INT1 GPIO21; `NoTfArchiveStorage` always `{hardware:false,supported:false,enabled:false,reason:"no_slot"}`; settings row disabled. 32 MB flash/NVS key fits.
- UI/animation budgets: shared UI but AMOLED dark-first (black background, thin local glowing ring/cross, green efficient, compact red cross, no full-screen flashes), 466×466=1.676× pixels/LCD full-frame 434 KB vs 259 KB, 30 fps baseline/60 fps light, stress benchmark both flavors (audio+Wi-Fi+animation+teleprompter+sync); LCD 16-line internal vs AMOLED 50-line PSRAM buffers; AMOLED init/first-frame latency measure. Legacy LCD BSP vs esp_board_manager AMOLED BSP wrappers in flavor BSP folders; IDF common 5.5.5 preferred (LCD plan 5.5.4 conflict—verify/fallback separate).
- Per-flavor test matrix: host tests shared core + each flavor adapters/strategies; on-device P0 for each board incl. wake pins, PMU, display, touch, archive capability, button, stress, power.

---

## 11. macOS client changes

- Voice Lock pane (Russian): status card/lock states/mode; teleprompter enrollment + highlight; «Проверить голос»; «Отключить замок на этом Mac»; «Удалить голос с этого Mac» (per-device, confirmation sheet); explicit «Восстановить из папки»; reveal folder. Remove transfer device list/buttons/approval lineage; keep enrollment replacement approval row (`enroll.approve`). No advisory wording by default.
- Archive pane/storage UI: status mode `mac_local` vs `puck_card` + device/card capability/free; toggle mirror of puck `archive_storage.enabled`; dialog on `supported false→true && enabled=false` (LCD card ready) [Включить]/[Позже]; fallback warning when supported goes false/offline; AMOLED row «Шайба AMOLED — нет слота карты, архив на Mac»; «Очистить архив» per active mode; reveal folder. Existing archive upload (`archive_ring` original quality FLAC → server) unchanged; server policy decides storage/deletion.
- Dock click fix: `handle_reopen` selects this Mac and shows/unminimizes/focuses settings window (implemented, built/installed/restarted; docs updated; committed in `9036c3d`).
- Settings UI redesign U1 per `03` (+ §9 revision): sidebar groups (Обзор, Сервер, Голос и ввод, Voice Lock, Архив, Права, Общие, Диагностика), grouped cards, native-feeling controls, dark/light, accessibility; no buttons-as-tabs.

---

## 12. Configuration defaults (server `$DATA/config.toml`)

```toml
[biometric]
enabled = true
model = "campplus_voxceleb_v1"
policy = "fail_open"            # fail_closed reserved
threshold = 0.40                # placeholder until B7 calibration
reject_margin = 0.05
threshold_cmd = 0.40
window_ms = 1500
hop_ms = 1000
min_speech_ms = 800
strict_segment_gate = true      # ordered owner-verified emission
diagnostic_advisory = false     # optional indication-only mode; default off

[biometric.enrollment]
sentences = [                    # proposed default text (T1/B3; confirm wording)
  "Сегодня утром я записал короткое голосовое сообщение для домашнего сервера.",
  "Потом проверил архив, открыл нужный файл и добавил несколько важных заметок.",
  "Теперь голосовая блокировка надёжно узнаёт меня и сохраняет порядок в делах.",
]
min_read_seconds = 20
max_read_seconds = 60
min_speech_ms = 15000
chunk_min_ms = 1500
chunk_max_ms = 5000
chunk_min_cos = 0.55
sentence_match_ratio = 0.8
highlight_throttle_ms = 100
test_phrase_optional = true

[biometric.confirm]
disable_phrase = "Я подтверждаю отключение замка биометрии"
unbind_phrase  = "Я подтверждаю удаление голоса с шайбы"
confirm_min_speech_ms = 1500
confirm_phrase_match_ratio = 0.8

[button]
ptt_threshold_ms = 600
button_talk_on_usb = true

[archive]
mode = "auto"                   # auto -> mac_local unless archive_puck config enabled; mac_local | puck_card override
archive_puck_id = ""            # set when user enables puck card storage
min_free_bytes = 268435456      # proposed effective threshold = max(this, 5% total); confirm
backfill_on_enable = true       # explicit enable may copy existing Mac archive; never on connect
delete_local_after_puck_ack = true
pushback_include_ref = true     # effective only in puck_card mode
pause_during_prompt = true
download_chunk_bytes = 8192
max_download_bytes_per_sec = 2000000
retention_until_puck_delivered = true
card_poll_interval_ms = 1500    # LCD awake mount probe/card polling
```

Client config: Voice Lock/Archive UI state only; no key-transfer fields. AMOLED has no server config change; capability runtime.

---

## 12.1 Development order & gates (user requirement)

1. **Phase S — Server first (B1 → B2 → B3 → B4):** protocol/contracts, model/embedder/registry, segment+command gating/lock states/button FSM, enrollment teleprompter service (T1–T5, T7 protocol side), archive dual-storage strategies/APIs, all server tests + mock flows (mock puck/client fixtures). Biometric logic lives in the hub server; nothing in Mac client/puck computes embeddings or lock decisions in v1.
2. **Phase M — macOS client (B5 Voice Lock + Archive UI with teleprompter T6/T7; then U1 settings redesign after B5 functional, may overlap):** wire to real server/model; enroll Mac mic via teleprompter; verify **Gate G-Mac**: enrolling once activates enforcing immediately; owner words typed, foreign filtered + red indicator, commands owner-gated, per-device delete/disable, archive mode dialog/fallback, tests+build green. **Only after G-Mac passes move to puck.**
3. **Phase P — Puck firmware last (B6):** Espressif IDE setup + hardware P0 for LCD first, AMOLED second; create shared repo/flavors; port protocol/UI (T8), key, disable/unbind phrase UI, button/power/archive; hardware validation deferred here.
4. **Phase C — Calibration & polish (B7):** thresholds/per-mic conditions, AMOLED power/FPS, docs sync.

## 13. Milestones

| # | Scope | DoD |
|---|---|---|
| **B0 — Research/decisions (done)** | Research, GLM review, user decisions, AMOLED variant research | Docs `Biometric log/` + `device_s3/hardware/...` |
| **B1 — Contracts** | Protocol crate/fixtures/error codes/DB migrations/config; add `archive_storage` capability + `archive.storage.status/set/changed`, enrollment/test/button/lock/key messages (remove transfer); per-device delete/unbind/disable; storage policy fields; update canonical plans/knowledge per audit in 04 | Protocol tests/goldens + C++ parity spec; fmt/clippy |
| **B2 — Hub biometric core** | model manifest/fetch; Rust fbank/CMVN parity; `ort` embedder + Mock; envelope template/validation/centroid; registry/repository; CLI `biometric model/analyze/verify/show` (no transfer CLI); HTTP voiceprints/test/approve/reference; tests | Unit/integration tests; parity; Rust RSS/latency recorded |
| **B3 — Hub runtime gating + enrollment** | Segment mask gate integrated into prompt audio/ASR words; filtered preview/final/status; `biometric.state/result/lock`; exact-span command gate; USB button priority/button FSM toggle/PTT; enrollment teleprompter service/progress/quality gate/key delivery; disable/unbind voice-confirm test purpose; auth replace/approve; fail-open matrix; DB | Existing server tests + new; mock-flow same/diff speaker; command/button/USB priority tests; enrollment fixture tests; per-device delete/disable/unbind tests |
| **B4 — Hub archive storage strategies** | `ArchiveStoragePolicy` + `LocalArchiveStrategy` + `PuckCardArchiveStrategy`; `archive_storage` tracker/messages/endpoints; capability false→true dialog signal; mode fallback; explicit-enable backfill; conditional delete-local/ref/clear/epoch; per-device clear; push-back queue active only puck_card; tests with MockPuck (LCD) + MockAmoled (no TF) | Tests: AMOLED always mac_local no deliveries; LCD supported rules simulate insert/remove/full/format; enable/disable/fallback/backfill/no-copy-on-connect; ledger/ack/clear epoch; HTTP Range/puck endpoint; retention; concurrency immediate prompt |
| **B5 — macOS client Voice Lock + Archive UI (Phase M, before puck)** | Russian Voice Lock pane with reusable teleprompter UI/reducer (T6) and enrollment orchestration (T7); test; disable/delete this Mac; restore; folder; Archive pane storage status/capability dialog/enable/fallback warning/clear; HUD indicators; Dock tests; API integration | Existing 101 tests + new UI tests incl. teleprompter progress fixture replay; npm build; **Gate G-Mac**: live integration with real server/model on Mac mic — enroll once → enforcing immediately; owner typed / foreign filtered + red HUD; commands owner-gated; delete/disable; archive mode/dialog/fallback; no puck needed |
| **B6 — Puck firmware flavors (Phase P, LAST; start only after Gate G-Mac)** | Preceded by Espressif IDE setup + P0 hardware validation LCD first, then AMOLED (flavor second) + stress benchmarks; no puck work before Gate G-Mac. Reuse shared progress contract/T8 teleprompter reducer; Create shared repo/flavors (`board_api`, `app_core`, `ui_common`, `flavors/lcd_1_85b`, `flavors/amoled_1_75c`); shared protocol/UI/enrollment/animations; LCD drivers + TfCardArchiveStorage capability; AMOLED CO5300/CST9217/AXP2101/QMI8658C + NoTfArchiveStorage (settings unavailable); key NVS/enroll/disable/unbind phrases; button USB priority/toggle/PTT; power/WoM per flavor; archive sync LCD only; teleprompter/animation dark AMOLED; host + on-device checklist | Host tests both flavors; on-device: LCD key/archive capability/insert-free dialog signal/power-button/USB/toggle/lock confirm phrases/stress; AMOLED display dark animation/audio-first/first-frame timing/PMU/USB detect/wake pins/no TF capability false/settings disabled/stress/power; both key persist and voice flows |
| **B7 — Calibration & polish** | Real owner/impostor/noise/distance calibration both device mics; thresholds update; AMOLED power/FPS measurements; docs sync (`01_research`, canonical plans/knowledge per audit); memory; TODOs review | Calibration table; thresholds finalized; stress/power results; all tests green |
| **U1 — Settings UI redesign (Phase M, after/parallel to B5 functional)** | Research tasks R-UI-1..6 + implementation 1–11 in `03` + revision §9: sidebar navigation (no buttons-as-tabs), grouped cards, window chrome/vibrancy, Voice Lock + Archive storage panes/dialogs, accessibility, screenshots light/dark, optional SwiftUI prototype gate | Tokens/IA; redesigned window build; existing client tests + new UI tests + npm build; manual macOS review; docs updated |

---

## 14. Test plan and acceptance criteria

- Protocol fixtures (archive_storage fields/status/set, lock/key/delete, enroll/test disable/unbind, button gestures; removed transfer absent); unknown-field tolerance; C++ parity.
- Template envelope/checksum/centroid/norm/invalid; hub auto-register self-contained puck key on fresh DB.
- Mask: mixed-speaker timeline fixtures (owner→foreign→owner), ordered emission, prior/uncertain/3 s window, boundary remask, `insufficient`, short prompt, statuses; commands exact span owner/foreign, idle no state; USB button priority (button prompt phrases typed as text; button press stops ambient prompt); button toggle/PTT/latches; battery/WoM states.
- Enrollment alignment/progress/finish/quality statuses; replacement auth voice-check/approve/timeout; disable/unbind phrase flows (ok/score_low/phrase_mismatch/insufficient/failed/timeout/no-key direct/re-enable); per-device delete isolation, no global unenroll, Mac delete direct.
- Archive dual strategy: AMOLED mock (hardware false/no slot) stays mac_local, no deliveries/dialogs; LCD capability matrix (no card/no slot? supported false; FAT32 write ok free ok → true; write fail/ro/full/format fail → false); false→true sends dialog signal; enable toggles puck NVS/status; mode switches mac_local↔puck_card; fallback on card removal/offline; explicit enable backfill vs no copy on connect; local cleanup after ack conditional; local clear offline epoch; mac_local clear Mac archive; reference only puck_card; multi-puck archive_puck_id; immediate next prompt concurrency; retention until ack.
- Regression: existing server/protocol/mac tests + npm build; fmt/clippy.
- Acceptance: biometric logic confirmed server-side (Mac client/puck only UI/audio/key agent); development order server→Mac→puck verified with Gate G-Mac documented before B6 start; teleprompter decomposition verified in stages: server T1–T5 + Mac T6/T7/T10 at Gate G-Mac (Mac renders same server progress fixtures — word states/sentence advance — and works with real model); puck T8/T9(C++ parity)/T10 completed in B6; fail-open silent no-key/no-lock; enrollment once per device → lock enforcing immediately (no advisory waiting); disable/unbind on puck requires phrase, fails keep state; exact-span stop limitation documented; per-device delete leaves other devices; Mac archive full in mac_local (incl. AMOLED); LCD card-ready false→true triggers enable dialog; enabled → puck_card with push-back; card removal/full falls back Mac for new prompts; connect alone copies nothing; clear archive works offline on LCD puck in puck_card and on Mac in mac_local; AMOLED settings storage row unavailable; firmware builds from one repo two flavor folders; both boards pass key/audio/button/power/UI stress acceptance; settings UI System Settings style.

---

## 15. Risks / future / TODOs

- Calibration on real voices/noise per device; command span overlap limitation; microphone-domain differences Mac vs puck (no transfer by design; each device enrolls own voice).
- AMOLED display power/wake/init delay/burn-in/stress; no TF slot limits archive strategy; AXP2101 driver/pin differences; touch/IMU/wake pin remap; IDF/BSP compatibility for both flavors.
- Dual storage transitions (card removal/full/offline/new puck) and local copy deletion vs backup semantics; explicit-enable backfill; multi-puck owner; card unencrypted/FAT32 single point; local clear epoch sync.
- Replay/cloning non-goal; future adaptation/diagnostic/anti-spoofing; Windows client later.
- TODO confirm: backfill_on_enable, delete_local_after_puck_ack, default storage toggle off, card-ready dialog location, min_free threshold formula/polling, touch wake, button stop timeout, common IDF version; enrollment sentence wording; sync remaining canonical protocol/server/mac-client/device_s3 contracts in B1 (audit `05`); Dock committed `9036c3d`.


===== FILE: Biometric log/04_puck_variants_and_archive_strategy.md =====

# 04 — Two Puck Variants, Dual Archive Storage Strategy & Full Conflict Audit

Date: 2027-01-01. Status: user decisions applied to the consolidated plan (`02_plan.md`), new canonical README (`README.md`); this file is the detailed design + audit report for adding the AMOLED puck variant.

Sources: user message 2027-01-01 (dual strategy/capability/firmware flavors), `glm_review/user_decisions_2027-01-01.md` (earlier Q&A), `../hardware/ESP32-S3-Touch-AMOLED-1.75C/README.md`, `../firmware/docs/PINMAP_AMOLED-1.75C.md`, `../datasheets/README.md`, existing plans in `план работы/`.

---

## 1. Summary of the decision

There are now two puck variants:

| Variant | Display/touch/PMU/IMU | TF slot | Default archive storage |
|---|---|---|---|
| **LCD-1.85B** (existing) | ST77916 360×360 + CST816S, BQ27220/ETA6098, QMI8658A, PCF85063 | **yes** (SDMMC 4-bit, `/sdcard`) | Mac archive; **unless** card is ready AND user enabled «Хранить архив на шайбе» on the puck → switch to puck TF storage |
| **AMOLED-1.75C** (ordered) | CO5300 466×466 AMOLED + CST9217, AXP2101, QMI8658C, no PCF85063 | **no** | **Mac archive always**; connecting it never copies the archive to the puck; the puck settings row «Хранить архив на шайбе» is visible but unavailable |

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
- AMOLED: capability always `{hardware:false, supported:false, enabled:false, reason:"no_slot"}`; settings row visible but disabled: «Недоступно в этой версии шайбы (нет слота карты)».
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
    ui_common/                    # LVGL screens/animations/teleprompter; receives IDisplay + theme profile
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
- Storage strategy lives in each flavor folder as requested: LCD = `TfCardArchiveStorage` (runtime capability/probe, enabled toggle handled by common settings/puck protocol), AMOLED = `NoTfArchiveStorage` (unavailable row in settings). Capability status is produced by `IArchiveStorage::status()` and sent via common protocol.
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
| 16 | `план работы/device_s3/04-ui-touch-zones.md` | LCD-only: ST77916, BL_PWM LEDC brightness/off, CST816S touch, 16-line buffers; AMOLED needs CO5300 brightness reg 0x51/ACL, SLPIN/DSTBON, even coordinates, 50-line PSRAM buffers, CST9217 mirror, dark animation profile, cold-init delay | **OPEN** (revision note): `IDisplay` + theme profile; audio-first on wake; animation dark set; stress test on AMOLED. |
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
- New AMOLED screenshot/UI: same LVGL UI can be shared; dark theme/higher brightness limit/temperature/burn-in considerations per flavor; no functional UI difference for Voice Lock except archive settings row unavailable.
- Boot/sleep timing: AMOLED panel init has 600+600 ms vendor delays + SLPOUT 120 ms; audio starts at button press independently; first frame may lag; test and optimize in B7.
- Battery/fuel gauge difference changes battery threshold logic (`≤20% warning, ≤3% no write`) — old BQ27220 current percentages vs AXP2101 0xA4; verify accuracy in P0 and per-flavor policy.

## 6. UI changes summary (for `03_settings_ui_analysis.md` / U1)

- **Archive pane** (Mac settings): storage mode card «Хранить архив: этот Mac (полный)» / «Карта шайбы `<id>`»; card capability/status/free space; toggle «Хранить архив на шайбе» (mirror of puck setting, disabled when unsupported); «Очистить архив» scoped to active storage; «Показать папку архива».
- **Dialog** when an LCD puck reports transition `archive_storage.supported false→true` while `enabled=false`: «Карта памяти готова. Включить хранение архива на шайбе?» buttons «Включить» / «Позже»; never for AMOLED (`no_slot`); re-show only on new false→true transition (or once per card mount).
- **Puck settings** (future screen): row «Хранить архив на шайбе» — LCD: switch enabled when `supported=true`, disabled hint «Вставьте карту памяти» when no card/full; AMOLED: disabled «Недоступно — нет слота карты»; hint free space. Toggle stored in NVS and sent `archive.storage.status`.
- **Voice Lock pane**: remove «Перенести голос на устройство…» and transfer UI; «Удалить голос» = delete this device's template only (Mac direct; puck via voice-confirmed phrase on puck; Mac pane future delete-puck-key); keep «Отключить замок» voice-confirmed on puck; no advisory string by default (`Замок активен`, пробный режим only if diagnostic toggle on).
- **Status strings**: archive fallback notice «Карта шайбы недоступна — новые записи сохраняются на Mac»; AMOLED puck row «Шайба AMOLED (нет слота карты) — архив на Mac».

## 7. Open items to confirm (proposed defaults)

1. `archive.backfill_on_enable`: on explicit enable in puck settings, copy existing Mac archive to card (earlier Q5 decision) vs only new prompts; default proposed **true** (never on mere connect).
2. In `puck_card` mode: delete Mac audio after ack (`delete_local_after_puck_ack=true`, earlier decision) vs keep Mac as backup; proposed **true**.
3. Default `archive_storage.enabled` on LCD puck: **false** until user enables/dialog (proposed); settings toggle on puck.
4. Multi-puck archive owner: proposed `archive_puck_id` = device where enabled; if two attempt, explicit UI confirmation.
5. `min_free_bytes` threshold: proposed effective threshold `max(256 MiB, 5% of total_bytes)` configurable (confirm).
6. IDF version for both flavors: prefer common 5.5.5; fallback separate toolchains if LCD BSP incompatible.
7. Card insertion dialog location: Mac UI dialog + puck screen prompt? Proposed Mac UI dialog first (puck settings shows row), add puck screen prompt later.
