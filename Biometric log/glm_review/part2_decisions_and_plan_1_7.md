# PART 2/3 — CONFIRMED DECISIONS + IMPLEMENTATION PLAN §1–§7 (VoiceInput Voice Lock)

_Part 2 of 3. Continues in Part 3 (§8–§16 + settings UI analysis)._

---

## README (index, confirmed decisions, TODOs, assumptions)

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

# Implementation Plan (sections 1–7)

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
