ROUND 2 REVIEW INPUT — Voice Lock consolidated plan (2027-01-01, after audit; canonical files under `Biometric log/`).

Part 4/4: 01_research_report.md (historical research; revision note at top governs obsolete claims).


===== FILE: Biometric log/01_research_report.md =====

# 01 — Research Report: Owner-Voice Biometric Lock ("Voice Lock") for VoiceInput

> **Revision note 2027-01-01 (superseded by consolidated plan):** this research report is the original research/benchmark pass; later decisions supersede parts of it: per-device keys only (no Mac→puck key transfer; §13 transfer analysis obsolete), internal NVS blob `biometric.key` (not LittleFS), key pushed right after `hello_ok` with `biometric.read` fallback 1 s later (not hub-requested every-connect read), lock enforcing immediately after enrollment (advisory optional diagnostic only), dual archive storage (Mac archive default/full; optional puck TF archive only on LCD-1.85B with ready card enabled in puck settings; AMOLED-1.75C has no TF slot), two puck variants/flavors (see `04_puck_variants_and_archive_strategy.md`), per-device delete (no global unenroll), USB button gestures confirmed (`button_talk_on_usb=true`) with physical-button priority, teleprompter decomposition T1–T10, development order server→Mac→puck, milestones B0–B7+U1 (old B8/B9 references mean current B7 calibration). Obsolete inline sections: exec-summary item 8, requirements R3–R5/R9 wording, §5.3 LittleFS, §6.1 reference path, §6.3/§6.4 flow details, §7 key-read recommendation, §8.1 USB "pending confirmation", §8.2 proposed hysteresis details, §9 unconditional TF archive, §13 transfer. See consolidated `02_plan.md` and `README.md` for authoritative decisions.

Date: 2027-01-01 (revised after design Q&A). Status: research findings, no production code.
Target system: VoiceInput monorepo (Rust hub server on MacBook Pro M1 Pro 16 GB, Tauri 2 macOS client, Tauri 2 Windows client planned, ESP32-S3 Waveshare ESP32-S3-Touch-LCD-1.85B puck).

---

## 1. Executive summary

