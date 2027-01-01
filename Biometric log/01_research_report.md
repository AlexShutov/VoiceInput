# 01 — Research Report: Owner-Voice Biometric Lock ("Voice Lock") for VoiceInput

Date: 2027-01-01. Author: agent research pass. Status: research findings, no production code.
Target system: VoiceInput monorepo (Rust hub server on MacBook Pro M1 Pro 16 GB, Tauri 2 macOS client, Tauri 2 Windows client planned, ESP32-S3 Waveshare ESP32-S3-Touch-LCD-1.85B puck).

---

## 1. Executive summary

1. **Feasibility: high.** Speaker verification (SV) with a small pretrained embedding network is a mature, off-the-shelf capability. A 7.2 M-parameter model (28 MB ONNX) produces a 512-dimensional voiceprint in ~28 ms for a 1.5 s utterance on one M1 Pro CPU core. No GPU and no new runtime stack are required: Rust's `ort` crate can run ONNX Runtime in the existing server process.
2. **Where to compute: on the MacBook hub.** All audio (puck stereo, Mac mic, Windows mic) already flows through `voice-input-server`. Computing embeddings and decisions centrally gives one implementation, one threshold policy, one audit log, and lets the puck stay a thin device that only stores the key and renders the red-cross animation. This also satisfies the user requirement that "analysis is done on the MacBook".
3. **What the puck stores:** a compact voiceprint key (~2–3 KB JSON or binary blob: 512 float32 embedding + model id + checksum + metadata) in internal flash; enrollment WAVs and the transferable key go through the TF/microSD card.
4. **When the hub reads the puck key:** at **puck connection time** — every WebSocket connect/`hello` (boot, wake, Wi-Fi reconnect, USB power-on). The server issues a `biometric.read` request and the puck returns its stored key; the hub caches it for the session. This is the natural "plug in / connect" moment, costs ~2–3 KB on the wire, and guarantees freshness after re-enrollment. Motion/WoM is not identity-related and should not trigger key reads; a USB/charging transition can be an optional refresh trigger.
5. **When verification happens:** as a gate at prompt start (first ~1.5 s of speech), continuously during recording (1.5 s windows every 1 s, reject on 2 consecutive misses) and once more before text delivery. On rejection the ASR output is not parsed/delivered, live preview is cleared, and the puck shows a red cross over its normal recording animation.
6. **Enrollment:** text-independent speaker verification does not require the user to repeat the enrollment phrase during dictation. The displayed prompt exists to standardize a ~6–10 s clean sample and to make casual replay harder (a random prompt can be added later). Three takes averaged into a centroid are recommended; a single 10 s take is acceptable for the MVP.
7. **Per-device templates:** the same owner is enrolled separately on each microphone domain (puck array, MacBook built-in mic, Windows mic). This avoids the largest accuracy risk — microphone/domain mismatch — and matches the user's requirement that every device has its own reference-voice folder.
8. **Main risks:** threshold calibration on real user voice/noise, short utterances, replay spoofing (a recorded owner voice can pass), and the firmware work needed on the puck. None is a blocker. Hardware note: the board has a **TF/microSD slot**, not a USB-A host port; "флешка" should be a TF card unless USB-C OTG host mode is deliberately built.

---

## 2. Requirements distilled from the user's description

| # | Requirement | Consequence for design |
|---|---|---|
| R1 | Each device (Mac, puck, Windows) has a folder with the owner's reference voice | Per-device storage layout; reference WAV + voiceprint JSON; server registry mirrors/validates them |
| R2 | Enrollment on puck: insert flash card, choose an on-screen menu item, read displayed text, recording is saved to the flash card | TF-card staging folder, puck enrollment UI (State machine), WAV writer, prompt text in Russian, on-screen "done / remove card" |
| R3 | Analysis is done on the computer (MacBook); fingerprint/key is sent back to the puck | Hub native model + CLI/HTTP analysis; key written to TF card and imported by puck into internal flash |
| R4 | Puck stores the biometric key/fingerprint | Internal flash key file (~2–3 KB), verified import, atomic write |
| R5 | When dictation starts in the puck, MacBook (or Windows in its role) must read the key stored on the puck; best time to be researched | Server reads key over WS at connect/hello and caches it; refresh rules in §7 |
| R6 | If another person dictates, voice must not be parsed; puck animation runs and a red cross lights up | Server-side rejection decision, no text delivery, `biometric.result` event to puck UI, LVGL red-cross overlay animation |
| R7 | Same mechanism on Mac via a client tab: button, choose/record the reference phrase/text | macOS settings tab ("Voice Lock"), record → upload to server → save local template; HUD red cross / toast on rejection; no preview/text inserted |
| R8 | Research feasibility, implementation options, resource consumption, especially on the puck; write detailed report + plan (in English) | This report and `02_plan.md` |

