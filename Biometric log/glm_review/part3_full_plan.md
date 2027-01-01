# PART 3/3 — FULL PLAN DOCUMENTS FOR FINAL ARCHITECTURE REVIEW & REWRITE (VoiceInput Voice Lock)

_Part 3 of 3. Complete plan set: README (decisions/TODOs/assumptions), full implementation plan 02_plan.md, settings UI analysis 03_settings_ui_analysis.md. Read all and, if there is at least one correction, return fully rewritten file(s) with every correction integrated (whole files, not diffs); no separate report/summary._

---

# FILE: README.md

# VoiceInput Biometric Lock ("Voice Lock") — Research & Plan

Status: research + implementation plan revised after the 2027-01-01 design Q&A; no production code yet.
Scope: owner-voice gating ("biometric lock") for dictation on the ESP32-S3 puck, the macOS client and (later) the Windows client.
Language: documents in this folder are English; product UI/prompts are Russian (per decision).

## Documents

| File | Content |
|---|---|
| `README.md` | Index, executive summary, confirmed decisions, TODOs, remaining assumptions |
| [`01_research_report.md`](01_research_report.md) | Feasibility research: speaker-verification landscape, local benchmark, resource budgets, ESP32-S3 storage/rendering/push-back analysis, teleprompter alignment, verification timing, privacy/security |
| [`02_plan.md`](02_plan.md) | Detailed implementation plan: architecture, storage and file formats, enrollment/teleprompter flow, key transfer, segment-wise gating, commands gating, protocol/API, TF push-back sync, server/client/puck components (GoF), milestones, tests, acceptance criteria, risks |
| [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md) | Configuration/settings UI audit, macOS System Settings design research, technology comparison (native SwiftUI vs Tauri restyle), information architecture, research & implementation task list for the settings UI redesign |

## Executive summary

Voice Lock is **feasible with low resource cost**. A text-independent speaker-verification model (WeSpeaker **CAM++** VoxCeleb, 512-d, 7.24 M params, 28 MB ONNX, Apache-2.0) runs on the **MacBook hub** (~28 ms per 1.5 s window on one M1 Pro CPU core, ~141 MiB peak RSS in the Python/ORT reference benchmark). The **puck stores only the voiceprint key** (~3 KB in internal LittleFS flash), records/streams stereo 16 kHz audio, renders the enrollment teleprompter and green/red animations, and syncs the archive to its TF card via server push-back.

### Confirmed decisions (from the 2027-01-01 Q&A)

| # | Decision |
|---|---|
| Q1 | **Enrollment/archive medium: TF/microSD card** in the board's TF slot (SDMMC 4-bit, `/sdcard`). No USB-A flash drive / USB-C OTG host support. |
| Q2 | **Verification is segment-wise, not whole-prompt rejection.** Prompt recording runs until its stop condition; sliding windows classify speech as owner or not. Only owner-verified segments are parsed into text/preview/ticker. Foreign speech is not parsed and shows a red animation; when the owner speaks again the animation turns green and parsing resumes. |
| Q2a | **Ambient/USB commands mode:** biometric is the lock for the command phrases. In idle, foreign speech and owner speech without «начало промпта» do nothing (screen stays off, no animation). Owner says «начало промпта» → screen on, green animation, prompt starts. During the prompt: owner → green + parse; foreign → red + not parsed; owner resumes → green + parse. «Конец промпта» stops the prompt **only when spoken by the owner**; foreign stop phrase is ignored. |
| Q2b | **Button mode (updated by Q10):** button press-down wakes the screen and starts recording immediately (does not wait for release, so no first words are lost); gestures: **short press (< threshold) = toggle** — recording continues after release until the next button press; **long press (≥ threshold) = push-to-talk** — recording continues while held and stops on release. Threshold `button_ptt_threshold_ms` (default ~600 ms, tunable). Voice phrases/commands are not parsed in either gesture, so «конец промпта» works from nobody. During recording the same segment-wise green/red gating applies. Old rule "long press ≥2000 ms = local sleep/mute action" is removed (it came from earlier planning docs, not from the user; in button recording a long hold is PTT). |
| Q2c | Prompts are **never aborted** because of a foreign voice; recording continues to its stop condition and full audio is archived. Text contains only owner-verified segments. |
| Q3 | **Fail-open**: missing/corrupt key or no valid voiceprint → puck works on any voice (commands/button normally, no permanent “not bound” lock badges). A brief lock/notice may appear on first power-on/wake; small icon — UI decision later. |
| Q4 | **Enrollment is one connected Russian text of 3 sentences read once**, not repeated takes. The puck screen is a **teleprompter**: text is shown sentence by sentence; live TinyASR words are aligned to the expected words; read words are highlighted darker; current word highlighted; next sentence appears when the current one is confidently read (word matching via normalization + fuzzy alignment/Levenshtein). |
| Q4a | **Enrollment channel: online over Wi-Fi** (required for live teleprompter ASR). TF card is **not required** for enrollment. Server computes the embedding from the full recording and sends the key to the puck over WS; puck stores it in internal flash. The reference recording is queued to the TF card later (push-back). |
| Q5 | **Key storage: internal flash** (`/biometric/owner.vp`, LittleFS, ~3 KB; 512 float32 = 2048 B + metadata). TF card holds **archive of all prompts** + **enrollment reference recording** for re-computing the key. Removing/corrupting the TF card does not disable the lock (fail-open is only for missing/invalid key). |
| Q6 | **Archive delivery: server push-back after finalization.** Puck does not write prompt audio during dictation. Server finalizes the prompt, creates the lossless FLAC archive, queues it for the puck; puck downloads in a background low-priority task, verifies SHA-256, writes atomically to TF. Immediate next prompt is safe: audio uplink has priority; download continues throttled or pauses/resumes (HTTP Range); queue survives disconnect/sleep. |
| Q6a | **Card format: FLAC lossless** (bit-exact PCM, same quality as WAV; 60 s ≈ 2 MB, 5 min ≈ 9–10 MB), layout mirrors the Mac archive: `/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` + daily `YYYY-MM-DD/transcriptions.txt`. Pushed via queue with per-card sync ledger, sha256 verification and idempotent delivery. All finalized prompts (including Mac/Windows built-in mic, when a puck with card is connected) are queued so all voice recordings live on the puck card. |
| Q7 | **Automatically active if a valid key exists** (no extra on/off switch for now). Later settings screen will allow enable/disable/delete key (then re-enroll). |
| Q8 | **UI and prompts are Russian** (puck screen, teleprompter text, hints, Voice Lock tab). Docs/code remain English. English UI is a later addition. |
| Q9 | **Mac client behaves segment-wise like the puck**: hotkey/command starts prompt; sliding windows decide segments; owner text is typed live, foreign speech is not typed and shows a red indicator/HUD/status, owner resumes → green + typing continues. Voice commands on the built-in mic are owner-gated too. |
| Q10 | **Button gestures:** short press toggle + long press push-to-talk coexist on the same BOOT button; both start capture immediately on press-down; toggle stops on next press, PTT stops on release; large timeouts remain TODO. Biometric segment gating identical in both. |
| Q11 | **Power modes / wake:** on **battery** there is no ambient always-listening by default (`voice_listen_on_battery=false`): microphone is off while sleeping, recording starts only by button (toggle/PTT), voice phrases are not parsed. Inactivity → screen timeout → deep sleep. **WoM accelerometer** wake uses a significant threshold (pick up / turn over; filters table bumps/typing): it pre-warms system/audio codec/pre-roll ring/Wi-Fi (PRE_ARMED) **without turning the screen on and without starting recording**; the screen lights and recording starts only when the button is pressed; if not pressed within timeout (~20 s, shorter no-follow-up check) → back to deep sleep. Touch may wake screen without recording (existing plan). On **USB**: ambient always-listening commands (owner-gated biometric phrases). USB button applicability of toggle/PTT is pending confirmation (proposed: button works always too). |
| Q12 | **Key transfer (voiceprint provisioning):** enroll once (e.g., on MacBook via Voice Lock tab/teleprompter); while binding the puck or another device, transfer the voiceprint **vector** from hub/MacBook to the target over authenticated WS/HTTP — no re-reading of the enrollment text. Focus stays on the hub/Mac client; the target confirms the transfer on its screen (puck) or tab (Mac/Windows); target stores the key internally (`/biometric/owner.vp`) and hub creates a linked per-source template (`origin:"transferred"`, `parent_voiceprint_id`, `transferred_from`). Transferred template is flagged; accuracy under mic-domain mismatch is validated in calibration; optional short on-device verification/adaptation (one ~5–8 s phrase, not the 3-sentence teleprompter) is offered only if desired/low score; full teleprompter enrollment remains fallback. |
| Q13 | **Where biometric runs:** computation stays on the **hub server** (MacBook Pro M1 Pro `voice-input-server`), because all audio (puck, Mac mic, Windows mic) flows through it and one model/policy serves all devices. The **macOS client** is the control surface: Voice Lock tab, enrollment teleprompter, key transfer UI, HUD/indicator, local `biometric/` folder. (If "on the Mac client" means UI/management, yes; model inference is in the hub process on the same MacBook. Optional client-local inference can be added later, not needed.) |
| Q14 | **Configuration UI redesign:** rewrite the settings/config UI in macOS System Settings style — sidebar navigation with grouped sections/icons instead of buttons-as-tabs, grouped rounded setting cards with label-left/control-right rows, native-feeling controls, dark/light, Russian UI. Research/design/tasks in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md); recommended pragmatic path: restyle existing Tauri settings window (Option B) + SwiftUI prototype gate for a native server settings app (Option A). |

### Measured on this MacBook (M1 Pro, 2026-01-01)

| Metric | Result |
|---|---|
| Model | 29,292,449 bytes (~28 MiB), opset 14, 7,236,516 parameters, 512-d embedding |
| CPU inference, 1 ORT thread | 1.5 s audio: 26–27 ms ONNX + 1.3 ms fbank = **~28 ms**; 3 s ~50 ms; 5 s ~81 ms; 10 s ~160 ms; ~54–60× realtime |
| Process memory (Python + ORT reference) | ~109 MiB after load, ~141 MiB peak; Rust `ort` estimate similar/lower, measure in B2 |
| Sanity cosines | Different speakers 0.09–0.16; same speaker halves 0.64–0.70; noise 20/10/5 dB: 0.82/0.63/0.51 |
| Added load while recording | ~3% of one CPU core with 1.5 s window every 1 s; zero GPU; model resident once |

### Puck feasibility summary

- Hardware: ESP32-S3R8, dual-core 240 MHz, 8 MB octal PSRAM @80 MHz, 16 MB flash, FreeRTOS; ST77916 360×360 RGB565 QSPI (BSP default 80 MHz, max 80 MHz), LVGL 9.5.0 + `esp_lvgl_adapter 0.3.2`, two 16-line draw buffers in internal RAM (~23 KB total), TF slot SDMMC 4-bit, ES7210 stereo 16 kHz.
- Compute verdict: audio streaming (64 KB/s), SD/FLAC push-back writing (no encoding/decoding on puck), teleprompter updates (5–10 Hz) and LVGL animations fit with disciplined task split; **30 fps animations are comfortable, 60 fps achievable for light dirty-area animations**, full-screen heavy effects should be avoided. On-device FPS/stress benchmark is a mandatory P0/P1 item; fallback is live WAV writing or lighter animations.
- On-device neural matching is not needed (hub always runs it); optional future ESP-DL path documented.

### TODOs (explicitly deferred)

