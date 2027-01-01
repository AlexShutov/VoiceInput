# SELF_REVIEW — second whole-plan analysis after the puck screens and receiver-list changes

Date: 2027-01-01. This is our cross-plan review after the updates; it is not the final Claude/GLM verdict. Full current plan: `FULL_PLAN.md` + `full_plan/`.

## 1. Changes made per user requirements

1. **Three puck screens** (`full_plan/device_s3/04-ui-touch-zones.md`, English summary `PUCK_UI_SPEC_EN.md`):
   - `MainScreen`: live intersecting smooth sine waves in the center during dictation (`SineWaveField` + `SineWaveRenderer`, LUT, smooth phases/amplitude from RMS, colors owner green/foreign red/neutral blue, 30 fps LCD/up to 60 AMOLED budget, animation timer stopped when screen off); outer battery arc ~3 mm (LCD ≈23 px, AMOLED ≈31 px via `DisplayProfile`), gradient green→yellow/orange→red, 20%/3% thresholds; ring of sector receiver buttons (`devices.list`), optimistic selection/rollback, offline style; bottom small gear sector → `SettingsScreen`.
   - `SettingsScreen`: "Bind voice" ("Re-bind voice"), "Unbind voice" (voice phrase via teleprompter), canonical disable/enable lock (phrase on disable), toggle "Save all recordings" (`archive_storage_enabled`) **visible only when a TF slot exists** (hidden on AMOLED), mute, bottom "Back" sector.
   - `TeleprompterScreen`: same frame (battery arc, low-alpha background waves), text in sentences filling almost the whole screen; words `unread` light sky blue `#9EDCFF` → `read` darker blue `#2563EB`/`#1D4ED8` (current accent + underline); `WordFlowLayout` without word breaks/auto-scroll; "Done"/cancel/errors; reducer parity with Mac T9. Default language `en`; enrollment sentences and phrases in English.
   - File layout for Claude: `components/ui_common/{theme,animations,widgets,screens,teleprompter,resources}`, models in `app_core`, `DisplayProfile` per flavor, host tests in `tests/ui_host`.
2. **Receiver list and puck selection**:
   - `protocol/03`: `hello_ok.devices` + `devices.list` broadcast (`client_id,name,os,zone,online,selected`, `selected_client_id`, `revision`; throttle ≤2 Hz); `select_target explicit` allowed from `/ws/puck` (explicit only); new `TargetRef.reason=manual_puck_receiver`; `zone.set` legacy; `protocol/04`: `GET /api/v1/devices`; `protocol/05`: `unknown_client`.
   - `server/04` + `server/PLAN`: hub keeps known receivers and `pucks.selected_client_id/pin_on_return`, broadcasts snapshots; puck selection pins `manual_puck_receiver`, updates `puck.zone` from the client's zone; on offline the target auto-resets per root rule while desired selection persists and pin is restored when the selected client returns (unless overridden manually by a client); puck button one-shot → selected receiver (else zone); `zone.set` legacy. Fixed the old contradiction "pin auto-reset (§2.1) vs pinned offline (§5)".
   - `device_s3/PLAN/05/08`: NVS `selected_client_id`, CLI `receiver list/select`, `select_target` outgoing, `devices.list` incoming, tests/P3/P5b/acceptance.
3. **Voice Lock/archive coherence**: `Biometric log/README` (D-13; D-10: AMOLED toggle hidden), `02_plan` (G11, B-D29, B-D26, messages, T8, common `ui_common`, budgets, B1/B6, acceptance), `03`/`04` (AMOLED toggle hidden on puck; Mac pane may show info line), root `full_plan/PLAN.md`, knowledge files, Windows plan 05 (PC name appears in `devices.list`).
4. **Language decision**: product UI, prompts, voice commands, enrollment sentences, confirmation phrases, and default ASR language are now **English** (`en`); explicit mentions of the previous language replaced in canonical plans; anonymous two-letter codes changed to `en` in plan specs.
5. **Claude package**: this folder with `CLAUDE.md`, `README.md`, `CLAUDE_PROMPT.md`, `FULL_PLAN.md`, `PUCK_UI_SPEC_EN.md`, full plan copies in `full_plan/`, review context in `references/`.

## 2. Contradictions checked and fixed