Implicit acceptance criteria:
- Verification latency must not disturb the dictation UX noticeably (target: total added latency ≤1.5 s at prompt start, hidden behind ASR buffering where possible).
- Resource cost on the MacBook must be negligible compared with the MLX TinyASR server (~200–225 MB RSS, GPU/Metal).
- The puck must remain able to dictate when the key is missing/corrupted (unless the user opts into fail-closed).
- Tokens/voiceprints are not logged; audio stays on the home LAN.

---

## 3. What exists in speaker verification (research landscape)

### 3.1 Task formulation

- **Speaker verification (SV)** answers "is this utterance spoken by the enrolled speaker?" using an **utterance-level embedding** compared with the enrolled template by cosine similarity (optionally with score normalization). It is **text-independent** for modern neural models: the spoken words do not matter, only voice characteristics.
- **Speaker identification (SID)** picks among N profiles; **diarization** segments who spoke when. Neither is needed for MVP; the design allows multiple profiles later.
- **Enrollment** extracts a template from one or more utterances of the owner; averaging L2-normalized embeddings (centroid) improves robustness.
- **Verification scores**: cosine similarity typically in [-1, 1]; thresholds are dataset/domain-specific. VoxCeleb-trained models reach sub-1% EER on clean VoxCeleb1-O trials, but deployed accuracy on a specific microphone/room/noise is different — local calibration is mandatory.
- **Anti-spoofing / liveness** (replayed or synthetic speech detection) is a separate research area (ASVspoof, AASIST, replay detection). Not part of the embedding model; a documented limitation for MVP.

### 3.2 Model families and candidates

| Model / family | Source / license | Embedding / params / size | Notes |
|---|---|---|---|
| **CAM++ (VoxCeleb)** — recommended | WeSpeaker (`wenet-e2e/wespeaker`, Apache-2.0); HF `Wespeaker/wespeaker-voxceleb-campplus` | 512-d, **7,236,516 params**, `voxceleb_CAM++.onnx` **29.3 MB** | Native ONNX export with inputs `feats [B,T,80]` → `embs [B,512]`; Apache-2.0; CPU-friendly; benchmarked locally (§4) |
| CAM++ 192-d (CN/EN) | 3D-Speaker / FunASR (`funasr/campplus`, Apache-2.0) | 192-d, ~28 MB PyTorch `.bin` | Smaller key (768 B), but requires PyTorch→ONNX conversion or FunASR runtime; trained mainly Chinese/English, Russian unverified |
| CAM++ multilingual (MLX port) | `mlx-community/campplus_multilingual_16k_advanced` (converted from ModelScope `speech_campplus_sv_zh_en_16k-common_advanced`) | 512-d, MLX `weights.npz` 28 MB | Could run on Metal via MLX; license field unclear on HF; unnecessary since CPU ONNX is fast enough |
| ECAPA-TDNN | SpeechBrain `speechbrain/spkrec-ecapa-voxceleb`, Apache-2.0 | 192-d, `embedding_model.ckpt` ~83 MB (+ classifier 5.5 MB) | Reported **0.80% EER** on VoxCeleb1-test (cleaned); heavier disk/memory; ONNX export requires care; well-known baseline |
| WeSpeaker ResNet34-LM | `pyannote/wespeaker-voxceleb-resnet34-LM`, wrapper CC-BY-4.0 | 256-d class config, ~26.6 MB `pytorch_model.bin` | Strong accuracy; pyannote/Torch inference or manual ONNX export; CC-BY-4.0 attribution required |
| NVIDIA TitaNet-small / large | NVIDIA NeMo, CC-BY-4.0 (`nvidia/speakerverification_en_titanet_large`) | small ~6 M, large ~23 M; 192/512-d | NeMo toolchain heavy; community ONNX conversions exist but less simple; good accuracy |
| x-vector / TDNN, i-vector/GMM-UBM | Kaldi / classic | 512-d x-vector; older i-vector | Legacy baselines, superseded by ECAPA/CAM++ |
| Picovoice Eagle | commercial SDK (proprietary) | on-device SV SDK | Cross-platform desktop/mobile/IoT; license cost; could avoid ONNX runtime but adds vendor dependency; not needed |
| Silero VAD (already in stack) | MIT | — | Detects speech, not speaker identity; useful to trim silence before embedding |