1. Button-mode large stop timeouts (auto-stop duration/limit values) — decide later; for now existing auto-stop/5-min limit applies as baseline. `button_ptt_threshold_ms` default ~600 ms (tunable on hardware). Old "long press ≥2000 ms = local action" rule is removed.
2. Puck settings screen with enable/disable biometric lock, delete key → requires re-enrollment; also key deletion flow.
3. Lock/bound indicator icon and brief first-power/wake notice — UI design later.
4. Live ticker ("бегущая строка") on puck during dictation — future firmware UI addition (server already sends preview text; design later).
5. Threshold calibration procedure/UI on real owner/impostor recordings (default threshold 0.40 placeholder).
6. Windows client Voice Lock tab/implementation.
7. Anti-spoofing/replay protection, randomized challenge — later phase.
8. Offline TF-card enrollment without live teleprompter — optional fallback; not in first version.
9. Behavior when a prompt contains no owner-verified speech at all (proposed: archive audio, empty text, no insertion, transcription entry `[нет речи владельца]` / status `none`) — confirm during implementation review.
10. Whether Mac/Windows built-in-mic prompts are pushed to the puck card too — proposed yes (all prompts in one place), queued until a puck with card is online; adjust if only puck prompts are wanted.
11. Key transfer UX details: automatic offer on puck connect when no key exists (proposed: offer + on-screen confirm) vs only manual trigger from Mac tab/puck menu; whether optional post-transfer verification/adaptation is auto-offered or manual; default transfer template choice (latest source template or explicit selection).
12. Settings UI redesign implementation choice: Tauri restyle first (recommended) vs native SwiftUI app prototype decision gate — see `03_settings_ui_analysis.md`.

## Remaining assumptions (proposed defaults; tell us if any should change)

- Threshold: cosine `0.40`, reject margin `0.05`, window 1500 ms, hop 1000 ms, min speech 600 ms; tune per device in B8. For live preview, verified words are emitted with ~1.5 s verification delay (window buffering); configurable.
- Button gesture threshold: short < `button_ptt_threshold_ms` (600 ms default) = toggle; long ≥ threshold = push-to-talk; power-source applicability on USB pending confirmation.
- Enrollment text: 3 Russian sentences (~25–30 s read); word highlight progress requires hub online; hub ASR uses existing TinyASR live stream/word timestamps.
- Reference recording of enrollment is stored on hub (`$DATA/biometric/enroll/...`) and queued to TF card `/voiceinput/biometric/ref/<voiceprint_id>/`.
- Local Mac/Windows template folders keep reference audio + `voiceprint.json`; hub registry is canonical for hub-side matching; local folder can restore hub registry if lost.
- All device UI strings Russian; threshold/config defaults from hub `/api/v1/biometric/config`.


---

# FILE: 02_plan.md

# 02 — Implementation Plan: VoiceInput Biometric Lock ("Voice Lock")

Date: 2027-01-01 (revised after design Q&A). Status: proposed plan for external review (GLM 5.4) before implementation; no code yet. Companion: [`01_research_report.md`](01_research_report.md).
Principles: repo methodology (`знания/методология.md`): Rust server/clients (idiomatic traits/composition, no god-objects), C++17 + explicit GoF patterns for puck firmware; protocol changes via `protocol/` crate + `план работы/protocol/`; plans/knowledge updated before/with code; `cargo fmt/clippy` and tests mandatory.

---

## 1. Goals and non-goals

### Goals
- G1: Owner voiceprint key enrolled online on the puck (live teleprompter, 3 Russian sentences read once) and via the macOS client Voice Lock tab; Windows tab later.
- G2: Puck stores the key in internal flash (~3 KB); TF card stores all prompt archives (FLAC lossless, Mac layout) and enrollment reference recordings via server push-back; Mac/Windows keep their own reference folders + templates.
- G3: Segment-wise biometric gating: only owner-verified speech is parsed/typed; foreign speech shows red animation/HUD and is excluded from text; owner speech resumes parsing and turns animation green. Prompts are never aborted by foreign speech.
- G4: Ambient commands mode (USB): biometric gates start/stop command phrases; idle stranger/owner speech without start phrase causes no screen wake/animation. Button mode: press-down wakes screen + starts immediately; short press = toggle, long hold = push-to-talk (stop on release); phrases inactive; same segment-wise gating. On battery: no ambient listening; WoM pick-up pre-warms audio/pre-roll/Wi-Fi with screen off until button press; inactivity sleep.
- G5: Hub reads puck key at every WS connect and caches for session; missing/corrupt key or no template → fail-open (any voice works), no permanent lock badges.
- G6: Zero extra work on puck for verification/FLAC coding; hub CPU ONNX (~28 ms/1.5 s window) and ~50–100 MB RSS; puck animations 30 fps baseline (60 fps light micro-animations), verified by stress benchmark.
- G7: Russian UI/prompts (docs/code English); automatic activation when key exists (settings toggle/delete later TODO).
- G8: Key transfer/provisioning: enroll once on MacBook, transfer voiceprint vector to puck/other device with confirmation and no text re-reading; provenance/quality safeguards; optional short verification/adaptation.
- G9: Settings/config UI redesigned in macOS System Settings style (see `03_settings_ui_analysis.md`), including Voice Lock and key-transfer controls.

### Non-goals (first version)
- Whole-prompt rejection (replaced by segment-wise gating).
- Replay/voice-cloning anti-spoofing, random challenge (later).
- Multiple owner profiles / identification (schema reserves fields).
- Windows client implementation (contract defined).
- Literal USB-A flash drive via USB-C OTG (TF card is the medium).
- Offline TF-card enrollment without teleprompter (optional fallback later).
- Puck settings screen with enable/disable/delete key (TODO), lock indicator icon design (TODO), live ticker on puck (TODO), button stop timeout tuning (TODO).
- On-device neural matching, template encryption.

---

## 2. Confirmed decisions

| ID | Decision |
|---|---|
| B-D1 | Verification runs centrally in the MacBook hub server; devices store templates/reference audio, render UI and do push-back storage. |
| B-D2 | Model: WeSpeaker CAM++ VoxCeleb 512-d ONNX (7,236,516 params, 29.3 MB, Apache-2.0), pinned by SHA-256; Rust `ort` CPU, single worker; fbank80+CMVN; cosine score. |
| B-D3 | Per-device templates for same `owner`: `puck-01`, `mac_mic`, `win_mic` later; hub selects template by prompt source; avoids mic-domain mismatch. |
| B-D4 | Key read from puck at every WS connect (`hello` → hub `biometric.read` → puck `biometric.key`), cached per session; refresh on reconnect/key change/power transition; lazy fallback before prompt; never on WoM/motion. |
| B-D5 | Verification is **segment-wise** via sliding windows; word-level filtering by timestamps; foreign speech not parsed; animation green/red per current window; prompt continues. |
| B-D6 | Ambient commands biometric-gated: owner-only start/stop/auto-enter command phrases; idle stranger/owner-without-command = no screen/animation; button mode commands disabled; stop = button gesture or large timeouts (TODO). |
| B-D15 | **Button gestures:** both gestures start capture immediately on press-down (no lost first words), screen wakes on press-down; short press (< `button_ptt_threshold_ms`, default 600 ms) = toggle (continues until next button press); long hold (≥ threshold) = push-to-talk (stops on release); while toggle-latched, next press stops immediately; both ignore voice command phrases and use identical segment-wise biometric gating. |
| B-D16 | **Power/wake:** battery default has no ambient listening (`voice_listen_on_battery=false`), mic off in deep sleep, recording only by button; inactivity → screen timeout → deep sleep. WoM significant-motion wake (pick up/turn over, filters bumps/typing) enters PRE_ARMED: warms codec/audio/pre-roll/Wi-Fi, **screen off**, no recording; screen+recording only on button press; timeout (~20 s/no-follow-up) → deep sleep. Touch may wake screen without recording. USB: ambient owner-gated commands; button gesture applicability on USB pending confirmation (proposed: works on USB too). |
| B-D17 | **Old rule removed:** "button long press ≥2000 ms = local action (screen/mute/sleep), does not cancel recording" (`button_long_press_ms`) is superseded by PTT hold; no sleep/mute action on long press. Canonical plan/protocol clauses referencing it must be updated in B1. |
| B-D18 | **Verification location:** hub server (MacBook) runs CAM++ inference/policy for all sources; Mac client = Voice Lock UI/control/enrollment/transfer/HUD/local folder (clarified per user; optional client-local inference later only if ever needed). |
| B-D19 | **Voiceprint key transfer:** enroll once; transfer the 512-d vector (~3 KB `voiceprint.json`) to another device (puck/Windows/another Mac) over authenticated WS/HTTP with target confirmation; no re-reading of enrollment text. Trigger from Mac Voice Lock tab («Перенести голос на шайбу») and/or puck menu; optional auto-offer at connect when target has no key. Target stores key internally (puck) or local folder (clients); hub creates linked per-source template (`origin:"transferred"`, `parent_voiceprint_id`, `transferred_from`, provenance); model/version/sha/dim/checksum must match; overwrite requires confirmation; target busy/offline handling via queue/retry. |
| B-D20 | **Transfer quality safeguards:** transferred templates flagged; per-template threshold; optional short post-transfer verification (one phrase ~5–8 s, score shown) and optional one-phrase adaptation (one ~8–10 s sentence → target-domain adapted template) — never a mandatory 3-sentence teleprompter re-read; full enrollment remains fallback; hardware calibration experiment in B8 compares transferred vs same-device template FRR/FAR. |
| B-D21 | **Settings/config UI redesign:** rewrite config UI in macOS System Settings style (sidebar navigation with grouped sections/icons, grouped rounded cards, label-left/control-right rows, native-feeling controls, dark/light, Russian UI; no buttons-as-tabs). Research/comparison/task list in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md); recommended: Tauri restyle of existing settings window + optional SwiftUI prototype gate for native server settings app. |
| B-D7 | Fail-open when key/template absent or invalid; auto-active when valid key exists; no permanent lock badges; settings toggle/delete later (TODO). |
| B-D8 | Enrollment online via Wi-Fi with live teleprompter: one connected Russian text of 3 sentences read once; hub does live ASR word alignment, highlights read words/current word, advances sentences; TF not required for enrollment. |
| B-D9 | Key stored internally in LittleFS `/biometric/owner.vp` (~3 KB); TF card does not hold the key; removing/corrupting TF does not disable lock. |
| B-D10 | TF card = archive of all finalized prompts (FLAC lossless, Mac layout by date + daily transcriptions.txt) + enrollment reference `/voiceinput/biometric/ref/<voiceprint_id>/`; delivered by server push-back queue after finalization. |
| B-D11 | FLAC lossless on card (bit-exact PCM; quality identical to WAV; 60 s≈2 MB, 5 min≈9–10 MB); no FLAC encode/decode on puck. |
| B-D12 | Push-back safe alongside immediate next prompt: audio uplink prioritized; archive download in separate low-prio task, paused/throttled during active prompt, Range resume, sha/ack, ledger idempotency, queue on hub until delivered. |
| B-D13 | Mac client same segment-wise behavior + Voice Lock tab (teleprompter enroll, folder, test, delete, reveal); hub filters preview/text centrally; client shows red/green indicator/HUD; built-in-mic commands owner-gated. |
| B-D14 | UI/prompts Russian; docs/code English. Threshold placeholders: threshold 0.40, margin 0.05, window 1500 ms, hop 1000 ms, min speech 600 ms (calibrate in B8). |

---

## 3. Architecture overview

