# VoiceInput Biometric Lock ("Voice Lock") — Research & Plan

Status: research + implementation plan (2027-01-01), no production code yet.
Scope: owner-voice gating ("biometric lock") for dictation on the ESP32-S3 puck, the macOS client and (later) the Windows client.
Language: all documents in this folder are English, as requested.

## Documents

| File | Content |
|---|---|
| `README.md` | This index, executive summary, recommendations, open questions |
| [`01_research_report.md`](01_research_report.md) | Feasibility research: speaker-verification landscape, models, local benchmarks on this MacBook, resource budgets, ESP32-S3 hardware/storage analysis, key-read timing, verification timing, privacy/security |
| [`02_plan.md`](02_plan.md) | Detailed implementation plan: architecture, per-device folders and file formats, enrollment flows, protocol/API additions, server/client/puck components (GoF roles), milestones, tests, acceptance criteria, risks |

## Executive summary

Voice Lock is **feasible with low resource cost**. The recommended design is a **text-independent speaker-verification template** (a normalized embedding vector, 512 float32 ≈ 2 KB) computed on the MacBook hub/server, stored per device, and used to gate dictation:

- **Puck**: stores the voiceprint key in internal flash (plus a TF-card staging folder for enrollment); it does **not** run the neural network in the MVP. On every WS `hello`/connect the server reads the key from the puck (recommended moment), caches it for the session, and verifies incoming audio. On mismatch the puck keeps its animation and overlays a **red cross**; the prompt is not transcribed/delivered.
- **macOS client**: a new "Voice Lock" settings tab records the enrollment phrase, asks the server to compute the voiceprint, stores the reference audio + template in a per-client folder, and shows a red-cross HUD/notification when a prompt is rejected (preview is cleared, final text is not inserted).
- **Windows client** (later): same folder/UI pattern sharing the same server-side verification.
- **Enrollment media**: the board has a **TF/microSD slot** on SDMMC 4-bit (`/sdcard`, GPIO 15/14/16/17/12/13). The USB-C port is the ESP32-S3 native USB-Serial/JTAG (GPIO19/20), so a literal USB-A flash drive would require OTG host mode sharing the USB PHY with the console plus VBUS sourcing. Recommendation: use a TF/microSD card as the "flash drive"; USB flash via OTG is a possible but riskier alternative.
- **Model**: WeSpeaker **CAM++** (VoxCeleb, 512-dim embedding, 7.24 M parameters, 28 MB ONNX, Apache-2.0), input 80-dim Kaldi fbank + utterance mean normalization (CMVN), cosine scoring. It is already converted to ONNX (`feats [B,T,80] → embs [B,512]`) and was benchmarked locally.

### Measured on this MacBook (M1 Pro, 2026-01-01)

| Metric | Result |
|---|---|
| Model file | 29,292,449 bytes (~28 MiB), opset 14, 7,236,516 parameters, embedding 512-d |
| CPU inference, 1 ONNX Runtime thread | 1.0 s audio: 19.8 ms ONNX; 1.5 s: 26–27 ms ONNX (+1.3 ms fbank = **~28 ms total**); 3 s: ~50 ms; 5 s: ~81 ms; 10 s: ~160 ms |
| Throughput | ~55–60× realtime on one CPU core (1.5 s window in ~28 ms) |
| Model load | ~130 ms cold (once at server start) |
| Process memory (Python + ORT reference) | ~109 MiB RSS after load, ~141 MiB peak in the benchmark script; Rust `ort` integration expected similar or lower (measure during implementation) |
| Sanity cosines (different speakers, male vs female) | 0.09–0.16 |
| Sanity cosines (same speaker, disjoint halves) | 0.64–0.70 |
| Same speaker + additive noise | 20 dB SNR: 0.82; 10 dB: 0.63; 5 dB: 0.51 |
| 0.5 s vs full utterance | 0.63 |

