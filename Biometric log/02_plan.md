# 02 — Implementation Plan: VoiceInput Biometric Lock ("Voice Lock")

Date: 2027-01-01. Status: proposed plan for review (no code yet). Companion: [`01_research_report.md`](01_research_report.md).
Principles: follow repo methodology (`знания/методология.md`): Rust server/clients (idiomatic traits/composition, no god-objects), C++17 + explicit GoF patterns for puck firmware; protocol changes go through `protocol/` crate + `план работы/protocol/`; plans/knowledge updated before/with code; tests and `cargo fmt/clippy` mandatory.

---

## 1. Goals and non-goals

### Goals
- G1: Owner voiceprint ("biometric key") can be enrolled on the puck (TF-card flow and optional online flow) and on the macOS client tab; Windows client later.
- G2: The puck and each client device keep a reference-voice folder; the puck keeps the computed key in internal flash; the hub keeps the canonical registry.
- G3: The hub reads the puck key at connection (WS `hello`) and uses it to verify dictated audio; another person's voice is not parsed/delivered; puck shows an animation with a red cross, Mac client shows a red-cross HUD/toast and clears preview.
- G4: Negligible resource cost: puck stores key only (no model), hub uses CPU ONNX (~28 ms per 1.5 s window, ~50–100 MB RSS), no GPU contention with MLX.
- G5: Fail-open by default (no key/model → normal dictation), configurable fail-closed; easy re-enroll/delete.
- G6: Full test coverage at protocol, server, client logic and puck host-test levels; on-device checks after firmware base exists.

### Non-goals (MVP)
- Anti-spoofing / replay detection / random challenge-response (documented limitation; later phase).
- Multiple owner profiles / speaker identification among many people (schema reserves `speaker`/`profile` fields).
- On-device neural matching on ESP32-S3 (optional later; hub is always available).
- Literal USB-A flash drive via USB-C OTG host (TF/microSD card is the supported transport; confirm with user).
- Cloud services, encryption of templates, biometric regulation features beyond local privacy.
- Windows client implementation (plan includes its folder/UI contract for later parity).

---

## 2. Proposed decisions (pending user confirmation)

| ID | Decision | Rationale |
|---|---|---|
| B-D1 | Verification computed on the MacBook hub server (`voice-input-server`); devices store templates/reference audio and render UI. | All audio already reaches the hub; one implementation/policy; puck stays thin. |
| B-D2 | Model: WeSpeaker CAM++ VoxCeleb 512-d ONNX (29.3 MB, Apache-2.0), pinned by SHA-256; Rust `ort` crate CPU EP, single worker; fbank80 (25 ms/10 ms, 20–8000 Hz) + utterance mean normalization (CMVN); L2-normalized embeddings; cosine score. | Measured ~28 ms per 1.5 s on one core; Apache-2.0; no GPU/MLX dependency. |
| B-D3 | Per-device templates for the same `owner`: puck (`puck-01`), Mac (`mac_mic`), Windows (`win_mic` later); hub chooses template by prompt source. | Avoids microphone domain mismatch; matches per-device reference folder requirement. |
| B-D4 | Key read moment: every puck WS connect (`hello` → server `biometric.read` → puck `biometric.key`), cached for the session; refresh on reconnect, `biometric.updated`/changed hash, power-source/USB transition; lazy fallback before prompt start if cache empty; never on WoM/motion. | Matches "лучше при подключении шайбы"; cheap (~3 KB), always fresh. |
| B-D5 | Gate stages: start gate (first ~1.5 s speech), continuous sliding windows (1.5 s every 1 s, reject on 2 consecutive `< threshold − margin`), final check before delivery. | Blocks other speakers before preview/parse; catches speaker change; prevents late takeover. |
| B-D6 | Reject action: finalize as rejected, no ASR text/parse, clear preview, archive audio optionally with `biometric_status=rejected`, notify puck + target client. | User requirement "голос должен не парситься"; keeps audio history. |
| B-D7 | Fail-open default when template/model missing/invalid; configurable `fail_closed`. | Avoids lockout; explicit lock is opt-in. |
| B-D8 | Enrollment prompt Russian, 3 takes × ~6–10 s recommended (centroid); MVP may accept 1 take. Text-independent model: no need to repeat phrase during dictation. | Robustness vs speed; phoneme coverage. |
| B-D9 | Storage: puck internal LittleFS `/biometric/owner.vp` (atomic write, SHA-256); TF staging `/voiceinput/biometric/`; Mac `~/Library/Application Support/com.alex.voiceinput.mac/biometric/`; server `$DATA/biometric/` + SQLite metadata; Windows `%APPDATA%\com.alex.voiceinput\biometric\` later. | Per-device reference folders + robust key storage. |
| B-D10 | Threshold placeholders: cosine 0.40, reject margin 0.05, window 1500 ms, hop 1000 ms, min speech 600 ms; calibrated in B6. | Research sanity data; must be tuned on owner/impostor data. |
| B-D11 | Enrollment media: TF/microSD card in the board's TF slot (USB-C is native Serial/JTAG; USB stick via OTG is out of scope). | Hardware reality (PINMAP Rev1.1/BSP). |

---

## 3. Architecture overview

```mermaid
flowchart LR
  subgraph Puck["ESP32-S3 puck"]
    PM[Puck mic ES7210 stereo 16k]
    PU[Puck UI LVGL + red-cross animation]
    PK[Internal flash: /biometric/owner.vp key]
    TF[TF/microSD: /voiceinput/biometric/ staging]
  end
  subgraph Mac["MacBook Pro M1 Pro (hub)"]
    SRV[voice-input-server\nWS/HTTP + biometric core]
    EMB[CAM++ ONNX embedder\nfbank80+CMVN, cosine]
    REG[Registry: $DATA/biometric + SQLite]
    ASR[MLX TinyASR]
  end
  subgraph Client["macOS client VoiceInput.app"]
    UI[Voice Lock settings tab + HUD]
    FOLDER[biometric/ reference.wav + voiceprint.json]
  end
  PM -->|WS PCM stereo 16k| SRV
  SRV -->|ASR| ASR
  SRV -->|biometric.read/key at hello| PK
  SRV -->|biometric.result rejected| PU
  EMB <--> SRV
  SRV <--> REG
  TF -.->|offline enrollment WAV + key transfer| SRV
  FOLDER <-->|enroll HTTP / template metadata| SRV
  SRV -->|biometric.result| UI