```mermaid
flowchart LR
  subgraph Puck["ESP32-S3 puck"]
    PM[ES7210 stereo 16k mic]
    PA[Audio pipeline + WS uplink]
    PU[LVGL UI: teleprompter, green/red animations]
    PK[Internal LittleFS: /biometric/owner.vp]
    TF[TF card: archive FLAC + refs + ledger]
    AS[ArchiveSync task: HTTP download + FatFS]
  end
  subgraph Hub["MacBook M1 Pro hub: voice-input-server"]
    WS[WS/HTTP + routing]
    SG[Segment biometric gate]
    CG[Command biometric gate]
    EM[CAM++ ONNX embedder]
    REG[Voiceprint registry + DB]
    EN[Enrollment teleprompter service]
    ASR[MLX TinyASR live + final]
    Q[Push-back delivery queue]
    AR[FLAC archive]
  end
  subgraph Mac["macOS client VoiceInput.app"]
    UI[Voice Lock tab + teleprompter + HUD]
    FOLDER[biometric/: reference.wav + voiceprint.json]
  end
  PM --> PA -->|WS stereo PCM frames| WS
  WS --> SG --> EM
  WS --> CG --> EM
  WS --> ASR
  ASR --> EN --> WS
  WS -->|filtered preview/text + biometric.state| PU
  WS -->|biometric.state/result| UI
  WS <-->|enroll.begin/progress/done| PU
  WS <-->|enroll.begin/progress/done| UI
  WS -->|biometric.read/key at hello| PK
  WS -->|archive pending/ack| AS
  AS -->|HTTP Range download| WS
  AS --> TF
  AR --> Q --> WS
  EM <--> REG
  FOLDER <--> REG
```

Verification truth is on the hub. The puck key lives internally and is pulled at connect; the hub returns a **filtered** preview/final text (only owner-verified segments) plus live `biometric.state` events driving green/red UI. Enrollment is an online streamed session with hub-side live alignment sending progress events to the puck/Mac UI. Archive sync is a background push-back from hub to puck TF.

---

## 4. Per-device storage and formats

### 4.1 Canonical `voiceprint.json` (same schema as before)

```json
{
  "schema": 1,
  "voiceprint_id": "vp_019b2c8e-... (UUID v7)",
  "speaker": "owner",
  "source": {
    "kind": "puck",                // "puck" | "mac_mic" | "win_mic"
    "device_id": "puck-01",       // puck device_id or client_id
    "hardware": "waveshare_esp32s3_lcd185b"
  },
  "model": {
    "name": "campplus_voxceleb",
    "version": "v1",
    "dim": 512,
    "preprocessing": "fbank80_kaldi+cmvn",
    "sha256": "<sha256 of pinned ONNX file>"
  },
  "embedding": {"encoding": "float32_le_base64", "data": "<base64 of 2048 bytes L2-normalized>"},
  "threshold": 0.40,
  "enrolled_at_ms": 1767225600000,
  "takes": 1,
  "audio_sha256": ["<sha256 reference recording>"],
  "checksum_sha256": "<sha256 over canonical fields: schema|voiceprint_id|speaker|source.kind|source.device_id|model.name|model.version|model.dim|model.preprocessing|model.sha256|embedding.data|threshold|enrolled_at_ms|takes>"
}
```
- Raw embedding 2048 B → base64 2732 chars; JSON ≈3.2 KB.
- Validate on hub: finite floats, dim=512, norm≈1 (tol 1e-3), model id/sha match, checksum. Puck validates only schema/model/dim/checksum (never compares vectors).
- Enrollment produces one reference recording per voiceprint; if multiple enrollment attempts/sentences are stored, reference file `enroll.flac` (+ optional per-sentence audio) — template is embedding of whole recording (or centroid per sentence; recommended centroid if sentence boundaries known; document in code).

### 4.2 Puck storage

| Path | Content |
|---|---|
| Internal LittleFS partition (64–256 KB) `/biometric/owner.vp` | Imported `voiceprint.json` for owner; atomic tmp→fsync→rename; NVS stores flags only (`biometric_enrolled`, `voiceprint_id`, `voiceprint_sha256`) |
| TF card `/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` | Server-pushed FLAC lossless archive; same naming/layout as Mac user archive |
| TF card `/voiceinput/archive/YYYY-MM-DD/transcriptions.txt` | Daily text paragraphs `[YYYY-MM-DD HH:MM:SS] текст` (+ failed/no-owner marker consistent with Mac format); appended atomically by puck during push-back |
| TF card `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` (+ `enroll.json`) | Enrollment reference recording + metadata (prompt sentences, device_id, date, model sha), pushed from hub; allows later re-fingerprinting |
| TF card `/voiceinput/.sync.json` | Sync ledger: delivery_id/prompt_id → asset, sha256, state (`stored`), text_synced flag, path, date; prevents duplicates |
| TF card `*.part` temp files | Atomic download targets before fsync+rename; cleaned on error |

TF card optional: FAT32, ASCII long names, mount `/sdcard` via SDMMC 4-bit (CLK 15, CMD 14, D0 16, D1 17, D2 12, D3 13). Card absent/full/removed mid-write never affects dictation or key; queue stays on hub until ack. Safe-unmount prompt/routine when removing/formatting; no card required for enrollment/key.

### 4.3 macOS client folder

`~/Library/Application Support/com.alex.voiceinput.mac/biometric/`:
- `reference.wav` (original native-quality enrollment recording, 48 kHz mono; user-deletable);
- `voiceprint.json` (canonical template, `source.kind="mac_mic"`, `device_id=client_id`);
- optional `meta.json` (display state/threshold override).

### 4.4 Windows client folder (later)
`%APPDATA%\com.alex.voiceinput\biometric\` same layout (`source.kind="win_mic"`).

### 4.5 Hub registry/storage
- `$DATA/models/biometric/campplus_voxceleb_v1.onnx` + manifest entry (HF repo/revision/file sha256/license Apache-2.0).
- `$DATA/biometric/voiceprints/<voiceprint_id>.json` canonical templates + SQLite `voiceprints` metadata.
- `$DATA/biometric/ref/<voiceprint_id>/enroll.flac` (+ per-sentence audio optional), source of push-back reference asset.
- SQLite `puck_deliveries` queue (§9) for archive/ref delivery state.
- Prompt archive existing FLAC (`~/Documents/voice/input/YYYY-MM-DD/...` or server archive); push-back serves the same file from HTTP `/api/v1/prompts/{id}/audio` (Range/ETag).

---

## 5. Enrollment flow (online teleprompter)

### 5.1 Text and requirements
- Config `[biometric.enrollment] sentences`: exactly 3 connected Russian sentences (~25–30 s total, varied phonemes, no tongue-twisters), editable in server config; hub `/api/v1/biometric/config` serves them to puck/Mac UI (Russian).
- Hub online required; TF card not required. Enrollment audio streams through existing WS audio frames (dedicated stream marked enrollment, not a normal prompt); hub stores reference, computes embedding once at end.

### 5.2 Teleprompter alignment (hub module `enrollment.rs` / `teleprompter.rs`)
- Expected words: tokenized per sentence (lowercase, strip punctuation, `ё→е`), stored with original display text/indices.
- Observed words: existing live ASR (`MlxAsrStream` TinyASR streaming) partial/commit words with timestamps; normalized same way.
- Alignment state: `sentence_index`, monotonic pointer over expected words, matched set (word indices), current word. For each new observed token/segment: compare against expected tokens in a small lookahead window using Levenshtein ≤1–2 (word-length dependent) or similarity ratio ≥0.7; skip filler/unmatched observed words; tolerate skipped expected words (ASR errors) without stalling; never go backwards (retries allowed only if same word re-recognized? keep simple: matched indices are monotonic; matched words become highlighted).
- Sentence advance: matched ordered ratio ≥ `sentence_match_ratio` (default 0.8) or last expected word matched → `sentence_index += 1`, send `enroll.text`-like progress with new sentence; reset pointer.
- Completion: all sentences matched OR manual finish from device OR elapsed ≥ `max_read_seconds` (default 60 s) OR `min_read_seconds` (20 s) reached and user taps done; on finish stop ASR stream; compute embedding (whole recording or per-sentence centroid); create voiceprint; store reference; send `enroll.done`.
- Progress event throttling: send on change, max ~10 Hz (`highlight_throttle_ms=100`); payload small.
- Robustness: if ASR/alignment fails/stalls, UI still allows manual finish after min duration; highlight is UX aid, not correctness gate; enrollment audio itself determines template.

### 5.3 Puck enrollment session (UI + protocol)
- Entry: menu item "Привязать голос" (touch gesture defined in `04-ui-touch-zones.md`; long-press center reserved per power rules — menu button/long-press on settings icon chosen in firmware UI plan).
- States (GoF State `EnrollmentSession`): `Idle → Connecting → Prompt(sentence i) → Recording/Reading → Saving → Success/Error`; shows "Нет связи с сервером" if WS offline.
- UI: current sentence displayed in circular safe area, words as highlightable elements (Cyrillic font); read words dark/highlighted, current word outlined, unread normal; progress ring/arc; sentence transition animation ~200–300 ms; "Готово" button available after `min_read_seconds`; countdown/progress optional.
- Flow: send `enroll.begin {session_id, source:"puck", device_id, language:"ru"}` → receive `enroll.text` → stream audio frames with enrollment marker → consume `enroll.progress` to highlight → when server sends final sentence done or user taps ready, send `enroll.finish` (or hub auto-finishes and sends `enroll.done`); receive `enroll.done {voiceprint}`, validate, write key `/biometric/owner.vp` atomically, update NVS, show "Голос привязан ✓". Hub also enqueues reference `ref` delivery to TF.
- If connection lost mid-enrollment: session aborts with "Нет связи" (retry); no partial key persisted.

### 5.4 Mac client Voice Lock tab
- Russian tab in settings: status (hub model ready, template present, voiceprint id/date, threshold), teleprompter area (3 sentences, word highlight driven by `enroll.progress` events), Record/Start button, live mic level, Done button after min duration, playback of reference? (optional), test voice ("Проверить голос": short recording → hub score verdict), "Привязать заново", "Удалить эталон" (local folder + hub template delete; fail-open), "Показать папку". Settings enable/disable toggle deferred TODO (auto-active; delete disables).
- Enrollment flow via WS: `enroll.begin {source:"mac_mic", client_id}` → sends existing mac mic audio frames (48 kHz→16 kHz? hub accepts client stream format; mark enrollment) → hub live ASR/alignment → `enroll.progress` highlights in Tauri UI → finish → `enroll.done {voiceprint}`; client saves `reference.wav` (original capture) + `voiceprint.json` in its folder; hub registry stores template for `mac_mic`.
- Local folder is portable: if hub registry missing template, client uploads/restores `voiceprint.json` to hub at connect via `PUT /api/v1/biometric/voiceprints/{id}` or capability restore.

### 5.5 Reference recording delivery
- Hub stores enrollment audio as lossless FLAC (existing flacenc; or WAV if source upload) and enqueues `ref` delivery: `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` + `enroll.json` metadata. Same push-back queue/ledger/ack as archives. If card absent, queued until later.

---

### 5.6 Voiceprint key transfer (provisioning without re-enrollment)

Goal: enroll owner once (e.g., on MacBook), then bind puck/other device by transferring the voiceprint vector — no 3-sentence teleprompter re-reading.

**Triggering:**
- Mac client Voice Lock tab: device list (online `puck-01`, client devices), button «Перенести голос на шайбу»/«Перенести голос на устройство…» → `POST /api/v1/biometric/transfer` `{from_voiceprint_id?, to:{device_id, source_kind, label}, require_confirm:true}`; hub resolves source template (explicit `from_voiceprint_id` or latest active owner template; prefer base enrolled template; UI lets user choose template/source if several) and sends offer over WS if target online, else queues pending transfer until connect.
- Puck menu: «Получить голос с MacBook» → sends `biometric.transfer.request {from_device_id?}` over WS → hub returns offer; equivalent HTTP pull `GET /api/v1/biometric/voiceprints/{id}` available as fallback.
- Optional auto-offer at connect: config `auto_transfer_offer=true`; in `hello_ok` processing, if puck/target has no valid key and hub has owner template, hub sends offer (still requires on-screen confirm unless `require_confirm=false`).

**Offer/confirm protocol (WS):**
- Server→target `biometric.transfer.offer {transfer_id, voiceprint:{voiceprint.json payload}, origin:{source_kind:"mac_mic"|"puck"|"win_mic", device_id, label:"MacBook Pro"}, parent_voiceprint_id, require_confirm:true|false, expires_ms?}`.
- Target puck UI: wakes screen (or queues if busy/recording), modal Russian prompt «Перенести голос с MacBook Pro?» with Да/Нет touch zones/button; if target already has a key additionally «Заменить текущий голос?»; timeout `transfer_confirm_timeout_ms=20000` → decline/no-response; while recording: defer offer until prompt ends or respond busy and hub retries (`defer_if_busy=true` default).
- On accept: validate `voiceprint` (schema/model name/version/sha/dim/preprocessing match local/known model config; finite floats; norm≈1; checksum; base64 length), atomic write `/biometric/owner.vp` (tmp→fsync→rename), update NVS flags/id/checksum, show «Голос перенесён ✓», reply `biometric.transfer.result {transfer_id, accepted:true, voiceprint_id, checksum}`; on decline/error reply `{accepted:false, reason?}`.
- On accept hub creates a linked `voiceprints` record for target source: new `voiceprint_id`, same embedding bytes, `origin:"transferred"`, `parent_voiceprint_id`, `transferred_from_source`, `transferred_from_device_id`, `transferred_at_ms`, threshold = parent/config value (may be per-origin); records registry; updates pending transfer state; target key now matches hub registry for that source; `biometric.updated`/next `biometric.read` returns same key/checksum.
- For Mac/Windows clients: client receives offer in UI dialog / saves `voiceprint.json` into its local `biometric/` folder (overwrite confirm), replies result; hub creates linked record for `mac_mic`/`win_mic` source (or uses existing registry); no audio needed.

**Quality safeguards (optional, never mandatory):**
- Transferred template flagged; server can display provenance/score/threshold in UI; default verification uses transferred template for target source (no silent fallback to other source).
- Optional «Проверить голос на шайбе»/test: one short phrase ~5–8 s → hub reports score vs transferred template (verdict + suggested adaptation).
- Optional one-phrase adaptation: one ~8–10 s Russian sentence on target mic (simple prompt, lightweight highlight optional) → hub computes target-domain embedding → stores as adapted linked template (`origin:"adapted"`) for target source and pushes updated key (`biometric.key.set`/transfer offer or local folder update); user can keep transferred template instead; full 3-sentence teleprompter remains fallback.
- Model upgrade invalidates old templates (model sha mismatch → fail-open/re-enroll); transfer rejects model mismatch.
- Security/edge: tokens/RBAC; only vector + metadata transferred (no raw audio); target confirmation prevents silent adoption; overwrite only with confirm; target busy/offline → queue/retry/timeout; multiple pucks addressed by device_id; delete/per-device revoke via API (later settings delete); fail-open on any transfer failure; no vector/token logging.

**DB:** `voiceprints` add `origin TEXT NOT NULL DEFAULT 'enrolled'` (`enrolled|transferred|adapted`), `parent_voiceprint_id TEXT NULL`, `transferred_from_source TEXT NULL`, `transferred_from_device_id TEXT NULL`, `transferred_at_ms INTEGER NULL`; `transfers` table optional/persist pending: `transfer_id PK, from_voiceprint_id, target_source_kind, target_device_id, state pending|offered|accepted|declined|failed|timeout|expired, created_at_ms, updated_at_ms, error`.
**Config `[biometric.transfer]`:** `enabled=true`, `require_confirm=true`, `auto_transfer_offer=true`, `confirm_timeout_ms=20000`, `defer_if_busy=true`, `offer_ttl_ms=300000`, `prefer_base_template=true`, `optional_verify=true`, `optional_adapt=true`.
**Compatibility:** `voiceprint.json` schema stays 1 (embedding/model/source fields unchanged); provenance lives in hub registry and optional `origin`/`parent_voiceprint_id` extra fields in transferred key (ignored by puck validator except known checksum semantics — checksum canonical fields unchanged; extra fields not included in checksum; document in protocol spec).

---

## 6. Connection-time key exchange and caching

### 6.1 Sequence

```mermaid
sequenceDiagram
  participant P as Puck
  participant S as Hub
  P->>S: WS connect + hello {capabilities.biometric:{supported,enrolled,voiceprint_id,scheme,checksum}}
  S->>S: hello_ok (+ biometric policy/model info)
  alt enrolled
    S->>P: biometric.read {request_id, slot:"owner"}
    P->>S: biometric.key {present:true, voiceprint:{...}}
    S->>S: validate schema/model/dim/norm/checksum; cache key for session
  else absent/invalid
    S->>S: cache absent; fail-open (unless fail_closed config)
  end
  S->>P: archive.pending {items:[...]} (optional, if deliveries)
  ...