Per-recording verification cost with a 1.5 s window every 1.0 s ≈ **~3% of one CPU core** while recording; model stays resident (~28 MB weights). This is negligible next to TinyASR/MLX on the 16 GB M1 Pro. The puck adds ~3 KB of stored key data and zero verification CPU.

### Recommended decisions (proposed, pending user confirmation)

| ID | Decision |
|---|---|
| B-D1 | Verification runs centrally in the MacBook hub server (`voice-input-server`); devices store templates/reference audio and render UI. Puck does not run a model in the MVP. |
| B-D2 | Model: CAM++ WeSpeaker VoxCeleb 512-d ONNX, Apache-2.0, pinned by SHA-256; Rust `ort` (ONNX Runtime) CPU, single worker; 16 kHz mono beamformed audio; fbank80 + CMVN; cosine score. |
| B-D3 | Per-device templates for the same owner: puck template computed from puck recordings (stored as key on puck + server registry), Mac template computed from Mac client recordings (stored in Mac folder + server registry), Windows later. This avoids cross-microphone domain mismatch. |
| B-D4 | Read the puck key from the puck when it connects: on every puck WS connect (`hello` → server requests key), cache for the session; refresh on reconnect, power/USB transition, or explicit re-enrollment. Do not read on WoM/motion (not identity-related). |
| B-D5 | Three-stage gating: (1) start gate on the first ~1.5 s speech before preview/parsing is committed; (2) sliding windows every 1 s during recording, reject on 2 consecutive low scores; (3) final check before text delivery. On reject: no transcription/delivery, preview cleared, `biometric.result rejected` sent to puck/client, puck shows red cross animation. |
| B-D6 | Fail-open by default when no voiceprint/model is available (dictation still works, lock icon shows "unlocked"); configurable fail-closed. |
| B-D7 | Enrollment via TF card (offline: puck records → Mac analyzes → key back to TF → puck imports) and optionally an online shortcut over WS/HTTP when the puck is connected. Mac client tab does the same via server HTTP API. |
| B-D8 | Enrollment prompt: displayed Russian text, 3 takes × ~6–10 s (centroid of L2-normalized embeddings); MVP may start with one 10 s take. Text-independent model: any phrase can be dictated later. |
| B-D9 | Storage: internal flash LittleFS data partition `/biometric/owner.vp` (key ~3 KB, atomic write) on puck; TF card folder `/voiceinput/biometric/` for WAV + `enroll.json` + `voiceprint.json` transfer; Mac folder `~/Library/Application Support/com.alex.voiceinput.mac/biometric/`; server registry in `$DATA/biometric/` + SQLite metadata. |
| B-D10 | Privacy/liveness: only embeddings/derived templates stored long-term where possible; raw enrollment WAVs kept in per-device reference folders; replay/voice-cloning spoofing is a documented MVP limitation (later: randomized challenge via TinyASR, anti-spoofing model). |

## Open questions for the user (to confirm before implementation)

1. **"Флешка"**: accept a **TF/microSD card** in the board's TF slot (recommended; already wired), or must it be a literal USB-A flash drive through the USB-C port (OTG host; conflicts with serial console, needs VBUS sourcing)?
2. On rejection: **stop the prompt immediately** (recommended) or keep recording but discard the text? Keep the rejected audio in the archive (recommended) or drop it?
3. Puck with no key / unreadable key: **fail-open** (dictate normally, show "unlocked") or fail-closed (require enrollment)?
4. Enrollment UX: 3 short takes (recommended, better robustness) or a single 10 s take for the MVP?
5. Should online enrollment over Wi-Fi be included as a convenience (in addition to the TF-card flow)? Recommended: yes.
6. Should the lock be active automatically once a voiceprint exists, or opt-in per device via a toggle? Recommended: toggle, default on after enrollment.
7. Voice prompts/messages on puck and Mac UI are Russian (product UI), while docs/code in English — confirm.
