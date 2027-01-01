# PART 3/3 — IMPLEMENTATION PLAN §8–§16 + SETTINGS UI ANALYSIS (VoiceInput Voice Lock)

_Part 3 of 3. Sections 8–16 continue the implementation plan whose sections 1–7 were in Part 2._

---

## REVIEW CONTEXT ANCHOR (self-contained summary for a fresh GLM session)

_You have no previous-session memory. This anchor plus the HANDOFF from Pass 2 and Part 3 below are your complete context. Full decisions/storage details are in Part 2 (not attached); this anchor summarizes what §8–§16 rely on._

- **System**: `voice-input-server` hub on MacBook Pro M1 Pro (Rust) receives all audio and runs **CAM++ VoxCeleb 512-d ONNX** verification centrally (CPU ~28 ms per 1.5 s window, model 28 MB Apache-2.0, fbank80+CMVN, cosine). Puck (ESP32-S3R8, LVGL 9.5, QSPI 80 MHz, TF SDMMC 4-bit) streams stereo 16 kHz PCM, stores only the key internally (LittleFS `/biometric/owner.vp`, ~3 KB), renders teleprompter/animations and syncs TF archive via server push-back. macOS Tauri client = Voice Lock UI/control, enrollment teleprompter, key transfer actions, HUD indicator, local `biometric/` folder (reference + `voiceprint.json`). Windows later. UI/prompts Russian; docs/code English.
- **Decisions B-D1..B-D21**: hub verification; CAM++ ONNX; per-device templates by source (`puck`, `mac_mic`, `win_mic`); key read at every WS connect (`hello` → `biometric.read/key`) cached per session; **segment-wise gating** (owner-verified words only; foreign speech not parsed + red animation; owner resumes green; prompt never aborted; sliding windows, threshold 0.40, margin 0.05, window 1500 ms/hop 1000 ms, word filtering by timestamps); **ambient USB**: biometric locks start/stop/auto-enter command phrases (owner-only; idle stranger/owner-without-start-phrase = no screen wake/animation; foreign stop ignored); **button**: press-down wakes screen + starts immediately, short press = toggle until next press, long hold = push-to-talk stop on release, phrases ignored; **battery**: no ambient (`voice_listen_on_battery=false`), WoM significant-motion wake enters PRE_ARMED (codec/pre-roll/Wi-Fi warm, **screen off**, no recording; screen+record only on button; timeout back to sleep); fail-open when key/template missing/invalid; auto-active with valid key; Russian UI; **online enrollment via Wi-Fi teleprompter**: one connected Russian text of 3 sentences read once, live TinyASR alignment + word highlights, embedding -> key stored internally, TF optional; **key stored internal**, TF = FLAC lossless archive mirroring Mac layout + daily `transcriptions.txt` + enrollment reference, delivered by **server push-back queue** (`archive.pending/ack`, HTTP Range, sha256, ledger, pause during prompt, retention until ack); **key transfer** (enroll once on MacBook, transfer vector ~3 KB to puck/device over authenticated WS/HTTP with target confirm, provenance `origin:"transferred"/"adapted"`, parent id, model/sha compatibility, optional short verify ~5–8 s and one-phrase adapt ~8–10 s, full enrollment fallback); **settings/config UI redesign** macOS System Settings style: sidebar + grouped cards/rows, no buttons-as-tabs, Voice Lock + transfer panes, task list in Part 3 UI analysis.
- **Canonical file formats**: `voiceprint.json` schema 1: `voiceprint_id`, `speaker:owner`, `source{kind,device_id,hardware}`, `model{name,version,dim:512,preprocessing,sha256}`, `embedding{encoding:"float32_le_base64",data}` (2048 B, L2-normalized), `threshold`, `enrolled_at_ms`, `takes`, `audio_sha256`, `checksum_sha256` over canonical fields. Puck internal key atomic tmp→fsync→rename; NVS flags only. TF: `/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac`, daily `transcriptions.txt`, `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac`, `/voiceinput/.sync.json` ledger. Hub registry `$DATA/biometric/voiceprints/*.json` + SQLite tables `voiceprints`, `pucks`, `puck_deliveries`, `transfers`; model manifest pinned sha256.
- **Existing protocol v1 context**: WS `/ws/client` and `/ws/puck`, binary 20 ms PCM frames (20-byte header), Bearer role tokens (`client_token`, `puck_token`, `hermes_token`), HTTP API `/api/v1/...` (status, prompts, audio Range/ETag, clients, pucks, config/public), command FSM on live partial snapshots, button events `tap/down/up`. New messages are optional extensions within v1 (unknown fields ignored; golden fixtures + C++ codec parity).
- **Fresh-session rule**: everything you need from Pass 1/Pass 2 is in the HANDOFF block pasted below. Do not refer to "previous chat"; do not assume unseen details beyond this anchor, Part 3 and HANDOFF.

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

# Settings UI analysis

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