```

### 6.2 Rules
- Read at **every** puck WS connect (boot/wake/reconnect). Timeout 300 ms; failure/missing/invalid → fail-open, log id/reason only (no vectors in log).
- Cache per session: embedding + voiceprint_id/checksum in RAM; replace on reconnect or changed `hello` metadata.
- Refresh triggers: reconnect; `biometric.updated {voiceprint_id, checksum}` after enrollment import while connected; optional power-source/USB transition re-read; lazy re-read before prompt start if cache empty. No WoM/motion reads, no polling.
- After enrollment online: hub already has the template; puck stores key from `enroll.done`; next session read returns it.
- Mac/Windows: hub registry holds template for `mac_mic`/`win_mic`; client hello capability metadata (`voiceprint_id`, checksum) lets hub pick template; if registry missing but client folder exists, hub requests template restore (HTTP PUT or WS upload). Fail-open if no valid template.
- Key ownership: puck internal key is authoritative for puck source; hub registry is mirror/backup (and used to push reference to TF). Deleting Mac template does not delete puck key; deleting key on puck (later settings screen/TODO) requires re-enrollment.

---

## 7. Runtime verification behavior

### 7.1 Segment-wise gate (per prompt, any source)

**Input:** mono 16 kHz after hub BF (puck) or client resample; speech-only via energy/VAD; rolling buffer ≤2 s. Word timestamps from ASR (existing tinyasr word timings; streaming compensation already in server).

**Windows:** `window_ms=1500`, `hop_ms=1000`, `min_speech_ms=600`. Embed each speech window with cached template in bilingual constant time (~28 ms) on dedicated worker; cosine score → `owner` (≥threshold), `foreign` (<threshold−margin), `uncertain` (between). Hysteresis: animation/segment state requires consistent verdicts (e.g., 2 consecutive windows to flip owner↔foreign; first foreign window may show red immediately if score clearly below threshold — config `fast_red=true` for responsiveness, parsing remains conservative). `consecutive` voting configurable.

**Owner time mask + word filtering:** maintain verified owner/foreign intervals over prompt timeline. ASR words are included in preview/final transcript only if their interval (word timestamp midpoint/overlap) falls in owner-verified region and not in foreign region; uncertain boundary words are held until next verdict or dropped if foreign. Result: owner words stream into preview/text/ticker with ~1 window latency (~1.2–1.5 s), foreign words never emitted/inserted/typed. Prompt never aborted by foreign speech; full audio continues streaming and is archived.

**Animation state events:** hub computes rolling state `{Owner, Foreign, Silent, Disabled}` per prompt/source and sends `biometric.state` (on change/throttle ≤5 Hz) to puck + target client(s) + relevant UIs:
- Owner verified speech → green animation;
- Foreign speech detected → red animation (red cross overlay while normal animation continues);
- Silence → neutral animation (no red/green emphasis);
- Lock disabled/no template → neutral (no biometric visual).
In ambient idle (no active prompt): **no** `biometric.state` animations / no screen wake (see commands gating §7.2).

**Final summary:** at finalize, hub sends `biometric.result {prompt_id, status:"verified"|"partial"|"none"|"disabled"|"error", owner_ms, foreign_ms, coverage, mean_score, threshold}`; DB columns `biometric_status`, `biometric_coverage`, `biometric_score`, optional foreign_ms. `ready` prompt text = filtered owner segments; if no owner speech: proposed empty text, status `none`, no client insertion, archive still queued; daily transcript line marker `[нет речи владельца]` (TODO confirm). Existing failed/cancelled paths unchanged (e.g., no speech error existing).

**Latency:** preview/final typing delayed ~1 window vs pre-biometric; configurable `strict_segment_gate=true` default; optimistically-emitted-and-erased mode optional later. Commands detection and stop timing unchanged apart from owner verification.

### 7.2 Ambient commands mode (USB, always-listening commands stream)

- Idle: ASR commands FSM detects candidate start/stop phrases on the commands stream. Before accepting a command phrase, hub verifies speaker of the audio span covering the phrase (+margin, ≥`min_speech_ms`) against template:
  - Owner «начало промпта»: accepted → prompt starts, screen wakes, animation begins green (or neutral until first owner window? start phrase itself is owner-verified → green), audio stream/ASR begins.
  - Foreign «начало промпта»: ignored completely — no prompt, no screen wake, no animation, no red cross.
  - Foreign chatter / owner speech without start phrase: ignored (commands FSM idle; screen off).
- During active prompt:
  - Owner segment → parse/preview + green animation.
  - Foreign segment → not parsed + red animation; prompt continues.
  - Owner resumes → parse + green.
  - Stop phrase candidate «конец промпта» (and auto-enter variant «конец промпта и ввод»): verify speaker span; owner → stop prompt/auto_enter per existing logic, cut phrase by timestamps; foreign → ignore candidate, prompt continues (foreign words filtered from text anyway). Repeated foreign stop candidate must not spam stop attempts: command cursor advances past verified/rejected span; no repeated triggers.
  - Auto-stop silence and 5-min limit unchanged; prompt can also end by timeout even if last speaker foreign.
- Prompt audio archive includes all speech (owner+foreign); text only owner-verified segments; stop phrase by owner removed as existing command-stripping logic.
- Commands gating applies to Mac built-in mic voice commands when enabled: same owner-only start/stop command verification.

### 7.3 Button mode: toggle + push-to-talk

Button gesture state machine (puck source of truth for timing; hub executes semantic events):

**States:** `BtnIdle` (no prompt) → `BtnPressed` (press-down received, prompt recording active, hold timer running) → `ToggleLatched` (short release, recording continues) or `PttRecording` (threshold crossed, recording while held) → stop on release / next press → `PromptFinalizing`. Large timeouts/limits TODO: existing auto-stop silence/5-min baseline remains a safety stop.

**Transitions:**
- `BtnIdle + press-down` (debounced 20–50 ms): wake screen locally; **start recording immediately** (pre-roll/P slot; after deep sleep pre_roll=0 as existing); send `button {action:"down", press_id}` to hub → hub starts prompt (`activation:"button"`), no biometric precheck, no command parsing.
- `BtnPressed + release before button_ptt_threshold_ms` (~600 ms default): puck sends `button {action:"up", press_id, hold_ms, gesture:"toggle"}`; hub keeps prompt recording (toggle latched). Next button press-down (`action:"down"` or `tap`) stops the prompt immediately.
- `BtnPressed + hold reaches/exceeds threshold`: gesture becomes PTT (no separate message needed; puck marks held state); recording continues while held; on release puck sends `button {action:"up", press_id, hold_ms, gesture:"push_to_talk"}` → hub stops prompt. Holding longer never maps to local sleep/mute (old ≥2000 ms rule removed; see B-D17).
- `ToggleLatched + any next press-down`: stop prompt immediately (hub stops on `down`/`tap`; subsequent release `up` ignored for stop). This avoids ambiguity if the second press is held.
- `PttRecording` release ends prompt even if hold was very long (subject only to max-duration/silence safety limits TODO); screen stays during recording/processing as existing.

**Behavior:**
- Voice command phrases are not parsed in both gestures (existing D18): «конец промпта» from anyone does nothing; only button gesture/timeout stops.
- During recording segment-wise gating as §7.1: owner → green + parsed; foreign → red + not parsed; owner resumes → green + parsed. If only silence → neutral animation; if foreign speech only → red animation, empty text (status `none`).
- Button press during processing/archive sync: starts new prompt immediately; hub finalizes previous in background (1 active + ≤2 finalizations), push-back queue handles archives (§9).
- USB power: ambient owner-gated commands active; button gesture applicability on USB is pending user confirmation — proposed behavior identical toggle/PTT works on USB too (override old "USB button only wakes screen"); if only battery, USB button remains screen-wake-only. Flag `button_talk_on_usb` config placeholder.

### 7.4 Power modes, sleep and WoM wake (battery vs USB)

- **Battery (default):** no ambient listening (`voice_listen_on_battery=false`; mic off in deep sleep; phrases not parsed; hub rejects `capture.start` with `audio_unavailable reason=battery_policy`). Prompts start only by button (toggle/PTT). Inactivity: screen timeout (existing `screen_timeout_s` ~15 s) → screen off; idle/timeout → deep sleep (existing 60 s policy; ensure unsent buffer flushed before sleep per existing rules). PSRAM is lost in deep sleep: pre-roll empty after sleep (`pre_roll_ms=0`), first frames buffered in PSRAM after button wake and sent once WS up (existing).
- **WoM accelerometer wake (P4b):** significant threshold = "picked up / turned over" (gravity vector change; filters table bumps, typing, small nudges; threshold/blanking tuned on hardware, ~100–150 mg starting point). Wake reason motion → `PRE_ARMED`: codec/audio path up + pre-roll ring filled + Wi-Fi/WS connecting in background, **screen stays OFF**, recording NOT started. Screen + recording start only on button press (press-down). If no button press within `pre_armed_timeout_ms` (~20 s; early back-to-sleep if no follow-up motion/orientation change ~2–3 s), return to deep sleep. Touch may wake screen (without recording) per existing plan; confirm if undesired.
- **USB:** ambient always-listening commands stream (mic always on), owner-gated biometric start/stop; screen dims/off while listening, lights on owner start phrase/touch/button; never deep sleeps while USB present. Button gesture applicability pending confirmation (§7.3).
- Old "long press ≥2000 ms = local action screen/mute/sleep" rule is removed everywhere (B-D17); power management uses inactivity/timeouts, not long-press.

### 7.5 Mac client behavior
- Same segment-wise logic for `mac_mic`: hotkey starts/stops; server filters preview/text to owner words; foreign speech not typed; `biometric.state` drives HUD/menu indicator: green while owner verified, red cross while foreign, neutral idle; owner resumes → green + typing continues. Existing preview delta insertion stays; because foreign words never arrive, no client-side erasing needed; failed/empty handling existing paths. Voice commands on built-in mic owner-gated same as §7.2.

### 7.6 Policy matrix (default fail-open)

| Situation | Behavior |
|---|---|
| Valid key/template + model ready | Gate active for that source as §7 |
| No template for source | Lock off: any voice parsed, neutral animations (no red); dictation normal |
| Key missing/corrupt/invalid on puck | Hub treats as absent (fail-open), logs reason; works on any voice; brief indicator optional (TODO) |
| Model missing/not downloaded | Biometric disabled; dictation normal; `/api/v1/status` shows `biometric.ready=false` |
| Hub biometric worker error/timeout | Fail-open per window (treat as owner/uncertain, never blocks audio); log; configurable fail-closed later |
| Fail-closed config (future) | Missing template => commands/button not parsed or rejected per config; default off |
| Prompt with no owner speech | Empty text, status `none`, no insertion, archive kept, daily marker TBD |
| Unicode/ASR command phrase only from foreign | Ignored as command; if inside prompt its words filtered |
| TF card absent/full | Archive/ref deliveries remain queued; key/dictation unaffected |

---

## 8. Protocol, HTTP API and CLI additions

Backward-compatible optional fields/messages within protocol v1; update `план работы/protocol/03-ws-messages.md`, `04-http-api.md`, `05-errors-conventions.md`, Rust crate + C++ codec + golden fixtures.

### 8.1 WS messages (new/optional)

- `hello` capability (puck/client) optional:
```json
"capabilities": {
  "biometric": {"supported": true, "enrolled": true, "voiceprint_id": "vp_...", "scheme": "campplus_voxceleb_v1", "dim": 512, "checksum": "<sha256>"}
}
```
`hello_ok` optional `biometric {enabled, policy:"fail_open", model_ready, threshold}`.
- `biometric.read` (Server→Puck): `{slot:"owner"}`, request_id.
- `biometric.key` (Puck→Server): `{present:true, voiceprint:{...}}` or `{present:false}`; invalid → `error` code `voiceprint_invalid` or hub silently fail-open; document response.
- `biometric.updated` (Puck→Server after key import/replacement while connected): `{voiceprint_id, checksum}` → hub re-issues read.
- Key transfer messages:
  - `biometric.transfer.request` (Puck/Client→Server; puck menu pull): `{from_device_id?, from_voiceprint_id?}` → hub responds with offer below.
  - `biometric.transfer.offer` (Server→target): `{transfer_id, voiceprint:{...}, origin:{source_kind, device_id, label}, parent_voiceprint_id, require_confirm, expires_ms?}`.
  - `biometric.transfer.result` (target→Server): `{transfer_id, accepted:true|false, voiceprint_id?, checksum?, reason?:"declined"|"busy"|"timeout"|"invalid_model"|"invalid_key"|"io_error"}`; hub updates `transfers` row and creates linked voiceprint on accept; also `biometric.key.set` remains for hub-computed adapted template push (optional one-phrase adaptation) with ack `biometric.key.set_ack {ok, voiceprint_id, checksum}`.
- `button` gesture extension (Puck→Server, existing message): `button {action:"down"|"up"|"tap", press_id, hold_ms?, gesture?:"toggle"|"push_to_talk"}`. New button FSM (§7.3): `down` starts prompt from idle (or stops when toggle-latched); `up` with `gesture:"push_to_talk"` stops prompt; `up` with `gesture:"toggle"` latches (keeps recording); `tap` legacy maps to toggle start/stop where applicable. `cancel` is no longer triggered by long press. Update `протокол/03` §1.6a, §3.x, `05-errors-conventions` long-press clause, golden fixtures, C++ codec; hub activation config informs puck of `button_ptt_threshold_ms` (puck is timing source of truth; hub trusts `gesture`/`hold_ms`).
- `biometric.state` (Server→Puck/Client, live during active prompt): `{prompt_id, state:"owner"|"foreign"|"silent"|"disabled", score?, threshold?, at_ms}`; throttled on change; drives animations/HUD. Not sent in idle ambient.
- `biometric.result` (Server→Puck/Client, at finalize): `{prompt_id, status:"verified"|"partial"|"none"|"disabled"|"error", owner_ms, foreign_ms, coverage, mean_score, threshold, at_ms}` (puck may ignore numeric fields; Mac HUD uses status).
- Enrollment teleprompter:
  - `enroll.begin` (Puck/Client→Server): `{session_id, source:"puck"|"mac_mic"|"win_mic", device_id/client_id, language:"ru"}`.
  - `enroll.text` (Server→sender): `{session_id, sentences:[{index, text, words:[...]}], min_read_seconds, max_read_seconds}` (Russian strings).
  - Audio streaming: reuse binary frames + `audio.begin`/`audio.end` with optional `enrollment_session_id` (and `activation:"enrollment"`) so hub routes frames to enrollment service; stream uses same 16 kHz mono/stereo format rules; contract tests/goldens.
  - `enroll.progress` (Server→sender): `{session_id, sentence_index, sentence_done, marked_words:[indices], current_word:index|null, matched_count, state:"reading"|"sentence_done"|"waiting"|"finishing"}`, throttled ≤10 Hz/on change.
  - `enroll.finish` (sender→Server): `{session_id, reason:"completed"|"manual"|"timeout"}`.
  - `enroll.done` (Server→sender): `{session_id, ok:true, voiceprint:{...voiceprint.json...}}` or `{ok:false, error}`. For puck this is key delivery; for Mac client template return. Hub stores reference + queues `ref` push-back on success.
- Push-back:
  - `archive.pending` (Server→Puck after hello_ok and/or when new deliverable appears): `{items:[{delivery_id, prompt_id, asset:"archive"|"ref", voiceprint_id?, format:"flac", size_bytes, sha256, local_date:"YYYY-MM-DD", filename:"HHMMSS_<prompt_id>.flac", text_entry:"[YYYY-MM-DD HH:MM:SS] текст"|null}]}`; optionally paginated/first N.
  - `archive.ack` (Puck→Server): `{delivery_id, prompt_id, asset, sha256, status:"stored"|"error", error?}`; hub marks delivered/retries.
  - Download via HTTP GET (Range/resume, Bearer `puck_token`): archive `GET /api/v1/prompts/{id}/audio` (existing, ETag/Range, FLAC); reference `GET /api/v1/biometric/voiceprints/{id}/reference` (new; FLAC/WAV file stored on hub). Text line included in `archive.pending` metadata; puck appends to daily `transcriptions.txt` idempotently via ledger.
- Error codes: add `voiceprint_invalid`, `enroll_failed`, `archive_sync_failed`? (`archive` errors can be WS error/ack error field), `voiceprint_required` for future fail-closed. Existing `voiceprint_rejected` from earlier draft no longer whole-prompt error; reserve/drop or use for status — document registry update.

### 8.2 HTTP API additions
| Method/Path | Purpose |
|---|---|
| `GET /api/v1/biometric/config` | Enrollment sentences, model info, threshold/policy defaults, enabled; used by puck/Mac UI (Russian strings) |
| `GET /api/v1/biometric/voiceprints` | List templates metadata |
| `GET /api/v1/biometric/voiceprints/{id}` | Full voiceprint.json (restore/backup) |
| `PUT /api/v1/biometric/voiceprints/{id}` | Restore client-local template into hub registry |
| `DELETE /api/v1/biometric/voiceprints/{id}` | Delete template (Mac tab; puck key unaffected until re-enroll) |
| `GET /api/v1/biometric/voiceprints/{id}/reference` | Reference recording download (Range/ETag; for push-back ref asset) |
| `POST /api/v1/biometric/enroll` | Fallback upload endpoint (WAV files + metadata) → voiceprint (useful CLI/tests, offline optional later, Windows tab parity). Online teleprompter enrollment uses WS, not this endpoint |
| `POST /api/v1/biometric/verify` | Test voice: WAV → `{status, score, threshold, model, voiceprint_id}` (Mac "Проверить голос" / «Проверить голос на шайбе») |
| `POST /api/v1/biometric/transfer` | Start transfer: `{from_voiceprint_id?, to:{source_kind, device_id/client_id}, require_confirm?}` → `{transfer_id, state}`; hub offers over WS or queues pending; Mac tab button «Перенести голос на шайбу» |
| `GET /api/v1/biometric/transfers` / `GET /api/v1/biometric/transfers/{id}` | List/status pending transfers (offered/accepted/declined/failed) |
| `POST /api/v1/biometric/voiceprints/{id}/adapt` | Optional one-phrase adaptation: multipart WAV (~8–10 s) + target source metadata → computes target-domain embedding, creates linked adapted voiceprint, returns it; hub pushes key to puck via `biometric.key.set` or client saves folder |
| `/api/v1/status` | Add `biometric: {enabled, model_ready, policy, templates, sources, pending_deliveries, pending_transfers}` |

### 8.3 Database migrations
- `prompts`: add `biometric_status TEXT` (`verified|partial|none|disabled|error|NULL`), `biometric_coverage REAL`, `biometric_score REAL`, `biometric_foreign_ms INTEGER` (optional).
- `voiceprints` table: `voiceprint_id PK, speaker, source_kind, device_id, model, model_sha256, dim, embedding BLOB, threshold REAL, enrolled_at_ms, checksum, reference_path, active, origin TEXT DEFAULT 'enrolled', parent_voiceprint_id TEXT NULL, transferred_from_source TEXT NULL, transferred_from_device_id TEXT NULL, transferred_at_ms INTEGER NULL`.
- `transfers` table: `transfer_id PK, from_voiceprint_id, target_source_kind, target_device_id, state pending|offered|accepted|declined|failed|timeout|expired, created_at_ms, updated_at_ms, error`. `puck_deliveries` add asset type `ref` unchanged; reference audio push still separate from vector transfer (vector only goes over WS/HTTP; audio reference syncs via TF queue).
- `puck_deliveries`: `delivery_id PK, prompt_id/voiceprint_id, asset, format, local_date, filename, text_entry, sha256, size_bytes, state pending|delivered|failed, attempts, created_at_ms, delivered_at_ms, last_error`.
- Prompt API DTOs add optional biometric fields (protocol crate update).

### 8.4 CLI
`voice-input-server biometric` subcommands:
- `model fetch|verify` (download/pin ONNX + manifest; offline install)
- `analyze --wav ... --source ... --device-id ... --out voiceprint.json` (offline analysis/fallback; also useful for tests/re-fingerprint)
- `verify --template voiceprint.json --wav test.wav`
- `show --template voiceprint.json`
- `enroll-upload` optional CLI equivalent of HTTP upload.

---

## 9. TF archive push-back design

### 9.1 Queue creation
- When a prompt finalizes and its FLAC archive exists (puck stereo 16k, or Mac/Windows original-quality FLAC), hub enqueues `archive` delivery for every online-or-later puck target with TF card sync enabled. Proposed: all finalized prompts (any source) are queued so the puck card holds all voice recordings; text line generated in Mac archive format (`[YYYY-MM-DD HH:MM:SS] текст` or failed marker). If only puck prompts should be synced, config flag `sync_all_sources=false` — TODO confirm.
- Enrollment completion enqueues `ref` delivery with reference FLAC + `enroll.json` (metadata: voiceprint_id, sentences, device_id, model sha, date).
- Delivery rows persist in DB; created transactionally with archive/voiceprint readiness; idempotent (unique prompt_id+asset).

### 9.2 Delivery flow (puck side)
- On WS connect after `hello_ok` (or when hub pushes `archive.pending`), puck receives pending items; ArchiveSyncManager (State: `Idle → Fetching → Writing → Verifying → Acking → Idle/Error/Retry`) processes one item at a time in a low-priority task on core 1:
  1. Check ledger `/voiceinput/.sync.json`: if delivery already stored and final file exists with matching SHA-256 → skip to ack.
  2. HTTP GET with Range resume from existing `*.part` (chunk 4–16 KB, direct write to FatFS temp `final.part`), incremental SHA-256 (mbedTLS).
  3. On complete: fsync, rename to final path (`/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` or `/voiceinput/biometric/ref/<id>/enroll.flac`); for archive also append/ensure text line in daily `transcriptions.txt` atomically (write temp/append+fsync; ledger flag `text_synced`), then update ledger `stored`.
  4. Send `archive.ack stored` over WS; hub marks `delivered`; on error send `archive.ack error` with reason and keep queue pending/retry with backoff on next connect/wake/card-present.
- Idempotency: unique delivery_id/prompt_id + ledger + SHA verify; duplicate notifications harmless. If final file exists with wrong sha → replace via temp; partial `.part` resumed via Range (ETag from hub).
- Hub retention: do not delete/replace server archive before delivery ack (config `retention_until_puck_delivered=true` / grace) so card can catch up; queue attempts persisted.
- Card absent/full/error: skip downloads, ack error (`card_missing`/`card_full`/`write_error`), keep queue pending; screen notice optional (TODO). Card removal during write: temp file invalid; retry whole/partial next time; no audio/key impact.

### 9.3 Concurrency with dictation and immediate next prompt
- Audio capture/uplink always higher priority: ArchiveSync task runs at low priority; during active prompt (recording/streaming) downloads are paused/throttled (`pause_archive_download_during_prompt=true` default) and resume via Range after prompt ends/finalizes; if a new prompt starts mid-download, manager pauses after current chunk (≤16 KB) and resumes later. No shared state with audio pipeline; no audio buffer used for sync; separate small buffers/PSRAM optional 8–16 KB.
- Prompt finalization concurrently: hub allows 1 active prompt + ≤2 background finalizations; push-back starts only after archive FLAC ready (finalize done); new prompt may start immediately (button/command) while previous finalizes/queues; hub queues sequentially; puck can record new prompt while old archive downloads in background. Tests: immediate double-prompt scenario (stop → new start within 100 ms) with archive queue/delivery and audio integrity.
- Wi-Fi bandwidth: uplink 64 KB/s payload; FLAC download tens of KB/s average (60 s prompt ~2 MB in <1 s at LAN speeds; throttled to e.g. max 1–2 MB/s). If Wi-Fi unstable, pause download; uplink frames priority queue; audio periodic buffer/resume unchanged.
- Sleep/power: on battery deep sleep interrupts HTTP; partial `.part` + Range resume on next connect; queue persists on hub. On USB/home idle download typically completes fast. Screen stays awake while finalizing as existing behavior; download continues in background even if screen off (awake states) or resumes on wake.
- Sync ledger format (example):
```json
{"schema":1,"deliveries":{"<delivery_id>":{"asset":"archive","prompt_id":"...","sha256":"...","path":"archive/2027-01-01/123456_<id>.flac","state":"stored","text_synced":true,"stored_at_ms":...}}}
```
Atomic write tmp+rename; size small (1 delivery ~200 B; thousands ~hundreds KB max; prune/rotate old entries optionally by date folders).

---

## 10. Puck compute budget, task design and GoF roles

### 10.1 Planned task/core allocation (to validate in P0/P1)
| Core | Task | Priority | Notes |
|---|---|---|---|
| Core 1 | Audio capture I2S DMA + frame assembly | high (~12) | 16 kHz stereo frames 20 ms; never blocked by UI/SD |
| Core 1 | ArchiveSync (HTTP download + FatFS + SHA) | low (3–4) | Pause during active prompt; chunk writes; yields; small buffers |
| Core 0 | NetClient Wi-Fi/WS | ~8 | Sends audio frames priority; JSON messages; enrollment stream |
| Core 0 | LVGL UI task (esp_lvgl_adapter) + animations + teleprompter | ~5 | Dirty-area rendering; 30 fps target; micro-animations 60 fps |
| Core 0 | Touch/buttons/IMU/power monitor/CLI | low | Existing plan roles |
- Memory: LVGL draw buffers internal ~23 KB (2×16 lines RGB565); PSRAM budget existing ~5 MB (LVGL assets/fonts ~0.5–1 MB, 60 s unsent audio 3.84 MB, pre-roll 128 KB, stacks) + archive download small buffers; LittleFS partition 64–256 KB for key. No big new allocations.
- UI rendering guidelines: circular safe layout; Cyrillic subset font; sentence words as per-word labels/objects (or styled spans) highlighting via style change on word bounds; animations via LVGL arcs/opacity/small objects with partial invalidation; no full-screen redraws/blur; state transitions short (~200–300 ms); log FPS/frame times in diagnostics and benchmark.
- Stress benchmark (P0/P1, mandatory): audio streaming at 20 ms frames + complex animation + teleprompter highlight updates + background archive download to SD + touch/Wi-Fi events; measure LVGL FPS/frame time, audio drop count, SD write throughput/latency, heap/PSRAM, Wi-Fi retries, power. Acceptance target: no dropped audio frames; ≥30 fps standard animations (≥25 fps floor), 60 fps light micro-animations where feasible. If insufficient: pause download tighter, reduce visual complexity/update rate, or fall back to lighter animations; live WAV recording remains fallback Strategy for archive.

### 10.2 Puck firmware components (C++17, GoF roles; integrate into planned structure)
New `components/puck_biometric/` and `components/puck_archive/` (+ UI hooks in `puck_ui`, net hooks in `puck_net`):
| Class | GoF role | Responsibility |
|---|---|---|
| `IKeyStore` (`LittleFsKeyStore`) | **Strategy/Adapter** | Atomic read/write `/biometric/owner.vp`, validate checksum/schema/model |
| `KeyValidator` | Chain/Pure | Validate imported voiceprint JSON/base64/dim/norm/sha |
| `EnrollmentSession` | **State** | Idle→Connecting→Prompt(i)→Reading→Saving→Success/Error; drives teleprompter UI and audio stream |
| `TeleprompterModel` | Value/Model | Sentences/words, highlight states (unread/current/read), advance logic from `enroll.progress` |
| `TeleprompterUi` | **Observer** | LVGL word objects + highlight rendering for progress events |
| `BiometricProtocolAdapter` | **Adapter** | Encode/decode `biometric.read/key/updated/state/result`, `enroll.*`, `archive.pending/ack`; cJSON RAII |
| `ArchiveSyncManager` | **State** | Delivery lifecycle, pause/resume, retry/backoff, ledger update |
| `ArchiveDownloader` (`EspHttpDownloader`) | **Adapter** | HTTP GET Range, chunked to temp file, incremental SHA-256 |
| `ICardStore` (`FatFsCardStore`) | **Strategy/Adapter** | Mount/lease TF, temp/final files, daily transcriptions append, ledger, unmount |
| `PromptAnimationController` | **State/Observer** | Idle/sleep, PromptActive(Owner/Foreign/Silent), Enrollment, Red-cross overlay animation synced to `biometric.state`; no animation in ambient idle |
| `BiometricService` | **Facade** | Thin coordinator injecting collaborators; no god-object |
- Enrollment teleprompter expected text comes from hub (`enroll.text`), so firmware stores no Russian prompt config beyond display font.
- `hello` capability and key import after `enroll.done` update NVS flags; key read served from RAM cached file.
- TF card optional: mount on demand/insert detection; if absent, enrollment/archive state handles gracefully.

### 10.3 Server modules (Rust, `server/src/biometric/` etc.)
| Module/type | Role | Responsibility |
|---|---|---|
| `model.rs` | Manifest/Repository | Pinned ONNX path, sha, version, dim |
| `fbank.rs` | Adapter/Pure | Kaldi-compatible fbank80+CMVN parity with Python reference |
| `embedder.rs` — `trait SpeakerEmbedder` | **Strategy/Adapter** | `embed(window) -> Result<Embedding>`; `OnnxCampplusEmbedder` single worker actor; `MockEmbedder` |
| `template.rs` | Value | Voiceprint validation, checksum, centroid, base64 |
| `store.rs` — `VoiceprintRepository` | **Repository** | Files + SQLite voiceprints; reference paths |
| `encoder.rs` / `alignment.rs` | Pure/State | Enrollment word alignment (normalize, monotonic fuzzy match, sentence advancement, progress generation) |
| `enrollment.rs` — `EnrollmentService` | **State/Service** | Online enrollment sessions per device: text send, live ASR stream routing, progress events, finish/embedding/key/reference enqueue |
| `gate.rs` — `SegmentGate` | **State** | Window embedding schedules, owner mask, word filtering, hysteresis, `biometric.state` transitions, final summary |
| `command_gate.rs` | **State/Strategy** | Verify command phrase speaker before accepting start/stop/auto_enter; suppress duplicate candidates |
| `policy.rs` — `BiometricPolicy` | **Strategy** | Fail-open/fail-closed, thresholds/margins |
| `pushback.rs` — `PushbackQueue` | **Repository/State** | DB deliveries, pending payload, ack handling, retention |
| `events.rs` | **Observer** | Emits `biometric.state/result`, `archive.pending` to routing/WS |
| `cli.rs` | Command | `biometric model/analyze/verify/show` |
Integration points: `audio/commands.rs` command FSM hooks; `engine/feed.rs` word stream + audio windows → segment gate; `engine/finalize.rs` filtered text/status/DB + queue enqueue; `ws.rs` new messages; `routing.rs` events to puck/target client; `config.rs` `[biometric]`, `[biometric.enrollment]`, `[archive_card]`; `state.rs` runtime status; `models.rs`/`db` migrations.

---

## 11. macOS client implementation

- Rust: `biometric.rs` (local folder atomic writes, enrollment WS session orchestration, template restore/delete, test voice HTTP), `commands.rs` new Tauri commands (`biometric_status`, `biometric_enroll_start`, `biometric_enroll_done`, `biometric_test`, `biometric_delete`, `biometric_reveal_folder`), `state.rs` Voice Lock UI state + biometric indicator state (`biometric.state`: owner/foreign/disabled) pushed via `client://state`, `ws.rs`/`app.rs` handle new WS messages and enrollment audio stream, `config.rs` enabled defaults.
- UI/TS: new Russian "Голосовая блокировка" pane: status card, teleprompter (3 sentences with word highlight spans bound to `enroll.progress`), Record/Done, level meter, test voice, re-enroll, delete, reveal folder; **key transfer section**: list of online devices (e.g., шайба `puck-01`, Windows/другой Mac), button «Перенести голос на шайбу» (starts HTTP transfer, shows pending/offered/confirmed/declined), optional «Проверить голос на шайбе» (short phrase score) and «Адаптировать под микрофон шайбы» (one short phrase); provenance/status labels for transferred/adapted templates; HUD/menu indicator red cross while foreign speech in an active prompt, green when owner verified, neutral idle; existing live preview/text insertion unchanged because server sends owner-filtered preview/text; HUD toast/indicator not blocking typing.
- **Settings UI redesign (separate work package, see [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md)):** replace `<nav class="tabs"><button>` pill nav with macOS System Settings-style sidebar navigation + grouped rounded cards with label-left/control-right rows, SF-style icons, native-feeling controls/window chrome/vibrancy, dark/light, Russian copy, accessible focus; integrate Voice Lock + transfer controls in sidebar IA; tests/screenshot/manual review. Task list and native-SwiftUI vs Tauri comparison are in file 03; recommended pragmatic path is Tauri restyle with a SwiftUI prototype decision gate.
- Tests: Rust unit tests for folder/layout/template validation, enrollment session state, WS event handling, indicator state; UI build (`npm run build`); existing 101 tests stay green; live integration with real server/model (enroll via teleprompter fixture playback, verify, refuse foreign fixture, preview filtered, delete/restore).

