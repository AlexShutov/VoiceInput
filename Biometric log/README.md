# VoiceInput Biometric Lock ("Voice Lock") — Research & Plan (consolidated 2027-01-01)

Status: consolidated plan after GLM architecture review + user Q&A + AMOLED puck order (new variant). No production code yet.
Language: docs English; product UI/prompts Russian.
**Source of truth:** this file + [`02_plan.md`](02_plan.md) + [`04_puck_variants_and_archive_strategy.md`](04_puck_variants_and_archive_strategy.md); UI research in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md); research/benchmark in [`01_research_report.md`](01_research_report.md); GLM review artifacts in `glm_review/` (`final/` is the reviewed baseline superseded by later decisions).

## Documents

| File | Content |
|---|---|
| `README.md` | Index, final decisions, open questions/TODOs |
| `02_plan.md` | Consolidated implementation plan (all user decisions + AMOLED variant + dual archive strategy applied) |
| `03_settings_ui_analysis.md` | Settings UI audit/System Settings redesign + revision §9 for dual storage/Voice Lock changes |
| `04_puck_variants_and_archive_strategy.md` | Two puck variants, `archive_storage` capability, dual storage strategies, firmware flavor layout, **full conflict audit** |
| `01_research_report.md` | Research/benchmarks (older assumptions superseded; revision note at top) |
| `glm_review/` | Part files, prompts, review_pass1/2, GLM final rewritten baseline, `user_decisions_2027-01-01.md` |

## Final decisions (consolidated)