**Recommendation rationale (CAM++ VoxCeleb ONNX):**
- Apache-2.0 (simplest license), native ONNX (works with Rust `ort` and Python `onnxruntime`), smallest deployable footprint among strong models (7.2 M params, 28 MB), 512-d embedding gives better discrimination than 192-d for a modest key size (2 KB vs 0.75 KB — irrelevant for storage).
- CPU inference is already fast enough (55–60× realtime on one core) that GPU/MLX is unnecessary; this avoids coupling voice lock to the MLX ASR server.
- VoxCeleb includes many speakers/accents/languages; speaker embeddings generalize reasonably to Russian, but this must be validated on the owner's real speech during calibration (milestone B6).

### 3.3 Rust integration options

| Option | Pros | Cons |
|---|---|---|
| **`ort` crate (ONNX Runtime bindings)** + pure-Rust Kaldi fbank (`kaldi-fbank` crate exists) — recommended | In-process, fast, no Python sidecar; consistent across server/CLI; model pinned as a file | ONNX Runtime binary/lib loading details on macOS (build config); must reproduce WeSpeaker CMVN preprocessing exactly |
| Python sidecar / extend `mlx-venv` | Reuse existing Python/MLX environment; quick prototyping; MLX CAM++ port exists | Extra process/RPC; couples voice lock to MLX supervisor lifecycle; slower startup; modeling code in Python alongside Rust server |
| Pure Rust neural inference (Candle / tract) | No C++ runtime dependency | ONNX model conversion/reimplementation of CAM++ ops; more work, risk of mismatch |
| Commercial SDK (Picovoice Eagle) | Ready-made enrollment/verification APIs | Proprietary licensing, unclear ESP32 support, vendor lock-in |

Preprocessing to reproduce (validated in the local benchmark): 16 kHz mono float PCM; 25 ms windows / 10 ms shift; 80 mel bins, low 20 Hz, high 8 kHz; no dither at inference; per-utterance mean normalization (CMVN: subtract feature mean across time) before the network; L2-normalize the output embedding and target template; score = dot product.

---

## 4. Local benchmark (measured on this MacBook)

Environment: MacBook Pro 14" M1 Pro, macOS, Python 3.13 venv, `onnxruntime 1.32.0` CPUExecutionProvider (single intra/inter-op thread), `kaldi-native-fbank`, model `Wespeaker/wespeaker-voxceleb-campplus/voxceleb_CAM++.onnx` downloaded to a temp directory; test audio: two SpeechBrain VoxCeleb examples (`example1.wav` 3.26 s male; `example2.flac` 2.07 s female).

### 4.1 Graph facts

- Input: `feats` float32 `[B, T, 80]`; output: `embs` float32 `[B, 512]`.
- ONNX opset 14; initializers total **7,236,516** parameters; file **29,292,449 bytes**.
- No built-in feature extraction: fbank + CMVN must be computed by the caller.

### 4.2 Latency (1 thread, median of repeated runs)

| Audio duration | Frames (10 ms) | ONNX ms | fbank ms | Total ms | Realtime factor |
|---|---|---|---|---|---|
| 0.8 s | 78 | 15.9 | — | ~17 | ~47× |
| 1.0 s | 98 | 19.8 | — | ~21 | ~48× |
| 1.5 s | 148 | 26–27 | 1.2–1.3 | **~28** | **~54×** |
| 2.0 s | 198 | 34.7 | — | ~36 | ~55× |
| 3.0 s | 298 | 50.0 | — | ~51 | ~59× |
| 5.0 s | 498 | 81.4 | — | ~82 | ~61× |
| 10.0 s | 998 | 160 | — | ~162 | ~62× |

- Cold session creation/load: **~130 ms** (once per process lifetime).
- `onnx` package load inflated the script peak to 199 MB; session-only measurement: **109 MiB RSS after load**, **141 MiB peak** after all inference workloads. These are Python + ORT numbers; the Rust `ort` figure must be measured during B2 (estimate: model 28 MB weights + ORT/runtime buffers ≈ 50–100 MB RSS increment).

### 4.3 Score sanity checks (not an EER measurement)