Windows client: same contract, folder `%APPDATA%\com.alex.voiceinput\biometric\`, WASAPI enrollment stream, tab UI, HUD; later milestone after Windows client core.

---

## 12. Configuration defaults

Server `$DATA/config.toml`:
```toml
[biometric]
enabled = true
model = "campplus_voxceleb_v1"
policy = "fail_open"              # future: fail_closed
threshold = 0.40
reject_margin = 0.05
window_ms = 1500
hop_ms = 1000
min_speech_ms = 600
consecutive_flip = 2              # windows to flip owner<->foreign for parsing; fast_red option
command_gate_margin_ms = 400      # audio margin around command phrase for speaker check
strict_segment_gate = true        # only emit owner-verified words (default)
send_state_throttle_ms = 200
archive_rejected = true           # keep full prompt audio regardless of foreign speech

[biometric.enrollment]
sentences = [
  "Сегодня я проверяю голосовую блокировку шайбы и читаю этот текст спокойно и отчётливо.",
  "Мой голос должен звучать без спешки, чтобы система точно запомнила его характеристики.",
  "Я говорю обычным голосом, держу шайбу рядом с собой и читаю каждое слово до конца."
]
min_read_seconds = 20
max_read_seconds = 60
sentence_match_ratio = 0.8
highlight_throttle_ms = 100