1. **Feasibility: high.** Speaker verification (SV) with a small pretrained embedding network is mature. A 7.2 M-parameter model (28 MB ONNX) produces a 512-d voiceprint in ~28 ms for a 1.5 s utterance on one M1 Pro CPU core; no GPU or new runtime stack is needed (`ort` ONNX Runtime bindings in the Rust server).
2. **Compute location: MacBook hub.** All audio already flows through `voice-input-server`; verification runs there. The puck stores only the key (~3 KB NVS blob `biometric.key`), streams stereo 16 kHz audio, runs the enrollment teleprompter UI and green/red animations, and (LCD-1.85B only, in `puck_card` mode) downloads archives to its TF card via server push-back; default archive storage is `mac_local` on Mac and AMOLED-1.75C has no TF slot.
3. **Verification semantics (revised): segment-wise gating, not whole-prompt reject.** Biometric windows classify speech intervals as owner vs not owner. Only owner-verified text is parsed/previewed/typed; foreign speech is ignored and shows a red animation; owner speech resumes parsing and turns animation green. The prompt continues to its stop condition regardless.
4. **Ambient vs button modes:** on USB ambient (always-listening commands), the voiceprint is the lock for the **start/stop command phrases**: only owner's «начало промпта» starts (and wakes screen/green animation), only owner's «конец промпта» ends; idle stranger talk or owner speech without start phrase triggers nothing. Button mode starts immediately on press-down, supports two gestures: short press = toggle (continues until next press), long hold = push-to-talk (stops on release); ignores voice command phrases and uses the same segment-wise gating during recording. On battery there is no ambient listening: WoM pick-up wake pre-warms audio/Wi-Fi without lighting the screen or recording; screen and recording start only on button press.
5. **Enrollment:** online over Wi-Fi, one connected Russian text of 3 sentences read once, with a **teleprompter** on the puck/Mac UI: hub live TinyASR words are aligned to expected words (normalization + fuzzy alignment/Levenshtein), read words are highlighted darker, current word highlighted, next sentence appears when the sentence is confidently read (shared progress contract T1–T10). Server computes the embedding from the full recording and returns the envelope key (`enroll.done`); TF card is optional for enrollment and, only in `puck_card` mode, later receives the reference recording and prompt archives by push-back.
6. **Archive (dual storage):** default `mac_local` stores the full archive on Mac (all sources); optional `puck_card` (LCD-1.85B with ready TF card enabled in puck settings) uses server push-back after finalization in **FLAC lossless** (bit-exact PCM, same quality as WAV), mirrored Mac layout by date + `transcriptions.txt`, verified by SHA-256, idempotent queue, resume on reconnect/sleep; immediate next dictation does not conflict (audio uplink prioritized, download background/paused/resumed). Key stays in internal NVS flash, so removing/corrupting TF card does not disable the lock; missing/corrupt key alone is fail-open (works on any voice).
7. **Main risks:** threshold calibration on real Russian speech/puck mic/noise, teleprompter alignment robustness, puck UI frame rate under concurrent load (30 fps baseline, 60 fps light animations), push-back sync edge cases, replay spoofing (documented MVP limitation), and firmware base not yet built.
8. **Voiceprint transfer (OBSOLETE — removed by decision D-3):** per-device templates only; Mac voiceprint is enrolled on `mac_mic`, puck on `puck`; no Mac→puck key transfer. (The puck's own key is self-contained and portable to another hub.) Full historical analysis in §13. Settings/config UI analysis (System Settings redesign) lives in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md).

---

## 2. Requirements distilled from the user's description and Q&A

| # | Requirement | Consequence |
|---|---|---|
| R1 | Each device has a reference-voice folder | Per-device storage layout (puck internal key + TF reference; Mac/Windows folder with reference WAV + `voiceprint.json`) |
| R2 | Enrollment on puck: read displayed Russian text; live teleprompter with word highlighting; 3 sentences read once | Online WS enrollment session, live ASR alignment on hub, progress events to puck UI, LVGL teleprompter screens |
| R3 | Analysis on MacBook; voiceprint key sent back to puck | Hub CAM++ embedder; key returned in `enroll.done` envelope (`voiceprint.json`) and pushed by puck as `biometric.key` after `hello_ok` |
| R4 | Puck stores the biometric key | Internal NVS atomic blob `biometric.key` ~3.3 KB; TF not used for key |
| R5 | Hub receives key from puck on connect | Puck pushes `biometric.key` right after `hello_ok`; hub fallback `biometric.read` after 1 s; no polling |
| R6 | Another person's speech not parsed; animation green/red per speaker; ambient commands locked to owner voice | Per-window biometric mask; word-level filtering by timestamps; command-phrase speaker verification in ambient mode; `biometric.state` live events to puck and clients |
| R7 | Mac client tab records the reference (teleprompter too); same segment-wise mechanism | Voice Lock tab in settings; live enrollment flow; local folder; HUD red indicator; owner-only preview; owner-gated commands on built-in mic |
| R8 | Feature active automatically when key exists; fail-open without key; settings toggle/delete later (TODO); UI Russian | Fail-open policy; config/UI defaults Russian; TODO list in README |
| R9 | Conditional TF storage: in `puck_card` mode (LCD-1.85B, card ready, enabled in puck settings) all new prompts + reference recording are stored on TF via server push-back; FLAC lossless; works even if user immediately starts a new prompt; default is Mac archive | Server `ArchiveStoragePolicy` + delivery queue, HTTP/WS push-back with Range/ack, atomic card writes, sync ledger, background task with audio priority |
| R10 | Puck must render beautiful animations at 30–60 fps while recording/sending audio, streaming to Mac, displaying teleprompter/live text, and downloading archives | Task/core budget, LVGL dirty-area animations, benchmark on hardware; research in §10 |
| R11 | Button has both toggle (short press) and push-to-talk (long hold, stop on release); start immediately on press-down; no long-press local sleep/mute rule | Button gesture FSM, protocol `gesture` field, threshold config, tests |
| R12 | Battery: no ambient listening; WoM pick-up wake pre-warms audio/Wi-Fi/pre-roll with screen off until button; inactivity sleep; screen and recording start only by button | PowerController/PRE_ARMED updates, WoM threshold tuning, screen policy, protocol/puck plan updates |

---

## 3. What exists in speaker verification (landscape)

### 3.1 Task formulation

- **Speaker verification (SV)** answers "is this utterance spoken by the enrolled speaker?" using an utterance-level embedding compared with a template by cosine similarity. Modern neural models are **text-independent** (any phrase works; no need to repeat enrollment text).
- **Enrollment**: template from one or more utterances; averaging L2-normalized embeddings (centroid) improves robustness. One long connected passage (~25–30 s) gives comparable or better coverage than repeated short takes.
- **Scoring**: cosine similarity in [-1, 1]; thresholds are dataset/domain-specific. VoxCeleb-trained models reach sub-1% EER on clean VoxCeleb1-O trials; deployed accuracy on a specific mic/room/noise needs local calibration.
- **Anti-spoofing/liveness** (replay/synthetic) is a separate research area (ASVspoof, AASIST); documented MVP limitation.

### 3.2 Candidate models

| Model / family | Source / license | Embedding / params / size | Notes |
|---|---|---|---|
| **CAM++ (VoxCeleb)** — recommended | WeSpeaker (`wenet-e2e/wespeaker`, Apache-2.0); HF `Wespeaker/wespeaker-voxceleb-campplus` | 512-d, **7,236,516 params**, `voxceleb_CAM++.onnx` **29.3 MB** | Native ONNX inputs `feats [B,T,80]` → `embs [B,512]`; Apache-2.0; CPU-friendly; benchmarked locally (§4) |
| CAM++ 192-d (CN/EN) | 3D-Speaker / FunASR (`funasr/campplus`, Apache-2.0) | 192-d, ~28 MB PyTorch `.bin` | Smaller key (768 B), needs PyTorch→ONNX or FunASR runtime; Russian unverified |
| CAM++ multilingual (MLX) | `mlx-community/campplus_multilingual_16k_advanced` | 512-d MLX `weights.npz` 28 MB | Metal/MLX path; license unclear; unnecessary because CPU ONNX is fast enough |
| ECAPA-TDNN | SpeechBrain `spkrec-ecapa-voxceleb`, Apache-2.0 | 192-d, checkpoint ~83 MB | Reported 0.80% EER VoxCeleb1-test cleaned; heavier disk/memory; ONNX export manual |
| WeSpeaker ResNet34-LM | `pyannote/wespeaker-voxceleb-resnet34-LM`, wrapper CC-BY-4.0 | 256-d, ~26.6 MB bin | Strong; needs pyannote/Torch or conversion; attribution required |
| NVIDIA TitaNet small/large | NVIDIA NeMo, CC-BY-4.0 | 192/512-d, ~6/23 M params | Strong; heavy NeMo toolchain; community ONNX conversions |
| x-vector / i-vector | Kaldi/classic | 512-d / older | Legacy baselines |
| Picovoice Eagle | commercial SDK | on-device SV SDK | Proprietary/licensed; not needed |
| Silero VAD (already in stack) | MIT | — | Speech detection, not identity; useful for trimming/window gating |

**Recommendation:** CAM++ VoxCeleb ONNX — Apache-2.0, native ONNX, 7.2 M params/28 MB, 512-d, CPU 54–60× realtime; avoids coupling to MLX/GPU; validate Russian/owner accuracy in calibration.

### 3.3 Rust integration options

| Option | Pros | Cons |
|---|---|---|
| **`ort` crate + pure-Rust Kaldi fbank (`kaldi-fbank`)** — recommended | In-process, fast, no Python; shared by server/CLI; model pinned file | ONNX Runtime linking on macOS; preprocessing parity (fbank+CMVN) must be tested |
| Python sidecar / `mlx-venv` | Quick reuse of existing Python env; MLX CAM++ port | Extra process/RPC; couples lifecycle to MLX supervisor; slower startup |
| Pure Rust (Candle/tract) | No C++ runtime | Model ops conversion/reimplementation risk |
| Commercial SDK (Picovoice Eagle) | Ready enrollment/verification APIs | License/vendor lock-in, unclear ESP32 relevance |

Preprocessing (validated in benchmark): 16 kHz mono float; 25 ms window / 10 ms shift; 80 mel bins (20–8000 Hz); no dither at inference; per-utterance mean normalization (CMVN: subtract feature mean over time); L2-normalize embedding and template; cosine = dot product. CMVN mattered (different-speaker cosine 0.40 without vs 0.16 with it in the sanity test).

---

## 4. Local benchmark (measured on this MacBook)

Environment: MacBook Pro 14" M1 Pro, macOS; Python 3.13 venv; `onnxruntime 1.32.0` CPUExecutionProvider, single intra/inter-op thread; `kaldi-native-fbank`; model `Wespeaker/wespeaker-voxceleb-campplus/voxceleb_CAM++.onnx` in temp dir; audio SpeechBrain examples (`example1.wav` 3.26 s male, `example2.flac` 2.07 s female).

### 4.1 Graph facts
- Input `feats` float32 `[B,T,80]`; output `embs` float32 `[B,512]`; opset 14.
- Initializers **7,236,516** parameters; file **29,292,449 bytes**.
- No built-in feature extraction: fbank+CMVN caller-side.

### 4.2 Latency (1 thread, median repeated runs)

| Audio | ONNX ms | fbank ms | Total ms | RTF |
|---|---|---|---|---|
| 0.8 s | 15.9 | — | ~17 | ~47× |
| 1.0 s | 19.8 | — | ~21 | ~48× |
| 1.5 s | 26–27 | 1.2–1.3 | **~28** | **~54×** |
| 2.0 s | 34.7 | — | ~36 | ~55× |
| 3.0 s | 50.0 | — | ~51 | ~59× |
| 5.0 s | 81.4 | — | ~82 | ~61× |
| 10.0 s | 160 | — | ~162 | ~62× |

- Cold session load ~130 ms (once per process).
- Session-only RSS 109 MiB after load, peak 141 MiB (Python+ORT); `onnx` package load inflated to 199 MB in one script. Rust `ort` estimate 50–100 MB incremental; measure in B2.

### 4.3 Score sanity checks (not EER)

| Pair | Cosine |
|---|---|
| Different speakers | 0.15–0.16 (halves 0.15 / 0.089) |
| Same speaker halves | 0.70 / 0.64 |
| Same speaker + noise 20/10/5 dB SNR | 0.82 / 0.63 / 0.51 |
| 0.5 s vs full utterance | 0.63 |

Interpretation: clean separation is large; noise degrades scores; short audio (<1 s) less reliable; hysteresis/window voting and local calibration are required. Threshold placeholder 0.40 with uncertainty margin 0.05 is reasonable to start.

---

## 5. Resource analysis

### 5.1 Hub server (M1 Pro, 16 GB)
- Disk: model 28 MB; templates ~3 KB/device; reference WAVs ~1–3 MB/device; archive already exists.
- RAM: ~50–100 MB incremental estimate (Python reference peak 141 MB); existing hub ~15 MB + MLX ~200–225 MB; fine.
- CPU: 0% idle; ~3% of one core while recording with 1.5 s windows every 1 s; enrollment teleprompter alignment adds tiny ASR word matching (reuses live ASR word timestamps) + embedding once (~160 ms for 25–30 s audio); push-back queue uses existing archive encode (already done for Mac archive).
- GPU: none (CPU ONNX).
- Network: key read ~3 KB per puck connect; enrollment audio stream 64 KB/s (existing WS path); push-back download from server to puck uses existing audio HTTP endpoint (Range/ETag) or dedicated stream.

### 5.2 Mac/Windows client
- No neural model in MVP (hub verifies audio from `mac_mic`/`win_mic`).
- Adds: enrollment teleprompter UI + recording/upload via WS live session (reuses existing capture/stream), local folder (`reference.*` + `voiceprint.json`), HUD/indicator, preview filtering logic/clearing. Memory trivial.

### 5.3 Puck (ESP32-S3R8)
- No verification compute. Key storage ~3.3 KB internal NVS blob `biometric.key` (no LittleFS). Enrollment online streams existing stereo audio + UI teleprompter/alignment events; reference pushed to TF only in `puck_card` mode. Archive push-back writes only bytes (no decode/encode) to TF with 4–16 KB buffers. Details in §12.

---

## 6. Enrollment UX and teleprompter research

### 6.1 Text and takes
- Model text-independent: any Russian text is fine; repeating identical phrases is unnecessary.
- Chosen scheme: **one connected Russian text of 3 sentences (~25–30 s total)** read once. Sentences should cover varied vowels/consonants; avoid tongue-twisters; natural pace; normal distance/volume.
- Reference audio is stored on hub (`$DATA/biometric/ref/<voiceprint_id>/enroll.flac`), used to compute the template and kept for later re-computation; in `puck_card` mode the same file is queued to TF card (`/voiceinput/biometric/ref/<voiceprint_id>/`).
- Key computed as embedding of the full recording (or centroid of per-sentence embeddings — choose one implementation; centroid per sentence may be slightly more robust and allows partial retry, recommended if sentence boundaries are known). With full recording ~25–30 s, ONNX inference ~0.4 s once; negligible.

### 6.2 Teleprompter alignment algorithm (hub-side)
Goal: know which expected words the user has read to highlight them on the puck screen in near real time, without rushing the user.
- Expected text: 3 sentences stored in config; server sends sentence text/words once at enrollment start (`enroll.text`).
- Observed speech: TinyASR live streaming session (`MlxAsrStream` already exists) yields partial/commit words with timestamps; server normalizes tokens (lowercase, strip punctuation, `ё→е`, strip spaces) and aligns observed words against the expected sentence word list.
- Alignment: monotonic pointer over expected words + local fuzzy matching (Levenshtein distance ≤1–2 depending word length; or token similarity ratio ≥0.7) within a small window ahead; skip inserted/filler words; allow missed words (ASR errors) without stalling; track `matched_words` (indices), `current_word`, `sentence_index`.
- Progress event (`enroll.progress`): sentence index, matched/marked word indices or ranges, current word index; sent on changes (roughly 2–10 Hz) to puck/client. UI highlights matched words dark/colored, current word (e.g., outlined/brighter), unread normal.
- Sentence completion: when matched ratio ≥ threshold (e.g., 0.8 of words matched in order, or last expected word reached with tolerance) → advance to next sentence, send new sentence text; if user pauses/misreads, stays; optional per-sentence retry not needed in first version.
- Completion: after last sentence matched or user taps "Готово"/timeout, stop enrollment session; hub computes embedding; returns `biometric.key.set`/`enroll.done` with voiceprint JSON; puck validates/imports key to LittleFS. If alignment stalls/ASR fails, allow manual finish after ≥minimum duration (e.g., 20 s) so enrollment is never blocked; highlight is UX, not correctness requirement.
- CPU/latency: reuses live ASR; matching is trivial string ops; progress updates small; no extra audio compute.

### 6.3 Enrollment flow (online, TF optional)
1. Puck/user selects "Привязать голос" (menu). Requires WS online to hub (else screen shows "Нет связи с сервером"; TF offline enrollment deferred TODO).
2. `enroll.begin {source:"puck", device_id, session_id}` → hub replies `enroll.text {sentences:[...], enrollment_seconds_min}`; puck shows sentence 1 and words.
3. Puck streams audio frames (16 kHz stereo PCM16, same capture path; can be a dedicated stream not starting a prompt) to hub during reading; hub runs live ASR + alignment, sends `enroll.progress {sentence_index, marked_words, current_word, ...}`. Puck UI updates highlights.
4. When complete (or manual finish), puck sends `enroll.finish {session_id}`; hub stops ASR, builds embedding, stores reference, creates `voiceprint.json` with `source.kind=puck`, sends `enroll.done {voiceprint}` (or via `biometric.key.set`), enqueues reference push-back to TF.
5. Puck validates envelope (schema/checksum/model/dim/base64 length; not norm/vector compare), writes NVS blob `biometric.key` atomically, sets enrolled flag/voiceprint_id; UI shows success; next `hello_ok`/`biometric.updated` reports key; hub currently connected already has it.
6. TTS not needed; no audio playback required (optional beep later).

### 6.4 Mac client Voice Lock tab (Russian UI)
- Same teleprompter flow using `mac_mic` stream: `enroll.begin {source:"mac_mic", client_id}`, hub returns sentences, live ASR alignment events drive word highlighting in the Tauri tab; finish → hub computes template for `mac_mic`, returns voiceprint; hub stores reference `$DATA/biometric/ref/<voiceprint_id>/enroll.flac` and registry copy; Mac client folder keeps `voiceprint.json` backup only (no auto-restore; optional local reference copy).
- Tab also: status (template present, lock state/mode, voiceprint id, date), "Перепривязать", "Отключить замок на этом Mac" (direct), "Удалить голос с этого Mac" (per-device delete of `mac_mic` template + local folder; fail-open, other devices untouched), "Проверить голос" (optional 5–8 s, score/verdict), "Показать папку"; no transfer buttons.
- Validation/loading of teleprompter text via hub config; progress events should render smoothly (highlight words via DOM spans; not high performance issue in webview).

### 6.5 TF card reference storage (only in `puck_card` mode)
- Path `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` (+ optional `enroll.json` metadata: prompt text, device_id, date, model/sha); delivered by push-back queue like archive only in `puck_card` mode (LCD-1.85B, card ready, enabled); if card absent/full, remains queued on hub. Hub reference stays in `$DATA/biometric/ref/` regardless. This lets the owner recompute/re-fingerprint later (re-enroll offline on Mac if needed).

---

## 7. When should the hub read the key from the puck? (timing research)

| Moment | Pros | Cons | Verdict |
|---|---|---|---|
| **WS connect / `hello`** (boot, wake, reconnect, network change) | Natural “connected” event; always fresh after re-enrollment; small (~3 KB); re-read on reconnect; no extra puck state machine | One round trip (~5–20 ms LAN); handle absent/invalid | **Recommended primary trigger** |
| Boot/wake before WS | Same as connect (WS connect follows boot/wake) | No independent benefit | Covered |
| USB/charging transition | User mental model “plugged in → hub reads key”; cheap refresh; catches re-import while connected | USB detected by BQ27220 current hysteresis, not GPIO; deep sleep plug-in does not wake puck; key rarely changes | Optional refresh trigger on `power_source` change |
| Prompt start (lazy fallback) | Only if needed; catches rotation without reconnect | Adds RTT only if cache empty | Fallback only when no cached key |
| WoM / motion | Earliest wake signal | Identity-unrelated; WoM does not necessarily connect WS | Not used |
| Polling | — | Wasteful | Not used |

**Recommendation (superseded flow):** puck pushes `biometric.key` right after `hello_ok` before audio frames and after every key change; hub fallback `biometric.read` 1 s after `hello_ok` if no key arrives (lock `pending` until key/first verdict ~1.5 s, then fail-open error); no WoM reads, no polling. Hub validates the self-contained envelope and auto-registers the puck-source template if absent (portable puck). Mac template metadata comes from `hello` capability / hub registry; client local folder backup restored only explicitly.

With internal key storage, the key is available even when TF card is removed/corrupt; fail-open occurs only when the key itself is absent/invalid.

---

## 8. Verification semantics research (revised: segment-wise gating)

### 8.1 Modes and behavior summary

**Ambient commands mode (USB, always-listening commands stream):**
- Idle: biometric gates command phrases. Voiceprint verifies speech around a detected command phrase:
  - Owner says «начало промпта» → accepted → screen wakes, green animation, prompt starts, audio streams, ASR output parsed.
  - Foreign voice says «начало промпта» → rejected → nothing happens: no screen wake, no animation, no prompt.
  - Owner speech without start phrase → nothing (screen stays off).
  - Foreign chatter → nothing.
- During prompt: sliding windows classify speech segments:
  - Owner segment → text parsed/previewed/ticker updated; animation green.
  - Foreign segment → its speech is not parsed (words filtered out); animation red cross (over normal animation).
  - Owner resumes → green again, parsing continues.
  - Stop phrase «конец промпта» accepted only from owner; foreign stop phrase ignored and prompt continues (its speech not parsed anyway). Owner stop phrase is cut from audio/text by timestamps as existing command logic; auto-enter command («конец промпта и ввод») also only from owner.
  - Auto-stop silence/5-min limit unchanged (standard behavior).
- Prompt not aborted by foreign speech; full audio archived; text includes only owner-verified segments.

**Button mode (battery button; USB applicability pending confirmation):**
- Button **press-down** (debounced) wakes the screen and starts recording immediately — both gestures start capture at press-down so the first words are never lost.
- Gesture classification by hold duration (`button_ptt_threshold_ms`, default ~600 ms, configurable):
  - Release before threshold → **toggle**: recording continues after release until the next button press; next press stops the prompt.
  - Hold ≥ threshold → **push-to-talk (PTT)**: recording continues while held and stops on button release. If still holding after threshold, must be PTT (cannot latch toggle).
  - Large timeouts/limits remain TODO; existing auto-stop silence/5-min limit baseline applies.
- Voice command phrases are not parsed in either gesture (existing D18), so «конец промпта» from anyone does nothing; button gesture/timeout stops the prompt.
- During recording same segment-wise green/red gating: owner → green + parse; foreign → red + not parsed; owner resumes → green + parse. If only silence, neutral animation; if foreign speech only, red animation, empty text.
- Button mode start does not require prior biometric verification; first window decides parsing. Button press during processing/archive sync starts a new prompt; hub finalizes previous in background.
- Old rule "long press ≥2000 ms = local action (screen/mute/sleep), does not cancel recording" is removed: during button recording a long hold is PTT. Local power-saving actions are driven by inactivity/timeouts, not by long-press.

**Power modes, wake and ambient (clarified 2027-01-01):**
- **Battery (default):** no ambient always-listening (`voice_listen_on_battery=false`); microphone is off in deep sleep; prompts start only by button (toggle/PTT); phrases are not parsed (hub rejects `capture.start` with `audio_unavailable reason=battery_policy`). Inactivity → screen timeout → deep sleep. While idle on battery the puck sleeps; it "always works" in the sense that pick-up + button immediately wakes and records.
- **WoM accelerometer wake (P4b):** significant threshold detects "picked up / turned over" (filters table bumps, typing, small nudges — tilt/gravity vector change, threshold/blanking tuned on hardware). On wake → `PRE_ARMED`: system/audio codec/pre-roll ring/Wi-Fi warm up in background, **screen stays OFF** and recording does NOT start. Screen lights and recording starts only when the button is pressed (press-down). If no button press within timeout (~20 s, short no-follow-up check) → back to deep sleep. Touch can wake screen (without recording) per existing plan; confirm if undesired.
- **USB:** ambient always-listening commands stream (mic always on), owner-gated biometric phrases start/stop prompts; screen lights on owner start phrase/touch/button; screen dims when idle though listening continues. Button gestures on USB confirmed (`button_talk_on_usb=true`); physical button has priority: a button-started prompt disables phrase commands («начало промпта»/«конец промпта» are plain owner text; button stops prompt), and pressing the button during an ambient prompt stops it immediately; after a button prompt ends, commands resume.

**Mac client (built-in mic, hotkey and optional voice commands):**
- Same segment-wise logic: preview/typing only owner-verified words; foreign speech not typed; red HUD/indicator while foreign; green + typing resumes on owner. Voice commands on built-in mic (if enabled) are owner-gated like ambient mode.

### 8.2 Window algorithm (proposed)
- Tape mono 16 kHz after hub BF (puck) / client resample; energy or existing VAD trims silence; keep ≤2 s rolling window buffer.
- Window: 1500 ms of speech, hop 1000 ms (`window_ms`, `hop_ms` configurable); embedding ~28 ms; cosine vs template. State per window: `owner` (score ≥ threshold), `foreign` (score < threshold − margin), `uncertain` (between).
- Hysteresis: require 2 consecutive foreign windows to flip animation to red / mark segment foreign? For animation responsiveness, flip red on first clearly-foreign window; for parsing safety, emit text only for words whose midpoints lie in windows confirmed owner (or hold fragments until owner confirmed). Need balance latency vs safety:
  - Proposed streaming policy: maintain owner-verified time mask; emit words to preview/ticker only when their interval overlaps confirmed owner windows and not foreign windows; when verdict changes, withheld tail is released or dropped accordingly. Startup delay ≈1 window (~1.2–1.5 s) at prompt start / after silence / after speaker change. Config `strict_segment_gate=true`; alternative lenient mode emits optimistically and removes foreign words on verdict (more complexity, not default).
  - Boundary words with uncertain verdict: hold until next window or drop if next is foreign (default drop at boundary if uncertain > one hop).
- Commands gating: when ASR matches a start/stop command candidate phrase in commands stream/prompt, extract audio span covering phrase plus small margin (≥ min speech ~1.2 s including nearby speech); compute embedding; accept only if owner (`cache command verdict` keyed by phrase span to avoid repeats). For stop phrase during prompt, gate before executing stop/auto_enter; if foreign → ignore candidate (cursor continues). Latency added negligible vs command detection latency (~2.5–4.8 s already observed).
- No whole-prompt reject: final transcript = concatenation of owner-verified segments; audio archive = full prompt. Final `biometric.result` is a summary: `status:"verified"|"partial"|"none"|"disabled"|"error"`, `owner_coverage`, `foreign_ms`, mean score; DB stores status/coverage.
- Empty owner speech prompt: proposed finalize with empty text, no client insertion; status `none`; archive kept; daily transcript entry `[нет речи владельца]` (TBD in TODO; implementation default).
- Accuracy factors: threshold calibration per device/voice; 1–1.5 s windows are more reliable than <1 s (0.5 s sanity cosine 0.63); noise degrades scores (5 dB → 0.51); per-device templates avoid mic mismatch; enrollment and verification use identical BF/pipeline.

### 8.3 Latency budget
| Stage | Latency |
|---|---|
| Key read at connect | ~5–20 ms RTT one-time |
| Command gate (ambient) | +~28 ms after candidate phrase detected; audio window buffer minimal (verdict uses already received audio) |
| Segment gating live preview | first words delayed by ~1 window (~1.2–1.5 s) at start and after speaker switch; steady-state streaming resumes; animation flip after ~1 window |
| Embedding compute | ~28 ms per 1.5 s window, every 1 s hop ≈ 3% one core; final summary ~50–80 ms |
| Enrollment teleprompter | alignment string ops per ASR partial (~10 Hz); highlight lag ≈ ASR partial latency (~0.3–0.6 s streaming delay + command path ~1 s) acceptable |

### 8.4 Spoofing/limitations
- Replay/cloned voice can pass; enrollment prompt reduces trivial replay; future random challenge (TinyASR word match) / anti-spoofing model. Twins/illness/whisper/distance false rejects; fail-open/threshold/re-enroll mitigate. Templates unencrypted in MVP.

---

## 9. Archive push-back to TF card — research (historical: unconditional TF; current dual storage: `mac_local` default, `puck_card` conditional on LCD-1.85B + ready card + enabled)

### 9.1 Requirements
- All finalized prompts archived on TF card in FLAC lossless, same quality as WAV (FLAC = bit-exact; no lossy codec anywhere).
- Mirrors Mac archive: `/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` + daily `/voiceinput/archive/YYYY-MM-DD/transcriptions.txt` (`[YYYY-MM-DD HH:MM:SS] текст` paragraphs, failed/no-speech marker consistent with Mac format).
- Reference recordings: `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` (+ `enroll.json`).
- Works with card absent/full/removed; idempotent; no interference with dictation even if user immediately presses button for next prompt.

### 9.2 Why push-back is viable and preferred
- Puck does no FLAC encoding/decoding; it just writes received bytes with 4–16 KB chunks to FatFS; CPU cost minimal; no big PSRAM buffer needed.
- Server already encodes FLAC archive for Mac; delivering the same file reuses it (SHA-256, size, Range/ETag endpoints exist in server HTTP API: `/api/v1/prompts/{id}/audio` supports Range/ETag).
- Card size: stereo 16 kHz FLAC speech ~30–35 KB/s → 60 s ≈ 2 MB, 5 min ≈ 9–10 MB; 32 GB card ≈ 100–150 h of prompts. (WAV would be 64 KB/s: 60 s 3.84 MB, 5 min 19.2 MB; quality identical, FLAC chosen for space.)
- Live write WAV variant: 64 KB/s constant FatFS writes on puck; requires 1–2 s PSRAM ring (64–128 KB) and storage task; robust offline, but adds live concurrency; kept as fallback Strategy.

### 9.3 Delivery protocol and concurrency with immediate next prompt
- Hub queue per puck target: `puck_deliveries` (DB): `prompt_id`, `asset="archive"|"ref"`, `sha256`, `bytes`, `local_date`, `filename`, `text_entry`, `state= pending|delivered|failed`, attempts. Created when prompt finalized/archive ready (including Mac/Windows mic prompts; ref files at enrollment).
- Notification over WS: `archive.available {prompt_id, asset, format:"flac", size_bytes, sha256, ...}`; download via HTTP `GET /api/v1/prompts/{id}/audio` (Bearer `puck_token`, Range resume, ETag/sha), or dedicated small server→puck stream. Text line provided with notification/payload (`archive.text {prompt_id, entry}`) or included in fetch endpoint; puck writes daily `transcriptions.txt` atomically and tracks synced state.
- Puck storage task (low priority, core 1): downloads chunked to `*.part` on TF, incremental SHA-256 (mbedTLS), fsync, rename to final path, update `/voiceinput/.sync.json` ledger (`prompt_id`→sha/date/text_synced), send `archive.ack {prompt_id, asset, sha256, status:"stored"|"error", error?}`; hub marks delivered. Idempotent: if ledger says stored and file exists/sha matches, skip; if mismatch, re-download.
- Immediate next prompt scenario: after stop, puck can start new prompt while hub finalizes previous (hub supports 1 active + ≤2 background finalizations). Archive download runs in background task; audio uplink frames have priority in net task/Wi-Fi; download throttled or paused during active recording (`pause_archive_download_during_prompt=true`, resume via Range). Since audio is 64 KB/s and FLAC downloads are MBs, even concurrent transfer is minor on LAN; pause policy makes it deterministic. New finalization simply appends another queue item; no shared mutable audio buffer on puck.
- Disconnect/sleep mid-download: partial `.part` + Range resume on next connect; hub queue retains until ack; wake/reconnect triggers pending list (`archive.pending` request/response or hello capability sync); retention must not delete server audio before puck ack (or configurable grace).
- Card absent/full/write error: puck does not ack `stored`; sends error; hub retries on next card present/connect; no dictation impact; optional screen notice "Карта заполнена/нет карты" (TODO UI). Temp file cleaned on error.
- Text consistency: daily `transcriptions.txt` lines appended when archive delivered (or text synced separately via finalize); ledger prevents duplicates when both finalize text and queue delivery exist. If Mac/Windows prompt delivered to puck card, timestamp/date from prompt `started_at_ms` local timezone same as Mac archive layout; text line same format.
- Reference delivery: same queue asset `ref`, path `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac`, metadata JSON; independent of key storage (key already internal).
- Wire traffic estimate: 60 s prompt archive ~2 MB; at typical LAN Wi-Fi 2.4 GHz effective 2–5 MB/s → <1 s; 5-min prompt ~10 MB → 2–5 s background, less than uplink capacity impact if throttled.
- Disk wear/robustness: FAT32; temp+rename; fsync; unmount safe before removal screen; if card removed during write, retry next time; card filesystem errors reported.

### 9.4 FLAC lossless clarification
FLAC is lossless compression: decoded PCM is bit-exact identical to source; no quality loss vs WAV. On puck no decoding needed for storage. On Mac playback/processing decodes losslessly. Therefore chosen format satisfies "maximally good, uncompressed-quality audio".

---

## 10. Puck compute budget, rendering, teleprompter & concurrency research

Desk research based on local Waveshare BSP/examples (`device_s3_samples/.../01_lvgl_demo`, `02_sd_card`, PINMAP Rev1.1) and ESP32-S3 specs; **on-device measurements are mandatory in P0/P1** because board firmware is not yet built.

### 10.1 Hardware/BSP facts
- ESP32-S3R8: dual-core Xtensa LX7 up to 240 MHz (sdkconfig `CONFIG_ESP_DEFAULT_CPU_FREQ_MHZ_240`), 8 MB octal PSRAM at 80 MHz (`CONFIG_SPIRAM_MODE_OCT`, `SPEED_80M`), 16 MB flash QIO, FreeRTOS, PSRAM stacks allowed.
- Display: ST77916 360×360 RGB565, 4-wire QSPI; BSP `CONFIG_BSP_LCD_SPI_CLOCK_HZ` default **80 MHz** (range 10–80 MHz); LVGL **9.5.0** + `esp_lvgl_adapter 0.3.2`; default two draw buffers of 16 lines (`BSP_LCD_BUFFER_HEIGHT=16`) in internal RAM = 360×16×2 B ×2 ≈ 23 KB (PSRAM buffers optional but internal avoids PSRAM→DMA bounce); dirty-area rendering supported by LVGL/adapter.
- Audio: ES7210 stereo 16 kHz PCM16 (64 KB/s), I2S DMA 6×240 frames (15 ms) + FrameAssembler 320 samples (20 ms); MIC3 reference for future AEC; PA off during recording.
- TF: SDMMC 4-bit (GPIO 15/14/16/17/12/13), FAT32 `/sdcard`, BSP lease/mount/unmount helpers; `02_sd_card` example demonstrates mount/write/read/unmount.
- Touch CST816S I2C; IMU QMI8658A; fuel gauge BQ27220; RTC PCF85063; buttons BOOT GPIO0; Wi-Fi 2.4 GHz + BLE 5.0.

### 10.2 Frame/render budget (estimates)
- Full frame 360×360 RGB565 = 129,600 px = 259.2 KB. 30 fps = 3.9 Mpx/s (~7.8 MB/s raw); 60 fps = 7.8 Mpx/s (~15.6 MB/s raw).
- QSPI 4-bit @80 MHz raw wire rate = 40 MB/s theoretical; command/address overhead and panel protocol reduce effective throughput; full-frame practical ceiling is tens of fps (optimistic ~50–90 fps raw theoretical, real-world lower). Dirty rectangles (word highlights, arcs, icons, small animations) transmit/send only changed strips, so partial animations at 60 fps are feasible.
- LVGL software rendering on 240 MHz dual-core: simple vector-ish animations (arcs, circles, opacity, small labels) with dirty areas are cheap; full-screen gradients/blur/large masked images are expensive. Recommendation:
  - Target **30 fps as the guaranteed smooth baseline for all animations**; **60 fps for light micro-animations** (pulse, rotating arc, small dot/particles) with small dirty regions.
  - Round UI: use LVGL arc/canvas/labels with partial invalidation; avoid full-screen redraws; pre-render static backgrounds; Cyrillic font subset for teleprompter (memory cost); avoid heavy blur/transparency over full screen.
  - Teleprompter: render sentence as word labels/objects (or styled spans) in a flex layout inside the circular safe area; highlight per-word style changes (only word bounds invalidated); scroll/advance sentence with a short transition animation (~200–300 ms), updates at 2–10 Hz; not a full-screen animation each event.
  - Animations for states: owner = green ring/arc animation; foreign = red cross overlay + red pulse (still animating); silence = neutral/idle; enrollment = progress ring/word highlights. Typical FPS counter from `esp_lvgl_adapter`/LVGL stats to log in diagnostics.

### 10.3 Task/core allocation (proposal, tune by measurement)
| Core | Tasks | Notes |
|---|---|---|
| Core 0 | Wi-Fi/LWIP/WS net task, LVGL/UI task, touch/button/IMU/power monitor/CLI | Wi-Fi stack and LVGL compete; keep UI rendering light/dirty-area; network frames from audio task via priority queue |
| Core 1 | Audio capture (I2S DMA + frame assembly, prio high), archive sync/storage task (download HTTP + FatFS write, low prio), enrollment/local recording if needed | Audio never blocked by SD writes; storage task yields; download chunk 4–16 KB |
- RAM/PSRAM: existing budget LVGL buffers internal ~23 KB; PSRAM ~5 MB used (LVGL images/fonts ~0.5–1 MB, 60 s unsent network buffer 3.84 MB, pre-roll 128 KB, stacks) leaving ~2.5 MB; push-back download needs only small buffers (4–16 KB + HTTP client); teleprompter words objects ~tens of KB; no big new PSRAM allocations. Key storage 3 KB LittleFS ~64–256 KB partition.
- Wi-Fi/TCP load: audio uplink ~50 frames/s ×~1.3–1.5 KB ≈ 65–80 KB/s payload (~0.6–1 Mbit/s with overhead); archive download throttled/paused during recording; teleprompter/preview JSON tiny (a few KB/s). BLE only control (not in MVP).
- CPU budget estimate (rough): audio DMA/frame copy few %; Wi-Fi/TCP/WS ~10–20%; LVGL animated UI ~15–40% of one core depending dirty area; push-back HTTP+SD write ~5–10% while downloading; JSON/protocol/alignment UI updates small. Dual-core headroom plausible for 30 fps target; 60 fps full-screen heavy animation + concurrent tasks may saturate; verify with stress benchmark.
- Stress benchmark (P0/P1): simultaneous (a) continuous audio streaming at 20 ms frames, (b) continuous complex LVGL animation + teleprompter word highlight updates, (c) archive download to SD in background, (d) touch/Wi-Fi events; measure LVGL frame times/fps, dropped audio frames, SD throughput/latency, RSS/heap, Wi-Fi retries, power draw. Acceptance: no dropped audio frames, UI ≥30 fps target (≥25 min) for standard animations; identify headroom for 60 fps micro-animations. If insufficient: lighter animations, pause download during prompt, lower UI update cadence, or live-WAV fallback (store plan Strategy).

### 10.4 On-device neural matching (not MVP)
- Possible with ESP-DL/TFLM small MFCC+TDNN/CNN (~100–500 KB int8, ~20–80 ms per window, ~1–3 mA), but accuracy unvalidated and hub always available. Defer.

---

## 11. Privacy, security, compliance

- All audio/templates stay on home LAN; local model; no cloud.
- Never log embeddings/raw vectors/tokens; log ids/scores/decisions only.
- Store derived templates long-term; reference audio in per-device folders/TF card (user-deletable). Enrollment reference kept on TF for re-fingerprinting as requested.
- Key integrity: SHA-256 checksum over model id/dim/preprocessing/vector bytes/metadata; hub validates received key (finite floats, dim=512, L2 norm≈1, model match, checksum); invalid → fail-open + log.
- Template is biometric data but not reversible to speech practically; unencrypted at rest in MVP; optional encryption/device binding later.
- Threat model: local household; replay/cloning passes (documented limitation); no anti-spoofing MVP.
- GDPR/BIPA: local-only, explicit enrollment, delete option (Mac tab + later puck settings); no cloud compliance burden; document.

---

## 12. Risks and unknowns

| Risk | Severity | Mitigation/validation |
|---|---|---|
| Threshold calibration on real Russian speech/puck mic/noise | Medium–high | Calibrate owner/impostor/noise per device (B6); hysteresis, window voting, per-device templates, configurable thresholds |
| Teleprompter alignment robustness (ASR errors, pacing, misreads) | Medium | Fuzzy monotonic matching, tolerance, manual finish fallback; highlight is UX not correctness |
| Puck FPS/CPU under concurrent audio+Wi-Fi+SD download+animations | Medium | Dirty-area LVGL, 30 fps baseline, stress benchmark P0/P1, pause download during prompt, lighter animation/fallback |
| Push-back sync edge cases (immediate next prompt, sleep, card removal/full, duplicates) | Medium | Queue DB, ledger, sha/ack, Range resume, separate low-prio task, tests; audio uplink priority |
| Rust/Python preprocessing parity (fbank+CMVN+ORT) | Medium | Reference vectors parity tests; pin model SHA |
| Mic/domain mismatch | Medium | Per-device templates; same BF pipeline enrollment/verify |
| Word filtering at segment boundaries (mixed speech) | Medium | Window/hop overlap, conservative gate, withheld tail, tests with mixed-speaker fixture |
| Replay/voice cloning spoofing | Medium | Documented MVP limitation; later challenge/anti-spoofing |
| Fail-open expectation vs key corruption | Low | Explicit validation + logs; fail-open without permanent UI clutter |
| Firmware base not yet built | Medium (schedule) | Biometric hooks designed into planned P0–P4 firmware work; host tests + on-device checklist |
| `ort` linking/size on macOS | Low | Measure B2; fallback Python sidecar/MLX port |

---

## 13. Voiceprint key transfer across devices (OBSOLETE — removed by decision D-3; per-device keys only)

### 13.1 Goal and feasibility
Enroll voice once (e.g., on MacBook with the Voice Lock tab teleprompter), then bind the puck or another device by transferring the biometric key automatically instead of asking the user to read the 3-sentence text again.
- A CAM++ voiceprint is one L2-normalized 512-float vector: 2048 B raw, `voiceprint.json` ≈3 KB. Transfer over LAN WS/HTTP takes milliseconds, needs no model inference and no audio upload; model/CPU/RAM cost on the target is zero (parse JSON, validate checksum, atomic write to LittleFS).
- Text independence is satisfied: the vector represents voice characteristics, not the enrollment words; target verification only needs the same model/preprocessing version.
- Feasibility: **high**. The open question is accuracy under microphone-domain mismatch, not mechanics.

### 13.2 Main risk: microphone-domain mismatch
- Enrollment on MacBook built-in mic (48 kHz mono) vs verification on puck ES7210 stereo 16 kHz + server beamforming (or Windows mic) is a cross-channel condition. Speaker embeddings are trained on varied channels, so cross-device matching usually works, but EER/score distributions degrade vs same-mic enrollment.
- Our local sanity test already showed noise degrades scores (20/10/5 dB SNR → 0.82/0.63/0.51), while clean different speakers 0.09–0.16 and same-speaker halves 0.64–0.70; mic/channel mismatch is comparable or larger than noise in the worst case.
- Mitigation hierarchy:
  1. **Transferred template flagged with provenance** (`origin:"transferred"`, `transferred_from:"mac_mic"`, `parent_voiceprint_id`), per-source threshold/config; hub verifies puck audio against the transferred template (registered for that source).
  2. **Optional post-transfer verification**: puck records one short phrase (~5–8 s, not the 3-sentence teleprompter); hub reports score vs transferred template; if comfortably above threshold → keep; if low → suggest adaptation. No mandatory re-reading.
  3. **Optional one-phrase adaptation**: record one ~8–10 s sentence on the target mic → compute target-domain embedding → store as adapted template (`origin:"adapted"`) for that device; this is a short calibration, not full enrollment; fallback remains the full teleprompter enrollment.
  4. Threshold calibration per origin/device in B7 (historical B8); experiment compares transferred vs same-device-enrolled score distributions (owner/impostor/noise/distance) on real puck hardware and later Windows.
- If accuracy proves insufficient on hardware, policy can require full enrollment for the puck by default while still offering transfer as a convenience with visible "score check" indicator.

### 13.3 Transfer flow options (recommended: server-mediated, confirm on target)
- **Hub canonical registry** stores owner templates (`voiceprints` table with source_kind/device_id/origin/parent). Mac client folder remains portable copy; puck internal flash stores the imported key.
- Triggers:
  1. **From Mac Client (Voice Lock tab / server settings):** lists online devices (e.g., `puck-01`); button «Перенести голос на шайбу»; hub sends an offer over WS to the puck (or HTTP pull if hub push unavailable).
  2. **From puck menu:** «Получить голос с MacBook» → hub finds owner template (prefer base enrolled template or explicit selection) → sends offer.
  3. **Optional auto-offer at connect:** if puck has no valid key and hub has an owner template, hub offers at `hello_ok`; config `auto_transfer_offer=true` default; puck shows confirmation.
- Offer/confirm: `biometric.transfer.offer {transfer_id, voiceprint, origin:{source_kind, device_id, label}, parent_voiceprint_id, require_confirm}`; puck shows Russian confirmation on screen («Перенести голос с MacBook Pro?» Да/Нет; replace warning if key exists; decline on timeout); on accept validate model/version/dim/checksum/norm → atomic write `/biometric/owner.vp` → reply `biometric.transfer.result {accepted:true, voiceprint_id, checksum}`; hub creates linked voiceprint record for target source and activates it; on decline/error target stays fail-open, hub marks transfer declined/failed.
- For Mac/Windows clients: hub registry is canonical for `mac_mic`/`win_mic`; client receives/downloads template via API (`GET /api/v1/biometric/voiceprints/{id}`) or WS offer, saves folder `voiceprint.json`; hub registers linked source template; confirm in tab dialog.
- Integrity/security: same model name/version/sha/preprocessing required (reject mismatch → fail-open + message); checksum verified; authenticated token RBAC (`client_token`/`puck_token`); only vector + metadata transferred (no raw audio by default; reference audio still syncs to TF separately); on-screen target confirmation prevents silent adoption by another puck; user can replace/delete per device.
- Edge cases: target busy recording → defer offer or reject (`busy`) and retry; offline target → queue offer until connect (pending transfers table/config timeout); multiple pucks → target by `device_id`, not broadcast; transfer while connected updates hub cache via `biometric.updated`; model upgrade invalidates transferred templates (require re-enroll); conflicting local key → confirm replace; key on target remains authoritative for that device; deleting Mac template does not delete puck key; deleting hub registry template leaves target working until deletion/transfer.

### 13.4 Resource cost (historical)
Transfer is ~3 KB JSON over LAN (sub-50 ms + confirmation UX); validation ~ms; puck writes ~3 KB NVS blob `biometric.key`; no model/CPU/RAM cost; hub DB row + provenance metadata. Only optional verification/adaptation uses existing embedding path (~28 ms per window).

### 13.5 Validation experiments (B7; historical B8)
- Enroll owner on MacBook (teleprompter) → transfer template to puck-01 (mock/hardware) → collect owner genuine + impostor utterances on puck → compare cosine distributions and FRR/FAR with transferred template vs puck-enrolled template; tune threshold/option policy; document table in `Biometric log/` or `knowledge/`.
- Repeat later for Windows mic; document whether one-phrase adaptation is recommended.

### 13.6 Where biometric verification runs (clarification)
- Verification inference and policy stay in the **hub server** process on the MacBook (all audio sources stream through it; single CAM++ ONNX worker, ~28 ms/window). The **Mac client** is the UI/control surface: Voice Lock pane, teleprompter enrollment, HUD green/red indicator, local `voiceprint.json` backup folder. No transfer actions (removed); no client-local inference in v1 (later option only). The puck is audio/UI/key agent; all biometric logic (model, registry, lock policy/states, gates, thresholds, teleprompter alignment service, archive policy) lives in the hub server. Development order: server → Mac (Gate G-Mac) → puck.

## 14. Sources

- WeSpeaker CAM++ ONNX: https://huggingface.co/Wespeaker/wespeaker-voxceleb-campplus (`voxceleb_CAM++.onnx` 29,292,449 B, Apache-2.0); WeSpeaker toolkit: https://github.com/wenet-e2e/wespeaker (Apache-2.0)
- CAM++ paper: arXiv:2303.00332 "CAM++: A Fast and Efficient Network for Speaker Verification Using Context-Aware Masking"
- SpeechBrain ECAPA-TDNN: https://huggingface.co/speechbrain/spkrec-ecapa-voxceleb (Apache-2.0; reported VoxCeleb1-test cleaned EER 0.80%)
- FunASR / 3D-Speaker CAM++ 192-d: https://huggingface.co/funasr/campplus (Apache-2.0)
- MLX CAM++ multilingual port: https://huggingface.co/mlx-community/campplus_multilingual_16k_advanced
- pyannote WeSpeaker ResNet34-LM: https://huggingface.co/pyannote/wespeaker-voxceleb-resnet34-lm (CC-BY-4.0 wrapper)
- NVIDIA TitaNet: https://huggingface.co/nvidia/speakerverification_en_titanet_large (CC-BY-4.0)
- Rust crates: `ort` (ONNX Runtime bindings, 2.0.0-rc series), `kaldi-fbank` (pure-Rust Kaldi-compatible online FBank)
- Local benchmark: temp venv `onnxruntime 1.32.0`, `kaldi-native-fbank`, `soundfile`, `onnx`; audio SpeechBrain `example1.wav`/`example2.flac`; measured 2026-01-01 on this MacBook Pro M1 Pro (scripts temporary, not committed)
- Puck hardware/BSP in repo: `device_s3/firmware/docs/PINMAP.md`, `device_s3/datasheets/ESP32-S3-Touch-LCD-1.85B_Rev1.1.pdf`, `device_s3/SAMPLES_ANALYSIS.md`, `knowledge/puck.md`, `plans/device_s3/PLAN.md`; local samples `device_s3_samples/ESP32-S3-Touch-LCD-1.85B/examples/esp-idf/{01_lvgl_demo,02_sd_card,06_mic_test}` (LVGL 9.5.0, esp_lvgl_adapter 0.3.2, QSPI 80 MHz, buffer height 16, PSRAM octal 80M, CPU 240 MHz, SDMMC 4-bit)
- Architecture/protocol: `knowledge/project-overview.md`, `knowledge/protocol.md`, `knowledge/server.md`, `knowledge/mac-client.md`, `plans/protocol/03-ws-messages.md`, `plans/mac-client/01-app-ui-dock-tray.md`