| # | Decision |
|---|---|
| D-1 | **Two puck variants, one firmware repo with two flavor folders:** LCD-1.85B (ST77916 360×360, CST816S, BQ27220/ETA6098, QMI8658A, PCF85063, TF slot SDMMC) and AMOLED-1.75C (CO5300 466×466, CST9217, AXP2101, QMI8658C, no PCF85063, **no TF slot**, 32 MB flash). Common C++17 core + `board_api` interfaces; `flavors/lcd_1_85b/` and `flavors/amoled_1_75c/` contain pins, display/touch/power/imu adapters and the archive storage strategy (`TfCardArchiveStorage` vs `NoTfArchiveStorage`). One source tree, two build targets (`BOARD_FLAVOR`). |
| D-2 | **Verification runs on the MacBook hub** (CAM++ VoxCeleb 512-d ONNX, ~28 ms/1.5 s, Apache-2.0, fbank80+CMVN, cosine). Mac client is UI/control/enrollment/HUD/local folder; puck stores key internally (NVS blob ~3.3 KB) and does no neural inference. |
| D-3 | **Per-device templates only; no cross-device key transfer.** Mac voiceprint is enrolled on Mac mic (`mac_mic`), puck voiceprint on puck mic (`puck`), Windows later on its mic. Any transfer scenario Mac→puck is removed (vectors differ by microphone). Puck key is self-contained and cryptographically validated, so the puck works with another hub/Windows without re-enrollment. |
| D-4 | **Enrollment:** online over Wi-Fi, live teleprompter with 3 Russian sentences read once, word highlighting/progress, quality gate (centroid of 1.5–5 s speech chunks, ≥15 s speech, self-consistency ≥0.55 for ≥90%, statuses); key saved internally and lock becomes **active/enforcing immediately**; verify phrase optional («Проверить голос», 5–8 s). No mandatory check phrase, no extra confirmation. |
| D-5 | **No default advisory mode.** No key / lock disabled → no biometric gating and no thresholds, puck works for all voices (fail-open). After binding + enabling lock → **working/enforcing mode** immediately (owner-only commands, foreign speech filtered out, green/red indicator). Thresholds are registry values calibrated in development milestone B8 (0.40/0.05 placeholders); optional diagnostic/calibration mode remains off by default. |
| D-6 | **Segment-wise verification:** sliding windows 1.5 s / hop 1.0 s over recording timeline, ordered prefix-blocking word emission, owner mask + final boundary remask; foreign speech not parsed and shows red animation; owner resumes → green + parsing continues; prompt never aborted by foreign speech; full audio archived. Exact-span command gating: start/stop/auto-enter phrases accepted only from owner (word-timestamp span + guard ≤100 ms, `threshold_cmd`), foreign stop ignored; known limitation: owner stop phrase overlapping foreign speech may not trigger (button/timeouts remain). |
| D-7 | **Button & power modes:** press-down wakes screen and starts capture immediately; short press (< `button_ptt_threshold_ms` ≈600 ms) = toggle until next press; long hold = push-to-talk stops on release; no long-press sleep/mute rule. On **USB**, both phrases and button gestures work (`button_talk_on_usb=true`), but physical button has priority: button-started prompt disables phrase commands («начало промпта»/«конец промпта» are plain owner text; button stops prompt); pressing button during ambient prompt stops it. **Battery**: no ambient listening (`voice_listen_on_battery=false`), recording only by button; inactivity → screen timeout → deep sleep. **WoM** significant-motion wake (pick up/turn over, filters bumps/typing) → PRE_ARMED: codec/audio/pre-roll + Wi-Fi link warm, **screen off**, no recording; screen+recording only on button press; timeout → deep sleep. Touch may wake screen (confirm). |
| D-8 | **Russian UI/prompts**, docs/code English. Fail-open silently with no permanent lock badges; explicit lock state (`biometric.lock`) with brief notice/repair hint only when needed. |
| D-9 | **Disable/unbind is per device.** Mac pane: «Отключить замок на этом Mac» / «Удалить голос с этого Mac» direct (trusted client UI, no voice phrase). Puck: «Отключить замок голоса» requires reading teleprompter phrase **«Я подтверждаю отключение замка биометрии»** (speaker score ≥ `threshold_cmd` + ASR phrase match ≥0.8); «Отвязать голос» requires its own confirmation phrase (e.g. «Я подтверждаю удаление голоса с шайбы»); failures/timeout keep lock/key. Re-enable needs no phrase. Future: delete puck key from Mac pane; current recovery hack: USB + AI wipes key. No global unenroll, archives not deleted with key; template/reference per device. |
| D-10 | **Archive storage is dual and conditional (new AMOLED puck → Mac archive by default):** Mac server archive is the default and stores all recordings (as without a puck). New capability field `archive_storage` reports whether a puck can currently store archive: `supported=true` iff hardware has TF slot && card inserted && mounted writable FAT32 && write-probe ok && free space ≥ threshold; false for AMOLED (no_slot), no card, bad format, read-only, full. User enables «Хранить архив на шайбе» in **puck settings** (NVS flag `enabled`); AMOLED row visible but unavailable. On supported false→true transition while disabled → UI dialog offers to enable. Only explicit enable switches effective mode to `puck_card` (FLAC lossless push-back/ledger/ack, 1.5s etc.); mere connection never copies the whole archive. If disabled/unsupported/card removed/full → mode falls back to `mac_local` (new prompts on Mac). LCD+card+enabled = `puck_card` (all sources queued; old Mac audio deleted after ack per config; explicit enable may backfill existing archive per config; reference recording pushed to card). Local «Очистить архив» on puck works offline; AMOLED settings show unavailable. |
| D-11 | **UI redesign** in macOS System Settings style (sidebar + grouped cards/rows, no buttons-as-tabs, Russian UI), including Voice Lock and Archive storage status/dialogs; task list in `03_settings_ui_analysis.md` (U1). |
| D-12 | **Dock bug fixed:** clicking Dock icon now selects this Mac and shows/raises the settings window (was `select_self` + focus restore hiding window). App rebuilt/installed/restarted; code uncommitted (see `план работы/mac-client/01`). |

## Open questions / TODOs (proposed defaults)

1. `archive.backfill_on_enable` = **true** (explicit enable copies existing Mac archive to card per earlier Q5; never on mere connect) vs new prompts only. Confirm.
2. In `puck_card` mode delete Mac audio after ack (`delete_local_after_puck_ack=true`) vs keep Mac backup. Confirm.
3. Default `archive_storage.enabled=false` until user enables via dialog/settings on puck. Confirm.
4. Card-ready dialog location: Mac UI dialog first; puck screen prompt optional later.
5. `archive.min_free_bytes` threshold (proposed 256 MiB or 5%), card polling policy, `archive_puck_id` multi-puck selection.
6. Touch-wake screen behavior on battery; `button_ptt_threshold_ms` tune; button stop timeout/auto-stop values.
7. Common ESP-IDF version for both flavors (prefer 5.5.5; fallback separate toolchains — LCD plan pinned 5.5.4).
8. Update `01_research_report.md` stale claims + canonical device_s3/server/mac-client/protocol plans per audit in `04` (B1); docs sync for Dock fix/knowledge.
9. Calibration B8 on hardware for both microphones/thresholds; AMOLED screen power/wake measurements; no anti-spoofing/replay protection in v1; optional diagnostic mode, template adaptation/anti-spoofing later; Windows client later.