```

Key idea: audio always flows through the hub. The puck key lives on the puck and is pulled by the hub at connect; the Mac/Windows template lives in its local folder and is registered with the hub at enrollment; verification decisions are made once on the hub and broadcast to the source device's UI.

---

## 4. Per-device folders, files and formats

### 4.1 Canonical voiceprint file `voiceprint.json`

```json
{
  "schema": 1,
  "voiceprint_id": "vp_019b2c8e-... (UUID v7)",
  "speaker": "owner",
  "source": {
    "kind": "puck",                // "puck" | "mac_mic" | "win_mic"
    "device_id": "puck-01",       // puck device_id, or client_id for mac/win
    "hardware": "waveshare_esp32s3_lcd185b"
  },
  "model": {
    "name": "campplus_voxceleb",
    "version": "v1",
    "dim": 512,
    "preprocessing": "fbank80_kaldi+cmvn",
    "sha256": "<sha256 of the pinned ONNX file>"
  },
  "embedding": {
    "encoding": "float32_le_base64",
    "data": "<base64 of 2048 bytes, L2-normalized>"
  },
  "threshold": 0.40,
  "enrolled_at_ms": 1767225600000,
  "takes": 3,
  "audio_sha256": ["<sha256 take1.wav>", "..."],
  "checksum_sha256": "<sha256 over canonical fields: schema|voiceprint_id|speaker|source.kind|source.device_id|model.name|model.version|model.dim|model.preprocessing|model.sha256|embedding.data|threshold|enrolled_at_ms|takes>"
}
```

Rules:
- Embedding bytes are little-endian IEEE 754 float32, 512 values, L2 norm 1.0 (tolerance 1e-3); hub rejects NaN/Inf/wrong dim/norm ≈ 0/checksum mismatch.
- `checksum_sha256` is computed over the canonical UTF-8 string above (fields joined with `|`, fixed order); puck only needs to parse metadata and verify the checksum over the known byte layout — it never compares embeddings.
- Size: raw 2048 B → base64 2732 chars; whole JSON ≈ 3.2 KB.
- Key read over WS carries the same fields (compact: only what puck stores; hub validates); file on puck may be the exact JSON or a compact binary wrapper (recommended: JSON for debuggability/simplicity, written atomically).

### 4.2 Puck storage

| Path | Content |
|---|---|
| Internal flash (LittleFS data partition, e.g., 512 KB) `/biometric/owner.vp` | Imported `voiceprint.json` for `owner`, ownership 0600-equivalent (FS ACL not applicable; integrity via checksum); atomic write `owner.tmp` → fsync → rename |
| Internal NVS | Small flags/status only (e.g., `biometric_enrolled=true`, `voiceprint_id`, `voiceprint_sha256` cache); avoid storing the full 3 KB blob in NVS |
| TF card `/voiceinput/biometric/enroll.json` | Enrollment manifest: schema, device_id, hardware, source=`puck`, prompt_id, prompt_text (Russian), started_at_ms, takes: `[{file:"take1.wav", sha256, duration_ms}]`, model hint |
| TF card `/voiceinput/biometric/takeN.wav` | Stereo 16 kHz PCM16 (MIC1 L / MIC2 R), same as live puck stream; WAV header standard PCM; ~640 KB per 10 s; streamed to disk in 4–16 KB chunks |
| TF card `/voiceinput/biometric/voiceprint.json` | Output of Mac analysis, placed beside takes for import; puck imports, validates, optionally keeps as backup |

TF card requirements: FAT32, ASCII names, `/sdcard` mount via SDMMC 4-bit (CLK 15, CMD 14, D0 16, D1 17, D2 12, D3 13); safe unmount (`esp_vfs_fat_sdcard_unmount`) before showing "remove card"; atomic write via temp file + rename; fsync before unmount. Enrollment is recommended on USB power; card writes happen on awake screen-on state.

### 4.3 macOS client folder

`~/Library/Application Support/com.alex.voiceinput.mac/biometric/`:
- `reference.wav` — original native-quality enrollment recording (48 kHz mono PCM16/float as captured; keep best take or concatenated takes; user-deletable);
- `takeN.wav` optional per-take if multiple; 
- `voiceprint.json` — canonical template returned by hub (same schema, `source.kind="mac_mic"`, `device_id=client_id`);
- `meta.json` optional UI state (threshold override, enabled flag).

### 4.4 Windows client folder (later)

`%APPDATA%\com.alex.voiceinput\biometric\` — same layout; `source.kind="win_mic"`; recorded via WASAPI, uploaded to hub HTTP enroll endpoint.

### 4.5 Hub server registry

- `$DATA/biometric/voiceprints/<voiceprint_id>.json` canonical copies; index in SQLite table `voiceprints` (see §8.4); `$DATA/biometric/enroll/<voiceprint_id>/takeN.wav` reference audio (optional retention, user-deletable);
- `$DATA/models/biometric/campplus_voxceleb_v1.onnx` + `manifest.json` entry (repo `Wespeaker/wespeaker-voxceleb-campplus`, revision pinned, file sha256, license Apache-2.0);
- `$DATA/biometric/tokens` not needed.

---

## 5. Enrollment workflows

### 5.1 Puck offline TF-card flow (canonical)

1. **Prepare**: hub model downloaded (install/update script or on first server start); user copies nothing manually.
2. **Puck menu**: user opens "Голос" / Voice Lock enrollment item (gesture defined in firmware plan: e.g., touch menu button; long-press center is reserved for power/sleep rules — define in `04-ui-touch-zones.md`). Screen shows Russian prompt text and "Нажмите, чтобы записать" (tap center) + take counter (1/3).
3. **Record takes**: for each take, puck records ~8–10 s stereo 16 kHz PCM16 (or until tap stop after ≥3 s), streams WAV to TF `/voiceinput/biometric/takeN.wav`; displays progress/level; on finish writes manifest `enroll.json`. Minimum total ≥3 s speech; recommended 3 takes.
4. **Done screen**: "Готово. Извлеките карту памяти." (safe unmount first).
5. **Analyze on MacBook**: card into Mac. Either:
   - Server running: `voice-input-server biometric analyze --card /Volumes/TF --source puck --device-id puck-01` (CLI calls the same analysis library; writes `voiceprint.json` to the card), or the Mac client can expose a "Analyze TF card" helper; or
   - HTTP: user opens Mac client Voice Lock tab → "Импортировать с TF-карты" (select folder) → client uploads takes to hub `POST /api/v1/biometric/enroll` → hub computes template and returns `voiceprint.json`; client writes it to the card folder. Recommended UX: one button in the Mac tab; CLI remains for headless use.
   
   Preprocessing for puck audio must match live: stereo → server's beamforming (`select_mic1`/`delay_and_sum`/`select_best` policy) → mono 16 kHz; then fbank/CMVN/embedding. Centroid: L2-normalize each take embedding, average, L2-normalize again; `takes` count recorded; threshold from config (0.40 placeholder).
6. **Import to puck**: card back into puck → enrollment screen (or auto-check when card mounted with `voiceprint.json`) → "Найден отпечаток. Привязать голос?" → validate schema/model/dim/sha; copy to `/biometric/owner.vp`; show "Голос привязан ✓"; mark `biometric_enrolled=true`; optionally delete staging files or keep backup.
7. **Connect**: puck sends `hello` with `capabilities.biometric {enrolled:true, voiceprint_id, scheme, checksum}`; hub requests full key; verification active.

### 5.2 Puck online enrollment shortcut (optional, recommended)

When the puck is online over Wi-Fi, the same enrollment session can upload `enroll.json` + takes to the hub (WS JSON with base64 chunks or HTTP multipart via mTLS-less LAN using puck token) within the existing session; hub computes template and returns `biometric.key.set` (same JSON) to puck; puck validates/imports exactly like the TF path. TF-card flow remains the offline fallback. Implementation can reuse the TF enrollment UI.

### 5.3 macOS client tab enrollment

- Settings → **Voice Lock** tab:
  - Status card: model ready/not downloaded, template present for this Mac, voiceprint id, enrolled date, threshold, lock enabled toggle, fail-open/closed indicator.
  - Prompt text (Russian, shared prompt set from hub config so puck and Mac can use the same phrases).
  - **Record**: button starts capture from the configured microphone; countdown ~8–10 s with live level meter; take counter (1/3); "Stop" allowed after 3 s; take can be re-recorded; playback button for each take.
  - **Compute & enable**: uploads takes (native 48 kHz) via `POST /api/v1/biometric/enroll` (Bearer `client_token`, multipart WAV + metadata `source=mac_mic`, `client_id`); hub resamples 48→16 kHz mono, computes centroid template, stores registry, returns `voiceprint.json`; client writes `reference.wav` + `voiceprint.json` into its folder; WS receives `biometric.enrolled` / next `hello` carries capability.
  - **Test voice**: record 3–5 s → upload `POST /api/v1/biometric/verify` → show score vs threshold (verified/uncertain/rejected) for calibration.
  - **Delete**: removes local folder template and calls `DELETE /api/v1/biometric/voiceprints/{id}` (or local disable); hub updates registry.
  - **Reveal folder** button (opens Finder path).
- Enrollment can also import a TF card folder (uploads the puck takes, source=`puck`, device_id=`puck-01`, writes `voiceprint.json` back to card) — one-click replacement for CLI step in §5.1.
- UI/TS: settings frontend is minimal; add a new tab/section using existing Tauri command/event pattern (`commands.rs`, `state.rs`); all logic in Rust.

### 5.4 Windows client tab (future parity)

Same tab layout; `source=win_mic`; folder `%APPDATA%\com.alex.voiceinput\biometric\`; uploads via hub HTTP; receives `biometric.result` via WS; clears preview/HUD red cross. No model in client.

---

## 6. Connection-time key exchange and caching

### 6.1 Sequence (puck connect)

```mermaid
sequenceDiagram
  participant P as Puck
  participant S as Hub server
  P->>S: WS connect + hello {capabilities.biometric:{enrolled,voiceprint_id,scheme,checksum}}
  S->>S: hello_ok (with biometric:{required/policy})
  alt capabilities.biometric.enrolled
    S->>P: biometric.read {request_id, slot:"owner"}
    P->>S: biometric.key {present:true, voiceprint: voiceprint.json payload}
    S->>S: validate dim/norm/model/checksum; cache key for session
  else not enrolled
    S->>S: cache absent; policy fail-open (or fail-closed if configured)
  end
  P->>S: audio.begin / frames ...
  S->>S: on prompt start: gate embeddings vs cached template
  S->>P: biometric.result {prompt_id, status:"rejected", score, threshold, animation:"red_cross"}