| Pair | Cosine |
|---|---|
| Example 1 vs Example 2 (different speakers) | 0.15–0.16 (halves: 0.15 / 0.089) |
| Example 1 halves (same speaker) | 0.70 |
| Example 2 halves (same speaker) | 0.64 |
| Example 1 + white noise 20 dB SNR vs clean half | 0.82 |
| Example 1 + white noise 10 dB SNR | 0.63 |
| Example 1 + white noise 5 dB SNR | 0.51 |
| First 0.5 s vs full utterance | 0.63 |

Interpretation:
- Clean separation between speakers is large (0.09–0.16 vs 0.64–0.70), supporting a starting threshold around **0.40** (with an uncertainty band).
- Noise degrades scores progressively; 5 dB SNR still scored 0.51 for the same speaker, but a threshold too high could reject noisy speech. This justifies **multi-window hysteresis** and local calibration rather than a single hard cutoff.
- Short audio (<1 s) is less reliable; require ≥0.6–0.8 s of speech per window.
- CMVN mattered: without mean normalization the different-speaker cosine was 0.40 instead of 0.16; preprocessing parity is critical.
- These are single-pair sanity checks on English VoxCeleb audio, not Russian puck audio; threshold calibration on the owner's real voice/device is a required milestone step.

---

## 5. Resource analysis

### 5.1 Hub server (MacBook Pro M1 Pro, 16 GB)

| Resource | Estimate / measurement |
|---|---|
| Disk (model) | 28 MB ONNX, pinned in `$DATA/models/` with SHA-256 manifest (same pattern as TinyASR) |
| Disk (templates/metadata) | ~3 KB per device template in server registry; raw reference WAVs kept per-device (~0.5–1 MB each); negligible |
| RAM | One resident ORT session: measured Python peak ~141 MB; Rust estimate ~50–100 MB incremental. Existing hub ~15 MB idle + MLX ~200–225 MB; total remains far below 16 GB |
| CPU while idle | 0% (no inference without speech) |
| CPU while recording (gate) | 1.5 s window every 1.0 s: ~28 ms/s ≈ **~2.8% of one core**; final check (≤5 s window) ~80 ms once; command-stream gating only on speech/energy, not continuous silence |
| Latency added | Pre-gate verdict after ~1.5 s speech + ~28 ms compute; ASR runs in parallel on buffered audio so final text latency is mostly unaffected; preview may start ~1.5 s later in strict mode |
| GPU | Not used (CPU ONNX); no contention with MLX/Metal ASR |
| Network | Key read at puck connect: ~3 KB JSON (base64 2.7 KB + metadata) per connect; enrollment upload: 0.3–1.3 MB WAV over LAN or TF card |

### 5.2 Mac / Windows client

