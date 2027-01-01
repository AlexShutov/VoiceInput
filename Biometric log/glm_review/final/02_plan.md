# 02 — Implementation Plan: VoiceInput Biometric Lock ("Voice Lock")

Date: 2027-01-01 (revised after design Q&A; architecture-review changes of PASS 1–3 applied 2027-01-01, see `glm_review/review_pass2.md` for the HANDOFF and §17 below). Status: reviewed plan; defaults marked "to confirm with user" are applied pending confirmation; no code yet. Companion: [`01_research_report.md`](01_research_report.md).
Principles: repo methodology (`знания/методология.md`): Rust server/clients (idiomatic traits/composition, no god-objects), C++17 + explicit GoF patterns for puck firmware; protocol changes via `protocol/` crate + `план работы/protocol/`; plans/knowledge updated before/with code; `cargo fmt/clippy` and tests mandatory.

---

## 1. Goals and non-goals

### Goals
- G1: Owner voiceprint key enrolled online on the puck (live teleprompter, 3 Russian sentences read once) and via the macOS client Voice Lock pane; Windows pane later.
- G2: Puck stores the key as one atomic NVS blob (~3.3 KB `voiceprint.json`); TF card stores all prompt archives from all sources (FLAC lossless, Mac layout) and the enrollment reference recording via server push-back; Mac/Windows keep a local `voiceprint.json` backup; the canonical reference recording lives on the hub.
- G3: Segment-wise biometric gating: only owner-verified speech is parsed/typed; foreign speech shows red animation/HUD and is excluded from text; owner speech resumes parsing and turns animation green. Prompts are never aborted by foreign speech; full audio is archived.
- G4: Ambient commands mode (USB): biometric gates start/stop command phrases by the exact phrase span; idle stranger/owner speech without start phrase causes no screen wake/animation. Button mode: press-down wakes screen + starts immediately (on battery and USB, `button_talk_on_usb=true`); short press = toggle, long hold = push-to-talk (stop on release); phrases inactive; same segment-wise gating. On battery: no ambient listening; WoM pick-up pre-warms audio/pre-roll/Wi-Fi link with screen off until button press; inactivity sleep.
- G5: Hub obtains the puck key by push — the puck sends `biometric.key` right after `hello_ok` (before any audio) and after every key change; hub caches it per session. The lock has explicit states (`biometric.lock`, §7.6): missing/corrupt key, no template, model mismatch or worker failure → fail-open (dictation works on any voice) with a brief notice and a repair path; no permanent lock badges.
- G6: Zero extra work on puck for verification/FLAC coding; hub CPU ONNX (~28 ms/1.5 s window) and ~50–100 MB RSS; puck animations 30 fps baseline (60 fps light micro-animations), verified by stress benchmark.
- G7: Russian UI/prompts (docs/code English); automatic activation when a valid key exists; v1 settings: «Отключить замок на устройстве» (keeps the template) and «Удалить голос» (global unenroll). Until the calibration criteria of B8 are met the lock runs in `advisory` mode (indication only, no filtering/gating), then `enforcing`.
- G8: Key transfer/provisioning: enroll once, transfer voiceprint vector to puck/other device with on-screen/tab confirmation and no text re-reading; manual triggers only (Mac pane, puck menu); optional «Проверить голос» (`biometric.test`).
- G9: Settings/config UI redesigned in macOS System Settings style (see `03_settings_ui_analysis.md`), including Voice Lock and key-transfer controls.

### Non-goals (first version)
- Whole-prompt rejection (replaced by segment-wise gating).
- Replay/voice-cloning anti-spoofing, random challenge (later).
- Multiple owner profiles / identification (schema reserves fields).
- Windows client implementation (contract defined).
- Literal USB-A flash drive via USB-C OTG (TF card is the medium).
- Offline TF-card enrollment without teleprompter (optional fallback later).
- Template adaptation (one-phrase or automatic), automatic transfer offers, automatic restore from a client folder (later, only after B8).
- Lenient "optimistically emit and erase" mode; VAD in the server (energy + ASR word timestamps only); fail-closed policy (reserved).
- Per-device/per-source template deletion (v1: global unenroll only); puck settings screen beyond menu items (lock on/off in the puck menu, delete from the Mac pane); lock indicator icon design, live ticker on puck, button stop timeout tuning (TODO).
- On-device neural matching, template encryption.

---

## 2. Confirmed decisions