[button]
ptt_threshold_ms = 600            # puck local: short < threshold = toggle; >= threshold = push-to-talk
button_talk_on_usb = true        # proposed/confirm: toggle+PTT also start prompts on USB (overrides old D18)

[biometric.transfer]
enabled = true
require_confirm = true            # on-screen confirmation on puck / dialog on client
auto_transfer_offer = true        # offer at connect if target has no valid key and hub has owner template
confirm_timeout_ms = 20000
defer_if_busy = true              # defer offer while target is recording/streaming; retry after prompt
offer_ttl_ms = 300000
prefer_base_template = true       # prefer base enrolled template over adapted/transferred when offering
optional_verify = true            # offer short ~5-8s verification on target (score shown)
optional_adapt = true             # offer one-phrase ~8-10s adaptation; not mandatory

[archive_card]
pushback_enabled = true
sync_all_sources = true           # proposed: Mac/Windows prompts too (TODO confirm)
pause_during_prompt = true
download_chunk_bytes = 8192
max_download_bytes_per_sec = 2000000
retention_until_puck_delivered = true
```
Client config: `biometric.enabled=true`, optional threshold override, folder path derived from app data dir; prompt strings from hub config.

---

## 13. Milestones

| # | Scope | Deliverables / DoD |
|---|---|---|
| **B0 — Research & decisions (done)** | Benchmark, landscape, compute/rendering/TF push-back analysis, Q&A decisions, this plan | Docs in `Biometric log/`; confirmed decisions in README |
| **B1 — Contracts** | Protocol messages/fixtures (`biometric.*`, `enroll.*`, `archive.*`, hello capability, `audio.begin` enrollment marker, `button` gesture extension), schemas (`voiceprint.json`, TF layout, sync ledger), error codes, DB migrations, config defaults; update canonical plans `план работы/protocol|server|device_s3|mac-client` + knowledge, **removing old `button_long_press_ms` local-action clauses and PRE_ARMED screen-on clause** (B-D16/B-D17) | Protocol crate + golden fixtures + C++ parity spec; `cargo test`/fmt/clippy green |
| **B2 — Hub biometric core** | Model manifest/download; Rust fbank+CMVN parity tests; `ort` embedder + Mock; template/centroid/checksum; repository; CLI `biometric analyze/verify/show/model`; HTTP voiceprints/config/verify/reference; tests | Unit/integration tests; parity vectors (Python reference); measured Rust RSS/latency recorded |
| **B3 — Hub runtime gating** | SegmentGate integration into prompt audio/ASR words; filtered preview/final text; `biometric.state`/`biometric.result`; commands gate in commands FSM (owner-only start/stop/auto_enter); ambient vs button semantics; **button FSM for toggle/PTT events (`down`/`up` gesture, latch, stop-on-next-press)**; DB statuses; fail-open matrix; tests incl. mixed-speaker fixtures | Existing 93 server tests green + new; mock-flow: owner words only, foreign filtered, animation state events, owner start/stop accepted, foreign start ignored (no prompt/state), foreign stop ignored, button phrases ignored; button tests: short press latches toggle until next press, long hold releases→PTT stop, both start on down, toggle-latched next press stops, no long-press cancel |
| **B4 — Hub enrollment teleprompter** | EnrollmentService online WS session; live ASR alignment/fuzzy matcher/progress; embedding finish; reference storage; voiceprint creation; `enroll.*` messages; HTTP upload fallback; tests (fixture speech vs expected sentences, pacing, misreads, manual finish) | Tests green; e2e mock enrollment returns valid key; reference file stored |
| **B5 — Hub push-back queue** | `puck_deliveries` table/queue; pending notification; HTTP Range/ETag downloads; ack handling; retention rule; immediate-next-prompt and reconnect scenarios; tests | Tests: queue created at finalize/enrollment; ack idempotent; range resume; retention; concurrency with active prompt; MockPuck downloads FLAC and verifies sha |
| **B6 — macOS client Voice Lock** | Russian tab, teleprompter enrollment via WS (`enroll.*`), local folder, test/delete/re-enroll/reveal, HUD red/green indicator from `biometric.state`, owner-filtered preview already server-side; restore template to hub; tests + build | Existing 101 client tests + new green; `npm run build`; live integration with server/model (fixtures) |
| **B7 — Puck firmware** | Preceded by P0/P1 hardware gate + **stress benchmark** (§10.1). `puck_biometric` + `puck_archive` components; internal key store/import; enrollment teleprompter UI (Cyrillic, highlighting); green/red animation + red-cross overlay; WS handlers (`biometric.read/key/updated/state/result`, `enroll.*`, `archive.pending/ack`); TF mount, Range download/write/sha/ledger/transcriptions; **button gesture FSM (press-down start, toggle latch / PTT release stop, threshold config) and power/wake updates (battery no ambient, WoM PRE_ARMED screen-off, PRE_ARMED timeout, wake→button)**; host tests + on-device checklist | Host tests + on-device: key persists reboot/sleep; teleprompter highlight playback; animations ≥30 fps in stress benchmark no audio drops; push-back writes FLAC+transcriptions; card absent/full retry; button toggle/PTT gestures verified (threshold ~600 ms, no lost first words); WoM pick-up wakes pre-armed with screen off until button; battery no ambient capture; no regressions |
| **B8 — Calibration & polish** | Real owner/impostor/noise/distance calibration per device; threshold update; mixed-speech test tuning; **transfer vs same-device template calibration experiment (§13.5 research report)**, optional adaptation evaluation; docs/knowledge/memory; Windows parity contract ready; TODOs reviewed | Calibration table (transferred vs enrolled FRR/FAR, thresholds); defaults finalized; docs updated |
| **B9 — Key transfer (provisioning)** | Hub `transfers` table/service, best-template selection, queue/offer/confirm/timeout; WS `biometric.transfer.request/offer/result`; HTTP `/api/v1/biometric/transfer`, `/transfers`, `/adapt`; linked voiceprint records (`origin`, `parent`); puck transfer confirm UI/import/ack + optional verify/adapt; Mac tab transfer buttons/status + client folder manual transfer; tests | Tests: enroll once on mac_mic → transfer to MockPuck/mock client → confirm/accept → key stored/validated/checksum; decline/timeout/busy/model mismatch/corrupt checksum/overwrite confirm; linked registry record used for target gating; no text re-read required; optional one-phrase adapt creates linked template; no regressions |
| **U1 — Settings UI redesign (macOS System Settings style)** | Expected output of [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md) research tasks R-UI-1..6 and implementation tasks 1–11: sidebar navigation (no buttons-as-tabs), grouped cards/rows, window chrome/vibrancy, Voice Lock + transfer panes, validation/accessibility, tests/screenshots; optional SwiftUI prototype decision gate | UI task list/tokens/IA; redesigned settings window build + screenshot review (light/dark); existing client tests + new UI tests + `npm run build` green; manual macOS review passed; docs updated |

Dependencies: B1→B2→B3→B4→B5; B6 can start against mock endpoints after B1/B4 contracts; B7 after firmware base P0–P4 and stress benchmark; B8 after real devices.

---

## 14. Test plan and acceptance criteria

### Unit/contract tests
- Protocol: serialize/deserialize/golden fixtures for all new messages, unknown-field tolerance, error codes; C++ host decode parity.
- Template: base64/float32/norm/checksum/validation/centroid/invalid; tamper rejection.
- Fbank/embedder: Python-vs-Rust parity vectors; determinism; timeout fail-open; MockEmbedder behavior.
- Alignment: token normalization, Levenshtein matching, monotonic pointer, skips/misreads, sentence ratio thresholds, progress throttling, manual finish/auto finish.
- SegmentGate: owner/foreign/uncertain windows, hysteresis, owner mask, word inclusion by timestamps, boundary behavior, mixed-speaker timeline fixtures, state transitions, final summary statuses (verified/partial/none/disabled/error).
- CommandGate: owner/foreign command spans, duplicate candidate suppression, owner-only stop/auto_enter, ambient idle silence (no state events/no prompt on owner speech without start phrase), button mode command disabled.
- PushBackQueue: enqueue/dedupe/ack/idempotency/retry/retention, retention concurrency.
- Key transfer: offer/confirm/accept/decline/timeout/busy resume, model mismatch/corrupt checksum rejection, overwrite confirmation, linked voiceprint record creation/provenance, auto-offer when target has no key, pending queue on offline target, optional verify/adapt endpoint/templates, cross-source template selection (no silent fallback).
- Policy matrix table tests.

### Server integration (mock flows + real model tests optional)
- Puck ambient: owner «начало промпта» → prompt starts, green state; foreign chatter → red state, no words; owner resumes → green, words appended; owner «конец промпта» stops; foreign «конец промпта» ignored.
- Puck ambient idle: foreign «начало промпта» → no prompt, no screen wake/state event; owner speech without start phrase → no prompt/state.
- Button mode: press-down starts recording; short release latches toggle (continues to next press); long hold (≥threshold) is PTT and stops on release; toggle-latched next press stops; phrases ignored; foreign speech only → red, empty text/status none; owner speech parses.
- Power/wake: battery mode rejects capture/commands (`battery_policy`), prompts only by button; WoM/pre-arm wakes with screen off/no recording; screen/record on button press; timeout returns deep sleep; USB ambient unaffected.
- Mac mic: hotkey prompt mixed-speaker fixture → preview contains only owner words; `biometric.state` events; commands owner-gated.
- Enrollment: mock ASR alignment fixture drives progress events; finish returns valid key; reference stored/queued.
- Push-back: finalize enqueues; MockPuck downloads with Range, verifies sha, acks; ack idempotent; pause during new prompt; reconnect resumes; retention holds until ack.
- Fail-open: no key/invalid key → all speech parsed, no red, no blocking.
- Regression: existing 93 server tests, 26 protocol, 101 mac-client tests green; fmt/clippy.

### Client tests
- Local folder atomic write/read, template validation/restore/delete; enrollment session state machine; teleprompter model updates from progress fixtures; indicator state; WS message handling.
- UI build (`npm run build`).

### Puck host/on-device tests
- Host C++: JSON codecs vs fixtures, KeyValidator/import atomic logic, TeleprompterModel highlighting, EnrollmentSession state, AnimationState transitions, ArchiveSyncManager state, ledger, WAV/FLAC byte writing (FLAC opaque write only), transcriptions append.
- On-device: key persist across reboot/sleep, key read over WS, enroll teleprompter highlight with real hub, green/red animation + red cross visible, TF mount/download Range/sha/ledger/transcriptions, card absent/full/removal during write, immediate new prompt while old download active, button toggle/PTT gestures (no lost first words, threshold, next-press stop), battery no ambient + WoM PRE_ARMED screen off then button wake, **key transfer offer screen confirm/decline/replace/timeout/busy defer and atomic import**, optional one-phrase verify/adapt on puck, stress FPS/no dropped audio, power draw.

### Acceptance criteria
1. Ambient: owner-only start/stop works; foreign command/chat/idle owner speech causes no screen wake/prompt/animation; during prompt foreign speech not parsed + red animation; owner resumes → green + parsing; full audio archived; text only owner segments.
2. Button: press-down starts immediately; short press = toggle until next press; long press = PTT stop on release; no local sleep/mute action on long press; phrases ignored; same segment gating. Battery: no ambient; WoM pre-arm wakes audio/Wi-Fi with screen off, screen+record only on button press.
3. Enrollment: puck teleprompter 3 Russian sentences read once with word highlighting; finish produces key stored internally; TF optional; reference queued to card.
4. Mac tab: teleprompter enroll, folder, test/delete; segment-wise indicator; owner-filtered preview/text; commands owner-gated.
5. Key read at every connect; no key/invalid → fail-open works any voice, no permanent badges.
6. Push-back: finalized prompt archive appears on TF in Mac-like layout as FLAC lossless + daily transcriptions line; SHA verified; idempotent; immediate next prompt no audio glitches; reconnect/sleep resumes; retention until ack.
7. Resources: hub added RSS ≤150 MiB, idle CPU ~0%, recording ≤5% one core, no GPU; puck stress benchmark meets ≥30 fps standard animations/no dropped audio, memory within budget.
8. Calibration: threshold tuned owner/impostor per device; documented FRR/FAR; docs updated; all tests green.
9. Key transfer: enrolling once on MacBook allows transferring the key to puck-01 (and later Windows) with on-screen/tab confirmation; no re-reading of the 3-sentence text; target stores/validates key and hub uses linked per-source transferred template; decline/timeout/busy/model mismatch/overwrite handled; optional short verify/adaptation works; hardware calibration compares transferred vs enrolled accuracy.
10. Settings UI: configuration UI follows macOS System Settings style (sidebar, grouped cards, label-left/control-right, no pill buttons-as-tabs), includes Voice Lock + transfer controls, works in light/dark and passes accessibility/manual review (see `03_settings_ui_analysis.md`).

---

## 15. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Threshold/real-world accuracy (Russian, puck mic, noise) | Calibration B8; hysteresis; per-device templates; configurable thresholds; fail-open |
| Teleprompter alignment errors/pacing | Fuzzy monotonic matching, tolerance, manual finish, highlight UX-only |
| Puck FPS under concurrent load | Dirty-area animations, 30 fps baseline, stress benchmark P0/P1, pause download during prompt, lighter visuals/fallback |
| Push-back edge cases (immediate next prompt, sleep, card remove/full, dup) | Queue DB, ledger, sha/ack, Range resume, separate low-prio task, audio priority, tests |
| Word boundary filtering with mixed speakers | Overlap windows, conservative threshold, withheld uncertain tails, mixed-speaker fixtures |
| Preprocessing parity | Python reference parity tests, pinned sha |
| Protocol backward compatibility | Optional fields/messages, unknown fields ignored, golden fixtures, C++ parity |
| Firmware base not built | Hooks planned now; host tests; on-device checklist |
| `ort` linking/size | Measure B2; fallback sidecar/MLX |

---

## 16. TODOs / out of scope

- Button-mode large stop timeouts/auto-stop values (decide later); `button_ptt_threshold_ms` default ~600 ms to tune on hardware; confirm whether button toggle/PTT works on USB (`button_talk_on_usb`, proposed yes) or only on battery; old long-press local action removed.
- Puck settings screen: enable/disable lock, delete key (requires re-enroll); lock indicator icon/brief first-power notice design.
- WoM threshold/blanking tuning on hardware; PRE_ARMED timeout/no-follow-up tuning; confirm screen stays off during PRE_ARMED (new clarification overriding older "screen on immediately" clause); confirm touch-wake screen behavior on battery (should touch wake screen without recording, or only button?).
- Live ticker ("бегущая строка") on puck during dictation — future UI addition using filtered preview text.
- Threshold calibration UI; fail-closed config semantics.
- Windows client Voice Lock tab/folder/enrollment (later; contract defined).
- Anti-spoofing/replay challenge; multiple profiles; template encryption/device binding.
- Offline TF-card enrollment (no live teleprompter) optional fallback.
- Confirm push-back of Mac/Windows prompts to puck card (`sync_all_sources=true` proposed) and no-owner-speech transcript marker.
- Confirm transfer UX: automatic offer on connect vs manual only; confirm required on target (proposed yes); optional verification/adaptation auto-offer vs manual; default template choice; hardware calibration policy (if cross-mic accuracy poor, require short adaptation or full enrollment for puck).
- Settings UI redesign choice between Tauri restyle and native SwiftUI server-config app prototype (`03_settings_ui_analysis.md` R-UI-3/R-UI-4).


---

# FILE: 03_settings_ui_analysis.md

# 03 — Settings / Configuration UI Analysis & Redesign Plan (macOS System Settings style)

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
4. **Голосовая блокировка (Voice Lock)** (new): статус модели/шаблона, привязка (телепромптер 3 предложения с подсветкой слов), тест голоса, перенос ключа на устройство, порог/чувствительность, удаление эталона.
5. **Архив** — загрузка исходного качества (48 кГц FLAC), размер буфера/последняя загрузка, очистка временных файлов, путь архива (reveal).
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
| R-UI-1 | Inventory every field/action currently in `mac-client/index.html` + planned Voice Lock/transfer fields; group according to §4; detect redundant/missing settings | Field inventory + IA table |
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
5. Add **Voice Lock** pane: status card, teleprompter enrollment with per-word highlight (spans bound to `enroll.progress`), test voice score, template folder reveal, delete/re-enroll, **transfer key to device** list/button/confirm status (from plan `02_plan.md`).
6. Add **Обзор** pane (status + quick actions) and **Диагностика** pane (versions, data folder reveal, logs); move server check/language there or group logically.
7. Feedback/validation: inline errors, dirty/saved indicator, disabled/enabled states, destructive confirmation sheets, loading/empty states, toasts consistent with System Settings style.
8. Accessibility & keyboard: focus order, VoiceOver labels, Escape/enter handling, full keyboard navigation; ensure text contrast/dark mode.
9. Tests: extend UI/main.ts state tests (pane selection, save triggers, Voice Lock teleprompter updates, transfer buttons); snapshot/screenshot comparison (light/dark) against reference System Settings style; keep existing Rust client tests (101) and `npm run build` green; manual visual review on macOS hardware.
10. Docs/knowledge: update `план работы/mac-client/01-app-ui-dock-tray.md`, `знания/mac-клиент.md`, session memory; record final tokens/screenshots.

**Optional native SwiftUI track (if R-UI-3/R-UI-4 approves)**
11. Swift Package prototype: `NavigationSplitView` sidebar + `Form(.grouped)` detail; SettingsAccess/SidebarSettingsKit evaluation; connect to hub local admin API/CLI; compare screenshots; decision gate before committing to a separate `.app` build/signing pipeline.

## 7. Acceptance criteria for the UI redesign

- No buttons-as-tabs anywhere: navigation is a sidebar with grouped sections, icons, selection highlight (or native tabs if ever horizontal); keyboard/VoiceOver accessible.
- Visual/structural match to macOS System Settings conventions (sidebar material, grouped rounded cards, label-left/control-right rows, native-looking switches/menus, semantic badges, restrained primary actions); consistent in light/dark mode.
- All existing settings and actions remain reachable and functional; Save/apply semantics preserved; token never logged.
- Voice Lock pane supports enrollment, teleprompter highlight, test, delete, and key transfer; layout holds at default/min window sizes and with long Russian labels.
- Existing tests plus new UI tests green; `npm run build` succeeds; manual review on macOS passes.

## 8. References

- Apple Human Interface Guidelines — Settings: https://developer.apple.com/design/human-interface-guidelines/settings
- SwiftUI `Settings` scene documentation: https://developer.apple.com/documentation/swiftui/settings
- `SettingsAccess` (SwiftUI Settings scene access, MIT): https://github.com/orchetect/SettingsAccess
- `SidebarSettingsKit` (System Settings–style sidebar prefs windows, MIT): https://github.com/chengzi-io/SidebarSettingsKit
- `window-vibrancy` (Tauri/tauri-apps window materials incl. sidebar, MIT): https://github.com/tauri-apps/window-vibrancy
- Current UI evidence in repo: `mac-client/index.html` lines 26–31 (button nav), `mac-client/src/styles.css`, `mac-client/src/main.ts`, `mac-client/src-tauri/tauri.conf.json` window `settings`.