- No neural model required in MVP (server verifies audio received from the client's mic). Client only records enrollment audio (CoreAudio/WASAPI 48 kHz → upload), stores reference folder, sends/receives WS events, and shows HUD/red-cross.
- Additional runtime memory: WAV recording buffer (~1–2 MB for 10 s native-quality audio or streamed), template JSON (~5 KB), UI tab. No persistent CPU.

### 5.3 Puck (ESP32-S3R8: 240 MHz dual-core, 512 KB SRAM + 8 MB PSRAM, 16 MB flash, TF slot, 500 mAh battery)

| Aspect | Finding |
|---|---|
| Verification compute | None in MVP; only key storage, checksum verification (mbedTLS SHA-256 ~ms), JSON parsing (~3 KB), TF FAT read/write, WS message handling |
| Key storage | 512 float32 = 2048 B raw; base64 ~2.7 KB; full JSON with metadata ~3.2 KB. LittleFS file `/biometric/owner.vp` (or tiny binary + JSON header); atomic tmp+rename. NVS blob is also viable if ≤~2 KB binary form (float16 = 1024 B or int8 = 512 B), but LittleFS avoids NVS blob-size constraints and is simpler for a 3 KB structured key. |
| Enrollment audio footprint | Stereo 16 kHz PCM16 on TF: 64 KB/s → 10 s = 640 KB; mono 320 KB. Stream directly to the TF file in small chunks (4–16 KB) — no large PSRAM buffer needed. FAT32, ASCII long names (`take1.wav`, `enroll.json`, `voiceprint.json`). |
| TF slot | SDMMC 4-bit: CLK GPIO15, CMD GPIO14, D0 16, D1 17, D2 12, D3 13 → `/sdcard` (from PINMAP Rev1.1/BSP). Already planned by the firmware plan; no pin conflict with audio/I2C/LCD/IMU. GPIO12–17 are RTC-capable, but no wake source uses them. |
| USB-C | Schematic: D_N/D_P wired to ESP32-S3 native USB (GPIO19/20), console is USB-Serial-JTAG; no USB-A port. A literal USB flash drive would require USB OTG host mode (same PHY as Serial/JTAG → console unavailable while host mode runs, or debug via UART pads) and VBUS 5 V sourcing/role negotiation on the Type-C port. High friction; **TF card is the practical "flash card"** . |
| UI animation | LVGL is already the UI stack; red-cross overlay is a simple image/vector + animation timer; no extra compute concerns (same as existing recording animation). |
| Power | Enrollment on USB power recommended (screen + TF write for ~20 s); negligible battery cost; key read on WS connect is ~milliseconds. |
| Optional on-device matching (not MVP) | Possible with ESP-DL/TFLM: MFCC front-end + tiny TDNN/CNN (~100–500 KB int8), ~20–80 ms per window on one core, ~1–3 mA while active; accuracy unvalidated, mic-domain consistent. ESP-SR provides VAD/NS/wake-word but no ready-made speaker-verification model. Defer unless offline locking without hub is required. |

### 5.4 Total added footprint (MVP)

- MacBook: +28 MB disk, +~50–100 MB RSS, ~3% of one CPU core while recording, zero GPU.
- Puck: ~3 KB internal flash, TF card staging (~0.7 MB per take), 0% CPU for matching.
- Clients: a few KB template + reference WAV; no model.
- Feasible with wide margin on all devices.

---

## 6. Enrollment media and workflow research (puck + TF card)

### 6.1 Why TF/microSD rather than USB-A flash drive

- The Waveshare board exposes a TF card slot wired to the ESP32-S3 SDMMC peripheral in 4-bit mode; the BSP reference examples include `02_sd_card` and a settings service that mounts `/sdcard`.
- The user-facing flow "insert flash card into puck" maps naturally to a microSD/TF card. It can be removed and inserted into the MacBook via a cheap USB-C/TF reader; the MacBook already has no card slot.
- USB-C port role: it is the native USB port (GPIO19/20) used for USB-Serial/JTAG console/provisioning; host mode for a USB stick is theoretically supported by ESP32-S3 USB OTG, but the board is wired as a device/sink, USB_SERIAL_JTAG and USB OTG share the PHY, and VBUS sourcing would need verification. Treat USB-stick support as out-of-scope unless the user insists.

### 6.2 Offline TF enrollment workflow (user's described scenario)

1. Puck (USB-powered or awake) — user inserts the TF card; puck mounts `/sdcard`.
2. User opens the puck's enrollment menu item (touch long-press / settings sector; exact gesture defined in the firmware plan). Screen shows a Russian prompt text and a recording countdown/level. A `BiometricEnrollmentSession` State object handles: Idle → Prompt → Recording → Saving → Done → Import (when `voiceprint.json` found) → Idle.
3. Puck records stereo 16 kHz PCM16 (MIC1/MIC2, as in normal capture) for each take (~8–10 s), writes `takeN.wav` + `enroll.json` into `/voiceinput/biometric/` on the TF card. `enroll.json` includes schema, device_id, hardware, source=`puck`, prompt text, timestamps, take list. Writes are flushed and flushed/closed before showing "remove card".
4. Card moved to the MacBook. The Mac analyzes with the hub's model (either the running server via `POST /api/v1/biometric/enroll`, or an offline CLI `voice-input-server biometric analyze …` that uses the same crate/model without the server running). Preprocessing must use the **same beamforming** as live puck audio (stereo→mono BF on the server) to keep enrollment/verification domains aligned.
5. The analysis produces `voiceprint.json` (normalized centroid embedding, model id, dim, threshold, metadata, checksum) written back to the TF card's `/voiceinput/biometric/` folder.
6. Card back into the puck. Puck detects `voiceprint.json`, validates schema/model/dim/checksum, atomically copies it to internal `/biometric/owner.vp`, updates a cached hash/status flag, shows "Голос привязан" (voice bound). Optionally the TF copy is kept as backup/reference.
7. Key availability: puck announces `biometric.enrolled=true` in `hello`; hub reads key via `biometric.read` on connect; verification becomes active.

Alternative online convenience: when the puck is connected over Wi-Fi, an enrollment session can upload the WAVs/`enroll.json` to the hub over WS or HTTP; the hub computes the template and pushes it back to the puck inside `biometric.key.set` (same validation/import path). The TF-card flow stays the canonical offline fallback.

### 6.3 Mac client enrollment tab

- Settings window gets a "Voice Lock" tab: status (model ready, template present, threshold), prompt text (Russian), big "Record" button with countdown/level meter, playback, "Compute voiceprint & enable", "Test voice" (score readout), "Delete template", advanced threshold slider, "Reveal folder".
- Recording is done by the client at native quality (48 kHz mono) through the existing capture stack; the client uploads the WAVs + metadata to the hub `POST /api/v1/biometric/enroll` (source=`mac_mic`, client_id). The hub resamples to 16 kHz, computes the template, stores it in the canonical registry, returns `voiceprint.json`; the client writes `reference.wav` (original recording) + `voiceprint.json` into `~/Library/Application Support/com.alex.voiceinput.mac/biometric/`.
- The same server-side verification is applied to audio arriving from `mac_mic`; on rejection the client clears preview, shows a red-cross HUD/toast, and no text is inserted. (Optionally in a later phase the client can verify locally with the shared crate; not needed because the hub runs on the same MacBook.)

### 6.4 Per-device templates

- A template is tied to its microphone domain: `puck-01` template computed from puck audio; `mac_mic` template from the MacBook mic; `win_mic` later. This avoids enrolling on a Mac mic and verifying on puck mic (domain mismatch can drop scores significantly).
- Speaker identity label `owner` groups templates across devices; the hub selects the template matching the current source of the prompt. Multiple owners/profiles can be added later by extending the key with a profile id.

---

## 7. When should the hub read the key from the puck? (timing research)

Options considered:

| Moment | Pros | Cons | Verdict |
|---|---|---|---|
| **WS connect / `hello`** (boot, wake, reconnect, network change) | Natural "connected" event; exactly when the hub learns the puck exists; key is small (~3 KB); always fresh after re-enrollment; re-read on every reconnect; no extra state machine on the puck | Costs one round trip at connect (~5–20 ms LAN); must handle absent/invalid key | **Recommended primary trigger** |
| Boot/wake before WS | Same as connect because WS connect follows boot/wake; WoM pre-arm does not connect/power identity | No independent benefit | Covered by connect |
| USB/charging transition | User's mental model "plugged the puck in → hub reads key"; cheap refresh; catches a card re-import while connected | USB plug-in is detected via BQ27220 current sign (sticky hysteresis), not a GPIO; in deep sleep plugging USB does not wake the puck; key usually unchanged | Optional refresh trigger (re-read on `power_source` change / charging event) |
| Recording start (lazy fallback) | Only read when needed; catches key rotation without reconnect | Adds WS RTT before first verdict only if key not cached; sessions already fetch at connect | Fallback only if no key cached |
| WoM / motion (accelerometer) | Earliest wake signal | Motion has nothing to do with identity; WoM only wakes screen/pre-roll and does not necessarily initiate WS connect; pointless traffic | Not used |
| Periodically / polling | — | Wasteful; key changes only via explicit re-enrollment | Not used |

**Recommendation:** read at **every puck WS connect (`hello` exchange)**; cache keyed by `puck device_id` + `boot_id`/`voiceprint_id`/checksum for the session; refresh if the puck reports a new voiceprint id/hash (`biometric.updated` or changed `hello` field) or on a power-source transition; keep a lazy re-read before prompt start if the cache is empty. The same rule for Mac/Windows clients: their template metadata is provided at `hello` and the vector is loaded from the hub registry (uploaded via HTTP at enrollment). This matches the user's preference ("лучше при подключении шайбы").

---

## 8. When and how to verify during dictation

### 8.1 Three-stage gate

1. **Start gate** (strict mode): once the prompt starts (start phrase, puck button, client hotkey), collect the first ~1.2–1.5 s of speech (trim silence with VAD/energy). Compute embedding (~28 ms) and compare. ASR may already run on the buffered audio, but preview/finalization is withheld until a verdict (or played optimistically and cleared on reject — simpler is to withhold). If rejected → abort prompt, no parse, send rejection UI event.
2. **Continuous gate**: while recording, emit a 1.5 s speech window every ~1.0 s. Maintain hysteresis: reject when 2 consecutive windows fall below `threshold - margin` (e.g., 0.35 if threshold is 0.40); a single uncertain window does not reject. This catches an owner starting and another person continuing. Cost ~3% of one core.
3. **Final gate**: before delivering final text, verify an embedding computed from up to the last ~5 s (or whole prompt capped at 5 s) of speech. Reject if below threshold, even if earlier windows passed — protects against someone else taking over near the end.

- **Commands stream / USB always-listening**: do not run verification on silence. When the start command is detected, gate the prompt with the window covering the command phrase + following speech (~1.5 s); if another speaker said "начало промпта", the prompt starts briefly and is rejected, puck shows red cross, no text. Alternatively a pre-command gate can be added later if false starts matter.
- **Short utterances**: require ≥0.6–0.8 s speech; if the whole prompt is shorter, run a single check at the final gate (score only) and apply the configured policy (recommended: reject if clearly below threshold, allow if uncertain band).
- **Max prompt length**: 5 min; sliding windows cost is linear and negligible; window audio is kept in a small ring (≤2 s) — no extra PSRAM/large buffer.
- **Decision outputs**: `verified`, `rejected`, `uncertain`, `disabled` (no template/policy off). Only `rejected` blocks parsing/delivery; `uncertain` never aborts mid-prompt (falls to final gate).
- **Rejection behavior** (proposed, pending user choice): immediately finalize as rejected; do not run/keep ASR text; clear client preview (existing failed/cancelled clearing path); archive audio (optional) with `biometric_status=rejected`; daily transcriptions line `[не распознано: voiceprint_rejected]` (same pattern as failed prompts); send `biometric.result rejected` to puck and target client; puck overlays red cross animation on its normal recording/preview animation for ~2 s; Mac/Windows client HUD red cross/toast.

### 8.2 Thresholds and calibration

- Start from cosine threshold **0.40**, reject margin 0.05, min speech 600 ms, window 1500 ms, hop 1000 ms. These are placeholders until calibrated.
- Calibration procedure (B6): on each device record owner genuine takes (3–5 utterances in normal use + noisy/distant) and impostor takes (2–3 other speakers). Compute score distributions; pick threshold maximizing margin (target FRR < ~1–3%, FAR as low as possible for household). Store threshold in template/server config.
- Score normalization (AS-norm with cohort) is a later accuracy upgrade if cross-condition scores overlap; not needed for MVP.
- Model/domain mismatch: per-device templates; enrollment and verification use identical mic + BF pipeline; for puck TF enrollment, analyze the stereo recording with the server BF exactly as live.

### 8.3 Latency budget

| Stage | Added latency |
|---|---|
| Key read at connect | ~5–20 ms RTT, one-time |
| Start gate | verdict after ~1.2–1.5 s speech + ~28 ms compute; hides under ASR buffering if preview is withheld; final text unaffected in most cases |
| Continuous windows | ~28 ms per second on one background worker; no blocking of audio/ASR tasks (spawn_blocking / dedicated actor) |
| Final gate | ~50–80 ms for ≤5 s window before text delivery |

### 8.4 Spoofing and limitations

- Replay attack (playing a recording of the owner) and synthetic voice cloning can pass; the displayed enrollment prompt reduces trivial replays only during enrollment. Later options: random phrase challenge displayed at prompt start and checked by TinyASR word match; anti-spoofing model (AASIST-style) as a second head; not MVP.
- Twins/close voices, illness, whisper, distant speech can cause false rejects; fail-open default and threshold control mitigate lockout; user can re-enroll or temporarily disable lock.
- Encryption at rest: templates are not encrypted in MVP; they are numeric embeddings (~2 KB), not reversible to speech in practice, but still biometric data. Optional HMAC/device binding or encryption can be added.

---

## 9. Privacy, security, compliance

- All audio/templates stay on the home LAN; no cloud calls; model runs locally.
- Never log embeddings, reference audio paths with voice data, or tokens; log only ids/scores/decisions (config flag `log_scores`, default info-level score optional).
- Store only derived templates long-term where possible; reference WAVs live in per-device folders and are user-deletable via UI. Enrollment WAVs on TF are staging artifacts; user can remove them.
- Template integrity: SHA-256 checksum over model id + dim + vector bytes + metadata; hub validates received key (finite floats, dim=512, L2 norm ≈1, checksum, model id match). Reject invalid key gracefully (fail-open + UI "key invalid").
- Device binding: voiceprint id can include device_id in metadata; optional future binding prevents copying a key between pucks (not required by user; copying between devices might be desirable for recovery).
- Biometric regulation (GDPR special category / BIPA if ever shared): local-only processing, explicit enrollment action, delete option; no compliance burden for home MVP but document it.

---

## 10. Risks and unknowns

| Risk | Severity | Mitigation / validation |
|---|---|---|
| Threshold mismatch/real-world accuracy (Russian speech, puck MEMS noise, distance) | Medium–high | Calibrate on owner/impostor recordings per device (B6); multi-window hysteresis; per-device templates; allow threshold tuning |
| Preprocessing parity (fbank/CMVN/ONNX) in Rust vs Python | Medium | Golden test vectors: Python reference embedding vs Rust within tolerance; pin model revision/SHA-256 |
| Mic/domain mismatch (enroll on one device, verify on another) | Medium | Per-device templates; same BF pipeline for puck enrollment; optional cross-device templates later |
| Replay/cloned voice spoofing | Medium (security expectation) | Document MVP limitation; optional random challenge/TinyASR word match later |
| Short prompts / silence-trimmed windows | Medium | Min speech threshold; final-gate only for short prompts; config policy |
| False rejection locks user out | Medium | Fail-open default; HUD/unlock message; easy disable/re-enroll; "unlocked" indicator |
| TF card UX (FAT mount, removal during write, card lost) | Low–medium | Safe unmount prompt, atomic tmp+rename, fsync, retry; TF is staging only, key in internal flash; card not required after import |
| USB-C stick expectation vs TF slot hardware | Low–medium | Confirm with user; TF recommended; USB OTG host is a separate hardware/software project |
| Puck firmware not yet implemented | Medium (schedule) | Biometric is an add-on to planned firmware P0–P4; design now so storage/UI/WS hooks are included from the start |
| ONNX Runtime `ort` integration/build size on macOS | Low | Measure in B2; fallback to Python sidecar or MLX port if `ort` linking is problematic |
| Privacy of stored biometric template | Low | Document; checksum; optional encryption later |
| License/attribution | Low | CAM++ Apache-2.0 (WeSpeaker); record model revision/SHA in manifest and NOTICE |

---

## 11. Sources

- WeSpeaker CAM++ ONNX model: https://huggingface.co/Wespeaker/wespeaker-voxceleb-campplus (`voxceleb_CAM++.onnx` 29,292,449 B, Apache-2.0); WeSpeaker repo/toolkit: https://github.com/wenet-e2e/wespeaker (Apache-2.0)
- CAM++ paper: "CAM++: A Fast and Efficient Network for Speaker Verification Using Context-Aware Masking", arXiv:2303.00332
- SpeechBrain ECAPA-TDNN: https://huggingface.co/speechbrain/spkrec-ecapa-voxceleb (Apache-2.0; VoxCeleb1-test cleaned EER 0.80% reported on model card)
- FunASR / 3D-Speaker CAM++ 192-d: https://huggingface.co/funasr/campplus (Apache-2.0, zh/en)
- MLX CAM++ multilingual port: https://huggingface.co/mlx-community/campplus_multilingual_16k_advanced
- pyannote WeSpeaker ResNet34-LM: https://huggingface.co/pyannote/wespeaker-voxceleb-resnet34-LM (CC-BY-4.0 wrapper)
- NVIDIA TitaNet: https://huggingface.co/nvidia/speakerverification_en_titanet_large (CC-BY-4.0)
- Rust crates: `ort` (ONNX Runtime bindings, 2.0.0-rc series on crates.io), `kaldi-fbank` (pure-Rust Kaldi-compatible online FBank)
- Local benchmark: temp venv `onnxruntime 1.32.0`, `kaldi-native-fbank`, `soundfile`, `onnx`; audio: SpeechBrain `example1.wav` / `example2.flac`; measured 2026-01-01 on this MacBook Pro M1 Pro (numbers in §4; scripts were temporary, not committed)
- Puck hardware/docs in repo: `device_s3/firmware/docs/PINMAP.md`, `device_s3/datasheets/ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf` (USB D_N/D_P → GPIO19/20, TF SDMMC 4-bit GPIO15/14/16/17/12/13), `знания/шайба.md`, `план работы/device_s3/PLAN.md`
- Architecture/protocol context: `знания/обзор_проекта.md`, `знания/протокол.md`, `знания/сервер.md`, `знания/mac-клиент.md`, `план работы/protocol/03-ws-messages.md`, `план работы/mac-client/01-app-ui-dock-tray.md`
