ROUND 2 REVIEW INPUT — Voice Lock consolidated plan (2027-01-01, after audit; canonical files under `Biometric log/`).

Part 1/4: README (decisions/TODOs) + 02_plan.md §1–§7.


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


===== FILE: Biometric log/02_plan.md (through §7) =====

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
