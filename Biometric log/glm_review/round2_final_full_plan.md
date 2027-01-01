ROUND 2 REVIEW INPUT — Voice Lock consolidated plan (2027-01-01, after audit; canonical files under `Biometric log/`).

Full canonical plan for FINAL pass: README + full 02_plan.md + 03_settings_ui_analysis.md + 04_puck_variants_and_archive_strategy.md.


===== FILE: Biometric log/README.md =====

# VoiceInput Biometric Lock ("Voice Lock") — Research & Plan (consolidated 2027-01-01)

Status: consolidated plan after GLM architecture review + user Q&A + AMOLED puck order (new variant). No production code yet.
Language: docs English; product UI/prompts Russian.
**Source of truth:** this file + [`02_plan.md`](02_plan.md) + [`04_puck_variants_and_archive_strategy.md`](04_puck_variants_and_archive_strategy.md); UI research in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md); research/benchmark in [`01_research_report.md`](01_research_report.md); audit in [`05_audit_2027-01-01.md`](05_audit_2027-01-01.md); GLM review artifacts in `glm_review/` (round 1 old artifacts archived; `final/` reserved for round-2 rewritten files; prompts/parts for round 2 in `glm_review/PROMPTS.md` + `round2_*`).

## Documents

| File | Content |
|---|---|
| `README.md` | Index, final decisions, open questions/TODOs |
| `02_plan.md` | Consolidated implementation plan (all user decisions + AMOLED variant + dual archive strategy applied) |
| `03_settings_ui_analysis.md` | Settings UI audit/System Settings redesign + revision §9 for dual storage/Voice Lock changes |
| `04_puck_variants_and_archive_strategy.md` | Two puck variants, `archive_storage` capability, dual storage strategies, firmware flavor layout, **full conflict audit** |
| `01_research_report.md` | Research/benchmarks (older assumptions superseded; revision note at top) |
| `05_audit_2027-01-01.md` | Audit of this consolidated plan (2027-01-01, session 2): contradictions, fixes applied, remaining open defaults |
| `glm_review/` | Old round (pass1–3 artifacts kept for history; `final/` reserved for the new round's rewritten baseline), new round `round2_*` parts, updated `PROMPTS.md`, `user_decisions_2027-01-01.md` |

## Final decisions (consolidated)

| # | Decision |
|---|---|
| D-0 | **Where biometric logic lives:** model/inference, voiceprint registry, lock policy/states, segment & command gating, thresholds, enrollment alignment service and archive-storage policy live in the **hub server** (`voice-input-server`, MacBook). The macOS client is a control/UI surface (Voice Lock pane, teleprompter rendering, HUD, local `voiceprint.json` backup) that talks to the same server API/WS as the puck; no client-local inference in v1. Development order: **server first → macOS client (verify lock end-to-end on Mac mic) → puck firmware last** (Espressif IDE/hardware validation deferred to the puck phase). |
| D-1 | **Two puck variants, one firmware repo with two flavor folders:** LCD-1.85B (ST77916 360×360, CST816S, BQ27220/ETA6098, QMI8658A, PCF85063, TF slot SDMMC) and AMOLED-1.75C (CO5300 466×466, CST9217, AXP2101, QMI8658C, no PCF85063, **no TF slot**, 32 MB flash). Common C++17 core + `board_api` interfaces; `flavors/lcd_1_85b/` and `flavors/amoled_1_75c/` contain pins, display/touch/power/imu adapters and the archive storage strategy (`TfCardArchiveStorage` vs `NoTfArchiveStorage`). One source tree, two build targets (`BOARD_FLAVOR`). |
| D-2 | **Verification runs on the MacBook hub** (CAM++ VoxCeleb 512-d ONNX, ~28 ms/1.5 s, Apache-2.0, fbank80+CMVN, cosine). Mac client is UI/control/enrollment/HUD/local folder; puck stores key internally (NVS blob ~3.3 KB) and does no neural inference. |
| D-3 | **Per-device templates only; no cross-device key transfer.** Mac voiceprint is enrolled on Mac mic (`mac_mic`), puck voiceprint on puck mic (`puck`), Windows later on its mic. Any transfer scenario Mac→puck is removed (vectors differ by microphone). Puck key is self-contained and cryptographically validated, so the puck works with another hub/Windows without re-enrollment. |
| D-4 | **Enrollment:** online over Wi-Fi, live teleprompter with 3 Russian sentences read once, word highlighting/progress, quality gate (centroid of 1.5–5 s speech chunks, ≥15 s speech, self-consistency ≥0.55 for ≥90%, statuses); key saved internally and lock becomes **active/enforcing immediately**; verify phrase optional («Проверить голос», 5–8 s). No mandatory check phrase, no extra confirmation. **Teleprompter/teletype decomposition:** server owns live ASR alignment + `enroll.progress`; Mac UI and later puck UI share the same progress contract and a reusable word-state reducer (unread/current/read, sentence advance) — Mac implements it first (B5) and tests against server fixtures; puck ports only the UI adapter later (B6). |
| D-5 | **No default advisory mode.** No key / lock disabled → no biometric gating and no thresholds, puck works for all voices (fail-open). After binding + enabling lock → **working/enforcing mode** immediately (owner-only commands, foreign speech filtered out, green/red indicator). Thresholds are registry values calibrated in development milestone B7 (0.40/0.05 placeholders); optional diagnostic/calibration mode remains off by default. |
| D-6 | **Segment-wise verification:** sliding windows 1.5 s / hop 1.0 s over recording timeline, ordered prefix-blocking word emission, owner mask + final boundary remask; foreign speech not parsed and shows red animation; owner resumes → green + parsing continues; prompt never aborted by foreign speech; full audio archived. Exact-span command gating: start/stop/auto-enter phrases accepted only from owner (word-timestamp span + guard ≤100 ms, `threshold_cmd`), foreign stop ignored; known limitation: owner stop phrase overlapping foreign speech may not trigger (button/timeouts remain). |
| D-7 | **Button & power modes:** press-down wakes screen and starts capture immediately; short press (< `button_ptt_threshold_ms` ≈600 ms) = toggle until next press; long hold = push-to-talk stops on release; no long-press sleep/mute rule. On **USB**, both phrases and button gestures work (`button_talk_on_usb=true`), but physical button has priority: button-started prompt disables phrase commands («начало промпта»/«конец промпта» are plain owner text; button stops prompt); pressing button during ambient prompt stops it. **Battery**: no ambient listening (`voice_listen_on_battery=false`), recording only by button; inactivity → screen timeout → deep sleep. **WoM** significant-motion wake (pick up/turn over, filters bumps/typing) → PRE_ARMED: codec/audio/pre-roll + Wi-Fi link warm, **screen off**, no recording; screen+recording only on button press; timeout → deep sleep. Touch may wake screen (confirm). |
| D-8 | **Russian UI/prompts**, docs/code English. Fail-open silently with no permanent lock badges; explicit lock state (`biometric.lock`) with brief notice/repair hint only when needed. |
| D-9 | **Disable/unbind is per device.** Mac pane: «Отключить замок на этом Mac» / «Удалить голос с этого Mac» direct (trusted client UI, no voice phrase). Puck: «Отключить замок голоса» requires reading teleprompter phrase **«Я подтверждаю отключение замка биометрии»** (speaker score ≥ `threshold_cmd` + ASR phrase match ≥0.8); «Отвязать голос» requires its own confirmation phrase (e.g. «Я подтверждаю удаление голоса с шайбы»); failures/timeout keep lock/key. Re-enable needs no phrase. Mac pane may also toggle puck lock/enable directly as a trusted client (`biometric.disabled.set`); voice confirmation is required for operations initiated on the puck screen. Future: delete puck key from Mac pane; current recovery hack: USB + AI wipes key. No global unenroll, archives not deleted with key; template/reference per device. |
| D-10 | **Archive storage is dual and conditional (new AMOLED puck → Mac archive by default):** Mac server archive is the default and stores all recordings (as without a puck). New capability field `archive_storage` reports whether a puck can currently store archive: `supported=true` iff hardware has TF slot && card inserted && mounted writable FAT32 && write-probe ok && free space ≥ threshold; false for AMOLED (no_slot), no card, bad format, read-only, full. User enables «Хранить архив на шайбе» in **puck settings** (NVS flag `enabled`); AMOLED row visible but unavailable. On supported false→true transition while disabled → UI dialog offers to enable. Only explicit enable switches effective mode to `puck_card` (FLAC lossless push-back/ledger/ack, 1.5 s card polling etc.); mere connection never copies the whole archive. If disabled/unsupported/card removed/full → mode falls back to `mac_local` (new prompts on Mac). LCD+card+enabled = `puck_card` (all sources queued; old Mac audio deleted after ack per config; explicit enable may backfill existing archive per config; reference recording pushed to card). Local «Очистить архив» on puck works offline; AMOLED settings show unavailable. |
| D-11 | **UI redesign** in macOS System Settings style (sidebar + grouped cards/rows, no buttons-as-tabs, Russian UI), including Voice Lock and Archive storage status/dialogs; task list in `03_settings_ui_analysis.md` (U1). |
| D-12 | **Dock bug fixed:** clicking Dock icon now selects this Mac and shows/raises the settings window (was `select_self` + focus restore hiding window). App rebuilt/installed/restarted; committed in `9036c3d` (see `план работы/mac-client/01`). |

## Development order (user requirement)

1. **Server phase (B1 contracts → B2 biometric core → B3 runtime gating + enrollment/teleprompter service → B4 archive storage strategies):** model/embedder, registry/lock states, gating, enrollment alignment/progress, disable/unbind phrases, archive policy + APIs, all server tests/mock flows. No puck hardware/Espressif IDE work yet.
2. **macOS client phase (B5 Voice Lock + Archive UI including reusable teleprompter rendering, then U1 settings UI redesign after B5 functional; may overlap):** connect to server; enroll Mac mic via live teleprompter, enforce lock end-to-end on Mac (same speaker vs foreign filtered, commands, HUD, delete/disable, archive mode/dialog/fallback), tests + build. **Gate G-Mac:** biometric lock verified working on Mac before touching puck firmware.
3. **Puck firmware phase last (B6 after Espressif IDE setup + hardware P0 for LCD first, AMOLED flavor as second):** shared firmware repo/flavors, protocol/UI/key/archive/button/power; hardware validation postponed to this phase.
4. **Calibration & polish (B7):** thresholds/mic conditions, AMOLED power/FPS, docs sync.

## Open questions / TODOs (proposed defaults)

1. `archive.backfill_on_enable` = **true** (explicit enable copies existing Mac archive to card per earlier Q5; never on mere connect) vs new prompts only. Confirm.
2. In `puck_card` mode delete Mac audio after ack (`delete_local_after_puck_ack=true`) vs keep Mac backup. Confirm.
3. Default `archive_storage.enabled=false` until user enables via dialog/settings on puck. Confirm.
4. Card-ready dialog location: Mac UI dialog first; puck screen prompt optional later.
5. `archive.min_free_bytes` threshold (proposed effective threshold `max(256 MiB, 5% of total_bytes)`; also card polling policy, `archive_puck_id` multi-puck selection). Confirm.
6. Touch-wake screen behavior on battery; `button_ptt_threshold_ms` tune; button stop timeout/auto-stop values.
7. Common ESP-IDF version for both flavors (proposed default 5.5.5 for both, verify legacy LCD BSP compiles in P0; fallback separate toolchains — LCD examples were 5.5.4). Confirm.
8. Docs sync per audit `05_audit_2027-01-01.md`: consolidated docs/03/knowledge/PLAN/Dock fixed; remaining canonical protocol/server/mac-client/device_s3 contract updates are part of B1 (see `04` §5 OPEN rows).
9. **GLM 5.4 Max re-review of the consolidated plan (round 2)** prepared: `glm_review/PROMPTS.md` + `round2_*` parts (survey parts ~15–20k tokens each, portable ARCHITECT HANDOFF between new sessions; final pass gets whole plan and writes rewritten files to `final/`). Run before coding.
10. Calibration B7 on hardware for both microphones/thresholds; AMOLED screen power/wake measurements; no anti-spoofing/replay protection in v1; optional diagnostic mode, template adaptation/anti-spoofing later; Windows client later.


===== FILE: Biometric log/02_plan.md =====

# 02 — Implementation Plan: VoiceInput Biometric Lock ("Voice Lock") — consolidated revision 2027-01-01

Status: consolidated plan after GLM architecture review + user decisions + AMOLED puck variant. No production code yet.
Companions: [`README.md`](README.md) (decision summary/TODOs), [`04_puck_variants_and_archive_strategy.md`](04_puck_variants_and_archive_strategy.md) (dual archive strategy, `archive_storage` capability, firmware flavor layout, conflict audit), [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md) (settings UI redesign), [`01_research_report.md`](01_research_report.md) (research/benchmarks; revision note).
Principles: Rust server/clients idiomatic traits/composition, no god-objects; puck firmware C++17 + explicit GoF patterns; protocol changes via `protocol/` crate + `план работы/protocol/`; plans/knowledge updated before code; tests + fmt/clippy mandatory.

---

## 1. Goals and non-goals

### Goals
- G1: Owner voiceprint enrolled online on puck (live teleprompter, 3 Russian sentences read once) and via macOS client Voice Lock pane; Windows later.
- G2: *Per-device* templates only: Mac voiceprint for Mac mic, puck voiceprint for puck mic (self-contained NVS key on puck, portable to another hub/Windows), Windows later for its mic. No cross-device/hub-to-puck key transfer.
- G3: Segment-wise biometric gating: only owner-verified words parsed; foreign speech shows red animation/HUD and is excluded; owner resumes → green + parsing; prompts never aborted by foreign speech; full audio archived.
- G4: Ambient USB commands owner-gated (start/stop/auto-enter exact-span); idle stranger/owner without start phrase = no screen/animation. Button: press-down wakes screen + starts immediately; short press toggle, long hold push-to-talk; gestures work on battery and USB; physical button has priority over phrases. Battery: no ambient; WoM pick-up pre-arms audio/pre-roll/Wi-Fi with screen off until button.
- G5: Lock is fail-open and silent (no permanent badges) when no key/template or error; explicit `biometric.lock` state + brief notice + repair hint. After valid enrollment/enable lock runs **enforcing immediately**; no default advisory phase.
- G6: Hub CPU ONNX (~28 ms/1.5 s window, ~50–100 MB RSS added, no GPU); puck animations 30 fps baseline, 60 fps light micro-animations (dark UI on AMOLED, measured stress benchmark).
- G7: Russian product UI/prompts; docs/code English.
- G8: Settings UI redesign (macOS System Settings style) includes Voice Lock + Archive storage controls (U1).
- G9: Archive storage dual strategy: Mac archive default/full; optional puck TF archive on LCD-1.85B only when card ready and user enables it in puck settings (new capability field + dialog); AMOLED-1.75C always Mac archive; connecting a puck never copies the entire archive automatically.
- G10: One firmware repository with two flavor folders (LCD-1.85B and AMOLED-1.75C), shared C++17 core + board adapters + per-flavor archive storage strategy.

### Non-goals (v1)
- Replay/voice-cloning anti-spoofing, random challenge, multi-profile identification, Windows client implementation (contract defined).
- Cross-device key transfer (removed), one-phrase adaptation, automatic restore from client folder, global unenroll.
- Default advisory/calibration-only gate; advisory remains only an optional diagnostic toggle.
- Literal USB-A flash drive via USB-C OTG on LCD board; TF storage on AMOLED (hardware absent).
- On-device neural inference, template encryption, uniform preemptive VAD (energy + ASR timestamps only).

---

## 2. Confirmed decisions

| ID | Decision |
|---|---|
| B-D1 | Verification runs centrally in hub server (`voice-input-server`, MacBook M1 Pro). Mac client = UI/control, teleprompter enrollment, HUD, local `voiceprint.json` backup. |
| B-D2 | Model: WeSpeaker CAM++ VoxCeleb 512-d ONNX (7,236,516 params, 29.3 MB, Apache-2.0), pinned SHA-256; Rust `ort` CPU, single worker, 1 thread; fbank80 + CMVN with parity tests (cosine ≥0.999 vs Python reference); cosine scoring. |
| B-D3 | Templates per device/source `(owner, source_kind, device_id)`: exactly one active per source; Mac=`mac_mic`, puck=`puck`, Windows=`win_mic` later. |
| B-D4 | Puck pushes key: `biometric.key` right after `hello_ok` before `audio.begin`/frames and after every key change; fallback `biometric.read` 1 s after `hello_ok` if none; lock `pending` until key arrives (deadline first window verdict ~1.5 s), then fail-open error if none. No WoM reads/polling. |
| B-D5 | Segment-wise mask algorithm (§7.1): windows 1500 ms/hop 1000 ms on recording timeline; no hysteresis for text; ordered prefix-blocking emission; prior=owner for uncertain; 3 consecutive uncertain → 3 s window; final-pass boundary remask only; statuses verified/partial/none/disabled/insufficient/error. |
| B-D6 | Command gate: exact span of command phrase by word timestamps (± guard ≤100 ms not crossing neighbouring speech, speech ≥500 ms, score ≥ `threshold_cmd`, no 1500 ms windows/prior). Owner-only start/stop/auto-enter; foreign commands ignored; idle stranger/chatter does nothing. Owner stop overlapping foreign speech may fail (documented limitation; button/timeouts remain). |
| B-D15 | Button gestures: press-down wakes screen + starts capture immediately; short press `< button_ptt_threshold_ms` (default 600 ms) = toggle continues until next press; long hold ≥ threshold = PTT stops on release; toggle-latched next press stops; any press-down during any active prompt stops it; voice phrases ignored in button prompts; same segment gating. |
| B-D16 | Power: USB ambient commands + button gestures (`button_talk_on_usb=true`, confirmed); physical button priority: button-started prompt disables phrase commands (phrases are plain owner text), button press stops ambient prompt; after button prompt end commands resume. Battery no ambient (`voice_listen_on_battery=false`); inactivity screen timeout → deep sleep. WoM significant motion → PRE_ARMED (codec/audio/pre-roll/Wi-Fi link warm, screen off, no recording); screen+record only on button; timeout → sleep. Touch may wake screen (confirm). |
| B-D17 | Old `button_long_press_ms` (≥2000 ms local sleep/mute) removed; long hold in recording = PTT. |
| B-D18 | No key transfer: `biometric.transfer.*`, Mac pane transfer buttons, puck menu «Получить голос с MacBook», `origin/parent/transferred_*` lineage, offer TTL logic removed. Enrollment happens on each device's own mic. Puck key is self-contained: any hub validates cryptographic envelope (checksum/schema/model/dim/norm) and auto-registers/uses it for that puck source (portable puck to Windows/other hub; no dependence on old registry/tombstone). |
| B-D19 | Enrollment (online, 3 Russian sentences once): hub live ASR alignment + word highlight progress; template = duration-weighted centroid of L2-normalized 1.5–5 s speech-chunk embeddings; ≥15 s speech; chunk self-consistency ≥0.55 for ≥90%; statuses ok/insufficient_speech/inconsistent_speech/busy/failed/aborted; finish by tap or 1.5 s silence; `audio.begin{activation:"enrollment"}` excluded from commands/routing/text/archive; `busy` during prompt/finalization; key stored on puck NVS and immediately lock active/enforcing; optional «Проверить голос» 5–8 s not blocking activation. |
| B-D20 | Lock states/mode: `biometric.lock{state, reason?, voiceprint_id?, checksum?, mode}`; states `not_enrolled|pending|active|key_invalid|model_mismatch|disabled_by_user|error`; `mode` normally `enforcing`; optional diagnostic/advisory toggle (`indication only`) default off. Fail-open except pending; no permanent lock badges; brief notice on prompt start if state abnormal. |
| B-D21 | Thresholds/registry: thresholds (`threshold`, `threshold_cmd`) and mode live in hub registry per (voiceprint, source), never in key/checksum; recalibration never invalidates keys. Placeholders 0.40/0.05 until B7 calibration (development milestone, not user wait). |
| B-D22 | Key format: `voiceprint.json` envelope `{schema,purpose?,payload,checksum_sha256}` where payload canonical JSON string carries voiceprint_id, speaker, source, model{name,version,dim,preprocessing,sha256}, embedding float32 LE base64 (2048 B, norm 1), enrolled_at, audio_sha256; checksum over opaque payload string (test vectors Rust/C++); hub validates envelope+checksum+finite/dim/norm/model; puck validates envelope checksum/schema/model/dim/base64 length (not norm, not vector compare). Stored as single atomic NVS blob `biometric.key` (~3.3 KB, NVS partition ≥32–64 KB; no LittleFS). |
| B-D23 | Auth/RBAC: first bind free (no key); replacing existing puck key requires voice check first ~5 s of new reading against current key (`score ≥ threshold_cmd`) or Mac approval (`enroll.approve` 60 s) if check fails/spoken wrong; overwrite confirmation; HTTP writes need `client_token` role; `puck_token` only own device operations/deliveries. No local sleep/mute actions. |
| B-D24 | Disable/unbind per device: Mac pane direct (no voice phrase) delete template for `mac_mic` + local folder, and may toggle puck lock/enable directly as a trusted client (`biometric.disabled.set`); puck «Отключить замок голоса» voice-confirmed teleprompter phrase **«Я подтверждаю отключение замка биометрии»** (`biometric.test.begin{purpose:"disable_lock"}`, speaker score ≥ threshold_cmd + ASR phrase match ≥0.8), failure/timeout keeps lock, re-enable no phrase; puck «Отвязать голос» voice-confirmed phrase «Я подтверждаю удаление голоса с шайбы» deletes puck key/template (puck becomes fail-open any voice) and hub drops only puck source template; future: Mac pane can delete puck key (illness case); current recovery hack USB+AI wipe. Archives not deleted with key; no global unenroll/tombstones across devices. |
| B-D25 | Stored text/archive markers: `prompts.text` = filtered owner text; daily `transcriptions.txt` markers partial/no speech/failed; Hermes returns filtered text; unfiltered optional off. |
| B-D26 | Dual archive storage (details in `04`): default `mac_local` = Mac archive stores all prompts all sources (as without puck); optional `puck_card` only for LCD-1.85B with `archive_storage.supported=true` (hardware TF slot && card present && writable FAT32 && probe ok && free ≥ min) && user `enabled=true` in puck settings (NVS); AMOLED has hardware=false/supported=false/reason no_slot, settings unavailable; `archive_storage` object in hello/status + WS `archive.storage.status`/`archive.storage.set`; dialog on supported false→true while enabled=false offers enable; mere connect never copies archive; mode fallback to mac_local if unsupported/offline/full; `puck_card` uses push-back queue FLAC/ledger/ack, all sources new prompts, optional backfill-on-enable (config default true), optional delete local Mac audio after ack; reference recording pushed to TF only in puck_card mode; local offline «Очистить архив» on puck only in puck_card mode; clear Mac archive in mac_local; `archive_puck_id` identifies chosen puck. |
| B-D27 | Firmware repo/flavors (`04` §4): one repo `device_s3/firmware/` with shared `board_api` interfaces + `app_core` + `ui_common`; folders `flavors/lcd_1_85b/` (ST77916/CST816S/QMI8658A/BQ27220+ETA6098/PCF85063/TF SDMMC; `TfCardArchiveStorage`) and `flavors/amoled_1_75c/` (CO5300/CST9217/QMI8658C/AXP2101/32MB/no TF; `NoTfArchiveStorage`); build via `BOARD_FLAVOR`; board-specific pins/drivers/theme profiles; no `#ifdef` logic in common core. |
| B-D28 | Settings UI redesign macOS System Settings style (sidebar, grouped cards, label-left/control-right, native controls, dark/light, Russian UI; no buttons-as-tabs), Voice Lock + Archive storage controls; U1 tasks in `03`. |

---

## 3. Architecture overview

```mermaid
flowchart LR
  subgraph Puck["ESP32-S3 puck (flavor LCD-1.85B | AMOLED-1.75C)"]
    PM[ES7210 stereo 16k mic]
    PA[Audio pipeline + WS uplink]
    PU[LVGL shared UI + flavor display adapter]
    PK[Internal NVS blob: biometric.key]
    ST[IArchiveStorage strategy:\nLCD=TfCardArchiveStorage\nAMOLED=NoTfArchiveStorage]
    TF[TF card (LCD only): FLAC archive + ref + ledger]
  end
  subgraph Hub["MacBook M1 Pro hub: voice-input-server"]
    WS[WS/HTTP + routing]
    SG[Segment biometric gate]
    CG[Command biometric gate]
    EM[CAM++ ONNX worker]
    REG[Voiceprint registry + lock states + DB]
    EN[Enrollment teleprompter service]
    ASR[MLX TinyASR live + final]
    AP[ArchiveStoragePolicy\neffective mode mac_local | puck_card]
    LS[LocalArchiveStrategy: Mac archive]
    PS[PuckCardArchiveStrategy: push-back queue]
  end
  subgraph Mac["macOS client VoiceInput.app"]
    UI[Voice Lock + Archive panes + teleprompter + HUD]
    FOLDER[biometric/: voiceprint.json]
  end
  PM --> PA -->|WS stereo PCM frames| WS
  WS --> SG --> EM
  WS --> CG --> EM
  WS --> ASR
  ASR --> EN --> WS
  WS -->|filtered preview/text + biometric.state/lock/result| PU
  WS -->|biometric.state/lock/result + text| UI
  WS <-->|enroll.*/biometric.test.*/archive.storage.*| PU
  WS <-->|enroll.*/biometric.test.*/archive.storage.*| UI
  PK -->|biometric.key after hello_ok| WS
  WS -->|biometric.key.delete| PK
  ST -->|archive.storage.status| WS
  AP --> LS
  AP --> PS
  PS -->|archive.pending/ack + HTTP Range| TF
  EM <--> REG
```

Truth: hub runs verification and lock policy. Puck key is stored internally (self-contained) and pushed; no transfer service. Archive storage policy selects `mac_local` or `puck_card` per capability + enabled flag; Mac archive is default full archive. Shared UI; AMOLED uses dark theme/animation profile; LCD display adapter uses PWM backlight; flavors supply board adapters & storage strategies.

---

## 4. Storage and formats

### 4.1 `voiceprint.json` (envelope, schema 1)
```json
{
  "schema": 1,
  "purpose": "biometric_key",
  "payload": "{\"schema\":1,\"voiceprint_id\":\"vp_...\",\"speaker\":\"owner\",\"source\":{\"kind\":\"puck\",\"device_id\":\"puck-lcd-01\",\"hardware\":\"lcd_1_85b\"},\"model\":{\"name\":\"campplus_voxceleb\",\"version\":\"v1\",\"dim\":512,\"preprocessing\":\"fbank80_kaldi+cmvn\",\"sha256\":\"...\"},\"embedding\":{\"encoding\":\"float32_le_base64\",\"data\":\"...\"},\"enrolled_at_ms\":1767225600000,\"audio_sha256\":[\"...\"]}",
  "checksum_sha256": "<sha256 over payload UTF-8 string>"
}
```
- Payload base64 2048 B embedding, L2 norm≈1; no thresholds/mode/origin in key. Hub validates envelope/checksum/finite/dim/norm/model; puck validates envelope checksum/schema/model/dim/base64 length. Puck stores whole envelope as single atomic NVS blob `biometric.key`, flags in NVS. No thresholds in key.
- Enrollment reference: hub `$DATA/biometric/ref/<voiceprint_id>/enroll.flac`; in `puck_card` mode also pushed to TF `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` (+ metadata). Mac client folder: `voiceprint.json` backup only (no auto-restore).

### 4.2 Mac/server archive (default `mac_local`)
- `~/Documents/voice/input/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` + daily `transcriptions.txt` (existing); source audio uploads unchanged (Mac client original quality, puck 16 kHz stereo).
- DB/FTS/Hermes unchanged; `prompts.archive_location` optional (`mac|puck`); server `archive.mode` persisted with `archive_puck_id`.

### 4.3 Puck internal storage
- NVS blob `biometric.key` (~3.3 KB; NVS partition ≥32–64 KB) + flags (`enrolled`, `disabled`, `archive_storage_enabled`, `archive_cleared_epoch`); no LittleFS partition needed. AMOLED has 32 MB Flash total but no TF slot; NVS/key fits both.
- LCD TF optional (`/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac`, daily `transcriptions.txt`, `/voiceinput/biometric/ref/...`, `/voiceinput/.sync.jsonl` append-only ledger, `*.part` temp, `/voiceinput/.archive.json` epoch metadata). FAT32, SDMMC 4-bit LCD pins. AMOLED `NoTfArchiveStorage` does none of this.

### 4.4 Hub registry/DB
- `$DATA/models/biometric/campplus_voxceleb_v1.onnx` + manifest (sha256/license).
- `voiceprints`: `voiceprint_id PK, speaker, source_kind, device_id, hardware, model, model_sha256, dim, embedding BLOB, threshold, threshold_cmd, mode, enrolled_at_ms, checksum, reference_path, active, superseded_at_ms, deleted_at_ms` (per-device deletion; no global tombstone semantics). `puck_deliveries` queue (only `puck_card` mode): delivery_id, prompt_id, asset, format, date, filename, text_entry, sha256, size, state pending|delivered|failed, attempts. `archive_settings`: mode, archive_puck_id, backfill flags. No `transfers` table.

---

## 5. Enrollment, disable, unbind (per device)

### 5.1 Online teleprompter enrollment (teleprompter/teletype decomposition)
Hub online required; TF card not required. One connected Russian text of 3 sentences read once; server does live ASR alignment, returns progress events; client renders words highlighted as just-read (unread → current → read) and advances sentences; same functionality for Mac client (first) and puck (later), no duplicated alignment logic in clients.

**Task decomposition (shared contract; owner milestones):**
| # | Component | Owner / milestone | Responsibility / tests |
|---|---|---|---|
| T1 | Sentences config + tokenizer/normalizer | Server B3 | 3 Russian sentences in hub config (proposed defaults in §12), lowercase/punctuation/ё→е tokenization; deterministic word lists sent in `enroll.text`; unit tests |
| T2 | Live ASR adapter | Server B3 | consumes existing TinyASR live words with timestamps during enrollment stream; mock adapter for fixture tests |
| T3 | Alignment engine | Server B3 | monotonic fuzzy matching (Levenshtein ≤1–2 / similarity ≥0.7), skip fillers/misreads without stalling, sentence advance ratio ≥0.8 (or last word matched), progress model (sentence_index, marked_words, current_word, sentence_done), throttle ≤10 Hz; fixture tests: normal pace, fast/slow, skipped/repeated words, ASR errors, manual finish |
| T4 | Enrollment session state + protocol | Protocol B1 / Server B3 | `enroll.begin{session_id,source,device_id,replace}`, `enroll.text`, `audio.begin{activation:"enrollment"}`, `enroll.progress`, `enroll.finish`, `enroll.done`, `enroll.approve_required`, `enroll.approve`, `enroll.approved`; state machine Idle→Reading→SentenceDone→Finishing→Done/Error/Aborted; busy during prompt/finalization; stream excluded from commands/routing/text/archive; pre_roll 0; golden fixtures |
| T5 | Quality gate + template key | Server B3 | chunk centroid/self-consistency/≥15 s speech; `enroll.done{status, voiceprint}`; reference stored; immediate enforcing; tests |
| T6 | Mac teleprompter UI/reducer | Mac client B5 | reusable TS `teleprompter` component: consume `enroll.text/progress` → word states unread/current/read, sentence transition animation/labels, progress indicator, mic level, «Готово» after min time, retry/error/timeout states; no local ASR/alignment; DOM/state tests replaying server progress fixtures; used in Voice Lock pane |
| T7 | Mac enrollment orchestration | Mac client B5 | `biometric.rs`/WS starts enrollment session, streams Mac mic frames with enrollment activation (existing capture path), handles progress/done/approve; saves envelope backup; live integration with real server model |
| T8 | Puck teleprompter UI/reducer | Puck B6 (last) | C++17 `TeleprompterModel` (same progress JSON reducer) + LVGL `TeleprompterUi` (word labels, dark AMOLED theme, sentence advance, «Готово»); host tests reuse same protocol fixtures; display adapter per flavor |
| T9 | Cross-client parity tests | Server/Mac/Puck | same progress fixture produces identical word states/sentence index in TS and C++ reducers; no duplicated alignment; acceptance: user reads 3 sentences, read words highlight darker/current outlined, next sentence appears when confident, manual finish works after min time |
| T10 | Confirmation-phrase teleprompter reuse | Mac/Puck B5/B6 | reuse T6/T8 reducer for one-phrase disable/unbind/test screens (`biometric.test.begin` purpose) with phrase from hub; Mac/pane test phrase; puck later |

Enrollment audio stream `audio.begin{activation:"enrollment", session_id}`: excluded from commands FSM/routing/text/archive; `busy` during active prompt/finalization. Embedding centroid contract per B-D19; failures keep old key/no partial persistence; `enroll.done {status, voiceprint}` returns envelope key; puck validates/writes NVS; hub stores registry for `puck` source + reference; on Mac enrollment template for `mac_mic` stored hub registry, Mac folder saves envelope backup. Lock active/enforcing immediately; optional check `biometric.test.begin{purpose:"check"}` (5–8 s) anytime.

### 5.2 Auth & replacement
- First binding (no key): free. Replacing existing puck key (`replace=true`): hub verifies first ~5 s of new reading vs current key (`score ≥ threshold_cmd`); if fails/wrong phrase → `enroll.approve_required` to Mac pane («Разрешить привязку шайбы» with 60 s countdown) → `enroll.approve` (WS or `POST /api/v1/biometric/enroll/approve`) → `enroll.approved` to puck or timeout abort. Mac pane direct re-enroll uses trusted client; no phrase. Overwrite confirmation on screen.

### 5.3 Voice-confirmed disable/unbind on puck
- Disable «Отключить замок голоса»: hub sends phrase in `biometric.test.ready` (`purpose:"disable_lock"`, `[biometric.confirm] disable_phrase="Я подтверждаю отключение замка биометрии"`); puck teleprompter + start; hub checks speaker score ≥ threshold_cmd AND normalized ASR phrase match ≥0.8; on ok puck sets NVS disabled, sends `biometric.disabled {disabled:true}` → state `disabled_by_user` (template kept); failure statuses phrase_mismatch/score_low/insufficient_speech/ failed keep lock active; timeout keeps lock; no key → direct toggle; re-enable no phrase; Mac pane direct toggle of puck lock/enable via client token (`biometric.disabled.set`; trusted client UI, voice phrase required only for puck-screen operations). Replay caveat documented (anti-spoofing non-goal).
- Unbind «Отвязать голос»: same mechanism with separate phrase «Я подтверждаю удаление голоса с шайбы»; on ok puck deletes NVS key/template & flags, sends `biometric.key.delete/ack` / `biometric.key{present:false}`; hub marks only puck source template deleted; Mac/Windows templates unaffected; future Mac pane can unbind puck (illness); current recovery hack USB+AI wipe. Mac pane «Удалить голос с этого Mac» deletes only `mac_mic` template + local folder (direct, no phrase). Archives prompt audio not deleted by voice delete.

---

## 6. Key exchange and portability

- Puck sends `biometric.key` immediately after `hello_ok` before any audio frames, and after every enrollment/delete/change. Hub validates envelope/checksum/model/dim/norm; if valid key corresponds to no registry record (e.g. puck moved to new hub/Windows), hub **auto-registers** active template for `(owner, puck, device_id)` from the key (`origin:"device_key"`, thresholds defaults/calibration defaults) — no global tombstone/registry lineage requirement. If registry has active record for same source with different voiceprint_id/checksum: device key is authoritative for puck source; hub updates/registers and logs the conflict (puck owns its key; no Mac confirmation required). Invalid key → fail-open lock `key_invalid` + notice.
- Fallback `biometric.read` 1 s after `hello_ok` if no key; lock `pending` ≤ first window verdict (~1.5 s) holds word emission; no key → fail-open.
- Mac/Windows: client hello capability metadata selects hub template; local folder backup restored only explicitly.

---

## 7. Runtime verification behavior

### 7.1 Segment-wise mask (enforcing mode)
- Input mono 16 kHz after BF/resample; energy+ASR speech; windows on recording timeline: window 1500 ms, hop 1000 ms (shifted full-length until first window), no re-windowing; embedding 28 ms/window.
- For each word (ASR timing), choose latest window covering word midpoint; `insufficient` if no full window (short prompt) → single embedding if ≥ `min_speech_ms` else status insufficient; window verdict owner (score ≥ threshold), foreign (< threshold−margin), uncertain (between); prior = owner; 3 consecutive uncertain → window extended to 3 s (single embedding) to resolve instead of prior.
- Ordered prefix-blocking emission: a word is emitted to preview/text only after its verdict is owner (owner-verified); no optimistic emit; foreign/uncertain words withheld; final pass remasks only boundary words near speaker changes/uncertain (cost bounded; >40 segments fallback to live mask). Prompt never aborted; full audio streams/archive.
- Animations (`biometric.state {state:"owner"|"foreign"|"silent"|"disabled", score, prompt_id}` throttled on change): no hysteresis for text; visual debounce ≤500 ms; owner → green; foreign speech → red cross overlay while normal animation continues; silence neutral; disabled neutral. In ambient idle no state events/no screen wake.
- Final summary `biometric.result {prompt_id, status:"verified"|"partial"|"none"|"disabled"|"error"|"insufficient", coverage, foreign_ms, mean_score}`; text = owner-filtered; no owner speech → empty text, status none, no client insertion, daily marker `[нет речи владельца]`, archive still stored.

### 7.2 Ambient USB commands
- Idle: command candidate phrase start/stop/auto-enter verified by exact span; owner start accepted → prompt starts, screen on, animation green; foreign command/ chatter/owner speech without start phrase → nothing (no screen/state/prompt); no red in idle.
- Active prompt: owner segments parsed+green; foreign filtered+red; owner resumes green+parsed; owner stop phrase (and auto-enter) accepted only via exact span and cuts phrase by timestamps; foreign stop ignored; prompt continues; silence timeout/5 min unchanged.
- **Button priority on USB**: if prompt started by button (`activation:"button"`) phrase commands disabled; «начало промпта»/«конец промпта» are plain owner text (filtered normally); stop by button. Pressing button during ambient phrase-started prompt stops it immediately. After button prompt ends commands resume. Button gestures on USB confirmed.

### 7.3 Button mode
- Press-down (debounce): screen wake local + start recording immediately (no precheck, no phrase parsing); hub starts prompt. Release < threshold → gesture toggle (latch, recording continues; next press stops). Hold ≥ threshold → PTT stops on release. Toggle-latched next press stops immediately. Max duration/silence limits apply (values TODO).
- Same segment gating/animation; no command phrases; empty/foreign-only → red/neutral, empty text status none.
- Voice-confirmed disable/unbind phrase reading uses teleprompter mode, not button toggle.

### 7.4 Power & wake (battery vs USB)
- Battery: no ambient (`voice_listen_on_battery=false`; mic off in deep sleep); recording only by button; inactivity screen timeout→screen off→deep sleep; active prompt/sync/inactivity timers countdown; touch wake screen without recording (confirm); WoM significant threshold → PRE_ARMED codec/pre-roll/Wi-Fi link warm screen off no recording; button press starts recording + screen; timeout/no follow-up → deep sleep.
- USB: ambient owner-gated commands + button gestures; screen dims/off while listening; no deep sleep. Screen-off brightness/driver per flavor: LCD PWM off/ST77916 sleep; AMOLED CO5300 brightness register/SLPIN/DSTBON (see 04; init delays P0).
- Old long-press local action removed.

### 7.5 Mac client behavior
- Built-in Mic same segment gating; hub filters preview/text centrally; foreign not typed; `biometric.state` drives HUD/menu indicator green/red/neutral; empty `ready` text erases printed preview and does not press Enter; built-in mic voice commands owner-gated exact-span (button option both/hold/tap unchanged); enrollment pane/teleprompter; optional test; per-device delete direct; Voice Lock pane strings Russian. Dock click shows settings window (fixed).

### 7.6 Lock states & fail-open matrix
| State | Behavior | UI |
|---|---|---|
| `not_enrolled` | no biometric gating; any voice; no thresholds applied | no permanent badge; pane «Голос не привязан» |
| `pending` | key awaited ≤ first verdict (~1.5 s); words withheld | neutral; woM no reads |
| `active` | enforcing (or optional diagnostic advisory) | «Замок активен» |
| `key_invalid`/`model_mismatch` | fail-open any voice; notice at prompt start; repair hint re-enroll on device | brief notice + pane status |
| `disabled_by_user` | lock off; template kept; re-enable no phrase | pane toggle |
| `error` (worker/absent) | fail-open any voice | log/pane |
- Mode: `enforcing` default after valid enrollment/enable; optional diagnostic toggle `advisory` (indication+scores log only, no filtering/gating) default off; thresholds registry per source; development calibration B7 sets defaults, no user-facing wait gate. Fail-open silent, no permanent lock badges.

---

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