| Found | Resolution |
|---|---|
| Root plan/puck UI spoke of `mac`/`win` zone sectors and `zone.set`, while requirement is a list of concrete receivers | Explicit receiver selection (`client_id`), `devices.list`/`hello_ok.devices`; `zone.set` kept legacy; `puck.zone` derived from the selected receiver for source-routing compatibility; UI shows receiver ring. |
| Server plan §2.1 said "pin auto-resets on offline", §5 said "pin stays pinned to offline client" | Fixed: target auto-resets to auto (root decision), `pucks.selected_client_id` persists; when the selected client returns the hub restores the pin if `pin_on_return=true` (not overridden by manual client `self/auto/explicit`); tests added. |
| Hub already knew clients (`/api/v1/clients`, status) but did not send the list to the puck or accept receiver selection | Added `hello_ok.devices`/`devices.list`, `select_target explicit` from puck, `manual_puck_receiver`, `unknown_client`, `pucks.selected_client_id/pin_on_return`, `GET /api/v1/devices`; snapshot excludes tokens. |
| AMOLED: canon said settings row "unavailable/disabled"; user requires toggle visible only if slot exists | Puck AMOLED row/toggle hidden entirely; Mac pane may show informational line; updated README/02/03/04 and knowledge. |
| New settings screen lists bind/unbind and archive toggle, but Voice Lock canon also requires disable/enable phrase flow and mute | Preserved in `SettingsScreen`: bind/unbind, canonical disable/enable (disable requires voice phrase via teleprompter; enable immediate), mute. |
| Sine-wave animation vs Voice Lock color/no-flash rules | Waves are the primary indicator during recording: owner green, foreign red, neutral blue; no red in idle; 150–300 ms crossfades; dark theme, thin local glow, no full-screen flashes; frame budget and timer stop when off. |
| "Text fills almost whole screen" vs round geometry/buttons | Teleprompter hides/collapses receiver ring; text area inside battery arc with margins; `WordFlowLayout` word wrap, auto-fit/scroll, no clipping; bottom "Done" sector + small cancel. |
| "Light blue → darker blue" on dark background can lose contrast | `#9EDCFF` unread → `#2563EB`/`#1D4ED8` read, current `#3B82F6` + underline; verify contrast/readability on device and tune `ThemeProfile`. |
| New animation/layout files must be created by the frontier model | Exact paths/classes in `PUCK_UI_SPEC_EN.md` / `04` §8; `CLAUDE.md`/prompt require real files, not stubs. |
| Language target changed to English everywhere; existing specs had other language codes/phrases | Updated canonical plans (`en` defaults, English phrases/labels/sentences); `CLAUDE_PROMPT.md`/`FULL_PLAN.md` English-only; code migration pending and reportable as mismatch. |

## 3. Open questions/risks for Claude (verify and rule)

1. **Voice Lock final pass is not complete**: known blockers from GLM round 2 (`references/glm_review_r2_pass1_v2.md`): uncertain semantics/§7.1, head/tail/pre-roll, enrollment over commands stream/single Mac capture session, disabled authority/delete direction, `voiceprint.json` contract, calibration before G-Mac. Verify independently; check no conflict with new UI/receivers.
2. **Receiver selection semantics**: one global `TargetManager` pin remains; puck selection sets the global pin on the receiver, client `self/auto` clears it — confirm desired behavior (alternative: separate per-puck preference without global pin). Cover: client selects self while puck selected another receiver; offline selected client returns; multiple clients in one zone.
3. **`devices.list` contents**: includes known offline clients with `online:false`. If strictly "connected online only" is desired, filter or keep for status display; check ring UX with >5 devices and long names.
4. **Protocol crate**: extending `select_target` to puck requires updating Rust crate `voiceinput-protocol` types/fixtures; verify compatibility with existing server/client types and `devices.list` in `ServerToPuck`; register `unknown_client`.
5. **Server/Mac code**: verify actual registry/routing/status implementation against new fields; check real Mac bugs against the pinned GitHub SHA and the English-language target (plan says English everywhere; existing code may have legacy localization pending migration).
6. **UI/performance**: confirm 30 fps LCD / 60 AMOLED feasible with audio+Wi-Fi+animation on ESP32-S3; verify text sizes/contrast on 360/466; confirm LVGL canvas/custom draw and double buffering availability; AMOLED power with waves and timer stop when off.
7. **Settings screen scope**: whether to keep only Voice Lock + archive + mute or add language/brightness rows; verify "Save all recordings" maps unambiguously to `archive_storage.enabled` and `archive.storage.status/set` directions match hub policy.
8. **Teleprompter**: model/word-flow must match Mac T6/T9 reducer on shared fixtures; verify word colors/scroll do not conflict with enrollment highlight states and confirmation phrases reuse the same screen.
9. **Mac source on GitHub**: find real bugs/mismatches with plan/server and the new English-target decisions; evidence must cite `file:line` at the recorded SHA.
