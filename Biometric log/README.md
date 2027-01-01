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