```

### 6.2 Rules

- **Primary read**: immediately after `hello_ok` on every WS connection (boot, wake, Wi-Fi reconnect). Request is idempotent with `request_id`; timeout ~300 ms; on timeout/missing → fail-open + `biometric.status` note.
- **Cache**: per puck connection/session: keyed by `device_id`; stored only in RAM (embedding vector + id/checksum). Replaced on reconnect or if `hello` reports a different `voiceprint_id`/`checksum`.
- **Refresh triggers**: `biometric.updated` notification (if puck imports/replaces key while connected; optional message `biometric.updated {voiceprint_id, checksum}` → hub re-issues `biometric.read`); USB/charging power-source change → optional re-read (cheap); lazy re-read before prompt start if no cache.
- **Not used**: WoM/accelerometer wake (not identity-related), periodic polling.
- **Mac/Windows/Mac-builtin**: template metadata comes from `hello` capability; hub loads canonical template from registry (keyed by `client_id`/source `mac_mic`); if client folder exists but hub registry missing (server reinstalled), client uploads/registers its local `voiceprint.json` at `hello` or via HTTP `PUT /api/v1/biometric/voiceprints` (recommended: `hello` includes metadata; hub requests template upload if missing). This makes the per-device folder the portable backup.
- **Puck key ownership**: the key on puck is authoritative for puck source; hub registry is a mirror for API/status/recovery (copied at import/read). If user deletes Mac folder, puck still works.

---

## 7. Runtime verification and rejection behavior

### 7.1 Gate state machine (per prompt)

States: `Idle` → `CollectingStart` (buffering speech until ≥1.2 s or min speech) → `StartCheck` (embedding) → `Verified` (ASR preview/delivery allowed) / `Rejected` (abort); while `Verified`: `Monitoring` (sliding windows) → `Rejected` on 2 consecutive misses; before delivery: `FinalCheck` → `Verified` → deliver, or `Rejected` → no delivery.

- Input audio: mono 16 kHz after hub BF (puck) or client resample; use VAD/energy trimming to select speech-only samples; keep ≤2 s rolling buffer for windows; for final check collect up to last 5 s speech (or whole prompt if shorter, capped 5 s).
- Window scoring: `score = dot(normalize(embedding(window)), template)`. Accept when `score >= threshold`; reject when `score < threshold − margin`. Config: `threshold=0.40`, `margin=0.05`, `window_ms=1500`, `hop_ms=1000`, `min_speech_ms=600`, `start_check_ms=1200`, `consecutive_rejects=2`, `final_window_ms=5000`.
- At start: if strict gating enabled, withhold preview until `StartCheck` passes (ASR can run so buffered audio is not lost); total user-visible delay = ~1.2–1.5 s speech + ~28 ms. Optional config `strict_start_gate=true` default; a `lenient` mode lets preview flow and clears it on reject.
- On rejection:
  1. Hub stops/ignores ASR for this prompt, does not run final pass or discards its result (no text stored/delivered); clears/prepares `recording.finalized` with `status="failed"`, `error.code="voiceprint_rejected"` (new error code; see §8.3), `truncated` per existing semantics.
  2. Archive audio policy: keep FLAC/WAV in user archive (recommended), `biometric_status="rejected"`, `biometric_score` stored; daily transcriptions line `[не распознано: voiceprint_rejected]` (reuses failed-prompt format); optional config `archive_rejected=true`.
  3. Send `biometric.result {prompt_id, status:"rejected", score, threshold, reason:"below_threshold"|"invalid_template"|"no_speech", animation:"red_cross", at_ms}` to puck (if source is puck) and to target client(s) (HUD).
  4. Puck UI: keep recording/processing animation running, overlay red-cross animation (e.g., 2 s pulse/fade) + optional short Russian label "Чужой голос" (or icon only per user request); stop recording immediately (puck sends audio.end/await finalized as existing flow); screen returns to idle/unlocked status.
  5. Mac/Windows client UI: clear live preview (call existing `clear_live_preview` path), show HUD/toast red cross "Голос не распознан" ~2 s, no insertion, no text.ack? Prompt finalized failed so existing failed handling applies; ensure client does not insert old preview.
- On `verified`: optional `biometric.result verified` (avoid noisy messages; could send only rejection + include status in finalized/state). For transparency send `biometric.result` with final status once (puck can show small lock icon), config `send_verified_result=true/false` default false except status.
- Commands stream: run start gate only after start command detected (window includes command phrase + next speech); no verification on idle listening; avoids CPU/energy waste and false alarms on background speech.

### 7.2 Policy matrix

| Situation | Behavior (default fail-open) |
|---|---|
| Template present + model ready | Gate active for that source; reject if score below rules |
| No template for source (never enrolled) | Lock off; dictation normal; UI shows unlocked icon |
| Template invalid/checksum mismatch on puck | Hub logs, treats as absent, requests re-enroll hint; fail-open; `biometric.result reason=invalid_template` on next prompt |
| Model missing/not downloaded | Biometric disabled; dictation normal; `/api/v1/status` shows `biometric.ready=false` |
| `biometric.enabled=false` in config or UI toggle off | No gate; key still stored |
| `fail_closed=true` + no template on puck | Prompt rejected with reason `voiceprint_required` (only if explicitly configured) |
| Prompt shorter than min speech | Single final check; if score ≥ threshold → pass; in uncertainty band → pass (fail-open default) or reject if `fail_closed` |
| Backend error/timeout in embedder | Fail-open + log; never crash audio pipeline (timeout 500 ms per window) |

### 7.3 State/UI events

- Hub maintains per-source biometric state: `{enabled, template_present, voiceprint_id, last_score, last_result, updated_at_ms}` exposed in `/api/v1/status` and `state`/`hello_ok` optional fields.
- Puck UI states: `Locked` (key present, icon), `Unlocked` (no key), `Checking` (optional during start gate), `Rejected` (red cross animation). Enrollment UI separate (`EnrollPrompt`, `EnrollRecording`, `EnrollSaving`, `EnrollImport`, `EnrollDone`).
- Mac client UI: Voice Lock tab statuses + HUD red-cross/verified; tray tooltip optional lock indicator.

---

## 8. Protocol, HTTP API and CLI additions

All protocol additions are optional fields/messages within protocol v1 (backwards compatible; unknown fields/types ignored per protocol rules); update `план работы/protocol/03-ws-messages.md`, `04-http-api.md`, `05-errors-conventions.md`, the Rust crate and C++ codec + golden fixtures.

### 8.1 WS messages

**Client/Puck `hello` capability (optional field)**
```json
"capabilities": {
  "audio_capture": true, "archive_upload": true, "injection": true, "hotkey_ptt": true,
  "biometric": {
    "supported": true,
    "enrolled": true,
    "voiceprint_id": "vp_...",
    "scheme": "campplus_voxceleb_v1",
    "dim": 512,
    "checksum": "<sha256>"
  }
}
```
Server `hello_ok` optional `biometric: {enabled: true, policy: "fail_open", read_key: true, threshold: 0.40, model_ready: true}`.

**Server → puck `biometric.read`**
```json
{"v":1,"type":"biometric.read","request_id":"req-...","ts_ms":...,"payload":{"slot":"owner"}}
```

**Puck → server `biometric.key`**
```json
{"v":1,"type":"biometric.key","request_id":"req-...","ts_ms":...,"payload":{
  "present": true,
  "voiceprint": { /* same fields as voiceprint.json, schema 1 */ }
}}
```
or `{"present": false}` if none. Hub validates; invalid returns `error` with code `voiceprint_invalid` (or silently fail-open + log; respond with `biometric.key_ack` optional).

**Server → puck `biometric.key.set`** (online enrollment shortcut, optional): payload `{voiceprint: {...}}`; puck validates + imports, replies `biometric.key.set_ack {ok:true}` or `error`.

**Server → puck / target client `biometric.result`**
```json
{"v":1,"type":"biometric.result","ts_ms":...,"payload":{
  "prompt_id": "uuid",
  "status": "rejected",            // "verified" | "rejected" | "uncertain" | "disabled"
  "score": 0.21,
  "threshold": 0.40,
  "stage": "start_gate",           // "start_gate" | "monitor" | "final"
  "reason": "below_threshold",     // "below_threshold" | "invalid_template" | "no_speech" | "voiceprint_required" | null
  "animation": "red_cross",        // puck only (client may ignore)
  "at_ms": 1767225600000
}}
```
`biometric.updated` (puck → server after key import/replacement): `{voiceprint_id, checksum}` triggers re-read if connected.

### 8.2 HTTP API additions

| Method/Path | Purpose |
|---|---|
| `POST /api/v1/biometric/enroll` | Multipart: 1–3 WAV files (any sample rate/channels; server resamples/beamforms as needed per `source`) + fields `source` (`puck|mac_mic|win_mic`), `device_id`/`client_id`, `speaker=owner`, optional prompt metadata. Returns `voiceprint.json` (201). Auth: `client_token` (or `puck_token` for online puck upload) |
| `POST /api/v1/biometric/verify` | Multipart WAV + optional `voiceprint_id`/`source` → `{status, score, threshold, model, voiceprint_id}` (test/calibration) |
| `GET /api/v1/biometric/voiceprints` | List templates (metadata only, no raw vectors? include metadata) |
| `GET /api/v1/biometric/voiceprints/{id}` | Full `voiceprint.json` (for client restore/backup) |
| `PUT /api/v1/biometric/voiceprints/{id}` | Restore/upload client-local `voiceprint.json` into hub registry (if hub lost registry) |
| `DELETE /api/v1/biometric/voiceprints/{id}` | Delete template (client Delete button; puck key unaffected until re-enroll/delete on device) |
| `GET /api/v1/biometric/config` | Prompt texts, model info, threshold defaults, policy for UI |
| `/api/v1/status` | Add `biometric: {enabled, model_ready, policy, templates:[...], sources:{...}}` |

### 8.3 Error codes and DB fields

- New `ErrorCode` variants: `voiceprint_rejected` (prompt failed due to biometric gate), `voiceprint_invalid` (key blob failed validation), `voiceprint_required` (fail-closed and no template), `biometric_unavailable` (optional, embedder error while fail-closed). Add to `protocol/rust/voiceinput-protocol/src/error.rs`, registry docs, and C++ codec enum mapping; HTTP mapping (422/409 as appropriate; likely `voiceprint_invalid` 422).
- SQLite migration: `prompts.biometric_status TEXT` (`verified|rejected|not_checked|disabled|NULL`), `prompts.biometric_score REAL`, optional `prompts.biometric_stage TEXT`; table `voiceprints (voiceprint_id TEXT PK, speaker TEXT, source_kind TEXT, device_id TEXT, model TEXT, model_sha256 TEXT, dim INTEGER, embedding BLOB, threshold REAL, enrolled_at_ms INTEGER, checksum TEXT, active INTEGER DEFAULT 1)`. Prompt API/`PromptDto` add optional biometric fields (protocol crate update; backward compatible).

### 8.4 CLI additions

`voice-input-server biometric` subcommands:
- `analyze --card <mount> [--source puck --device-id puck-01]` → reads `/voiceinput/biometric/enroll.json` + takes, writes `voiceprint.json` on card (offline TF workflow; works even if server not running, using the same crate/model; load config/model paths from `$DATA`).
- `enroll --wav a.wav [--wav b.wav ...] --source mac_mic --device-id <client_id> --out voiceprint.json` → compute template offline.
- `verify --template voiceprint.json --wav test.wav` → print score/decision.
- `show --template voiceprint.json` → metadata summary (never print raw vector unless `--print-embedding` debug).
- `model fetch` optional to download/verify pinned ONNX (or server startup auto-checks with manifest).

---

## 9. Component design and GoF roles

### 9.1 Server (Rust, `server/src/biometric/`)

Small modules with single responsibility; traits for Strategy/Adapter; no global mutable state (injected into `AppState`).

| Module/type | Role | Responsibility |
|---|---|---|
| `model.rs` / `ModelManifest` | Value/Repository | Pinned model path, SHA-256, version, dim, preprocessing id; verify file on startup |
| `fbank.rs` | Pure function/Adapter | Kaldi-compatible 80-dim fbank + CMVN from mono f32 16 kHz; parity tests with Python reference |
| `embedder.rs` — `trait SpeakerEmbedder` | **Strategy/Adapter** | `embed(&AudioWindow) -> Result<Embedding>`; `OnnxCampplusEmbedder` (`ort`, single worker thread/actor via channel; timeout 500 ms; `MockEmbedder` for tests) |
| `template.rs` | Value objects | `Voiceprint` struct, validation (finite, dim, norm, checksum), centroid computation from takes, base64 codec, canonical checksum |
| `store.rs` — `VoiceprintRepository` | **Repository** | Atomic file store `$DATA/biometric/voiceprints/*.json` + SQLite metadata; load/put/delete/list; registry mirror |
| `policy.rs` — `trait BiometricPolicy` | **Strategy** | `FailOpenPolicy` / `FailClosedPolicy`, threshold/margin/window config, decision mapping (`Verified/Rejected/Uncertain/Disabled`) |
| `gate.rs` — `BiometricGate` | **State** | Per-prompt state machine (Idle→CollectingStart→StartCheck→Verified→Monitoring→FinalCheck→Rejected/Done); consumes speech windows, emits `GateEvent` |
| `source.rs` | Observer wiring | Per-source template binding (puck cached key / mac_mic registry / win_mic); handles `biometric.read/key` exchange, validation, caching |
| `events.rs` | **Observer** | Hub emits `BiometricResult` to WS routing (puck + target client) and updates status/DB |
| `http.rs` (in `http_api.rs`) | Facade endpoint handlers | Enroll/verify/list/get/put/delete/config |
| `cli.rs` | Command | `voice-input-server biometric …` subcommands |

Integration points:
- `engine/feed.rs` / `audio` pipeline: tap speech frames/mono 16 kHz into the gate (ring buffer ≤2 s per active prompt; only when biometric enabled/template present); no blocking in audio tasks — feed to dedicated biometric worker via bounded channel.
- Prompt lifecycle (`recording.started` / command start / button or hotkey): initialize gate; on reject: cancel/ignore ASR result and finalize with `voiceprint_rejected` (`engine/finalize.rs`, `routing`, `archive/userdir`).
- `ws.rs`: handle `biometric.key`/`updated`/`key.set_ack` messages; send `biometric.read`/`result`/`key.set`.
- `routing.rs`: route `biometric.result` to puck source and target client; include in `state`/`status`.
- `config.rs`: `[biometric]` section.
- `state.rs`: `BiometricRuntime` (model ready, templates, per-source state).
- `models.rs`/`db`: migration and prompt columns.
- Tests: fbank parity, embedding parity, template validation/checksum, centroid, policy matrix, gate state machine, protocol fixtures, mock-flow e2e (same/diff speaker fixtures, rejection no text, red-cross event).

### 9.2 macOS client (Tauri 2, Rust+TS)

- Rust modules: `biometric.rs` (folder layout, record/upload orchestration, template save/delete, local state), additions to `commands.rs` (Tauri commands: `biometric_status`, `biometric_record_start/stop`, `biometric_enroll`, `biometric_test`, `biometric_delete`, `biometric_import_card`, `biometric_reveal_folder`), `state.rs` (Voice Lock UI state pushed via `client://state`), `ws.rs`/`app.rs` (hello capability metadata, `biometric.result` handling → clear preview/HUD, `biometric.enrolled` status), `config.rs` (enabled flag/threshold override optional), UI `src/main.ts` settings tab markup/styles (new "Voice Lock" section in settings window; HUD red cross overlay reuse existing HUD window with new mode/icon).
- Behavior: on `biometric.result rejected` for own prompt: call `clear_live_preview` if preview shown, mark state, show HUD red cross for ~2 s, ignore later preview; ensure no final text insertion (final arrives failed/cancelled path).
- Tests: Rust unit tests for folder write/atomic, template JSON parsing/validation, import-card metadata, rejection-clears-preview state machine with mocks; existing 101 tests stay green; `cargo fmt/clippy`, `npm run build`.
- Enrollment recording uses existing capture path (native 48 kHz mono) or a dedicated lightweight recorder; upload streaming to HTTP (multipart) with Bearer token; no token logging.

### 9.3 Puck firmware (C++17, planned components; integrate into `план работы/device_s3/`)

New component `puck_biometric` (thin; C interface only at BSP/FATFS boundary) + hooks in `puck_ui`, `puck_net`, `puck_power`/storage:
| Class | GoF role | Responsibility |
|---|---|---|
| `IKeyStore` (`LittleFsKeyStore`, `TfCardStagingStore`) | **Strategy / Adapter** | Persist/read/validate `/biometric/owner.vp`, TF staging files, atomic writes, checksum (mbedTLS) |
| `KeyValidator` | Chain of responsibility/Pure | Schema/model/dim/base64/checksum validation of imported `voiceprint.json` |
| `EnrollmentSession` | **State** | Idle → Prompt → Recording → Saving → WaitCard/Import → Done/Error; drives UI prompts and recorder |
| `WavFileWriter` | Builder/Adapter | Streaming PCM16 WAV header + chunks to TF file, fsync/unmount |
| `BiometricProtocolAdapter` | **Adapter** | Encode/decode `biometric.read`, `biometric.key`, `biometric.key.set`, `biometric.result` JSON via cJSON RAII |
| `BiometricUiController` | **Observer** | Listens for gate results/import events, drives LVGL red-cross overlay animation, lock icons, enrollment screens |
| `BiometricService` | **Facade** | Coordinates session, stores, protocol, UI; no god-object: delegates to small collaborators |

Integration: `puck_net` handles new messages in existing WS dispatcher; key cache in RAM + NVS hash; `hello` capability fields; `puck_ui` new screens (enrollment prompt/record/done/import; red-cross overlay on normal animation; lock/unlock status icon); `puck_power` policy: recommend enrollment on USB, TF writes while awake; no audio path changes needed beyond existing stereo recording reused for enrollment (disable network streaming during local enrollment or allow parallel if bandwidth/TF fine — simplest: enrollment pauses normal commands capture for the ~10 s session, screen on).

Host tests in `device_s3/firmware/tests` (PC): JSON codecs against `protocol/fixtures/v1/biometric_*.json`, checksum validation, key import/atomic logic, WAV writer bytes, enrollment state machine, red-cross overlay state transitions; on-device checks: TF mount/write/read, WAV playback on Mac valid, key import persists across reboot/sleep, WS exchange, screen animation visible, no regression in audio streaming/commands. Follow `device_s3/ЗОЛОТАЯ_ФИЧА.md` and `device_s3/AGENTS.md` order when implementing firmware.

Memory/priority budgets: enrollment session runs in UI/main context or a low-priority task; file IO chunks 4–16 KB; no PSRAM blow-up (stream to TF; optional 1–2 MB allow for recording if needed); keep audio task priority untouched. LittleFS partition addition to `partitions.csv` (OTA-compatible layout maintained).

### 9.4 Windows client (future, same contract)

Parity modules in `windows-client/src-tauri/src/biometric.rs`: folder `%APPDATA%\...`, Voice Lock tab UI, WASAPI recording upload, `biometric.result` HUD clear preview; no model. Add protocol capability in hello; tests later.

---

## 10. Configuration (`server $DATA/config.toml` and client configs)

Server `[biometric]` defaults:
```toml
[biometric]
enabled = true
model = "campplus_voxceleb_v1"          # manifest entry in $DATA/models/biometric/manifest.json
policy = "fail_open"                     # "fail_open" | "fail_closed"
threshold = 0.40                         # cosine, placeholder until calibration
reject_margin = 0.05                     # reject if score < threshold - margin
window_ms = 1500
hop_ms = 1000
start_check_ms = 1200
min_speech_ms = 600
consecutive_rejects = 2
final_window_ms = 5000
strict_start_gate = true                 # withhold preview until start check passes
send_verified_result = false
archive_rejected = true
delete_takes_after_enroll = false        # keep reference takes per device folder
enrollment_takes = 3                     # recommended; 1 accepted
enrollment_take_seconds = 10
prompt_texts = [
  "Сегодня я проверяю голосовую блокировку шайбы и читаю этот текст спокойно и отчётливо.",
  "Мой голос должен звучать без спешки, чтобы система точно запомнила его характеристики.",
  "Я говорю обычным голосом, держу шайбу рядом с собой и читаю каждое слово до конца."
]
```
Client config additions: `biometric.enabled=true`, optional `threshold_override`, prompt texts from hub `/api/v1/biometric/config`; folder path derived from app data dir.

---

## 11. Milestones (implementation plan)

| Milestone | Scope | Deliverables / DoD |
|---|---|---|
| **B0 — Research** (done) | Benchmark, landscape, architecture, this report/plan | Docs in `Biometric log/`; user decisions on open questions |
| **B1 — Contracts** | Protocol messages/fixtures, schemas (`voiceprint.json`, TF `enroll.json`), error codes, config; update `план работы/protocol`, `server`, `device_s3`, `mac-client` plans + knowledge | Protocol crate changes + golden fixtures (`biometric.read/key/result/key.set`), C++ parity spec in `протокол.md`/plans; tests green (`cargo test`), clippy/fmt; plan/knowledge updated before code |
| **B2 — Server biometric core** | Model download/pin manifest; Rust fbank + CMVN (parity with Python reference); `ort` embedder + Mock; template validation/centroid/checksum; repository; CLI `biometric analyze/enroll/verify/show`; HTTP endpoints; tests incl. Python-vs-Rust parity vectors | Unit + integration tests; measured Rust RSS/latency recorded; model manifest with SHA-256 and license notice |
| **B3 — Hub gating integration** | Gate state machine hooked into prompt audio; policy; reject finalization (`voiceprint_rejected`, no text); DB migration (biometric prompt columns + voiceprints table); routing events to puck/target; status fields; mock-flow tests with same/diff speaker fixtures; real-model test ignored unless model present | Existing 93 server tests still green + new tests; e2e mock: same speaker delivered, impostor rejected with `biometric.result` and no text; `recording.finalized` failed code |
| **B4 — macOS client** | Voice Lock settings tab, record/upload/enroll/test/delete/reveal; local folder; hello capability + template restore; reject handling (clear preview + HUD red cross); TF-card import helper; UI build | Existing 101 tests + new tests; `npm run build`; live integration with real server (manual/automatic where possible); docs/plans updated |
| **B5 — Puck firmware** (after firmware base P0–P4 available; coordinate with puck plan) | `puck_biometric` component; TF mount + staging; enrollment UI screens + WAV to TF; key import/validate/persist; WS `biometric.read/key/key.set/updated`; red-cross overlay animation; lock icon | Host tests + on-device checklist (TF R/W, import persists across reboot, WS exchange, animation screenshot/observation, audio regression check); firmware plan docs updated |
| **B6 — Calibration & polish** | Real-voice calibration on puck + Mac (owner/impostor/noise/distance), threshold update; 3-take centroid verification; docs/knowledge/session memory; Windows parity contract ready | Calibration table (scores/FRR/FAR) in `Biometric log/` or `знания/`; defaults finalized; memory entry. Optional later: online enrollment UX polish, Windows tab, anti-spoofing challenge |

Dependencies: B4 can run parallel to B2/B3 using mock endpoints; B5 depends on puck firmware base (not yet implemented — fits natural order if biometric hooks planned before firmware UI/network work). Recommended order: B1 → B2 → B3 → B4 → B5 → B6.

---

## 12. Test plan and acceptance criteria

### Unit/contract tests
- Protocol crate: serialization/deserialization/golden fixtures for biometric messages, unknown-field tolerance, error codes; C++ host tests parse same fixtures.
- Template: base64, float32 LE, norm, finite checks, checksum determinism, tamper rejection, centroid (normalize→mean→normalize), empty/invalid takes.
- Fbank/embedder: Python reference vectors for fixed WAVs; Rust embedding cosine ≥0.999 vs Python and/or max abs diff tolerance; determinism; timeout path → fail-open; MockEmbedder for flows.
- Gate state machine: start gate pass/reject, monitoring consecutive rejects, final reject, uncertain band, short prompt, disabled/no-template, fail-closed, invalid template, speaker-change scenario fixtures.
- Policy matrix (§7.2) as table-driven tests.

### Integration/e2e (server mock flows)
- Puck flow: hello with enrolled capability → server `biometric.read` → puck replies key → commands start → same-speaker fixture audio passes (text delivered normally) / different-speaker fixture rejected (no text, `recording.finalized failed voiceprint_rejected`, `biometric.result rejected animation=red_cross`).
- Mac client flow: enroll via HTTP (fixture WAV) → template stored/returned → hello capability → prompt with mac_mic audio same/diff speaker → reject clears preview (client state test), HUD event emitted.
- TF CLI flow: fixture card folder → `biometric analyze` creates valid `voiceprint.json` with checksum and centroid.
- HTTP tests: auth tokens, multipart limits, invalid audio → 422, delete/get/put, status fields.
- Regression: full existing server suite (93), client suite (101), protocol tests (26) remain green; `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`.

### Acceptance criteria
1. Enrolled puck keyed at connect: server logs `biometric.key loaded` (no raw vector in log); on reconnect after re-enroll, new key is used.
2. Owner prompt on puck: transcript delivered normally; start-gate delay not noticeable beyond ~1.5 s preview start; final text equals pre-biometric behavior (except optional small delay).
3. Impostor prompt on puck: no text inserted/archived as transcript; puck screen shows running animation with red cross; `biometric.result rejected` observed; prompt failed with `voiceprint_rejected`.
4. Mac client tab: can record, compute/enable, test, delete; folder contains `reference.wav` + `voiceprint.json`; on impostor prompt preview cleared, HUD red cross, no insertion; owner prompt works.
5. Missing model/template: dictation unaffected (fail-open), status shows unlocked.
6. Resources on MacBook: added RSS ≤150 MiB, idle CPU ~0%, recording CPU ≤5% of one core, no GPU usage; verified with `ps`/`top` and benchmark.
7. Puck: key file ≤4 KB in internal flash, TF staging works on FAT32, import persists across reboot/sleep, no audio/Wi-Fi regressions, animation visible.
8. Threshold calibrated on owner/impostor recordings; documented FRR/FAR; user can adjust threshold/disable lock.

---

## 13. Risks and mitigations (implementation view)

- Accuracy wins only with calibration; schedule B6 and treat thresholds as config, not hardcoded expectations.
- Preprocessing parity is the top technical risk for B2: keep a Python reference script in repo tests (small, no model weights committed; download in test setup or use precomputed vectors) and assert embedding parity.
- Don't block tokio/audio tasks with ONNX: dedicated OS thread/actor, bounded channel, timeout; if inference stalls, fail-open.
- Rejection UX must not leave stale preview: reuse explicit clear-preview path and test with client state mocks; server stops sending preview after reject.
- TF card removal during write: unmount/fsync flow on screen; write-to-temp then rename; detect missing card gracefully (enrollment screen error).
- Firmware base not yet built: integrate biometric hooks into the puck plan before implementation; keep component small and testable on host.
- Protocol compatibility: all new fields optional; older puck/client ignore them; golden fixtures updated; C++ codec must tolerate unknown fields.
- Privacy: no embedding/audio in logs; reference folders user-deletable; tokens redacted (existing logging conventions).

---

## 14. Out of scope / future phases

- Anti-spoofing (AASIST-style model, replay detection) and randomized prompt challenge verified by TinyASR word timestamps.
- Multi-profile identification ("who is speaking" with several enrolled people), per-profile thresholds.
- On-device puck verification (tiny ESP-DL/TFLM model) for offline/no-hub operation.
- Cross-device score normalization/AS-norm and automatic threshold adaptation.
- USB-A flash drive support via USB-C OTG host mode.
- Windows client UI/implementation (contract defined here; add alongside Windows client work).
- Encrypted template storage / device-bound keys / biometric template protection scheme.