| ID | Decision |
|---|---|
| B-D1 | Verification runs centrally in the MacBook hub server; devices store templates/reference audio, render UI and do push-back storage. |
| B-D2 | Model: WeSpeaker CAM++ VoxCeleb 512-d ONNX (7,236,516 params, 29.3 MB, Apache-2.0), pinned by SHA-256; Rust `ort` CPU, version pinned, static linking or `load-dynamic` with an explicit dylib path (decided in B2), one inference thread, single worker; fbank80+CMVN with the preprocessing contract (`preprocessing`, per-source `bf_mode`) recorded in the registry and parity-tested against the Python/WeSpeaker reference (cos ≥0.999); cosine score. |
| B-D3 | Per-device templates for same `owner`: `puck-01`, `mac_mic`, `win_mic` later; hub selects template by prompt source; exactly one **active** template per (owner, source_kind, device_id), all others `superseded`; avoids mic-domain mismatch. |
| B-D4 | Puck key is **pushed** by the puck: `biometric.key` is sent immediately after `hello_ok`, before `audio.begin`/frames (same TCP stream, ordering guaranteed) and again after every key change while connected; `biometric.read` is a single fallback request 1 s after `hello_ok` if no key arrived; no re-read on power transition and no WoM reads (WS opens on button only). Until the key arrives the lock is `pending` (words are not emitted, audio flows), deadline = first window verdict (~1.5 s); no key → fail-open + `biometric.lock{state:"error", reason:"key_unavailable"}`. |
| B-D5 | Verification is **segment-wise** via sliding windows (1500 ms / hop 1000 ms on the recording timeline) with the single mask algorithm of §7.1: no hysteresis for text, strictly ordered (prefix-blocking) emission, prior-based `uncertain` handling, final-pass remasking of boundaries only; foreign speech not parsed; animation green/red per current verdict; prompt continues. |
| B-D6 | Ambient commands biometric-gated by the **exact span** of the command phrase (word timestamps ± guard ≤100 ms that never crosses neighbouring speech, speech in span ≥500 ms, `score ≥ threshold_cmd`; no 1500-ms windows and no prior for commands): owner-only start/stop/auto-enter; idle stranger/owner-without-command = no screen/animation; button mode commands disabled; stop = button gesture or large timeouts (TODO). In `advisory` mode commands are not gated. |
| B-D15 | **Button gestures:** both gestures start capture immediately on press-down (no lost first words), screen wakes on press-down; short press (< `button_ptt_threshold_ms`, default 600 ms) = toggle (continues until next button press); long hold (≥ threshold) = push-to-talk (stops on release); while toggle-latched, next press stops immediately; both ignore voice command phrases and use identical segment-wise biometric gating. Any press-down during an active prompt of any activation stops that prompt immediately. |
| B-D16 | **Power/wake:** battery default has no ambient listening (`voice_listen_on_battery=false`, reported to the hub as `preferences.voice_commands=false`), mic off in deep sleep, recording only by button; inactivity → screen timeout → deep sleep. WoM significant-motion wake (pick up/turn over, filters bumps/typing) enters PRE_ARMED: warms codec/audio/pre-roll and the **Wi-Fi link only** (association/DHCP; WS opens on button press), **screen off**, no recording; screen+recording only on button press; timeout (~20 s) → deep sleep (early back-to-sleep after 2–3 s without follow-up motion is off by default, tuned on hardware). Touch may wake screen without recording. USB: ambient owner-gated commands; button gestures work on USB too (`button_talk_on_usb=true`, default applied 2027-01-01 — to confirm with user; overrides the old "USB button only wakes screen" clause). |
| B-D17 | **Old rule removed:** "button long press ≥2000 ms = local action (screen/mute/sleep), does not cancel recording" (`button_long_press_ms`) is superseded by PTT hold; no sleep/mute action on long press. Canonical plan/protocol clauses referencing it must be updated in B1. |
| B-D18 | **Verification location:** hub server (MacBook) runs CAM++ inference/policy for all sources; Mac client = Voice Lock UI/control/enrollment/transfer/HUD/local folder (clarified per user; optional client-local inference later only if ever needed). |
| B-D19 | **Voiceprint key transfer:** enroll once; transfer the 512-d vector (~3.3 KB `voiceprint.json`) to another device (puck/Windows/another Mac) with target confirmation; no re-reading of enrollment text. **Manual triggers only** (v1): Mac Voice Lock pane «Перенести голос на устройство…» → `POST /api/v1/biometric/transfer`; puck menu «Получить голос с MacBook» → `biometric.transfer.request`, hub answers with a WS offer (no HTTP pull for the puck). `auto_transfer_offer=false`; `require_confirm=true` always (the path `false` does not exist); offers live in hub memory with TTL 300 s (no `transfers` table; an undelivered transfer is simply repeated by the user); target busy/offline → hub answers busy, retry after the prompt. Target stores key internally (puck, NVS blob) or local folder (clients); hub creates a linked per-source template (`origin:"transferred"`, `parent_voiceprint_id`, `transferred_from_source/device_id`, `transferred_at_ms`) and marks it the single active template for that (owner, source_kind, device_id); model/version/sha/dim must match; overwrite requires on-screen confirm; overwriting a key of **another lineage** additionally requires confirmation in the Mac pane. |
| B-D20 | **Transfer quality safeguards:** transferred templates flagged; thresholds and `mode` live in the registry per (voiceprint_id, source_kind); a transferred template for another mic domain stays `advisory` until B8 proves it (same-device enrollment on the puck's own microphone is the path to `enforcing` for the puck); optional «Проверить голос» (`biometric.test`: one 5–8 s phrase → score shown) after a transfer or anytime from the pane/puck menu; **no one-phrase adaptation in v1** (later, only if B8 shows a mic-domain gap); full enrollment remains fallback; hardware calibration experiment in B8 compares transferred vs same-device template FRR/FAR. Model upgrade → hub recomputes enrolled-source templates from `ref`; device keys become `model_mismatch` and a recomputed key is offered through the same manual transfer flow with on-screen confirmation (never silent fail-open + re-enroll). |
| B-D21 | **Settings/config UI redesign:** rewrite config UI in macOS System Settings style (sidebar navigation with grouped sections/icons, grouped rounded cards, label-left/control-right rows, native-feeling controls, dark/light, Russian UI; no buttons-as-tabs). Research/comparison/task list in [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md); recommended: Tauri restyle of existing settings window + optional SwiftUI prototype gate for native server settings app. |
| B-D7 | Fail-open (user decision Q3) for every lock state except `pending`: missing/corrupt key, no template, model/registry mismatch or worker error → dictation works on any voice; every non-active lock state is visible (`biometric.lock` to puck and clients, status string in the Mac pane/HUD, brief notice on the puck at prompt start, hub event without vectors) and repairable (§7.6); auto-active when a valid key exists; no permanent badges. |
| B-D8 | Enrollment online via Wi-Fi with live teleprompter: one connected Russian text of 3 sentences read once; hub does live ASR word alignment, highlights read words/current word, advances sentences; TF not required for enrollment. |
| B-D9 | Key stored as a single atomic NVS blob `biometric.key` (`voiceprint.json`, ~3.3 KB; NVS partition sized ≥32–64 KB — there is no LittleFS partition in the puck layout); TF card does not hold the key; removing/corrupting TF does not disable lock. |
| B-D10 | TF card = archive of all finalized prompts from all sources (FLAC lossless, Mac layout by date + daily transcriptions.txt) + enrollment reference `/voiceinput/biometric/ref/<voiceprint_id>/` (`pushback_include_ref=true`, user decision: the reference is kept on the card for re-computing); delivered by server push-back queue after finalization; only prompts finalized after the first connect are synced (`pushback_backfill_days=0`). |
| B-D11 | FLAC lossless on card (bit-exact PCM; quality identical to WAV; 60 s ≈ 2 MB, 5 min ≈ 9–10 MB); no FLAC encode/decode on puck. |
| B-D12 | Push-back safe alongside immediate next prompt: audio uplink prioritized; archive download in separate low-prio task with constant throttling ≤256–512 KB/s (16 KB chunks) and backpressure on the puck's TX queue / unsent ring / RSSI; on battery the sync window is ≤60 s after a prompt at charge >30 % (or USB only by config); Range resume, sha/ack, ledger idempotency, queue on hub until delivered; the inactivity sleep timer counts an active sync. |
| B-D13 | Mac client same segment-wise behavior + Voice Lock pane (teleprompter enroll, folder, «Проверить голос», «Отключить замок на этом Mac», «Удалить голос» = global unenroll, «Восстановить из папки» explicit only, reveal); hub filters preview/text centrally; `ready` with empty text erases the printed preview and neither inserts nor presses Enter; HUD green/red/neutral + lock-state string; built-in-mic commands owner-gated. |
| B-D14 | UI/prompts Russian; docs/code English. Placeholders until B8: threshold 0.40, margin 0.05, `threshold_cmd` 0.40, `enroll_min_chunk_cos` 0.55. Fixed behaviour: window 1500 ms, hop 1000 ms, `min_speech_ms` 800, command guard ≤100 ms, offer TTL 300 s. `mode=advisory` until the B8 criteria are met. |
| B-D22 | **Lock states and mode:** `biometric.lock {state, reason?, voiceprint_id?, checksum_sha256?, mode}` with `state ∈ not_enrolled \| pending \| active \| key_invalid \| model_mismatch \| template_mismatch \| disabled_by_user \| error` and `mode ∈ advisory \| enforcing`; sent in `hello_ok` and on every change to the puck and the clients; `enforcing` only after the B8 criteria for (origin, source_kind), `advisory` = indication only (text not filtered, commands not gated). |
| B-D23 | **Removal/disable in v1:** «Удалить голос» = global unenroll in one DB transaction: tombstone all owner `voiceprints` (`deleted_at_ms`), delete hub `ref/*`, enqueue `biometric.key.delete` to the puck (until delivered, the puck key is ignored → `disabled_by_user` + notification), Mac client deletes its folder, tombstone (`op:"delete"`) for `ref` in the push-back queue; prompt archives are not deleted; a tombstoned `voiceprint_id` is never restored. «Отключить замок на устройстве» = local flag (`biometric.disabled`), template kept, re-enable any time. Restore from the Mac folder only by explicit action, only if the registry has no active template for that source and no tombstone for that id. |
| B-D24 | **Authorization:** first binding (no key) is free; replacing an existing key on the puck requires either a voice check of the first ~5 s of the new reading against the current key (`score ≥ threshold_cmd`) or approval in the Mac pane (`enroll.approve`, valid 60 s); deletion only from the Mac pane; transfer acceptance confirmed on the target screen (another lineage → additionally the Mac pane). HTTP write endpoints require the `client_token` (role Client; a dedicated `biometric.write` scope is reserved for when tokens gain scopes — today roles are per token); `puck_token` only receives offers / `key.delete` / `enroll.begin` for its own `device_id` and downloads its own deliveries. |
| B-D25 | **Enrollment contract:** template = duration-weighted centroid of L2-normalized embeddings of 1.5–5 s speech chunks (re-normalized); ≥15 s of speech else `insufficient_speech`; chunk self-consistency (cosine to centroid ≥ `enroll_min_chunk_cos`) for ≥90 % of chunks else `inconsistent_speech`; `enroll.done.status ∈ ok \| insufficient_speech \| inconsistent_speech \| busy \| failed \| aborted`; finish from the «Готово» state by 1500 ms of silence or tap; `max_read_seconds` = hard stop; `busy` while a prompt is active or finalizing; transport `audio.begin{activation:"enrollment"}` excluded from commands FSM, routing, text delivery and prompt archive; `pre_roll_ms=0`; the check phrase after binding is optional (Q4 default: does not block activation, available as «Проверить голос»). |
| B-D26 | **Push-back audio for the puck:** `GET /api/v1/puck/deliveries/{delivery_id}/audio` (puck_token, only deliveries of its own `device_id`, Range/ETag via the existing `serve_file_range`); `/api/v1/prompts/{id}/audio` stays Client\|Hermes. |
| B-D27 | **Stored text:** `prompts.text` = filtered owner text (exactly what was delivered); `text_unfiltered` optional, default off; daily transcript file and Hermes API return the filtered text (markers for `partial`/`none`). |

---

## 3. Architecture overview

```mermaid
flowchart LR
  subgraph Puck["ESP32-S3 puck"]
    PM[ES7210 stereo 16k mic]
    PA[Audio pipeline + WS uplink]
    PU[LVGL UI: teleprompter, green/red animations]
    PK[Internal NVS blob: biometric.key]
    TF[TF card: archive FLAC + ref + ledger]
    AS[ArchiveSync task: HTTP download + FatFS]
  end
  subgraph Hub["MacBook M1 Pro hub: voice-input-server"]
    WS[WS/HTTP + routing]
    SG[Segment biometric gate]
    CG[Command biometric gate]
    EM[CAM++ ONNX embedder worker]
    REG[Voiceprint registry + lock states + DB]
    EN[Enrollment teleprompter service]
    TR[Transfer service + biometric.test]
    ASR[MLX TinyASR live + final]
    Q[Push-back delivery queue]
    AR[FLAC archive]
  end
  subgraph Mac["macOS client VoiceInput.app"]
    UI[Voice Lock pane + teleprompter + HUD]
    FOLDER[biometric/: voiceprint.json (+ enroll.flac copy)]
  end
  PM --> PA -->|WS stereo PCM frames| WS
  WS --> SG --> EM
  WS --> CG --> EM
  WS --> ASR
  ASR --> EN --> WS
  WS -->|filtered preview/text + biometric.state/lock/result| PU
  WS -->|biometric.state/lock/result + ready text| UI
  WS <-->|enroll.*/biometric.test.*| PU
  WS <-->|enroll.*/biometric.test.*| UI
  UI -->|enroll.approve, transfer, unenroll, restore, lock on/off| REG
  PK -->|biometric.key after hello_ok| WS
  WS -->|biometric.key.delete| PK
  WS -->|archive.pending/ack| AS
  AS -->|HTTP Range GET /api/v1/puck/deliveries| WS
  AS --> TF
  AR --> Q --> WS
  EM <--> REG
  TR --> WS
```

Verification truth is on the hub. The puck key lives internally and is **pushed** by the puck right after `hello_ok` (and after every key change); the hub validates it against the registry and answers with the lock state (`biometric.lock`), returns a **filtered** preview/final text (only owner-verified segments; unfiltered in `advisory` mode) plus live `biometric.state` events driving green/red UI. Enrollment and the check phrase (`biometric.test`) are online streamed sessions with hub-side live alignment sending progress events to the puck/Mac UI. Archive sync is a background push-back from hub to puck TF. Key transfer is always manual-triggered and confirmed on the target.

---

## 4. Per-device storage and formats

### 4.1 Canonical `voiceprint.json` (schema 1)

Envelope — the checksum covers a detached payload string, so neither side re-serializes:

```json
{
  "payload": "<canonical JSON of the fields below, serialized once by the hub and carried as a string>",
  "checksum_sha256": "<sha256 of the UTF-8 bytes of the payload string>"
}
```

Payload fields (parsed view):
```json
{
  "schema": 1,
  "voiceprint_id": "vp_019b2c8e-... (UUID v7)",
  "speaker": "owner",
  "source": {
    "kind": "puck",                // "puck" | "mac_mic" | "win_mic" (origin of the embedding)
    "device_id": "puck-01",       // puck device_id or client_id
    "hardware": "waveshare_esp32s3_lcd185b"   // informational
  },
  "model": {
    "name": "campplus_voxceleb",
    "version": "v1",
    "dim": 512,
    "preprocessing": "fbank80_kaldi+cmvn",   // model input pipeline id, identical for all sources
    "sha256": "<sha256 of pinned ONNX file>"
  },
  "embedding": {"encoding": "float32_le_base64", "data": "<base64 of 2048 bytes L2-normalized>"},
  "enrolled_at_ms": 1767225600000,
  "takes": 1,                      // informational
  "audio_sha256": ["<sha256 of enroll.flac>"]   // informational
}
```
- **No policy fields in the key:** `threshold`, `threshold_cmd`, `mode` are registry values per (voiceprint_id, source_kind) and are never part of the key or its checksum — recalibration (B8) never invalidates keys. `origin`/`parent_voiceprint_id`/`transferred_from_*` live in the registry only (they may be attached outside the envelope for display and are ignored by validators).
- Checksum = SHA-256 over the exact `payload` string bytes: the receiver hashes the bytes it received, then parses; no byte-level canonicalization of numbers/separators on either side. A golden test vector (payload string + expected checksum + valid/invalid variants) is published in `protocol/` and used by both the Rust and the C++ validator (one validator specification, S11).
- Raw embedding 2048 B → base64 2732 chars; envelope ≈3.3 KB.
- Validate on hub: envelope parses, checksum, finite floats, dim=512, norm≈1 (tol 1e-3), model name/version/sha equal the pinned model. Puck validates only checksum, schema, model name/version/dim (equal to the compiled-in model id) and base64 length 2732; never the norm, never compares vectors. `source` is informational on the puck (a transferred key carries the origin's source; the registry record for the target source is created when the transfer is accepted).
- Enrollment produces one reference recording per voiceprint (`enroll.flac`, canonical on the hub); the template is the centroid of speech-chunk embeddings (B-D25, §5.2).

### 4.2 Puck storage

| Path | Content |
|---|---|
| Internal NVS blob `biometric.key` (≤4 KB) | `voiceprint.json` envelope for owner; single atomic NVS write; NVS flags `biometric_enrolled`, `voiceprint_id`, `checksum_sha256`, `biometric_disabled` (lock off on this puck, key kept) |
| TF card `/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` | Server-pushed FLAC lossless archive; same day-folder structure and file names as the Mac user archive (`~/Documents/voice/input/YYYY-MM-DD/...`), different root; path/name/text/date are supplied by the server |
| TF card `/voiceinput/archive/YYYY-MM-DD/transcriptions.txt` | Daily lines `[YYYY-MM-DD HH:MM:SS] текст`; for a `partial` prompt `[YYYY-MM-DD HH:MM:SS] [речь владельца NN%] текст`; for `none` `[YYYY-MM-DD HH:MM:SS] [нет речи владельца]`; failed prompts `[не распознано: <code>]`; appended idempotently by puck during push-back |
| TF card `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` (+ `enroll.json`) | Enrollment reference recording + metadata (prompt sentences, device_id, date, model sha), pushed from hub; allows later re-fingerprinting |
| TF card `/voiceinput/.sync.jsonl` | Append-only sync ledger (one JSON record per delivery state change: delivery_id/prompt_id → asset, op (`put`\|`delete`), sha256, state (`pending`\|`stored`\|`blocked`), text_synced, path, date; tombstones for deleted `ref`); compacted when the card is mounted and idle; prevents duplicates |
| TF card `*.part` temp files | Atomic download targets before fsync+rename; cleaned on error |

NVS partition ≥32–64 KB (no `partitions.csv` exists yet; B1 adds the requirement to `device_s3/01`). TF card optional: FAT32, ASCII long names, mount `/sdcard` via SDMMC 4-bit (CLK 15, CMD 14, D0 16, D1 17, D2 12, D3 13), mount without the card-detect pin. Card absent/full/removed mid-write never affects dictation or key; queue stays on hub until ack. Safe-unmount prompt/routine when removing/formatting; no card required for enrollment/key. Download, SHA and ledger buffers live in PSRAM (§10.1).

### 4.3 macOS client folder

`~/Library/Application Support/com.alex.voiceinput.mac/biometric/`:
- `voiceprint.json` (canonical envelope, `source.kind="mac_mic"`, `device_id=client_id`);
- optional copy of `enroll.flac` (playback otherwise via hub `GET /api/v1/biometric/voiceprints/{id}/reference`).
No `reference.wav` (the client stream is 16 kHz; the hub recording is canonical) and no `meta.json`. The folder is a backup only: nothing is uploaded at connect; «Восстановить из папки» is an explicit action (B-D23).

### 4.4 Windows client folder (later)
`%APPDATA%\com.alex.voiceinput\biometric\` same layout (`source.kind="win_mic"`).

### 4.5 Hub registry/storage
- `$DATA/models/biometric/campplus_voxceleb_v1.onnx` + manifest entry (HF repo/revision/file sha256/license Apache-2.0).
- `$DATA/biometric/voiceprints/<voiceprint_id>.json` canonical templates + SQLite `voiceprints` metadata (active/superseded, origin/parent, thresholds, `mode`, tombstone).
- `$DATA/biometric/ref/<voiceprint_id>/enroll.flac`, source of the push-back reference asset and of re-computation after a model upgrade; never removed by retention (only by global unenroll).
- `$DATA/biometric/calibration/<date>.jsonl` — per-window scores (no vectors, no audio) logged while a source is in `advisory` mode, the input for B8.
- SQLite `puck_deliveries` queue (§9) for archive/ref delivery state.
- Prompt archive existing FLAC (`~/Documents/voice/input/YYYY-MM-DD/...`); push-back serves the same file through `GET /api/v1/puck/deliveries/{delivery_id}/audio` (Range/ETag); `/api/v1/prompts/{id}/audio` remains Client|Hermes.

---

## 5. Enrollment flow (online teleprompter)

### 5.1 Text and requirements
- Config `[biometric.enrollment] sentences`: exactly 3 connected Russian sentences (~25–30 s total, varied phonemes, no tongue-twisters, no numerals/abbreviations/rare names), editable in server config; hub `/api/v1/biometric/config` serves them to puck/Mac UI (Russian). Each sentence is verified with the TinyASR live stream before being used (I11).
- Hub online required; TF card not required. Enrollment audio streams through the existing WS audio frames with `audio.begin {activation:"enrollment", session_id}` (new activation variant in `protocol/`, server and puck; an old hub answers the existing `error unknown_type`/`bad_message` and the UI shows «Обновите сервер»); the stream is excluded from the commands FSM, routing, text delivery and the prompt archive; `pre_roll_ms=0`; if the source currently holds the commands stream, the hub first sends `capture.stop` and restores it afterwards.
- Enrollment (and `biometric.test`) is refused with `busy` while a prompt is active or finalizing (MLX `threads=2`); the client shows «Диктовка идёт — попробуйте после» and retries.

### 5.2 Teleprompter alignment (hub module `enrollment.rs` / `teleprompter.rs`)
- Expected words: tokenized per sentence (lowercase, strip punctuation, `ё→е`), stored with original display text/indices.
- Observed words: existing live ASR (`MlxAsrStream` TinyASR streaming) partial/commit words with timestamps; normalized the same way.
- Alignment state: `sentence_index`, **monotonic** pointer over expected words, matched set (word indices), current word — never goes backwards, no retries. For each new observed token/segment: compare against expected tokens in a small lookahead window using Levenshtein ≤1–2 (word-length dependent) or similarity ratio ≥0.7; skip filler/unmatched observed words; tolerate skipped expected words (ASR errors) without stalling.
- Sentence advance — one rule: the last expected word of the sentence matched **or** the user taps «Далее»; `sentence_index += 1`, send `enroll.progress` with the new sentence; reset pointer. (`sentence_match_ratio` is removed.)
- Completion: all 3 sentences matched → state «Готово» (not a stop): auto-finish after 1500 ms of silence or on tap; `elapsed ≥ max_read_seconds` (default 60 s) = hard stop; `min_read_seconds` (20 s) only enables the «Готово» tap. On finish: stop the ASR stream, cut the recording to the end of the last matched word (+ margin, not trailing noise), compute the embedding (§5.6-quality contract: centroid of 1.5–5 s speech chunks, ≥15 s speech, self-consistency), create the voiceprint, store `enroll.flac`, send `enroll.done`.
- Progress event throttling: send on change, max ~10 Hz (`highlight_throttle_ms=100`); payload small. Highlight lags the voice by ≈0.6 s (streaming ASR commit) — acceptable, shown in the UI copy.
- Robustness: if ASR/alignment fails/stalls, UI still allows manual finish after min duration; highlight is UX aid, not correctness gate; the enrollment audio itself determines the template, and the quality statuses of `enroll.done` are the real gate.

### 5.3 Puck enrollment session (UI + protocol)
- Entry: menu item "Привязать голос" (touch gesture defined in `04-ui-touch-zones.md`; long-press center reserved per power rules — menu button/long-press on settings icon chosen in firmware UI plan).
- States (GoF State `EnrollmentSession`): `Idle → Connecting → Prompt(sentence i) → Recording/Reading → Ready(«Готово») → Saving → Success/Error`; shows "Нет связи с сервером" if WS offline; "Обновите сервер" if the hub rejects the enrollment activation; "Диктовка идёт" on `busy`.
- UI: current sentence displayed in circular safe area, words as highlightable elements (Cyrillic font); read words dark/highlighted, current word outlined, unread normal; progress ring/arc; sentence transition animation ~200–300 ms; "Готово" button enabled after `min_read_seconds` and always tappable as «Далее» while reading; countdown/progress optional.
- Flow: `enroll.begin {session_id, source:"puck", device_id, language:"ru", replace:<key exists>}` → receive `enroll.text` → `audio.begin {activation:"enrollment", session_id}` + frames → consume `enroll.progress` to highlight → hub auto-finishes from «Готово» or user taps → `enroll.finish {reason}` → `enroll.done {session_id, status, voiceprint?}`; on `ok` validate the key, write the NVS blob atomically, update NVS flags, push `biometric.key` to the hub, show "Голос привязан ✓"; the optional check phrase («Проверить голос», §5.6) is offered as a button, never required for activation. Hub also enqueues the `ref` delivery to TF.
- Replacing an existing key (B-D24): the first ~5 s of the new reading are verified with the current key (`score ≥ threshold_cmd`); on failure the hub sends `enroll.approve_required {session_id, expires_ms:60000}`, the puck shows «Подтвердите привязку в настройках VoiceInput на Mac», the Mac pane shows the pending request with «Разрешить» (`POST /api/v1/biometric/enroll/approve` → `enroll.approved`); timeout → `enroll.done {status:"aborted", reason:"approval_timeout"}`.
- If connection is lost mid-enrollment: session aborts with "Нет связи" (retry); no partial key persisted. `enroll.done`/`transfer.offer` frames are ≈3.3 KB JSON + envelope: the puck WS RX buffer must be ≥8192 bytes (currently planned 4096, `device_s3/05`) and the `net_task` stack is checked — hardware test in §14.

### 5.4 Mac client Voice Lock pane
- Russian pane in settings: status card (hub model ready, lock state/mode for this Mac, voiceprint id/date, thresholds from the hub), teleprompter area (3 sentences, word highlight driven by `enroll.progress`), Record/Start button, live mic level, «Готово»/«Далее», «Проверить голос» (`biometric.test`: short phrase → hub score verdict), «Привязать заново», «Отключить замок на этом Mac» (toggle, template kept), «Удалить голос» (global unenroll, red destructive action with confirmation sheet; fail-open afterwards), «Восстановить из папки» (explicit; enabled only when the registry has no active template for this source and no tombstone for that id), «Показать папку».
- Enrollment flow via WS: `enroll.begin {source:"mac_mic", client_id}` → `audio.begin {activation:"enrollment", session_id}` + existing mac mic frames (48 kHz → 16 kHz as today) → hub live ASR/alignment → `enroll.progress` → `enroll.done {voiceprint}`; client saves `voiceprint.json` (and the `enroll.flac` copy it downloads from the hub) in its folder; hub registry stores the active template for `mac_mic`.
- Local folder is a backup only (no auto-upload at connect); restore is the explicit «Восстановить из папки» → `PUT /api/v1/biometric/voiceprints/{id}`, refused by the hub with `conflict` if the registry already has an active template for that source or a tombstone for that id.

### 5.5 Reference recording delivery
- Hub stores enrollment audio as lossless FLAC (existing flacenc; or WAV if source upload) and enqueues a `ref` delivery: `/voiceinput/biometric/ref/<voiceprint_id>/enroll.flac` + `enroll.json` metadata. Same push-back queue/ledger/ack as archives; `pushback_include_ref=true` by default (user decision: the reference stays on the card for re-computing). If the card is absent, the delivery waits in the queue.
- Global unenroll enqueues a tombstone (`op:"delete"`) that removes the folder from the card; retention never deletes `ref`. Privacy note: a removable FAT32 card then carries the owner's reference voice — accepted by the user; replay of it does not bypass anything that v1 promises (anti-spoofing is a non-goal) but can trigger owner-gated commands; documented in §15.

### 5.6 Voiceprint key transfer (provisioning without re-enrollment)

Goal: enroll owner once (e.g., on MacBook), then bind puck/other device by transferring the voiceprint vector — no 3-sentence teleprompter re-reading.

**Triggering (manual only, v1):**
- Mac client Voice Lock pane: device list (online `puck-01`, client devices), button «Перенести голос на устройство…» → `POST /api/v1/biometric/transfer {from_voiceprint_id, to:{source_kind, device_id/client_id, label}}`; hub validates the source template (explicit `from_voiceprint_id`; if several active templates exist the UI lets the user pick) and sends the offer over WS if the target is online, else answers `target_offline` — the user repeats later. Offers live in memory with TTL 300 s; no `transfers` table.
- Puck menu: «Получить голос с MacBook» → `biometric.transfer.request {from_device_id?, from_voiceprint_id?}` over WS → hub answers with the offer (no HTTP pull for the puck).
- No automatic offer at connect (`auto_transfer_offer=false`): a hub must never push keys unsolicited (rogue-hub scenario); repair of a broken lock is a UI hint plus one of the manual triggers above (§7.6). Mac/Windows clients as targets: the pane shows the offer in a dialog.

**Offer/confirm protocol (WS):**
- Server→target `biometric.transfer.offer {transfer_id, voiceprint:{payload, checksum_sha256}, origin:{source_kind:"mac_mic"|"puck"|"win_mic", device_id, label:"MacBook Pro"}, parent_voiceprint_id, expires_ms:300000}`.
- Target puck UI: wakes screen (or answers `busy` while recording — the user retries after the prompt), modal Russian prompt «Перенести голос с MacBook Pro?» with Да/Нет touch zones/button; if the target already has a key additionally «Заменить текущий голос?»; timeout `confirm_timeout_ms=20000` → decline.
- On accept: validate `voiceprint` (checksum, schema, model name/version/sha/dim equal the compiled-in model id, base64 length), atomic NVS write, update NVS flags/id/checksum, push `biometric.key` to the hub, show «Голос перенесён ✓», reply `biometric.transfer.result {transfer_id, accepted:true, voiceprint_id, checksum_sha256}`; on decline/error reply `{accepted:false, reason?:"declined"|"busy"|"timeout"|"invalid_model"|"invalid_key"|"io_error"}`.
- On accept hub creates a linked `voiceprints` record for the target source: new `voiceprint_id`, same embedding bytes, `origin:"transferred"`, `parent_voiceprint_id`, `transferred_from_source`, `transferred_from_device_id`, `transferred_at_ms`; it becomes the single active template for that (owner, source_kind, device_id), previous ones `superseded`; thresholds are copied from the parent as starting values and `mode` starts `advisory` for another mic domain (B-D20); the next `biometric.key`/`biometric.lock` reflects the active state.
- For Mac/Windows clients: client receives the offer in a UI dialog / saves `voiceprint.json` into its local `biometric/` folder (overwrite confirm), replies result; hub creates the linked record for `mac_mic`/`win_mic` (or uses the existing registry); no audio needed.
- Overwriting a key of **another lineage** (different `parent_voiceprint_id` line) additionally requires confirmation in the Mac pane (`POST /api/v1/biometric/transfer/confirm {transfer_id}`); the same lineage (repair, model upgrade) needs only the target screen.

**Quality safeguards (optional, never mandatory):**
- Transferred template flagged; the pane shows provenance/score/threshold; verification for a source uses only that source's active template (no silent fallback to another source).
- «Проверить голос» = `biometric.test` — one short phrase 5–8 s → `biometric.test.result {status: ok|insufficient_speech|failed, score, threshold, voiceprint_id}`; the same contract serves the post-enrollment check, the post-transfer check and the pane/puck-menu button. HTTP variant `POST /api/v1/biometric/verify` (WAV) for CLI/tests.
- No adaptation in v1 (`optional_adapt`, `biometric.key.set`, `POST .../adapt` removed). If B8 shows a mic-domain gap for transferred puck templates, one-phrase adaptation is designed then; until then a transferred template for the puck stays `advisory` and the path to `enforcing` is enrollment on the puck's own microphone.
- Model upgrade: hub recomputes enrolled-source templates from `ref` (same `voiceprint_id`, new embedding/checksum); device keys become `model_mismatch` (§7.6) and the recomputed key is offered through the manual transfer flow with on-screen confirmation; transfer rejects model mismatch.
- Security/edge: tokens/RBAC (B-D24); only vector + metadata transferred (no raw audio); target confirmation prevents silent adoption; overwrite only with confirm; multiple pucks addressed by device_id; global unenroll revokes everywhere (§6.2); fail-open on any transfer failure; no vector/token logging.

**DB:** `voiceprints` columns `origin TEXT NOT NULL DEFAULT 'enrolled'` (`enrolled|transferred|adapted` — `adapted` reserved), `parent_voiceprint_id TEXT NULL`, `transferred_from_source TEXT NULL`, `transferred_from_device_id TEXT NULL`, `transferred_at_ms INTEGER NULL`, `active INTEGER`, `superseded_at_ms INTEGER NULL`, `threshold REAL`, `threshold_cmd REAL`, `mode TEXT`, `calibrated_at_ms INTEGER NULL`, `deleted_at_ms INTEGER NULL`. No `transfers` table (offers in memory, TTL 300 s).
**Config `[biometric.transfer]`:** `enabled=true`, `confirm_timeout_ms=20000` (TTL 300 s and "always confirm" are fixed behaviour, not config).
**Compatibility:** `voiceprint.json` envelope is schema 1 (embedding/model/source fields unchanged); provenance lives in the hub registry; validators ignore unknown fields outside the payload string.

---

## 6. Connection-time key exchange and caching

### 6.1 Sequence

```mermaid
sequenceDiagram
  participant P as Puck
  participant S as Hub
  P->>S: WS connect + hello {capabilities.biometric:{supported:true, enrolled:true, voiceprint_id, dim, checksum_sha256, disabled:false}}
  S->>P: hello_ok {biometric:{enabled, model_ready, policy:"fail_open", lock:{state:"pending", mode}}}
  P->>P: send biometric.key BEFORE audio.begin / frames (same TCP stream)
  P->>S: biometric.key {present:true, voiceprint:{payload, checksum_sha256}}
  S->>S: validate checksum/schema/model/dim/norm; match registry (active, not tombstoned); cache key for session
  S->>P: biometric.lock {state:"active", voiceprint_id, checksum_sha256, mode}
  alt no biometric.key within 1 s after hello_ok
    S->>P: biometric.read {request_id, slot:"owner"} (single fallback request)
    P->>S: biometric.key {present:true|false, ...}
  end
  P->>S: audio.begin + frames (prompt / resume upload)
  S->>P: archive.pending {items:[...]} (if deliveries)
```

### 6.2 Rules
- The puck pushes `biometric.key` at **every** WS connect (boot/wake/reconnect) immediately after `hello_ok`, before `audio.begin`/frames, and again after every key change (enroll, transfer, delete); `biometric.updated {voiceprint_id, checksum_sha256}` may precede it as a notification. `biometric.read` is sent once, 1 s after `hello_ok`, only if no key arrived. No re-read on power transition, no WoM reads, no polling.
- Hub validates and matches the key against the registry (voiceprint_id active, checksum equal, model equal) and answers `biometric.lock`; cache per session: embedding + voiceprint_id/checksum in RAM; replaced on reconnect or on a new `biometric.key`.
- `pending`: until the key is validated, words are not emitted (audio and ASR continue); deadline = first window verdict (~1.5 s); no key by then → fail-open for this prompt + `biometric.lock {state:"error", reason:"key_unavailable"}`.
- After online enrollment/transfer while connected: the puck stores the key and immediately pushes the new `biometric.key`; the hub answers with the new lock state.
- Mac/Windows: hub registry holds the active template for `mac_mic`/`win_mic`; client `hello` capability metadata (`voiceprint_id`, checksum) lets the hub pick the template; the local folder is never auto-restored (B-D23). Fail-open if no valid template.
- Key ownership: the puck NVS key is authoritative for the puck source; the hub registry is its mirror/backup (and supplies the reference for TF). Global unenroll (B-D23) is one DB transaction followed by: `biometric.key.delete {voiceprint_id?}` to the puck (offline → delivered on next connect; until delivered the puck key is ignored → `disabled_by_user` + notification), Mac folder deletion by the client, `ref` tombstone in the push-back queue; the puck erases the blob and flags and answers `biometric.key {present:false}` → `not_enrolled`. «Отключить замок на устройстве» keeps key and template: puck menu toggle or Mac pane → `biometric.disabled {disabled:true}` (puck→hub) / `biometric.disabled.set {disabled:true}` (hub→puck, from `POST /api/v1/biometric/devices/{device_id}/lock`) → `biometric.lock {state:"disabled_by_user"}`; re-enable reverses it.

---

## 7. Runtime verification behavior

### 7.1 Segment-wise gate (per prompt, any source)

**Input:** mono 16 kHz after hub BF (puck) or client resample; no VAD in the server — speech energy gives `Silent`/`insufficient`, ASR word timestamps give the text timeline. No separate biometric ring buffer: windows are read from the existing 30 s ring (`StreamActor`, `03-audio-pipeline-commands.md`) at recording-timeline positions (`first_sample − stream_sample_base − shift`, `DISCONTINUITY` gaps respected); embedding runs on the single worker outside the actor thread and never blocks audio/ASR. Word timestamps in streaming `preview_only:true` deltas are verified in B3 (§12); if they prove unreliable, preview gating uses the authoritative snapshots (~260 ms) instead.

**Windows (fixed behaviour, §12 config):** `window_ms=1500`, `hop_ms=1000`; a window is embedded when its audio has been fully received; speech energy < `min_speech_ms=800` in a window → `insufficient` (no embedding). Cosine score → `owner` (≥ threshold), `foreign` (< threshold − margin), `uncertain` (between). Worker queue ≤3 windows; overflow → `uncertain`; >5 consecutive worker errors → `error` (below). Thresholds are per (voiceprint_id, source_kind) registry values; 0.40/0.05 are placeholders until B8.

**Owner time mask — one algorithm:**
1. Verdict timeline over the prompt on the recording timeline (above).
2. A word takes the verdict of the latest-starting window that covers the word's midpoint; `uncertain` → prior; `insufficient`/no window → the word waits.
3. Prior at prompt start = `owner` (button/hotkey — the press asserts ownership; ambient — the start phrase was verified by the command gate); the prior changes only on a confident verdict; 3 consecutive `uncertain` → one extended 3000 ms window; still `uncertain` → prior.
4. Emission is strictly ordered (prefix-blocking): a word goes to preview when it and all preceding words are resolved (owner → emit, foreign → skip); there are no late insertions into the middle, so the client's `live_preview_delta` only ever erases a suffix and erasures come from ASR revisions alone.
5. Animation follows the current verdict — no hysteresis for text: `Owner` → green, `Foreign` → red at once, `Silent` by energy, `Pending`, `Error`; visual debounce ≤500 ms.
6. Final text: words of the final ASR pass are remasked at finalize — only speaker-change boundaries (±1500 ms) and all `uncertain`/held intervals are re-embedded in 1500–3000 ms segments; confident intervals are not recomputed (cost O(speaker changes)); >40 segments → the rest keeps the live mask, `remask_partial=true`.
7. Short prompts (speech <1500 ms): one embedding of the whole speech (if ≥ `min_speech_ms`) + prior; otherwise prior; status `insufficient`.
8. No «[…]» markers in the inserted text; no lenient mode.

**Mode `advisory` (until B8):** the same windows/verdicts/state events are computed, but text is not filtered and commands are not gated; per-window scores are logged to `$DATA/biometric/calibration/` for calibration. **Mode `enforcing`:** full behaviour above for the sources whose calibration criteria are met.

**Animation state events:** hub computes `{Owner, Foreign, Silent, Pending, Error}` per prompt/source and sends `biometric.state` (on change, throttle ≤5 Hz) to puck + target client(s) + relevant UIs:
- Owner verified speech → green animation;
- Foreign speech detected → red animation (red cross overlay while normal animation continues);
- Silence → neutral animation (no red/green emphasis);
- Lock disabled/no template → neutral (no biometric visual).
In ambient idle (no active prompt): **no** `biometric.state` animations / no screen wake (see commands gating §7.2).

**Final summary:** at finalize, hub sends `biometric.result {prompt_id, status:"verified"|"partial"|"none"|"insufficient"|"disabled"|"error", owner_ms, foreign_ms, coverage, mean_score, threshold, dropped_words, held_unresolved_words, at_ms}`; DB columns `biometric_status`, `biometric_coverage`, `biometric_score`, `biometric_foreign_ms`, `biometric_dropped_words`, `biometric_held_unresolved_words`. `prompts.text` = filtered owner text (what is delivered); `text_unfiltered` is stored only with `store_text_unfiltered=true` (default off). If no owner speech: empty text, status `none`, no client insertion, archive still queued; daily transcript line `[YYYY-MM-DD HH:MM:SS] [нет речи владельца]` (confirmed), `[речь владельца NN%]` prefix for `partial`. Existing failed/cancelled paths unchanged (e.g., no speech error existing).

**Latency (vs today):** commands start/stop = ASR commit (~0.6 s) + span embedding (≤30 ms) + guard ≈ **+0.1–0.3 s**, decision ≤300 ms beyond the ASR commit; live preview of a word waits ≤1 window (~1.5 s after its midpoint); final text +0.3–1 s for boundary remasking. Enrollment/transfer are unaffected.

### 7.2 Ambient commands mode (USB, always-listening commands stream)

- Idle: ASR commands FSM detects candidate start/stop phrases on the commands stream. Before accepting a command phrase, the hub embeds the **exact span of the phrase** from the 30 s ring — first word start − guard (≤100 ms, never crossing into preceding speech) … last word end + guard (≤100 ms, never crossing into following speech); speech in the span <500 ms → candidate rejected; `score ≥ threshold_cmd` (separate threshold, calibrated in B8 on 0.8–2.5 s phrases: clean/noisy/foreign/TV/same-sex family) → owner. No 1500-ms windows and no prior are used for commands; the decision takes ≤300 ms beyond the ASR commit; the prompt start is dated back by the word timestamps (audio already in the ring). Known limitation: overlap with foreign speech (timestamps imprecise, both voices inside the span) may reject the owner's phrase — accepted by the user (2027-01-01); the button and the silence/5-min timeouts remain.
  - Owner «начало промпта»: accepted → prompt starts, screen wakes, animation green, audio stream/ASR begins; prior = `owner`.
  - Foreign «начало промпта»: ignored completely — no prompt, no screen wake, no animation, no red cross.
  - Foreign chatter / owner speech without start phrase: ignored (commands FSM idle; screen off).
- During active prompt:
  - Owner segment → parse/preview + green animation.
  - Foreign segment → not parsed + red animation; prompt continues.
  - Owner resumes → parse + green.
  - Stop phrase candidate «конец промпта» (and auto-enter variant «конец промпта и ввод»): same exact-span check; owner → stop prompt/auto_enter per existing logic, cut phrase by timestamps; foreign → ignore candidate, prompt continues (foreign words filtered from text anyway). Repeated foreign stop candidates never spam: the command cursor advances past each verified/rejected span; no repeated triggers (existing cursor semantics).
  - Auto-stop silence and 5-min limit unchanged; prompt can also end by timeout even if last speaker foreign.
- Prompt audio archive includes all speech (owner+foreign); text only owner-verified segments; stop phrase by owner removed as existing command-stripping logic.
- Commands gating applies to Mac built-in mic voice commands when enabled: same owner-only start/stop command verification.
- In `advisory` mode: commands are not gated (any voice starts/stops as today); the state indication still runs.

### 7.3 Button mode: toggle + push-to-talk

Button gesture state machine (puck source of truth for timing; hub executes semantic events):

**States:** `BtnIdle` (no prompt) → `BtnPressed` (press-down received, prompt recording active, hold timer running) → `ToggleLatched` (short release, recording continues) or `PttRecording` (threshold crossed, recording while held) → stop on release / next press → `PromptFinalizing`. Large timeouts/limits TODO: existing auto-stop silence/5-min baseline remains a safety stop.

**Transitions:**
- `BtnIdle + press-down` (debounced 20–50 ms): wake screen locally; **start recording immediately** (pre-roll/P slot; after deep sleep pre_roll=0 as existing); send `button {action:"down", press_id}` to hub → hub starts prompt (`activation:"button"`), no biometric precheck, no command parsing.
- `BtnPressed + release before button_ptt_threshold_ms` (~600 ms default): puck sends `button {action:"up", press_id, hold_ms, gesture:"toggle"}`; hub keeps prompt recording (toggle latched). Next button press-down (`action:"down"` or `tap`) stops the prompt immediately.
- `BtnPressed + hold reaches/exceeds threshold`: gesture becomes PTT (no separate message needed; puck marks held state); recording continues while held; on release puck sends `button {action:"up", press_id, hold_ms, gesture:"push_to_talk"}` → hub stops prompt. Holding longer never maps to local sleep/mute (old ≥2000 ms rule removed; see B-D17).
- `ToggleLatched + any next press-down`: stop prompt immediately (hub stops on `down`/`tap`; subsequent release `up` ignored for stop). This avoids ambiguity if the second press is held.
- **Any press-down during an active prompt of any activation (ambient/commands, hotkey-less) stops that prompt immediately; the release is ignored; a new prompt starts only with the next press.** On USB this is the existing button override in the commands stream.
- `PttRecording` release ends prompt even if hold was very long (subject only to max-duration/silence safety limits TODO); screen stays during recording/processing as existing.

**Behavior:**
- Voice command phrases are not parsed in both gestures (existing D18): «конец промпта» from anyone does nothing; only button gesture/timeout stops.
- During recording segment-wise gating as §7.1: owner → green + parsed; foreign → red + not parsed; owner resumes → green + parsed. If only silence → neutral animation; if foreign speech only → red animation, empty text (status `none`).
- Button press during processing/archive sync: starts new prompt immediately; hub finalizes previous in background (1 active + ≤2 finalizations), push-back queue handles archives (§9).
- USB power: `button_talk_on_usb=true` (default applied 2027-01-01 — to confirm with user): toggle/PTT behave identically on USB, overriding the old "USB button only wakes screen" clause (`device_s3/03-power-sleep-wake.md` clause to update in B1); the hub advertises the value in `hello_ok.activation_config`.

### 7.4 Power modes, sleep and WoM wake (battery vs USB)

- **Battery (default):** no ambient listening (`voice_listen_on_battery=false` → reported to the hub as `preferences.voice_commands=false`; mic off in deep sleep; phrases not parsed). The **puck** answers `capture.start`/`audio.begin` with `error audio_unavailable {details.reason:"battery_policy"}` (the hub does not reject; it immediately falls back to the target's local mic, existing rule). Prompts start only by button (toggle/PTT). Inactivity: screen timeout (existing `screen_timeout_s` ~15 s) → screen off; idle/timeout → deep sleep (existing 60 s policy; ensure unsent buffer flushed before sleep per existing rules). PSRAM is lost in deep sleep: pre-roll empty after sleep (`pre_roll_ms=0`), first frames buffered in PSRAM after button wake and sent once WS up (existing).
- **Sleep invariant (I19):** an active prompt (any activation, including toggle-latched recording while the user pauses to think) and an enrollment/test session forbid `SLEEP_DEEP`; their boundaries are the 5-min limit and the silence auto-stop. The inactivity timer also counts an active push-back sync (§9). To be written into `device_s3/03-power-sleep-wake.md` in B1.
- **WoM accelerometer wake (P4b):** significant threshold = "picked up / turned over" (gravity vector change; filters table bumps, typing, small nudges; threshold/blanking tuned on hardware, ~100–150 mg starting point). Wake reason motion → `PRE_ARMED`: codec/audio path up + pre-roll ring filled + **Wi-Fi link only** (association/DHCP; no WS, so no key read ever happens on motion), **screen stays OFF**, recording NOT started. WS opens, `hello` is sent and the key pushed only on button press. If no button press within `pre_armed_timeout_ms` (~20 s) → deep sleep; the early back-to-sleep after 2–3 s without follow-up motion is **off by default** (it would defeat PRE_ARMED when the puck is held still) and is tuned on hardware. Touch may wake screen (without recording) per existing plan; confirm if undesired.
- **USB:** ambient always-listening commands stream (mic always on), owner-gated biometric start/stop; screen dims/off while listening, lights on owner start phrase/touch/button; never deep sleeps while USB present. Button gestures work on USB (§7.3).
- Old "long press ≥2000 ms = local action screen/mute/sleep" rule is removed everywhere (B-D17); power management uses inactivity/timeouts, not long-press.

### 7.5 Mac client behavior
- Same segment-wise logic for `mac_mic`: hotkey starts/stops; server filters preview/text to owner words; `biometric.state` drives HUD/menu indicator: green while owner verified, red cross while foreign, neutral idle; owner resumes → green + typing continues. Existing `live_preview_delta` insertion stays (suffix-only erasure; emission is ordered server-side, §7.1). **`ready` with empty text (`status none|insufficient|error|disabled` with no owner words) erases the printed preview, inserts nothing and does not press Enter (`auto_enter` suppressed).** The existing rule "empty `preview` is ignored" stays for `preview` only. Failed/empty handling otherwise existing paths. Voice commands on built-in mic owner-gated same as §7.2. Lock state (`biometric.lock`) is shown as a status string in the pane and in the HUD tooltip. To be added to `план работы/mac-client/03` in B1.

### 7.6 Lock states, policy matrix and repair (default fail-open)

`biometric.lock {state, reason?, voiceprint_id?, checksum_sha256?, mode}` is computed per source and sent in `hello_ok` and on change to the puck and all clients; the Mac pane and HUD show a status string; the puck shows a brief notice only at prompt start (no permanent badge, per Q3); every transition is a hub event (ids/reasons only, no vectors).

**Voice-confirmed disable from the puck (decided 2027-01-01):** turning the lock off from the puck menu requires the owner to read the confirmation phrase shown on the puck teleprompter (default `[biometric.confirm] disable_phrase = "Я подтверждаю отключение замка биометрии"`). Flow: puck menu «Отключить замок голоса» → `biometric.test.begin {session_id, purpose:"disable_lock", source:"puck", device_id}` → hub replies `biometric.test.ready {session_id, purpose:"disable_lock", phrase, hint, min_speech_ms}` (phrase from hub config; screen shows it with optional word highlight and «Начать»/level) → audio via `audio.begin {activation:"enrollment", session_id}` (not archived) → hub checks (a) speaker score against the current active voiceprint ≥ `threshold_cmd` and (b) ASR phrase match (normalized expected words, monotonic fuzzy match ≥0.8 of words) → `biometric.test.result {session_id, status:"ok"|"phrase_mismatch"|"score_low"|"insufficient_speech"|"failed", score, threshold, phrase_match}`. On `ok` the puck sets NVS `biometric_disabled=true`, sends `biometric.disabled {disabled:true}` and shows «Замок отключён»; on `score_low`/`phrase_mismatch` shows «Голос не распознан — повторите» (retry) and keeps the lock active; timeout/cancel keeps the lock active. If no valid key exists, the lock is already fail-open and the menu toggle is direct. Re-enabling (puck menu or Mac pane) needs no phrase: restores protection. On the Mac pane the toggle uses the trusted `client_token` UI directly (no voice phrase). Known MVP limitation: a recording of the owner saying the phrase can pass (anti-spoofing non-goal; random phrase variants later).

| State | Meaning | Behaviour | Notice (Russian product string) | Repair |
|---|---|---|---|---|
| `not_enrolled` | No active template for (owner, source) | Lock off: any voice parsed, neutral animation | none (puck); pane: «Голос не привязан» | Enroll or transfer |
| `pending` | Key not yet received this session (puck) | Words not emitted, audio flows; deadline first window verdict | none | Auto-resolves; falls to `error key_unavailable` |
| `active` | Valid key + active template + model ready | Gate as §7 in `mode` | «Замок активен» / «Замок активен (пробный режим)» for `advisory` | — |
| `key_invalid` | Key fails validation (checksum/schema/base64/model id) | Key ignored, fail-open | «Ключ голоса повреждён — замок выключен» | Transfer again / «Привязать заново» |
| `model_mismatch` | Key model ≠ hub model (upgrade) | Fail-open | «Модель голоса обновлена — обновите голос на устройстве» | Hub recomputes from `ref`; manual transfer offer with confirm |
| `template_mismatch` | Key id/checksum has no active registry record (deleted/tombstoned/other lineage) | Fail-open | «Эталон голоса не найден — перенесите голос заново» | Manual transfer / enroll; hub sends `key.delete` if unenrolled |
| `disabled_by_user` | Lock toggled off on the device, or global unenroll awaiting `key.delete` | Fail-open, neutral | none (user intent) | Toggle on / transfer |
| `error` | Worker failure >5 consecutive windows, key unavailable after `pending`, or biometric subsystem down | Fail-open, never green | «Замок недоступен — проверьте сервер» | Auto-recovers when the worker recovers; hub event |

- Repair is always user-triggered: the pane/puck shows the hint above plus a button for the manual transfer flow (§5.6) or enrollment; automatic repair offers are deferred (rogue-hub concern) and may return as `auto_repair_offer` after B8.
- Fail-open "per window" on a worker error is bounded: not longer than 5 consecutive windows, then `error` + «Замок недоступен»; a worker error never blocks audio or ASR.

| Situation | Behaviour |
|---|---|
| Valid key/template + model ready | Gate active for that source as §7 (`advisory` or `enforcing`) |
| No template for source | `not_enrolled`: any voice parsed, neutral animation; dictation normal |
| Key missing/corrupt/invalid on puck | `key_invalid`/`template_mismatch`: hub ignores key, logs reason, fail-open, notice at prompt start |
| Model missing/not downloaded | Biometric disabled; dictation normal; `/api/v1/status` shows `biometric.model_ready=false`; `biometric.lock{error, model_not_ready}` |
| Hub biometric worker error/timeout | Fail-open per window (`uncertain`) ≤5 windows, then `error`; log; configurable fail-closed later |
| Fail-closed config (future) | Missing template => commands/button not parsed or rejected per config; default off |
| Prompt with no owner speech | Empty text, status `none`, no insertion, archive kept, daily marker `[нет речи владельца]` |
| Unicode/ASR command phrase only from foreign | Ignored as command (enforcing); if inside prompt its words filtered |
| TF card absent/full | Archive/ref deliveries remain queued/blocked; key/dictation unaffected |

---

## 8. Protocol, HTTP API and CLI additions

Backward-compatible optional fields/messages within protocol v1; update `план работы/protocol/03-ws-messages.md`, `04-http-api.md`, `05-errors-conventions.md`, Rust crate + C++ codec + golden fixtures. Unknown `type`/fields are ignored by existing peers (§1 of `03`), so every addition below is additive.

### 8.1 WS messages (new/optional)

- `hello` capability (puck/client) optional:
```json
"capabilities": {
  "biometric": {"supported": true, "enrolled": true, "voiceprint_id": "vp_...", "dim": 512, "checksum_sha256": "<sha256>", "disabled": false}
}
```
- `hello_ok` optional `biometric {enabled, model_ready, policy:"fail_open", lock:{state, reason?, voiceprint_id?, checksum_sha256?, mode}}` (clients and puck); `activation_config.button_talk_on_usb` added for the puck.
- `biometric.lock` (Server→Puck/Client): `{state, reason?, voiceprint_id?, checksum_sha256?, mode}` — in `hello_ok` and on every change (§7.6).
- `biometric.key` (Puck→Server, push): `{present:true, voiceprint:{payload, checksum_sha256}}` or `{present:false, reason?:"disabled"|"unenrolled"|"none"}`; sent immediately after `hello_ok` (before `audio.begin`/frames) and after every key change; hub validates → `biometric.lock`; invalid → `error voiceprint_invalid` + `biometric.lock{key_invalid}`.
- `biometric.read` (Server→Puck): `{request_id, slot:"owner"}` — single fallback request 1 s after `hello_ok` if no key arrived.
- `biometric.updated` (Puck/Client→Server, informational): `{voiceprint_id, checksum_sha256}` after a key/template change while connected; immediately followed by a fresh `biometric.key` (puck) or by an explicit restore (client).
- `biometric.key.delete` (Server→Puck): `{voiceprint_id?}` — erase the NVS blob and flags; puck answers `biometric.key {present:false, reason:"unenrolled"}`.
- `biometric.disabled` (Puck/Client→Server): `{disabled:true|false}` — local lock toggle, template kept; `biometric.disabled.set` (Server→Puck/Client): `{disabled:true|false}` — the same from the Mac pane/HTTP; both lead to `biometric.lock{disabled_by_user|active}`.
- Key transfer messages (manual triggers only):
  - `biometric.transfer.request` (Puck/Client→Server): `{from_device_id?, from_voiceprint_id?}` → hub responds with the offer (or `error conflict busy` / `target_offline`-style reply).
  - `biometric.transfer.offer` (Server→target): `{transfer_id, voiceprint:{payload, checksum_sha256}, origin:{source_kind, device_id, label}, parent_voiceprint_id, expires_ms:300000}`.
  - `biometric.transfer.result` (target→Server): `{transfer_id, accepted:true|false, voiceprint_id?, checksum_sha256?, reason?:"declined"|"busy"|"timeout"|"invalid_model"|"invalid_key"|"io_error"}`; hub creates the linked voiceprint on accept. No HTTP pull for the puck; no `biometric.key.set` (adaptation removed).
- `biometric.test` (one contract for post-enrollment check, post-transfer check, the «Проверить голос» button and voice-confirmed lock disable): `biometric.test.begin {session_id, voiceprint_id?, source, device_id/client_id, purpose?:"check"|"disable_lock"}` (sender→Server) → `biometric.test.ready {session_id, hint, purpose?, phrase?, min_speech_ms?}` (hub supplies `phrase` for `purpose:"disable_lock"` from `[biometric.confirm] disable_phrase`; optional word highlighting can reuse teleprompter progress) → audio via `audio.begin {activation:"enrollment", session_id}` (not archived) → `biometric.test.result {session_id, status:"ok"|"insufficient_speech"|"phrase_mismatch"|"score_low"|"failed", score, threshold, voiceprint_id?, phrase_match?}`; `busy` while a prompt is active. For `purpose:"disable_lock"` `ok` requires speaker score ≥ `threshold_cmd` AND normalized ASR phrase match ≥0.8 of expected words; on `ok` the puck writes NVS `biometric_disabled=true` and sends `biometric.disabled {disabled:true}` (lock state `disabled_by_user`).
- `button` gesture extension (Puck→Server, existing message): `button {action:"down"|"up"|"tap", press_id, hold_ms?, gesture?:"toggle"|"push_to_talk"}`. New button FSM (§7.3): `down` starts prompt from idle (or stops when toggle-latched); `up` with `gesture:"push_to_talk"` stops prompt; `up` with `gesture:"toggle"` latches (keeps recording); `tap` legacy maps to toggle start/stop where applicable. `cancel` is no longer triggered by long press. Update `протокол/03` §1.6a, §3.x, `05-errors-conventions` long-press clause, golden fixtures, C++ codec; hub activation config informs puck of `button_ptt_threshold_ms`/`button_talk_on_usb` (puck is timing source of truth; hub trusts `gesture`/`hold_ms`).
- `biometric.state` (Server→Puck/Client, live during active prompt): `{prompt_id, state:"owner"|"foreign"|"silent"|"pending"|"error", score?, threshold?, mode, at_ms}`; throttled on change; drives animations/HUD. Not sent in idle ambient.
- `biometric.result` (Server→Puck/Client, at finalize): `{prompt_id, status:"verified"|"partial"|"none"|"insufficient"|"disabled"|"error", owner_ms, foreign_ms, coverage, mean_score, threshold, dropped_words, held_unresolved_words, at_ms}` (puck may ignore numeric fields; Mac HUD uses status).
- Enrollment teleprompter:
  - `enroll.begin` (Puck/Client→Server): `{session_id, source:"puck"|"mac_mic"|"win_mic", device_id/client_id, language:"ru", replace:true|false}`; hub answers `error enroll_busy` (or a `busy` status) while a prompt is active/finalizing; with `replace:true` the hub runs the voice check of the first ~5 s or sends `enroll.approve_required {session_id, expires_ms:60000}`; approval: `POST /api/v1/biometric/enroll/approve` (Client) → `enroll.approved {session_id}` to the puck.
  - `enroll.text` (Server→sender): `{session_id, sentences:[{index, text, words:[...]}], min_read_seconds, max_read_seconds}` (Russian strings).
  - Audio streaming: binary frames after `audio.begin {activation:"enrollment", session_id}` (new `Activation` variant in the Rust crate and the puck; old hubs answer `unknown_type`/`bad_message` → «Обновите сервер»); the hub routes frames to the enrollment service; same 16 kHz format rules; contract tests/goldens.
  - `enroll.progress` (Server→sender): `{session_id, sentence_index, sentence_done, marked_words:[indices], current_word:index|null, matched_count, state:"reading"|"sentence_done"|"ready"|"finishing"}`, throttled ≤10 Hz/on change.
  - `enroll.finish` (sender→Server): `{session_id, reason:"completed"|"manual"|"timeout"}`.
  - `enroll.done` (Server→sender): `{session_id, status:"ok"|"insufficient_speech"|"inconsistent_speech"|"busy"|"failed"|"aborted", reason?, voiceprint?:{payload, checksum_sha256}, check?:{score, threshold}}`. For puck this is key delivery; for Mac client template return. Hub stores reference + queues `ref` push-back on success. `check` present only when the optional check phrase was run.
- Push-back:
  - `archive.pending` (Server→Puck after hello_ok and when new deliverables appear): `{items:[{delivery_id, op:"put"|"delete", asset:"archive"|"ref", prompt_id?, voiceprint_id?, format:"flac", size_bytes, sha256?, local_date:"YYYY-MM-DD", filename:"HHMMSS_<prompt_id>.flac", rel_path, text_entry:"[YYYY-MM-DD HH:MM:SS] текст"|null}]}`; optionally paginated/first N.
  - `archive.ack` (Puck→Server): `{delivery_id, status:"stored"|"blocked"|"error", error?:"card_missing"|"card_full"|"write_error"|"checksum_mismatch"|"http_error"}`; hub marks delivered / schedules backoff / keeps blocked.
  - Download via HTTP GET (Range/resume, Bearer `puck_token`): `GET /api/v1/puck/deliveries/{delivery_id}/audio` (archive or `ref` asset, ETag/Range). Text line included in `archive.pending` metadata; puck appends to daily `transcriptions.txt` idempotently via ledger.
- Error codes: add `voiceprint_invalid` (hub rejects a pushed key), `enroll_failed`, `enroll_busy` (or reuse `conflict`), `biometric_disabled` (reserved for future fail-closed: `voiceprint_required`). `voiceprint_rejected` from the earlier draft is dropped (no whole-prompt rejection). WS RX buffer of the puck ≥8192 bytes (`enroll.done`/`transfer.offer` ≈3.3 KB + envelope).
- Puck WS client: `buffer_size ≥ 8192` (today planned 4096, `device_s3/05`).

### 8.2 HTTP API additions
| Method/Path | Purpose / role |
|---|---|
| `GET /api/v1/biometric/config` | Enrollment sentences, model info, `mode`, policy, thresholds (read-only display); used by puck/Mac UI (Russian strings) — Client |
| `GET /api/v1/biometric/voiceprints` | List templates metadata (origin, parent, active/superseded, per-source lock states) — Client |
| `GET /api/v1/biometric/voiceprints/{id}` | Full `voiceprint.json` envelope (backup) — Client |
| `PUT /api/v1/biometric/voiceprints/{id}` | Explicit restore of a client-local template into the hub registry; `conflict` if the registry has an active template for that source or a tombstone for that id — Client |
| `DELETE /api/v1/biometric/voiceprints` | **Global unenroll** (one transaction, B-D23) — Client |
| `GET /api/v1/biometric/voiceprints/{id}/reference` | Reference recording download (Range/ETag; Mac playback) — Client; **not** for the puck |
| `GET /api/v1/puck/deliveries/{delivery_id}/audio` | Push-back asset (archive FLAC or `ref`) for the puck — Puck, only its own `device_id`, Range/ETag via `serve_file_range` |
| `POST /api/v1/biometric/enroll` | Fallback upload endpoint (WAV files + metadata) → voiceprint (CLI/tests, offline optional later, Windows parity). Online teleprompter enrollment uses WS — Client |
| `POST /api/v1/biometric/verify` | Test voice: WAV → `{status, score, threshold, model, voiceprint_id}` (HTTP variant of `biometric.test`) — Client |
| `POST /api/v1/biometric/transfer` | Start transfer: `{from_voiceprint_id, to:{source_kind, device_id/client_id, label}}` → `{transfer_id, state: offered\|target_offline\|busy}`; hub offers over WS (TTL 300 s, in memory) — Client |
| `POST /api/v1/biometric/transfer/confirm` | Mac-pane confirmation for overwriting a key of another lineage `{transfer_id}` — Client |
| `GET /api/v1/biometric/transfers` | Current in-memory offers/status (optional, UI only) — Client |
| `POST /api/v1/biometric/enroll/approve` | Approve a pending puck re-binding `{session_id}` (60 s) — Client |
| `POST /api/v1/biometric/devices/{device_id}/lock` | `{enabled:false\|true}` — lock off/on for a device without deleting the template (hub → `biometric.disabled.set`) — Client |
| `/api/v1/status` | Add `biometric: {enabled, model_ready, mode, locks:[{source_kind, device_id, state, reason?}], templates, sources, pending_deliveries}` |

Roles: every write endpoint requires the `client_token` (role Client); `biometric.write` scope is reserved for when tokens gain scopes (`01-transport-auth.md` defines roles per token today). `puck_token` reaches only `GET /api/v1/puck/deliveries/{id}/audio` and its WS messages. No endpoint ever returns embeddings to the puck.

### 8.3 Database migrations
- `prompts`: add `biometric_status TEXT` (`verified|partial|none|insufficient|disabled|error|NULL`), `biometric_coverage REAL`, `biometric_score REAL`, `biometric_foreign_ms INTEGER`, `biometric_dropped_words INTEGER`, `biometric_held_unresolved_words INTEGER`, `text_unfiltered TEXT NULL` (only with `store_text_unfiltered=true`).
- `voiceprints` table: `voiceprint_id PK, speaker, source_kind, device_id, model, model_sha256, dim, preprocessing, bf_mode, embedding BLOB, enrolled_at_ms, checksum_sha256, reference_path, active INTEGER, superseded_at_ms INTEGER NULL, origin TEXT DEFAULT 'enrolled', parent_voiceprint_id TEXT NULL, transferred_from_source TEXT NULL, transferred_from_device_id TEXT NULL, transferred_at_ms INTEGER NULL, threshold REAL, threshold_cmd REAL, mode TEXT, calibrated_at_ms INTEGER NULL, deleted_at_ms INTEGER NULL (tombstone)`.
- No `transfers` table (offers in memory, TTL 300 s).
- `puck_deliveries`: `delivery_id PK, prompt_id/voiceprint_id, asset archive|ref, op put|delete, format, local_date, filename, rel_path, text_entry, sha256, size_bytes, state pending|delivered|failed|blocked|cancelled, attempts, next_attempt_at_ms, created_at_ms, delivered_at_ms, last_error`.
- Prompt API DTOs add optional biometric fields (protocol crate update); Hermes API returns the filtered `text` by default.

### 8.4 CLI
`voice-input-server biometric` subcommands:
- `model fetch|verify` (download/pin ONNX + manifest; offline install)
- `analyze --wav ... --source ... --device-id ... --out voiceprint.json` (offline analysis/fallback; also useful for tests/re-fingerprint)
- `verify --template voiceprint.json --wav test.wav`
- `show --template voiceprint.json`
- `enroll-upload` optional CLI equivalent of HTTP upload.
- `recalibrate --voiceprint <id> --from-ref` (recompute after a model upgrade) and `unenroll` (global unenroll).

---

## 9. TF archive push-back design

### 9.1 Queue creation
- When a prompt finalizes and its FLAC archive exists (puck stereo 16k ≈2 MB/min, Mac/Windows 48 kHz mono ≈3–5 MB/min — measured in B5), hub enqueues an `archive` delivery for every puck target with TF card sync enabled (`pushback_include_other_sources=true`: all prompts from all sources, user decision Q6a — accepted risk: a removable FAT32 card carries the whole dictation history; mitigated only by the flags and the safe-unmount routine, no encryption in v1). `pushback_backfill_days=0`: only prompts finalized after the first connect are queued, no history backfill. Text line generated in the Mac archive format (`[YYYY-MM-DD HH:MM:SS] текст`, `[речь владельца NN%]`, `[нет речи владельца]`, `[не распознано: <code>]`).
- Enrollment completion enqueues `ref` delivery (`pushback_include_ref=true`) with reference FLAC + `enroll.json` (voiceprint_id, sentences, device_id, model sha, date); global unenroll enqueues `op:"delete"` for that `ref` path.
- Delivery rows persist in DB; created transactionally with archive/voiceprint readiness; idempotent (unique prompt_id/voiceprint_id + asset + op). Free-space guard: hub skips enqueueing when the last reported card free space is below `min_free_mb` (puck reports free bytes in `archive.ack`).

### 9.2 Delivery flow (puck side)
- On WS connect after `hello_ok` (or when hub pushes `archive.pending`), puck receives pending items; ArchiveSyncManager (State: `Idle → Fetching → Writing → Verifying → Acking → Idle/Blocked/Retry`) processes one item at a time in a low-priority task:
  1. Check ledger `/voiceinput/.sync.jsonl`: if delivery already `stored` and final file exists with matching SHA-256 → skip to ack; `op:"delete"` → remove the folder/file, record tombstone, ack.
  2. HTTP GET `GET /api/v1/puck/deliveries/{delivery_id}/audio` with Range resume from existing `*.part` (chunk 16 KB, direct write to FatFS temp `final.part`), incremental SHA-256 (mbedTLS); constant throttle ≤256–512 KB/s.
  3. On complete: fsync, rename to final path (`/voiceinput/archive/YYYY-MM-DD/HHMMSS_<prompt_id>.flac` or `/voiceinput/biometric/ref/<id>/enroll.flac`); for archive also append/ensure text line in daily `transcriptions.txt`; order is file → fsync → text → fsync → ledger → fsync → ack.
  4. Send `archive.ack stored` over WS; hub marks `delivered`; on error send `archive.ack error` with reason and keep the queue pending with backoff (`next_attempt_at_ms`); `blocked` (card missing/full) → hub keeps the row and retries on next connect/wake/card-present.
- Idempotency: unique delivery_id/prompt_id + ledger + SHA verify; duplicate notifications harmless. If final file exists with wrong sha → replace via temp; partial `.part` resumed via Range (ETag from hub).
- Hub retention: do not delete/replace server archive or `ref` before delivery ack (`retention_until_puck_delivered=true`); `pending`/`blocked` rows and `ref` are never removed by retention; queue attempts persisted.
- Card absent/full/error: skip downloads, ack `blocked` (`card_missing`/`card_full`/`write_error`), keep queue; screen notice optional (TODO). Card removal during write: temp file invalid; retry whole/partial next time; no audio/key impact. Mount without the card-detect pin (insert detection by mount retry).

### 9.3 Concurrency with dictation and immediate next prompt
- Audio capture/uplink always higher priority: ArchiveSync task runs at low priority with constant throttling ≤256–512 KB/s (16 KB chunks) and **backpressure**: pause when the puck's WS TX queue grows, the unsent audio ring is non-empty or RSSI degrades; resume by Range. This applies to the **recording of a prompt**, not to the open commands stream (which is always active on USB). No shared state with audio pipeline; no audio buffer used for sync; download/SHA/ledger buffers in PSRAM (8–16 KB each).
- Prompt finalization concurrently: hub allows 1 active prompt + ≤2 background finalizations; push-back starts only after archive FLAC ready (finalize done); new prompt may start immediately (button/command) while previous finalizes/queues; hub queues sequentially; puck can record new prompt while old archive downloads in background. Tests: immediate double-prompt scenario (stop → new start within 100 ms) with archive queue/delivery and audio integrity.
- Wi-Fi bandwidth: uplink 64 KB/s payload; FLAC download ≤256–512 KB/s (60 s prompt ~2 MB in 4–8 s); SDMMC ISR priority below I2S; SD p99 write latency measured in the stress benchmark (FAT32 cluster sizes, nearly-full card). If Wi-Fi unstable, backpressure pauses the download; uplink frames priority queue; audio periodic buffer/resume unchanged.
- Battery: sync window ≤60 s after a prompt at charge >30 % (`battery_window_after_prompt_s`, `battery_min_charge_pct`), or USB only (`pushback_usb_only=true`); the inactivity sleep timer counts an active sync (I19).
- Sleep/power: on battery deep sleep interrupts HTTP; partial `.part` + Range resume on next connect; queue persists on hub. On USB/home idle download typically completes fast. Screen stays awake while finalizing as existing behavior; download continues in background even if screen off (awake states) or resumes on wake.
- Sync ledger format (append-only, one record per line):
```json
{"delivery_id":"...","asset":"archive","op":"put","prompt_id":"...","sha256":"...","path":"archive/2027-01-01/123456_<id>.flac","state":"stored","text_synced":true,"at_ms":...}
```
Compacted (rewritten atomically tmp+rename) when the card is mounted and the sync is idle; size small (1 record ~200 B; thousands ~hundreds KB max; prune/rotate old entries optionally by date folders).

---

## 10. Puck compute budget, task design and GoF roles

### 10.1 Planned task/core allocation (to validate in P0/P1)
| Core | Task | Priority | Notes |
|---|---|---|---|
| Core 1 | Audio capture I2S DMA + frame assembly | high (~12) | 16 kHz stereo frames 20 ms; never blocked by UI/SD |
| Core 1 | ArchiveSync (HTTP download + FatFS + SHA) | low (3–4) | Throttled, backpressure during prompt recording; chunk writes; yields; PSRAM buffers |
| Core 0 | NetClient Wi-Fi/WS | ~8 | Sends audio frames priority; JSON messages; enrollment stream; RX buffer ≥8192 |
| Core 0 | LVGL UI task (esp_lvgl_adapter) + animations + teleprompter | ~5 | Dirty-area rendering; 30 fps target; micro-animations 60 fps |
| Core 0 | Touch/buttons/IMU/power monitor/CLI | low | Existing plan roles |
- Core assignment (LVGL vs Wi-Fi core) is decided by the stress benchmark; the table is the starting hypothesis.
- Memory: LVGL draw buffers internal ~23 KB (2×16 lines RGB565); PSRAM budget existing ~5 MB (LVGL assets/fonts ~0.5–1 MB, 60 s unsent audio 3.84 MB, pre-roll 128 KB, stacks) + archive download/SHA/ledger buffers (all `MALLOC_CAP_SPIRAM`); key in NVS blob (no LittleFS partition; NVS ≥32–64 KB). No big new internal allocations.
- UI rendering guidelines: circular safe layout; Cyrillic subset font; sentence words as per-word labels/objects (or styled spans) highlighting via style change on word bounds; animations via LVGL arcs/opacity/small objects with partial invalidation; no full-screen redraws/blur; state transitions short (~200–300 ms); log FPS/frame times in diagnostics and benchmark.
- Stress benchmark (P0/P1, mandatory; B8 criteria): audio streaming at 20 ms frames + complex animation + teleprompter highlight updates + background archive download to SD + touch/Wi-Fi events; measure LVGL FPS/frame time, audio drop count and jitter, SD write throughput/p99 latency (FAT32 clusters, nearly-full card), minimum internal free heap, Wi-Fi retries, brownout margin under Wi-Fi TX + SD write + backlight, power; soak 2–4 h and 100 sleep/wake cycles. Acceptance target: no dropped audio frames; ≥30 fps standard animations (≥25 fps floor), 60 fps light micro-animations where feasible. If insufficient: tighten backpressure, reduce visual complexity/update rate, or fall back to lighter animations; live WAV recording remains fallback Strategy for archive.

### 10.2 Puck firmware components (C++17, GoF roles; integrate into planned structure)
New `components/puck_biometric/` and `components/puck_archive/` (+ UI hooks in `puck_ui`, net hooks in `puck_net`, power hooks in the existing power policy):
| Class | GoF role | Responsibility |
|---|---|---|
| `IKeyStore` (`NvsKeyStore`) | **Strategy/Adapter** | Atomic read/write/erase of the NVS blob `biometric.key` and flags, incl. `biometric_disabled` |
| `KeyValidator` | Chain/Pure | Validate checksum/schema/model id/dim/base64 length against the shared `protocol/` test vectors (same spec as the hub) |
| `KeyPushPolicy` | **Strategy** | Send `biometric.key` right after `hello_ok` (before `audio.begin`) and after every key change; answer `biometric.read` |
| `EnrollmentSession` | **State** | Idle→Connecting→Prompt(i)→Reading→Ready→Saving→Success/Error; drives teleprompter UI and the enrollment audio stream; voice-check/approval flow for key replacement |
| `TeleprompterModel` | Value/Model | Sentences/words, highlight states (unread/current/read), «Далее» advance logic from `enroll.progress` |
| `TeleprompterUi` | **Observer** | LVGL word objects + highlight rendering for progress events |
| `BiometricProtocolAdapter` | **Adapter** | Encode/decode `biometric.lock/key/read/updated/key.delete/disabled/state/result`, `biometric.transfer.*`, `biometric.test.*`, `enroll.*`, `archive.pending/ack`; cJSON RAII; ≥8 KB RX frames |
| `ArchiveSyncManager` | **State** | Delivery lifecycle (put/delete), throttle/backpressure, pause/resume, retry/backoff, blocked state, ledger |
| `ArchiveDownloader` (`EspHttpDownloader`) | **Adapter** | HTTP GET Range on `/api/v1/puck/deliveries/{id}/audio`, chunked to temp file, incremental SHA-256 |
| `ICardStore` (`FatFsCardStore`) | **Strategy/Adapter** | Mount/lease TF, temp/final files, daily transcriptions append, ledger, unmount |
| `PromptAnimationController` | **State/Observer** | Idle/sleep, PromptActive(Owner/Foreign/Silent/Pending/Error), Enrollment, red-cross overlay synced to `biometric.state`; lock notices at prompt start; no animation in ambient idle |
| `BiometricService` | **Facade** | Thin coordinator injecting collaborators; no god-object |
- Enrollment teleprompter expected text comes from hub (`enroll.text`), so firmware stores no Russian prompt config beyond display font.
- `hello` capability from the NVS flags; key push served from the RAM-cached blob; `biometric.key.delete` erases blob + flags.
- Active prompt (any activation) or enrollment/test session inhibits `SLEEP_DEEP` (power policy hook).
- TF card optional: mount on demand/insert detection; if absent, enrollment/archive state handles gracefully.

### 10.3 Server modules (Rust, `server/src/biometric/` etc.)
| Module/type | Role | Responsibility |
|---|---|---|
| `model.rs` | Manifest/Repository | Pinned ONNX path, sha, version, dim; `ort` version pin/linking |
| `fbank.rs` | Adapter/Pure | Kaldi-compatible fbank80+CMVN parity with Python reference (cos ≥0.999) |
| `embedder.rs` — `trait SpeakerEmbedder` | **Strategy/Adapter** | `embed(window) -> Result<Embedding>`; `OnnxCampplusEmbedder` single worker actor (queue ≤3 windows, error counter → `error` after 5); `MockEmbedder` |
| `template.rs` | Value | Voiceprint envelope validation, detached-payload checksum, centroid, base64 |
| `store.rs` — `VoiceprintRepository` | **Repository** | Files + SQLite voiceprints (active/superseded, thresholds/mode, tombstone), reference paths, unenroll transaction |
| `lock.rs` — `LockTracker` | **State/Observer** | Per-source lock state + mode, `biometric.lock` emission, notices, repair hints |
| `encoder.rs` / `alignment.rs` | Pure/State | Enrollment word alignment (normalize, monotonic fuzzy match, «Далее»/last-word advance, progress generation) |
| `enrollment.rs` — `EnrollmentService` | **State/Service** | Online enrollment sessions per device: text send, live ASR stream routing, progress events, quality statuses, finish/centroid/key/reference enqueue, busy, replace authorization, `biometric.test` |
| `gate.rs` — `SegmentGate` | **State** | Window schedule, owner mask (§7.1), ordered word filtering, prior handling, remasking, `biometric.state`, final summary |
| `command_gate.rs` | **State/Strategy** | Exact-span speaker check before accepting start/stop/auto_enter; suppress duplicate candidates |
| `transfer.rs` — `TransferService` | **Service** | Manual triggers, in-memory offers (TTL 300 s), result handling, linked voiceprint creation |
| `policy.rs` — `BiometricPolicy` | **Strategy** | Fail-open/fail-closed, per-source thresholds/mode, advisory vs enforcing |
| `pushback.rs` — `PushbackQueue` | **Repository/State** | DB deliveries (put/delete), pending payload, ack/backoff/blocked handling, retention |
| `events.rs` | **Observer** | Emits `biometric.state/result/lock`, `archive.pending` to routing/WS |
| `cli.rs` | Command | `biometric model/analyze/verify/show/recalibrate/unenroll` |
Integration points: `audio/commands.rs` command FSM hooks; `engine/feed.rs` word stream + ring windows → segment gate (verification outside the actor); `engine/finalize.rs` filtered text/status/DB + queue enqueue; `ws.rs` new messages and the `enrollment` activation; `routing.rs` events to puck/target client; `config.rs` `[biometric]`, `[biometric.enrollment]`, `[biometric.transfer]`, `[archive_card]`; `state.rs` runtime status; `models.rs`/`db` migrations; `http_api.rs` new endpoints and the puck delivery route.

---

## 11. macOS client implementation

- Rust: `biometric.rs` (local folder atomic writes, enrollment WS session orchestration, `biometric.test`, explicit restore, global unenroll, lock toggle, transfer start/confirm, enroll approve), `commands.rs` new Tauri commands (`biometric_status`, `biometric_enroll_start`, `biometric_enroll_done`, `biometric_test`, `biometric_unenroll`, `biometric_restore`, `biometric_set_lock_enabled`, `biometric_transfer`, `biometric_transfer_confirm`, `biometric_enroll_approve`, `biometric_reveal_folder`), `state.rs` Voice Lock UI state + biometric indicator state (`biometric.state`: owner/foreign/silent/pending/error; `biometric.lock`: status string) pushed via `client://state`, `ws.rs`/`app.rs` handle new WS messages and the enrollment audio stream, `config.rs` enabled defaults. **Finalization: `ready` with empty text erases the preview, inserts nothing, suppresses `auto_enter`** (I26).
- UI/TS: new Russian "Голосовая блокировка" pane: status card (lock state/mode string, model ready, voiceprint id/date), teleprompter (3 sentences with word highlight spans bound to `enroll.progress`, «Готово»/«Далее»), Record/Done, level meter, «Проверить голос» (score), «Привязать заново», «Отключить замок на этом Mac», «Удалить голос» (global unenroll, confirmation sheet), «Восстановить из папки» (enabled only when allowed), reveal folder; **key transfer section**: list of devices (шайба `puck-01`, другой Mac/Windows), button «Перенести голос на устройство…» (manual only; shows offered/accepted/declined/busy/offline), pending «Разрешить привязку шайбы» approval row, «Обновить голос на устройстве» hint for `model_mismatch`; provenance/status labels for transferred templates; HUD/menu indicator red cross while foreign speech in an active prompt, green when owner verified, neutral idle, lock-state tooltip; existing live preview/text insertion unchanged because server sends owner-filtered preview/text; HUD toast/indicator not blocking typing.
- **Settings UI redesign (separate work package, see [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md)):** replace `<nav class="tabs"><button>` pill nav with macOS System Settings-style sidebar navigation + grouped rounded cards with label-left/control-right rows, SF-style icons, native-feeling controls/window chrome/vibrancy, dark/light, Russian copy, accessible focus; integrate Voice Lock + transfer controls in sidebar IA; tests/screenshot/manual review. Task list and native-SwiftUI vs Tauri comparison are in file 03; recommended pragmatic path is Tauri restyle with a SwiftUI prototype decision gate.
- Tests: Rust unit tests for folder/layout/template validation, enrollment session state, WS event handling, indicator and lock-state strings, `ready`+empty-text finalization (preview erased, no insertion, `auto_enter` suppressed), transfer/approve command payloads; UI build (`npm run build`); existing 101 tests stay green; live integration with real server/model (enroll via teleprompter fixture playback, `biometric.test`, refuse foreign fixture, preview filtered, global unenroll/restore, lock toggle).

Windows client: same contract, folder `%APPDATA%\com.alex.voiceinput\biometric\`, WASAPI enrollment stream, pane UI, HUD; later milestone after Windows client core.

---

## 12. Configuration defaults

Server `$DATA/config.toml` (minimal set; everything else is fixed behaviour):
```toml
[biometric]
enabled = true
model = "campplus_voxceleb_v1"
policy = "fail_open"              # future: fail_closed
mode = "advisory"                 # advisory|enforcing — default for sources without B8 calibration; registry values win
threshold = 0.40                  # placeholder until B8 (registry per voiceprint/source wins)
threshold_cmd = 0.40              # placeholder until B8 (0.8–2.5 s command phrases)
reject_margin = 0.05              # placeholder until B8
window_ms = 1500
hop_ms = 1000
min_speech_ms = 800
uncertain_max_windows = 3         # then one 3000 ms extended window
min_enroll_speech_s = 15
enroll_min_chunk_cos = 0.55       # placeholder until B8
store_text_unfiltered = false     # option: keep the full transcript
send_state_throttle_ms = 200
archive_rejected = true           # keep full prompt audio regardless of foreign speech

[biometric.enrollment]
sentences = [
  "Сегодня я проверяю голосовую блокировку шайбы и читаю этот текст спокойно и отчётливо.",
  "Мой голос должен звучать без спешки, чтобы система точно запомнила его характеристики.",
  "Я говорю обычным голосом, держу шайбу рядом с собой и читаю каждое слово до конца."
]
min_read_seconds = 20
max_read_seconds = 60            # hard stop
silence_finish_ms = 1500         # auto-finish from «Готово»
highlight_throttle_ms = 100
test_phrase_after_enroll = false # optional check phrase (does not block activation)

[biometric.confirm]
disable_phrase = "Я подтверждаю отключение замка биометрии"  # shown on puck teleprompter; verified voice + phrase match
confirm_min_speech_ms = 1500
confirm_phrase_match_ratio = 0.8

[button]
ptt_threshold_ms = 600            # puck local: short < threshold = toggle; >= threshold = push-to-talk
button_talk_on_usb = true         # default applied 2027-01-01 — to confirm with user (overrides old D18)

[biometric.transfer]
enabled = true
confirm_timeout_ms = 20000       # on-screen confirmation on puck / dialog on client; TTL 300 s and confirm always are fixed

[archive_card]
pushback_enabled = true
pushback_include_other_sources = true   # all sources (Q6a) — accepted risk: removable FAT32 holds all dictation
pushback_include_ref = true             # user decision: reference stays on the card for re-computing
pushback_backfill_days = 0              # only new prompts
min_free_mb = 64
pushback_usb_only = false
battery_min_charge_pct = 30
battery_window_after_prompt_s = 60
download_chunk_bytes = 16384
max_download_bytes_per_sec = 262144     # 256 KiB/s; up to 512 KiB/s if the stress benchmark allows
retention_until_puck_delivered = true
```
Client config: `biometric.enabled=true`, folder path derived from app data dir; prompt strings from hub config.

---

## 13. Milestones

| # | Scope | Deliverables / DoD |
|---|---|---|
| **B0 — Research & decisions (done)** | Benchmark, landscape, compute/rendering/TF push-back analysis, Q&A decisions, this plan | Docs in `Biometric log/`; confirmed decisions in README |
| **B1 — Contracts** | Protocol messages/fixtures (`biometric.*` incl. `lock/key/key.delete/disabled`, `enroll.*` with statuses and `approve`, `biometric.test.*`, `archive.*` with `op`, hello capability, `hello_ok.biometric`, `audio.begin` `activation:"enrollment"`, `button` gesture extension), `voiceprint.json` envelope + golden test vector in `protocol/`, TF layout, append-only ledger, error codes, DB migrations (thresholds/mode/tombstone, `text_unfiltered`), config defaults; update canonical plans `план работы/protocol\|server\|device_s3\|mac-client` + knowledge: **remove old `button_long_press_ms` clauses and the PRE_ARMED screen-on clause**, set `button_talk_on_usb=true` (USB clause in `device_s3/03`), PRE_ARMED = Wi-Fi link only, sleep invariant (active prompt/enrollment forbid `SLEEP_DEEP`), NVS ≥32–64 KB (`device_s3/01`), WS RX buffer ≥8192 (`device_s3/05`), Mac `ready`+empty-text rule (`mac-client/03`) | Protocol crate + golden fixtures (incl. ≥8 KB frames) + C++ parity spec; `cargo test`/fmt/clippy green |
| **B2 — Hub biometric core** | Model manifest/download; `ort` pin/linking/1 thread + RSS/latency measurement; Rust fbank+CMVN parity tests (cos ≥0.999); embedder worker (queue ≤3, error counter) + Mock; template envelope/checksum/centroid; repository with thresholds/mode/tombstone and unenroll transaction; CLI `biometric analyze/verify/show/model/recalibrate/unenroll`; HTTP voiceprints/config/verify/reference/unenroll/approve/lock; tests | Unit/integration tests; parity vectors (Python reference); key test vectors; measured Rust RSS/latency recorded |
| **B3 — Hub runtime gating** | SegmentGate per §7.1 (mask algorithm, ordered emission, prior, remasking) into prompt audio/ASR words from the 30 s ring; filtered preview/final text; `biometric.state`/`biometric.result`; `LockTracker` + `biometric.lock` + fail-open bounds; key push/`biometric.read` fallback/`pending`; commands exact-span gate in commands FSM (owner-only start/stop/auto_enter); `advisory` vs `enforcing` + calibration score log; `button` FSM for toggle/PTT events (`down`/`up` gesture, latch, stop-on-next-press, press-down stops any active prompt); DB statuses; tests incl. mixed-speaker fixtures | Existing 93 server tests green + new; mock-flow: owner words only, foreign filtered, state events, owner start/stop accepted, foreign start ignored, foreign stop ignored, advisory mode leaves text unfiltered, lock states/notices, key missing → `pending` → fail-open + `error`; button tests: short press latches toggle until next press, long hold releases→PTT stop, both start on down, toggle-latched next press stops, press-down during ambient prompt stops it, no long-press cancel |
| **B4 — Hub enrollment teleprompter** | EnrollmentService online WS session; `activation:"enrollment"` routing (excluded from commands/routing/archive, `capture.stop` restore); live ASR alignment/«Далее» rule/progress; quality contract (≥15 s, chunk consistency, statuses); silence finish/max stop; reference storage; voiceprint creation; `enroll.*` messages incl. `approve_required/approved`; `biometric.test`; HTTP upload fallback; tests (fixture speech vs expected sentences, pacing, misreads, manual finish, insufficient/inconsistent, busy, replace voice-check) | Tests green; e2e mock enrollment returns valid key + statuses; reference file stored; `biometric.test` returns score |
| **B5 — Hub push-back queue** | `puck_deliveries` table/queue (put/delete, backoff, blocked); `GET /api/v1/puck/deliveries/{id}/audio` Range/ETag; pending notification; ack handling; retention rule (never `pending`/`ref`); backfill=0; free-space guard; battery window; immediate-next-prompt and reconnect scenarios; size measurement (48 kHz FLAC/min); tests | Tests: queue created at finalize/enrollment; ack idempotent; range resume; retention; concurrency with active prompt; `ref` tombstone; MockPuck downloads FLAC via the puck endpoint and verifies sha; puck_token rejected on `/api/v1/prompts/{id}/audio` |
| **B6 — macOS client Voice Lock** | Russian pane, teleprompter enrollment via WS (`enroll.*`), local folder, «Проверить голос», global unenroll, lock toggle, explicit restore, enroll approve, transfer start/confirm; HUD red/green indicator from `biometric.state` + lock-state string from `biometric.lock`; owner-filtered preview already server-side; `ready`+empty text handling; tests + build | Existing 101 client tests + new green; `npm run build`; live integration with server/model (fixtures) |
| **B7 — Puck firmware** | Preceded by P0/P1 hardware gate + **stress benchmark** (§10.1). `puck_biometric` + `puck_archive` components; NVS key store/push/delete/disable; enrollment teleprompter UI (Cyrillic, highlighting, «Готово»); green/red animation + red-cross overlay + lock notices; WS handlers (`biometric.lock/key/read/key.delete/disabled/state/result`, `biometric.transfer.*`, `biometric.test.*`, `enroll.*`, `archive.pending/ack`), RX buffer ≥8192; TF mount, Range download/write/sha/ledger/transcriptions with throttle + backpressure + battery window; **button gesture FSM (press-down start, toggle latch / PTT release stop, threshold config, USB too) and power/wake updates (battery no ambient, WoM PRE_ARMED Wi-Fi-only with screen off, PRE_ARMED timeout, wake→button, sleep inhibited during prompt/enrollment/sync)**; host tests + on-device checklist | Host tests + on-device: key persists reboot/sleep; key pushed before first frames after wake (no lost gating); teleprompter highlight playback; `enroll.done`/`transfer.offer` frames received intact (≥8 KB RX); animations ≥30 fps in stress benchmark no audio drops; push-back writes FLAC+transcriptions; card absent/full retry; toggle-latched recording survives pauses (no deep sleep); button toggle/PTT gestures verified on battery and USB (threshold ~600 ms, no lost first words); WoM pick-up wakes pre-armed with screen off until button; battery no ambient capture (`audio_unavailable battery_policy`); lock notices shown at prompt start; replace-key voice check/approval; no regressions |
| **B8 — Calibration → gate to `enforcing`** | Real owner/impostor/noise/distance calibration per (origin, source_kind): owner window acceptance ≥95 % (silence/1 m/dictation), impostors ≤2 % (same-sex family, TV), command phrases 0.8–2.5 s for `threshold_cmd`, enrollment-vs-window pairs, **transferred vs same-device template FRR/FAR**; writes thresholds/mode/`calibrated_at_ms` into the registry; docs/knowledge/memory; Windows parity contract ready; TODOs reviewed. Can start as soon as B3 runs on `mac_mic` (advisory score log) and for the puck after B7; each source switches to `enforcing` independently when its criteria are met | Calibration table (FRR/FAR, thresholds, per-source mode); defaults finalized; docs updated |
| **B9 — Key transfer (provisioning)** | Hub `TransferService` (manual triggers, in-memory offers TTL 300 s, confirm, busy/offline replies); WS `biometric.transfer.request/offer/result`; HTTP `/api/v1/biometric/transfer`, `/transfer/confirm`; linked active voiceprint records (`origin`, `parent`, supersede previous); model-upgrade recompute from `ref`; puck transfer confirm UI/import/ack + «Проверить голос»; Mac pane transfer buttons/status/approval + client folder; tests | Tests: enroll once on mac_mic → transfer to MockPuck/mock client → confirm/accept → key stored/validated/checksum; decline/timeout/busy/offline/model mismatch/corrupt checksum/overwrite confirm/other-lineage needs pane confirm; TTL expiry; linked registry record used for target gating, previous superseded; no text re-read required; `biometric.test` on the transferred template; no auto-offer, no HTTP pull for puck; no regressions |
| **U1 — Settings UI redesign (macOS System Settings style)** | Expected output of [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md) research tasks R-UI-1..6 and implementation tasks 1–11: sidebar navigation (no buttons-as-tabs), grouped cards/rows, window chrome/vibrancy, Voice Lock + transfer panes, validation/accessibility, tests/screenshots; optional SwiftUI prototype decision gate | UI task list/tokens/IA; redesigned settings window build + screenshot review (light/dark); existing client tests + new UI tests + `npm run build` green; manual macOS review passed; docs updated |

Dependencies: B1→B2→B3→B4→B5; B6 can start against mock endpoints after B1/B4 contracts; B7 after firmware base P0–P4 and stress benchmark; B8 starts after B3 (mac_mic) / B7 (puck) and must be complete before any source is switched to `enforcing`; B9 after B4 and B7 (hub part testable with MockPuck right after B4); U1 after B6.

---

## 14. Test plan and acceptance criteria

### Unit/contract tests
- Protocol: serialize/deserialize/golden fixtures for all new messages (incl. ≥8 KB `enroll.done`/`transfer.offer` frames), unknown-field tolerance, error codes; C++ host decode parity; `voiceprint.json` golden test vector (checksum over the detached payload string) shared by Rust and C++ validators.
- Template: envelope/base64/float32/norm/checksum/validation/centroid/invalid; tamper rejection; no policy fields in the key.
- Fbank/embedder: Python-vs-Rust parity vectors (cos ≥0.999); determinism; worker queue overflow → `uncertain`; 5 consecutive errors → `error`; MockEmbedder behavior.
- Alignment: token normalization, Levenshtein matching, monotonic pointer, skips/misreads, last-word/«Далее» sentence advance, progress throttling, silence auto-finish, manual finish, `max_read_seconds` hard stop; enrollment quality statuses (≥15 s, chunk consistency).
- SegmentGate: owner/foreign/uncertain windows, prior at start, 3×uncertain → extended window, word verdict by latest covering window, `insufficient` windows, ordered prefix-blocking emission, discontinuity/`shift` timelines, mixed-speaker timeline fixtures, short prompts (<1500 ms), boundary remasking (only speaker changes/held intervals), >40 segments → `remask_partial`, state transitions, final summary statuses (verified/partial/none/insufficient/disabled/error), advisory mode leaves text unfiltered but logs scores.
- CommandGate: exact span with guard (never crossing neighbouring speech), <500 ms speech rejected, owner/foreign start/stop/auto_enter, owner stop right after foreign speech (documented limitation — measured, not asserted), foreign stop after owner, duplicate candidate suppression, ambient idle silence (no state events/no prompt on owner speech without start phrase), button mode commands disabled, advisory mode does not gate.
- LockTracker: every state transition (`not_enrolled/pending/active/key_invalid/model_mismatch/template_mismatch/disabled_by_user/error`), `hello_ok` payload, notices/repair hints, fail-open bound (5 windows), tombstoned key → `template_mismatch`, `key.delete` delivery, `biometric.disabled`/`disabled.set` round trip.
- EnrollmentService: statuses (`ok|insufficient_speech|inconsistent_speech|busy|failed|aborted`), `capture.stop`/restore of the commands stream, `pre_roll_ms=0`, replace voice-check pass/fail → `approve_required` → `approve`/timeout, `biometric.test` begin/ready/result.
- PushbackQueue: enqueue/dedupe/ack/idempotency/retry/backoff/blocked, `op:"delete"` tombstone, retention holds `pending` and `ref`, free-space guard, puck endpoint authorization (puck_token only, own `device_id`).
- Key transfer: offer/confirm/accept/decline/timeout/busy/offline, model mismatch/corrupt checksum rejection, overwrite confirmation, other-lineage requires pane confirm, TTL 300 s expiry, linked active voiceprint record + supersede previous, no auto-offer, no HTTP pull for the puck, cross-source template selection (no silent fallback), model-upgrade recompute from `ref`.
- Global unenroll: single transaction (tombstone, `ref` deleted, `key.delete` queued, `ref` tombstone queued), archives untouched, tombstoned id never restored (`PUT` refused), lock toggle keeps the template.
- Voice-confirmed puck disable: `biometric.test{purpose:"disable_lock"}` phrase from config; owner + matching phrase → `disabled_by_user`; foreign score / wrong phrase / too-short / timeout → lock stays active; no key → direct toggle; re-enable no phrase; Mac pane toggle direct.
- Authorization: puck_token refused on `/api/v1/biometric/*` and `/api/v1/prompts/{id}/audio`; client_token refused on `/api/v1/puck/*`.
- Policy matrix table tests.

### Server integration (mock flows + real model tests optional)
- Puck ambient (enforcing): owner «начало промпта» → prompt starts, green state; foreign chatter → red state, no words; owner resumes → green, words appended; owner «конец промпта» stops; foreign «конец промпта» ignored.
- Puck ambient advisory: same fixture → text unfiltered, commands ungated, state events + score log present.
- Puck ambient idle: foreign «начало промпта» → no prompt, no screen wake/state event; owner speech without start phrase → no prompt/state.
- Key exchange: `biometric.key` arrives before `audio.begin`; no key → `pending` → after first window verdict fail-open + `biometric.lock{error, key_unavailable}`; invalid checksum → `key_invalid` + fail-open; tombstoned key → `template_mismatch` + `key.delete`.
- Button mode: press-down starts recording; short release latches toggle (continues to next press); long hold (≥threshold) is PTT and stops on release; toggle-latched next press stops; press-down during an ambient prompt stops it; phrases ignored; foreign speech only → red, empty text/status none; owner speech parses; same on USB (`button_talk_on_usb=true`).
- Power/wake: battery mode → puck answers `audio_unavailable {battery_policy}`, prompts only by button; WoM/pre-arm wakes with screen off/no recording/no WS; button → WS, key push, recording; timeout returns deep sleep; USB ambient unaffected.
- Mac mic: hotkey prompt mixed-speaker fixture → preview contains only owner words; `biometric.state` events; `ready` with empty text → client erases preview, no insertion, no Enter; commands owner-gated.
- Enrollment: mock ASR alignment fixture drives progress events; finish returns valid key + `ok`; `insufficient_speech`/`inconsistent_speech` cases; `busy` during a prompt; reference stored/queued; replace voice-check/approval path.
- Push-back: finalize enqueues; MockPuck downloads via the puck endpoint with Range, verifies sha, acks; ack idempotent; backpressure during new prompt; reconnect resumes; retention holds until ack; battery window policy.
- Regression: existing 93 server tests, 26 protocol, 101 mac-client tests green; fmt/clippy.

### Client tests
- Local folder atomic write/read, template validation/restore (explicit, conflict-aware)/global unenroll, lock toggle; enrollment session state machine; teleprompter model updates from progress fixtures; indicator state + lock-state strings; `ready`+empty-text finalization (preview erased, no insertion, `auto_enter` suppressed); WS message handling; transfer/approve command payloads.
- UI build (`npm run build`).

### Puck host/on-device tests
- Host C++: JSON codecs vs fixtures (incl. ≥8 KB frames), KeyValidator (shared test vectors)/import atomic logic, KeyPushPolicy ordering (key before `audio.begin`), TeleprompterModel highlighting, EnrollmentSession state incl. approval flow, AnimationState transitions + lock notices, ArchiveSyncManager state (put/delete, throttle, backpressure, blocked), ledger, WAV/FLAC byte writing (FLAC opaque write only), transcriptions append.
- On-device: key persist across reboot/sleep, key pushed over WS before first frames, enroll teleprompter highlight with real hub, `enroll.done`/`transfer.offer` frames intact, green/red animation + red cross visible, lock notices at prompt start, **«Отключить замок голоса» teleprompter confirmation phrase (owner ok → off; stranger/wrong phrase/short/timeout → still locked; no key → direct; re-enable direct)**, TF mount/download Range/sha/ledger/transcriptions, card absent/full/removal during write, immediate new prompt while old download active, toggle-latched recording with pauses never enters deep sleep, button toggle/PTT gestures on battery and USB (no lost first words, threshold, next-press stop), battery no ambient + WoM PRE_ARMED screen off then button wake, **key transfer offer screen confirm/decline/replace/timeout and atomic import**, «Проверить голос» on puck, stress FPS/no dropped audio/minimum internal heap/SD p99/brownout margin, soak 2–4 h + 100 sleep/wake cycles, power draw.

### Acceptance criteria
1. Ambient (enforcing): owner-only start/stop works; foreign command/chat/idle owner speech causes no screen wake/prompt/animation; during prompt foreign speech not parsed + red animation; owner resumes → green + parsing; full audio archived; text only owner segments. In advisory mode (before B8): text unfiltered, commands ungated, indication present.
2. Button: press-down starts immediately (battery and USB); short press = toggle until next press; long press = PTT stop on release; press-down during any active prompt stops it; no local sleep/mute action on long press; phrases ignored; same segment gating; toggle-latched recording never sleeps. Battery: no ambient; WoM pre-arm wakes audio/Wi-Fi link with screen off and no WS, screen+record+key push only on button press.
3. Enrollment: puck teleprompter 3 Russian sentences read once with word highlighting; finish produces a centroid key stored internally; quality statuses enforced (≥15 s, consistent); TF optional; reference queued to card; key replacement requires voice check or Mac approval.
4. Mac pane: teleprompter enroll, folder, «Проверить голос», global unenroll, lock toggle, explicit restore; segment-wise indicator + lock-state string; owner-filtered preview/text; `ready` with empty text erases preview without insertion/Enter; commands owner-gated.
5. Key pushed at every connect before audio; no key/invalid/tombstoned/model-mismatch → fail-open with the specified lock state, notice at prompt start and repair hint; no permanent badges; worker failure bounded (5 windows) → «Замок недоступен», never green.
6. Push-back: finalized prompt archive (all sources, new prompts only) appears on TF in Mac-like layout as FLAC lossless + daily transcriptions line with markers; SHA verified; idempotent; throttled with backpressure; immediate next prompt no audio glitches; reconnect/sleep resumes; battery window ≤60 s at >30 %; retention until ack; `ref` on card by default, removed on global unenroll.
7. Resources: hub added RSS ≤150 MiB, idle CPU ~0 %, recording ≤5 % one core, no GPU; puck stress benchmark meets ≥30 fps standard animations/no dropped audio, memory within budget, SD p99 and brownout within the measured envelope.
8. Calibration: thresholds per (origin, source_kind) tuned and recorded in the registry with `mode=enforcing` only after the B8 criteria (owner ≥95 %, impostors ≤2 %); documented FRR/FAR incl. transferred vs enrolled; docs updated; all tests green.
9. Key transfer: enrolling once on MacBook allows transferring the key to puck-01 (and later Windows) by a manual trigger with on-screen/pane confirmation; no re-reading of the 3-sentence text; target stores/validates key and hub uses the linked active transferred template; decline/timeout/busy/offline/model mismatch/overwrite handled; «Проверить голос» works; no auto-offer; hardware calibration compares transferred vs enrolled accuracy.
10. Settings UI: configuration UI follows macOS System Settings style (sidebar, grouped cards, label-left/control-right, no pill buttons-as-tabs), includes Voice Lock (lock states, enroll, test, unenroll, lock toggle, restore) + transfer controls, works in light/dark and passes accessibility/manual review (see `03_settings_ui_analysis.md`).
11. Removal: «Удалить голос» removes templates, references, device keys and local folder in one transaction while archives stay; a tombstoned voiceprint is never restored; «Отключить замок на устройстве» keeps the template and is reversible; on the puck disabling requires reading the teleprompter phrase «Я подтверждаю отключение замка биометрии» verified by voiceprint score + ASR phrase match (foreign/wrong/short/timeout leaves the lock active); Mac pane toggle is direct.

---

## 15. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Threshold/real-world accuracy (Russian, puck mic, noise) | `advisory` mode until B8 criteria; per-(voiceprint, source) thresholds in the registry; per-device templates; calibration score log; fail-open |
| Owner's stop phrase right after foreign speech rejected (span overlap/timestamps) | Accepted limitation (user, 2027-01-01); B8 measures the rate; button and silence/5-min timeouts remain |
| Transferred template mic-domain mismatch | Transferred templates stay `advisory`; enforcing for the puck via enrollment on its own mic; B8 compares FRR/FAR; adaptation only if proven necessary |
| Teleprompter alignment errors/pacing | Fuzzy monotonic matching, tolerance, «Далее»/manual finish, highlight UX-only, quality statuses as the real gate |
| Word boundary filtering with mixed speakers | Exact window/mask algorithm, boundary remasking, prefix-blocking, mixed-speaker fixtures; unverified streaming timestamps → authoritative snapshots |
| Puck FPS under concurrent load | Dirty-area animations, 30 fps baseline, stress benchmark P0/P1, backpressure on download, lighter visuals/fallback |
| Push-back edge cases (immediate next prompt, sleep, card remove/full, dup) | Queue DB, ledger, sha/ack, Range resume, throttle + backpressure, battery window, separate low-prio task, audio priority, tests |
| Removable FAT32 card holds all dictation and the owner's reference voice (Q6a, `pushback_include_ref=true`) | Accepted by user; flags `pushback_include_other_sources`/`pushback_include_ref`, safe-unmount routine; encryption later (TODO) |
| Rogue hub pushing keys | Manual triggers only, target confirmation always, no HTTP pull for the puck, lineage overwrite needs the Mac pane; vectors never logged |
| Preprocessing parity | Python reference parity tests (cos ≥0.999), pinned sha, registry preprocessing contract |
| Protocol backward compatibility | Optional fields/messages, unknown fields ignored, golden fixtures, C++ parity, old hub → «Обновите сервер» |
| Firmware base not built | Hooks planned now; host tests; on-device checklist |
| `ort` linking/size | Pin + measure in B2; static or `load-dynamic`; fallback sidecar/MLX |
| Replay of owner voice (no anti-spoofing in v1) | Non-goal, documented; randomized challenge later |

---

## 16. TODOs / out of scope

- Button-mode large stop timeouts/auto-stop values (decide later); `button_ptt_threshold_ms` default ~600 ms to tune on hardware; **confirm `button_talk_on_usb=true` with the user** (default applied 2027-01-01; `device_s3/03` USB clause to update in B1); old long-press local action removed.
- Lock indicator icon design and brief first-power notice (v1 shows only the lock notice at prompt start); puck settings screen beyond menu items («Отключить замок», «Получить голос с MacBook», «Привязать голос», «Проверить голос»).
- WoM threshold/blanking tuning on hardware; PRE_ARMED timeout tuning and the early back-to-sleep option (off by default); confirm screen stays off during PRE_ARMED (clarification overriding the older "screen on immediately" clause); confirm touch-wake screen behavior on battery.
- Live ticker ("бегущая строка") on puck during dictation — future UI addition using filtered preview text.
- Calibration UI; fail-closed config semantics; `biometric.write` token scope.
- Windows client Voice Lock pane/folder/enrollment (later; contract defined).
- Anti-spoofing/replay challenge; multiple profiles; template encryption/device binding; card encryption.
- Offline TF-card enrollment (no live teleprompter) optional fallback.
- Per-source template deletion (v1: global unenroll only); one-phrase adaptation and automatic repair/offers (only after B8); persistent `transfers` history.
- Settings UI redesign choice between Tauri restyle and native SwiftUI server-config app prototype (`03_settings_ui_analysis.md` R-UI-3/R-UI-4).
- Decided 2027-01-01 (no longer open): `[нет речи владельца]` marker confirmed; all sources pushed to the card with `pushback_backfill_days=0`; reference kept on the card (`pushback_include_ref=true`); transfer UX = manual triggers + confirm; check phrase optional.

---

## 17. Applied architecture-review changes (2027-01-01)

1. §2 (B-D4, B-D22), §6, §8.1: key exchange rebuilt as push (`biometric.key` right after `hello_ok`, `biometric.read` single fallback, `pending` state, no WoM/power re-reads); explicit lock states `biometric.lock{state, mode}` with notices and repair (B10, B12, S12).
2. §4.1, §5.6, §8.3: `threshold`/policy removed from `voiceprint.json`; checksum over a detached `payload` string with a shared golden test vector; thresholds/`mode` per (voiceprint_id, source_kind) in the registry; one active template per (owner, source_kind, device_id) (B11, C15, C16, S13, S19).
3. §4.2, §10.1: LittleFS replaced by a single NVS blob (NVS ≥32–64 KB); WS RX buffer ≥8192; TF layout described as "same structure as Mac archive, different root" (C19, C29, I29).
4. §5.1–5.3, §8.1: enrollment contract — centroid template, ≥15 s, consistency statuses, `enroll.done.status`, «Готово» + silence finish, `max_read_seconds` hard stop, `audio.begin{activation:"enrollment"}` (old hub → «Обновите сервер»), `busy`, replace-key voice check or `enroll.approve` (B16, B14, I24, C22, C11).
5. §5.4, §5.6: Mac folder without `reference.wav`/`meta.json`; no auto-restore at connect — explicit «Восстановить из папки» only (I31, C14, S15).
6. §5.6, §7.6, §8, §12, §13 (B9): transfer reduced to manual triggers, `auto_transfer_offer=false`, `require_confirm=true` always, in-memory offers TTL 300 s, no `transfers` table, no HTTP pull for the puck, no adaptation; transferred templates stay advisory until B8; model upgrade → recompute from `ref` + manual offer (B17, C3, C13/C25, I13, S14, S24). Repair of a broken lock is a hint + manual trigger (reconciles B12 "auto-offer" with B17/S14).
7. §2 (B-D23), §6.2, §8: global unenroll in one transaction with tombstones, `biometric.key.delete`, `ref` tombstone, archives untouched; «Отключить замок на устройстве» keeps the template; RBAC: write endpoints Client-only, puck_token limited to own deliveries/messages (B13, B14, I14).
8. §7.1, §11, §14: single mask algorithm — no hysteresis, prior at start, 3×uncertain extended window, ordered prefix-blocking emission, boundary remasking, `biometric.result` fields, advisory/enforcing modes, no VAD, 30 s ring instead of a biometric buffer, worker queue ≤3 / 5 errors → `error`, latency table, Mac `ready`+empty-text rule (B15, I21–I23, I26, I30, I33, C17, C18, C23, C30).
9. §7.2: commands gated by the exact phrase span (guard ≤100 ms, speech ≥500 ms, `threshold_cmd`), no windows/prior; overlap with foreign speech documented as accepted limitation (B9, open question 2).
10. §7.3–7.4: press-down stops any active prompt; sleep invariant for prompt/enrollment/sync; PRE_ARMED = Wi-Fi link only; `audio_unavailable` sent by the puck; `button_talk_on_usb=true` applied as default (to confirm) (I18–I20, C21, open question 1).
11. §8.2, §9: puck delivery endpoint `GET /api/v1/puck/deliveries/{id}/audio`; all sources on card with `pushback_backfill_days=0`, `pushback_include_ref=true` (user decision, overrides I32/S23), throttle ≤256–512 KB/s + backpressure, battery window ≤60 s at >30 %, ledger `pending|stored|blocked` + `op put|delete` (B6, I23, C24, C26, open question 5).
12. §7.1, §7.6, §8.3, §11: stored text contract — `prompts.text` filtered, `text_unfiltered` option (off), daily markers `[речь владельца NN%]`/`[нет речи владельца]`, Hermes returns filtered text (I25, C28).
13. §2 (B-D25), §5.2, §8.1, §12: single `biometric.test` contract; check phrase optional (open question 4); sentence advance = last word or «Далее» (`sentence_match_ratio` removed) (S16, S21, C31, I27).
14. §12, §13 (B8), §14: minimal config (S18); B8 becomes the gate to `enforcing` with explicit criteria, starts early on `mac_mic` via the advisory score log, per-source switch (B5/B8 PASS 1, I30, open question 6).
15. §10, §14: stress-benchmark criteria (minimum internal heap, audio jitter, SD p99, brownout, soak), `ort` pin/1 thread/RSS, parity cos ≥0.999, core assignment decided by benchmark, shared key validator (B8 PASS 1, I3, I4, I15, S11).
