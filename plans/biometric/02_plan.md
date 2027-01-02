# 02 — Implementation Plan: VoiceInput Biometric Lock ("Voice Lock") — consolidated revision 2027-01-01

Status: consolidated plan after GLM architecture review + user decisions + AMOLED puck variant. No production code yet.
Companions: [`README.md`](README.md) (decision summary/TODOs), [`04_puck_variants_and_archive_strategy.md`](04_puck_variants_and_archive_strategy.md) (dual archive strategy, `archive_storage` capability, firmware flavor layout, conflict audit), [`03_settings_ui_analysis.md`](03_settings_ui_analysis.md) (settings UI redesign), [`01_research_report.md`](01_research_report.md) (research/benchmarks; revision note).
Principles: Rust server/clients idiomatic traits/composition, no god-objects; puck firmware C++17 + explicit GoF patterns; protocol changes via `protocol/` crate + `plans/protocol/`; plans/knowledge updated before code; tests + fmt/clippy mandatory.

---

## 1. Goals and non-goals

### Goals
- G1: Owner voiceprint enrolled online on puck (live teleprompter, 3 English sentences read once) and via macOS client Voice Lock pane; Windows later.
- G2: *Per-device* templates only: Mac voiceprint for Mac mic, puck voiceprint for puck mic (self-contained NVS key on puck, portable to another hub/Windows), Windows later for its mic. No cross-device/hub-to-puck key transfer.
- G3: Segment-wise biometric gating: only owner-verified words parsed; foreign speech shows red animation/HUD and is excluded; owner resumes → green + parsing; prompts never aborted by foreign speech; full audio archived.
- G4: Ambient USB commands owner-gated (start/stop/auto-enter exact-span); idle stranger/owner without start phrase = no screen/animation. Button: press-down wakes screen + starts immediately; short press toggle, long hold push-to-talk; gestures work on battery and USB; physical button has priority over phrases. Battery: no ambient; WoM pick-up pre-arms audio/pre-roll/Wi-Fi with screen off until button.
- G5: Lock is fail-open and silent (no permanent badges) when no key/template or error; explicit `biometric.lock` state + brief notice + repair hint. After valid enrollment/enable lock runs **enforcing immediately**; no default advisory phase.
- G6: Hub CPU ONNX (~28 ms/1.5 s window, ~50–100 MB RSS added, no GPU); puck animations 30 fps baseline, 60 fps light micro-animations (dark UI on AMOLED, measured stress benchmark). Main-screen animation is live intersecting smooth sine waves during dictation, three-screen UI per G11; stress benchmark includes animation+teleprompter+audio+Wi-Fi.
- G7: English product UI/prompts; docs/code English.
- G8: Settings UI redesign (macOS System Settings style) includes Voice Lock + Archive storage controls (U1).
- G9: Archive storage dual strategy: Mac archive default/full; optional puck TF archive on LCD-1.85B only when card ready and user enables it in puck settings (new capability field + dialog); AMOLED-1.75C always Mac archive; connecting a puck never copies the entire archive automatically.
- G10: One firmware repository with two flavor folders (LCD-1.85B and AMOLED-1.75C), shared C++17 core + board adapters + per-flavor archive storage strategy.
- G11: Puck UI = three screens (2027-01-01 user requirement): Main (live smooth intersecting sine-wave animation during dictation; outer battery circular arc thickness ~3 mm green→red; next ring of circular-sector receiver buttons listing hub-connected devices received at connect/change; bottom small gear sector → settings); Settings (Voice Lock bind/unbind buttons + archive toggle "Archive all dictations" visible only if TF slot exists, i.e. hidden on AMOLED; canonical disable/enable/mute preserved); Teleprompter (similar frame, text sentences filling almost full screen, unread words light sky blue → dictated/recognized words darker blue, "Done"). Details and file layout: `plans/device_s3/04-ui-touch-zones.md`; hub receiver list + `select_target explicit` from puck: `protocol/03` §4.5/§1.3, `server/04`.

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
| B-D18 | No key transfer: `biometric.transfer.*`, Mac pane transfer buttons, puck menu "Get voice from MacBook", `origin/parent/transferred_*` lineage, offer TTL logic removed. Enrollment happens on each device's own mic. Puck key is self-contained: any hub validates cryptographic envelope (checksum/schema/model/dim/norm) and auto-registers/uses it for that puck source (portable puck to Windows/other hub; no dependence on old registry/tombstone). |
| B-D19 | Enrollment (online, 3 English sentences once): hub live ASR alignment + word highlight progress; template = duration-weighted centroid of L2-normalized 1.5–5 s speech-chunk embeddings; ≥15 s speech; chunk self-consistency ≥0.55 for ≥90%; statuses ok/insufficient_speech/inconsistent_speech/busy/failed/aborted; finish by tap or 1.5 s silence; `audio.begin{activation:"enrollment"}` excluded from commands/routing/text/archive; `busy` during prompt/finalization; key stored on puck NVS and immediately lock active/enforcing; optional "Check voice" 5–8 s not blocking activation. |
| B-D20 | Lock states/mode: `biometric.lock{state, reason?, voiceprint_id?, checksum?, mode}`; states `not_enrolled|pending|active|key_invalid|model_mismatch|disabled_by_user|error`; `mode` normally `enforcing`; optional diagnostic/advisory toggle (`indication only`) default off. Fail-open except pending; no permanent lock badges; brief notice on prompt start if state abnormal. |
| B-D21 | Thresholds/registry: thresholds (`threshold`, `threshold_cmd`) and mode live in hub registry per (voiceprint, source), never in key/checksum; recalibration never invalidates keys. Placeholders 0.40/0.05 until B7 calibration (development milestone, not user wait). |
| B-D22 | Key format: `voiceprint.json` envelope `{schema,purpose?,payload,checksum_sha256}` where payload canonical JSON string carries voiceprint_id, speaker, source, model{name,version,dim,preprocessing,sha256}, embedding float32 LE base64 (2048 B, norm 1), enrolled_at, audio_sha256; checksum over opaque payload string (test vectors Rust/C++); hub validates envelope+checksum+finite/dim/norm/model; puck validates envelope checksum/schema/model/dim/base64 length (not norm, not vector compare). Stored as single atomic NVS blob `biometric.key` (~3.3 KB, NVS partition ≥32–64 KB; no LittleFS). |
| B-D23 | Auth/RBAC: first bind free (no key); replacing existing puck key requires voice check first ~5 s of new reading against current key (`score ≥ threshold_cmd`) or Mac approval (`enroll.approve` 60 s) if check fails/spoken wrong; overwrite confirmation; HTTP writes need `client_token` role; `puck_token` only own device operations/deliveries. No local sleep/mute actions. |
| B-D24 | Disable/unbind per device: Mac pane direct (no voice phrase) delete template for `mac_mic` + local folder, and may toggle puck lock/enable directly as a trusted client (`biometric.disabled.set`); puck "Disable voice lock" voice-confirmed teleprompter phrase **"I confirm disabling biometric lock"** (`biometric.test.begin{purpose:"disable_lock"}`, speaker score ≥ threshold_cmd + ASR phrase match ≥0.8), failure/timeout keeps lock, re-enable no phrase; puck "Unbind voice" voice-confirmed phrase "I confirm deleting the puck voiceprint" deletes puck key/template (puck becomes fail-open any voice) and hub drops only puck source template; future: Mac pane can delete puck key (illness case); current recovery procedure USB service command + local reset. Archives not deleted with key; no global unenroll/tombstones across devices. |
| B-D25 | Stored text/archive markers: `prompts.text` = filtered owner text; daily `transcriptions.txt` markers partial/no speech/failed; Hermes returns filtered text; unfiltered optional off. |
| B-D26 | Dual archive storage (details in `04`): default `mac_local` = Mac archive stores all prompts all sources (as without puck); optional `puck_card` only for LCD-1.85B with `archive_storage.supported=true` (hardware TF slot && card present && writable FAT32 && probe ok && free ≥ min) && user `enabled=true` in puck settings (NVS); AMOLED has hardware=false/supported=false/reason no_slot, **puck settings archive toggle hidden entirely** (2027-01-01 user requirement; Mac pane may show info row); `archive_storage` object in hello/status + WS `archive.storage.status`/`archive.storage.set`; dialog on supported false→true while enabled=false offers enable; mere connect never copies archive; mode fallback to mac_local if unsupported/offline/full; `puck_card` uses push-back queue FLAC/ledger/ack, all sources new prompts, optional backfill-on-enable (config default true), optional delete local Mac audio after ack; reference recording pushed to TF only in puck_card mode; local offline "Clear archive" on puck only in puck_card mode; clear Mac archive in mac_local; `archive_puck_id` identifies chosen puck. |
| B-D27 | Firmware repo/flavors (`04` §4): one repo `device_s3/firmware/` with shared `board_api` interfaces + `app_core` + `ui_common`; folders `flavors/lcd_1_85b/` (ST77916/CST816S/QMI8658A/BQ27220+ETA6098/PCF85063/TF SDMMC; `TfCardArchiveStorage`) and `flavors/amoled_1_75c/` (CO5300/CST9217/QMI8658C/AXP2101/32MB/no TF; `NoTfArchiveStorage`); build via `BOARD_FLAVOR`; board-specific pins/drivers/theme profiles; no `#ifdef` logic in common core. |
| B-D28 | Settings UI redesign macOS System Settings style (sidebar, grouped cards, label-left/control-right, native controls, dark/light, English UI; no buttons-as-tabs), Voice Lock + Archive storage controls; U1 tasks in `03`. |
| B-D29 | Puck UI three screens + receiver ring (2027-01-01 user requirement; canonical in `plans/device_s3/04-ui-touch-zones.md`): Main (sine-wave animation, outer battery arc ~3 mm green→red, receiver sector buttons from hub `devices.list`/`hello_ok.devices`, gear bottom sector), Settings (bind/unbind Voice Lock + canonical disable/enable phrase, archive toggle only if TF slot exists [hidden AMOLED], mute), Teleprompter (text sentences almost full screen, unread sky blue → read dark blue, "Done"). Hub broadcasts devices (`devices.list`), puck selects exact receiver via `select_target explicit` (reason `manual_puck_receiver`, NVS `selected_client_id`); `zone.set` legacy. Files `ui_common/{animations,widgets,screens,theme,teleprompter,resources}`. |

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
Hub online required; TF card not required. One connected English text of 3 sentences read once; server does live ASR alignment, returns progress events; client renders words highlighted as just-read (unread → current → read) and advances sentences; same functionality for Mac client (first) and puck (later), no duplicated alignment logic in clients.

**Task decomposition (shared contract; owner milestones):**
| # | Component | Owner / milestone | Responsibility / tests |
|---|---|---|---|
| T1 | Sentences config + tokenizer/normalizer | Server B3 | 3 English sentences in hub config (proposed defaults in §12), lowercase/punctuation/Unicode-aware tokenization; deterministic word lists sent in `enroll.text`; unit tests |
| T2 | Live ASR adapter | Server B3 | consumes existing TinyASR live words with timestamps during enrollment stream; mock adapter for fixture tests |
| T3 | Alignment engine | Server B3 | monotonic fuzzy matching (Levenshtein ≤1–2 / similarity ≥0.7), skip fillers/misreads without stalling, sentence advance ratio ≥0.8 (or last word matched), progress model (sentence_index, marked_words, current_word, sentence_done), throttle ≤10 Hz; fixture tests: normal pace, fast/slow, skipped/repeated words, ASR errors, manual finish |
| T4 | Enrollment session state + protocol | Protocol B1 / Server B3 | `enroll.begin{session_id,source,device_id,replace}`, `enroll.text`, `audio.begin{activation:"enrollment"}`, `enroll.progress`, `enroll.finish`, `enroll.done`, `enroll.approve_required`, `enroll.approve`, `enroll.approved`; state machine Idle→Reading→SentenceDone→Finishing→Done/Error/Aborted; busy during prompt/finalization; stream excluded from commands/routing/text/archive; pre_roll 0; golden fixtures |
| T5 | Quality gate + template key | Server B3 | chunk centroid/self-consistency/≥15 s speech; `enroll.done{status, voiceprint}`; reference stored; immediate enforcing; tests |
| T6 | Mac teleprompter UI/reducer | Mac client B5 | reusable TS `teleprompter` component: consume `enroll.text/progress` → word states unread/current/read, sentence transition animation/labels, progress indicator, mic level, "Done" after min time, retry/error/timeout states; no local ASR/alignment; DOM/state tests replaying server progress fixtures; used in Voice Lock pane |
| T7 | Mac enrollment orchestration | Mac client B5 | `biometric.rs`/WS starts enrollment session, streams Mac mic frames with enrollment activation (existing capture path), handles progress/done/approve; saves envelope backup; live integration with real server model |
| T8 | Puck teleprompter UI/reducer | Puck B6 (last) | C++17 `TeleprompterModel` (same progress JSON reducer, паритет fixture с Mac T9) + LVGL `TeleprompterScreen` по `device_s3/04` §6: текст предложениями почти на весь круглый экран (несколько предложений/скролл без обрезки слов), слова `unread` светло-небесно-синий `#9EDCFF` → `read` тёмно-синий `#2563EB` (current акцент+подчёркивание), плавные переходы цвета, тёмная тема LCD/AMOLED, фоновая анимация синусоид с низкой α, "Done"/отмена/ошибки/approve-timeout; `WordFlowLayout` host-тесты на длинных английских фразах; display adapter per flavor |
| T9 | Cross-client parity tests | Server/Mac/Puck | same progress fixture produces identical word states/sentence index in TS and C++ reducers; no duplicated alignment; acceptance: user reads 3 sentences, read words highlight darker/current outlined, next sentence appears when confident, manual finish works after min time |
| T10 | Confirmation-phrase teleprompter reuse | Mac/Puck B5/B6 | reuse T6/T8 reducer for one-phrase disable/unbind/test screens (`biometric.test.begin` purpose) with phrase from hub; Mac/pane test phrase; puck later |

Enrollment audio stream `audio.begin{activation:"enrollment", session_id}`: excluded from commands FSM/routing/text/archive; `busy` during active prompt/finalization. Embedding centroid contract per B-D19; failures keep old key/no partial persistence; `enroll.done {status, voiceprint}` returns envelope key; puck validates/writes NVS; hub stores registry for `puck` source + reference; on Mac enrollment template for `mac_mic` stored hub registry, Mac folder saves envelope backup. Lock active/enforcing immediately; optional check `biometric.test.begin{purpose:"check"}` (5–8 s) anytime.

### 5.2 Auth & replacement
- First binding (no key): free. Replacing existing puck key (`replace=true`): hub verifies first ~5 s of new reading vs current key (`score ≥ threshold_cmd`); if fails/wrong phrase → `enroll.approve_required` to Mac pane ("Approve puck binding" with 60 s countdown) → `enroll.approve` (WS or `POST /api/v1/biometric/enroll/approve`) → `enroll.approved` to puck or timeout abort. Mac pane direct re-enroll uses trusted client; no phrase. Overwrite confirmation on screen.

### 5.3 Voice-confirmed disable/unbind on puck
- Disable "Disable voice lock": hub sends phrase in `biometric.test.ready` (`purpose:"disable_lock"`, `[biometric.confirm] disable_phrase="I confirm disabling biometric lock"`); puck teleprompter + start; hub checks speaker score ≥ threshold_cmd AND normalized ASR phrase match ≥0.8; on ok puck sets NVS disabled, sends `biometric.disabled {disabled:true}` → state `disabled_by_user` (template kept); failure statuses phrase_mismatch/score_low/insufficient_speech/ failed keep lock active; timeout keeps lock; no key → direct toggle; re-enable no phrase; Mac pane direct toggle of puck lock/enable via client token (`biometric.disabled.set`; trusted client UI, voice phrase required only for puck-screen operations). Replay caveat documented (anti-spoofing non-goal).
- Unbind "Unbind voice": same mechanism with separate phrase "I confirm deleting the puck voiceprint"; on ok puck deletes NVS key/template & flags, sends `biometric.key.delete/ack` / `biometric.key{present:false}`; hub marks only puck source template deleted; Mac/Windows templates unaffected; future Mac pane can unbind puck (illness); current recovery procedure USB service command + local reset. Mac pane "Delete voice from this Mac" deletes only `mac_mic` template + local folder (direct, no phrase). Archives prompt audio not deleted by voice delete.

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
- **Button priority on USB**: if prompt started by button (`activation:"button"`) phrase commands disabled; "start prompt"/"end prompt" are plain owner text (filtered normally); stop by button. Pressing button during ambient phrase-started prompt stops it immediately. After button prompt ends commands resume. Button gestures on USB confirmed.

### 7.3 Button mode
- Press-down (debounce): screen wake local + start recording immediately (no precheck, no phrase parsing); hub starts prompt. Release < threshold → gesture toggle (latch, recording continues; next press stops). Hold ≥ threshold → PTT stops on release. Toggle-latched next press stops immediately. Max duration/silence limits apply (values TODO).
- Same segment gating/animation; no command phrases; empty/foreign-only → red/neutral, empty text status none.
- Voice-confirmed disable/unbind phrase reading uses teleprompter mode, not button toggle.

### 7.4 Power & wake (battery vs USB)
- Battery: no ambient (`voice_listen_on_battery=false`; mic off in deep sleep); recording only by button; inactivity screen timeout→screen off→deep sleep; active prompt/sync/inactivity timers countdown; touch wake screen without recording (confirm); WoM significant threshold → PRE_ARMED codec/pre-roll/Wi-Fi link warm screen off no recording; button press starts recording + screen; timeout/no follow-up → deep sleep.
- USB: ambient owner-gated commands + button gestures; screen dims/off while listening; no deep sleep. Screen-off brightness/driver per flavor: LCD PWM off/ST77916 sleep; AMOLED CO5300 brightness register/SLPIN/DSTBON (see 04; init delays P0).
- Old long-press local action removed.

### 7.5 Mac client behavior
- Built-in Mic same segment gating; hub filters preview/text centrally; foreign not typed; `biometric.state` drives HUD/menu indicator green/red/neutral; empty `ready` text erases printed preview and does not press Enter; built-in mic voice commands owner-gated exact-span (button option both/hold/tap unchanged); enrollment pane/teleprompter; optional test; per-device delete direct; Voice Lock pane strings English. Dock click shows settings window (fixed).

### 7.6 Lock states & fail-open matrix
| State | Behavior | UI |
|---|---|---|
| `not_enrolled` | no biometric gating; any voice; no thresholds applied | no permanent badge; pane "Voice not bound" |
| `pending` | key awaited ≤ first verdict (~1.5 s); words withheld | neutral; woM no reads |
| `active` | enforcing (or optional diagnostic advisory) | "Lock active" |
| `key_invalid`/`model_mismatch` | fail-open any voice; notice at prompt start; repair hint re-enroll on device | brief notice + pane status |
| `disabled_by_user` | lock off; template kept; re-enable no phrase | pane toggle |
| `error` (worker/absent) | fail-open any voice | log/pane |
- Mode: `enforcing` default after valid enrollment/enable; optional diagnostic toggle `advisory` (indication+scores log only, no filtering/gating) default off; thresholds registry per source; development calibration B7 sets defaults, no user-facing wait gate. Fail-open silent, no permanent lock badges.

---

## 8. Protocol, HTTP API, DB additions (v1 optional extensions)

### 8.1 WS messages (summary; full contracts in B1)
- `hello` capabilities (puck/client): `biometric{supported,enrolled,voiceprint_id,scheme,dim,checksum}`, `archive_storage{hardware,supported,enabled,card_present,mounted,writable,free_bytes,total_bytes,reason}`, `hardware:"lcd_1_85b"|"amoled_1_75c"`. `hello_ok`: lock state/mode, archive mode, config info; для шайбы — `selected_client_id` и `devices[{client_id,name,os,zone,online,selected}]`.
- Receiver list/selection (2027-01-01): сервер ведёт реестр клиентов-приёмников и шлёт шайбе `devices.list` (broadcast при register/unregister/rename/zone/selection; throttle ≤2 Гц); шайба выбирает конкретный приёмник `select_target {mode:"explicit",target_client_id,source:"puck_touch"}`; `TargetRef.reason=manual_puck_receiver`; сервер сохраняет `pucks.selected_client_id` (+ `pin_on_return`), обновляет `puck.zone=client.zone`; при офлайне — автосброс таргета по корневому правилу, сохранённый выбор восстанавливает pin при возврате (если не переопределён клиентом); `zone.set` legacy. Ошибка `unknown_client`.
- `biometric.key` (puck→hub push), `biometric.read` (fallback), `biometric.key.delete` (hub→puck, per device), `biometric.updated`.
- `biometric.lock {state, reason?, voiceprint_id?, checksum?, mode}` server→puck/clients on change; `biometric.state` live window state; `biometric.result` final summary.
- `biometric.disabled` (puck→hub toggle status), `biometric.disabled.set` (hub→puck from Mac pane); `biometric.key.delete`/ack for per-device unbind.
- Enrollment: `enroll.begin{session_id,source,device_id,replace}`, `enroll.text`, `audio.begin{activation:"enrollment",session_id}`, `enroll.progress`, `enroll.finish`, `enroll.done{status, voiceprint?}`, `enroll.approve_required`, `enroll.approve` (Mac→hub WS or HTTP), `enroll.approved` (hub→puck).
- `biometric.test` unified (`biometric.test.begin/ready/result`): `biometric.test.begin{session_id,purpose:"check"|"disable_lock"|"unbind",source,device_id,voiceprint_id?}` → `biometric.test.ready{hint,phrase?,min_speech_ms?}` → enrollment-activation audio → `biometric.test.result{status,score,threshold,phrase_match?,voiceprint_id?}`.
- Button: `button{action:"down"|"up"|"tap", press_id, hold_ms?, gesture?:"toggle"|"push_to_talk"}`; button priority semantics above; no `cancel` on long press; long-press local action removed.
- Archive storage: `archive.storage.status{archive_storage{...}}` puck→hub on any change (включая toggle "Archive all dictations" в настройках шайбы; AMOLED строка скрыта); `archive.storage.set{enabled}` hub→puck; `archive.storage.changed{mode,puck_id?,capability?}` hub→clients optional/status; `archive.pending/ack` for push-back (puck_card only); `archive.cleared{epoch,cleared_at_ms}`.
- Removed: all `biometric.transfer.*` messages/offer flow.
- Errors: add `voiceprint_invalid`, `voiceprint_required` (future), `archive_storage_unavailable`, reasons codes (`no_slot/no_card/mount_failed/unsupported_fs/not_writable/card_full`), `enroll_failed`, `unsupported` absent (old hub uses unknown_type/bad_message). Button long-press clause removed.

### 8.2 HTTP API
| Method/Path | Purpose |
|---|---|
| `GET /api/v1/biometric/config` | enrollment sentences, model/policy defaults, confirmation phrases (English) |
| `GET/DELETE /api/v1/biometric/voiceprints/{id}` | get/backup; delete per-device template (only that source; not global) |
| `PUT /api/v1/biometric/voiceprints/{id}` | explicit restore client backup if none active for source (no tombstone across devices) |
| `GET /api/v1/biometric/voiceprints/{id}/reference` | reference audio (puck_card push-back/ref asset) |
| `POST /api/v1/biometric/enroll/approve` | approve puck re-binding/replacement (60 s) |
| `POST /api/v1/biometric/verify` | test WAV → score/verdict |
| `POST /api/v1/biometric/devices/{device_id}/lock` | disable/enable lock on device (template kept; trusted client direct; puck-screen disable requires voice phrase; enable no phrase) |
| `POST /api/v1/biometric/devices/{device_id}/unbind` | future: delete device voice (Mac pane; puck local phrase primary) |
| `POST /api/v1/archive/storage/enable {device_id, enabled}` | set puck `archive_storage_enabled` (hub sends `archive.storage.set`) |
| `POST /api/v1/archive/clear {scope:"mac_local"|"puck_card", device_id?}` | clear active archive (mac_local clears Mac archive/DB/texts; puck_card local clear/epoch) |
| `GET /api/v1/puck/deliveries/{id}/audio` | puck delivery download (Range/ETag, puck_token, puck_card mode); `/api/v1/prompts/{id}/audio` remains Client\|Hermes |
| `/api/v1/status` | `biometric`, `archive{mode,puck_id?,capability{},enabled,reason}` |
| Removed | `/api/v1/biometric/transfer`, `/transfers`, `/adapt` |

### 8.3 DB migrations
- `voiceprints`: as §4.4; `prompts`: biometric_status/coverage/score/foreign_ms/archive_location; `puck_deliveries`; `archive_settings` (mode, archive_puck_id, backfill flags); no `transfers`.

---

## 9. Dual archive storage strategy (summary; full details `04`)

- Effective mode from `ArchiveStoragePolicy`: `puck_card` iff configured `archive_puck_id` puck has `hardware && supported && enabled` and reachable; otherwise `mac_local`. `supported` = TF hardware && card present && writable FAT32 mount && write-probe && free ≥ effective threshold (`max(archive.min_free_bytes=256 MiB, 5% of total_bytes)` proposed default, confirm); false incl. AMOLED no slot, no card, invalid fs, read-only, full.
- `mac_local` (`LocalArchiveStrategy`): Mac archive stores all prompts all sources; no deliveries; reference hub only. AMOLED/no puck/LCD without card/disabled all use this. Full Mac archive behavior restored.
- `puck_card` (`PuckCardArchiveStrategy`): all finalized prompts all sources queued; FLAC lossless layout/ledger/sha/ack/Range; optional explicit-enable backfill of existing Mac archive (`archive.backfill_on_enable=true` default; never on mere connect); optional delete local Mac audio after ack (`delete_local_after_puck_ack=true`); reference pushed to TF (`pushback_include_ref=true`); local offline clear on puck with epoch sync; retention until ack; pause during prompt; multi-puck via `archive_puck_id`.
- Fallback: card removed/invalid/full/disabled/offline → switch `mac_local` for new prompts; old card-only audio remains on card (no auto rehydration), Mac DB/text remains; status/notice. On valid card return & enabled=true → resume `puck_card` (no repeated dialog).
- Dialog/capability: capability false→true while `enabled=false` → Mac UI dialog "Memory card ready. Store archive on puck?" [Enable]/[Later]; enabling stored on puck NVS; puck settings row primary (toggle "Archive all dictations"); **AMOLED puck settings row hidden entirely** (no TF slot; 2027-01-01 user requirement); no dialog for AMOLED/no_slot. Mac pane keeps informational line "AMOLED puck - no card slot, archive on Mac".
- Clear archive: `mac_local` → Mac pane clear removes Mac audio/text/DB entries; `puck_card` → puck settings local offline clear `/voiceinput/archive/*` + epoch; Mac pane may mirror online. Voice key/template not touched by archive clear.

---

## 10. Puck firmware architecture (flavors & GoF)

- Repo layout per `04` §4: `device_s3/firmware/{board_api,app_core,ui_common,flavors/lcd_1_85b,flavors/amoled_1_75c,main}`; CMake `BOARD_FLAVOR` selects flavor; builds `voiceinput-puck-lcd` and `voiceinput-puck-amoled`.
- Common `app_core`: AppController, AudioPipeline (ES7210 stereo 16k, frames 20 ms), NetClient/WS codec, EnrollmentSession/TeleprompterModel (reducer)/ReceiverListModel, PromptAnimationController + `SineWaveField` (модель живых пересекающихся синусоид: фазы/амплитуда от RMS/состояния/цвета owner/foreign/neutral, LUT, host-тесты), BiometricKeyStore (NVS envelope validation), ArchiveSyncManager (used only when strategy `TfCardArchiveStorage` reports supported+enabled), SettingsModel/power/button FSM per interfaces. No board `#ifdef` in common logic.
- Common `ui_common` (три экрана по `plans/device_s3/04-ui-touch-zones.md` §8): `theme/ThemeProfile`, `animations/SineWaveRenderer` (LVGL canvas/LUT/glow/AA/dirty region), `widgets/{BatteryArc,SectorButton,ReceiverRing,BottomSectorButton}`, `screens/{ScreenRouter,MainScreen,SettingsScreen,TeleprompterScreen}`, `teleprompter/WordFlowLayout`, `resources/{icons,fonts}`; flavors supply `DisplayProfile{px_per_mm,arc_thickness_px (~23 LCD / ~31 AMOLED),fps_cap,theme}`. Main screen — синусоиды в центре, внешняя дуга батареи ~3 мм (зелёный→красный), кольцо секторных кнопок приёмников из `devices.list`, нижняя шестерёнка → настройки; настройки — привязка/отвязка Voice Lock + canonical disable/enable, toggle архива только при TF-слоте (AMOLED скрыта), mute; телепромптер — текст почти на весь экран, цвета слов sky→dark blue, "Done". `PromptAnimationController` управляет волнами в записи, биометрический цвет (owner green/foreign red, idle без красного), плавные кроссфейды 150–300 мс.
- `board_api` interfaces (**Adapter/Strategy**): `IDisplay` (init/show/hide/brightness/sleep/wake/even-area contract/theme profile), `ITouch`, `IImu` (WoM), `IPowerMonitor`, `IArchiveStorage` (`status()` capability, mount/probe/write/delete/ledger), `IPins`.
- `lcd_1_85b`: old PINMAP; `TfCardArchiveStorage` (SDMMC 4-bit, FAT32 probe, free space, write/read ledger); ST77916/CST816S/BQ27220/ETA6098/PCF85063/QMI8658A adapters. `archive_storage.hardware=true`; runtime supported depends card.
- `amoled_1_75c`: PINMAP_AMOLED; CO5300 display (brightness 0x51, ACL, even coordinates, 50-line PSRAM double buffer, dark theme, brightness limit, SLPIN/DSTBON, init delays 600+600 ms/SLPOUT 120 ms—audio starts before screen), CST9217 touch (GPIO11/2 mirror), AXP2101 power (STATUS1 bit5 USB detect, percent 0xA4, VBAT/VBUS/VSYS, ALDO1 MIC, charge config), QMI8658C INT1 GPIO21; `NoTfArchiveStorage` always `{hardware:false,supported:false,enabled:false,reason:"no_slot"}`; settings row disabled. 32 MB flash/NVS key fits.
- UI/animation budgets: shared UI but AMOLED dark-first (black background, thin local glowing waves/ring, green efficient, compact red foreign indicator, no full-screen flashes), 466×466=1.676× pixels/LCD full-frame 434 KB vs 259 KB, 30 fps baseline/60 fps light, sine-wave canvas render ≤6–8 ms LCD/≤8–10 ms AMOLED, stress benchmark both flavors (audio+Wi-Fi+sine-wave animation+teleprompter+sync); LCD 16-line internal vs AMOLED 50-line PSRAM buffers; AMOLED init/first-frame latency measure; animation timer stopped when screen off. Legacy LCD BSP vs esp_board_manager AMOLED BSP wrappers in flavor BSP folders; IDF common 5.5.5 preferred (LCD plan 5.5.4 conflict—verify/fallback separate).
- Per-flavor test matrix: host tests shared core + each flavor adapters/strategies; on-device P0 for each board incl. wake pins, PMU, display, touch, archive capability, button, stress, power.

---

## 11. macOS client changes

- Voice Lock pane (English): status card/lock states/mode; teleprompter enrollment + highlight; "Check voice"; "Disable lock on this Mac"; "Delete voice from this Mac" (per-device, confirmation sheet); explicit "Restore from folder"; reveal folder. Remove transfer device list/buttons/approval lineage; keep enrollment replacement approval row (`enroll.approve`). No advisory wording by default.
- Archive pane/storage UI: status mode `mac_local` vs `puck_card` + device/card capability/free; toggle mirror of puck `archive_storage.enabled`; dialog on `supported false→true && enabled=false` (LCD card ready) [Enable]/[Later]; fallback warning when supported goes false/offline; AMOLED row "AMOLED puck - no card slot, archive on Mac"; "Clear archive" per active mode; reveal folder. Existing archive upload (`archive_ring` original quality FLAC → server) unchanged; server policy decides storage/deletion.
- Dock click fix: `handle_reopen` selects this Mac and shows/unminimizes/focuses settings window (implemented, built/installed/restarted; docs updated; committed in `9036c3d`).
- Settings UI redesign U1 per `03` (+ §9 revision): sidebar groups (Обзор, Сервер, Голос и ввод, Voice Lock, Архив, Права, Общие, Диагностика), grouped cards, native-feeling controls, dark/light, accessibility; no buttons-as-tabs.

---

## 12. Configuration defaults (server `$DATA/config.toml`)

```toml
[biometric]
enabled = true
model = "campplus_voxceleb_v1"
policy = "fail_open"            # fail_closed reserved
threshold = 0.40                # placeholder until B7 calibration
reject_margin = 0.05
threshold_cmd = 0.40
window_ms = 1500
hop_ms = 1000
min_speech_ms = 800
strict_segment_gate = true      # ordered owner-verified emission
diagnostic_advisory = false     # optional indication-only mode; default off

[biometric.enrollment]
sentences = [                    # proposed default text (T1/B3; confirm wording)
  "This morning I recorded a short voice message for my home server.",
  "Then I checked the archive, opened the needed file, and added a few important notes.",
  "Now the voice lock reliably recognizes me and keeps my work organized.",
]
min_read_seconds = 20
max_read_seconds = 60
min_speech_ms = 15000
chunk_min_ms = 1500
chunk_max_ms = 5000
chunk_min_cos = 0.55
sentence_match_ratio = 0.8
highlight_throttle_ms = 100
test_phrase_optional = true

[biometric.confirm]
disable_phrase = "I confirm disabling biometric lock"
unbind_phrase  = "I confirm deleting the puck voiceprint"
confirm_min_speech_ms = 1500
confirm_phrase_match_ratio = 0.8

[button]
ptt_threshold_ms = 600
button_talk_on_usb = true

[archive]
mode = "auto"                   # auto -> mac_local unless archive_puck config enabled; mac_local | puck_card override
archive_puck_id = ""            # set when user enables puck card storage
min_free_bytes = 268435456      # proposed effective threshold = max(this, 5% total); confirm
backfill_on_enable = true       # explicit enable may copy existing Mac archive; never on connect
delete_local_after_puck_ack = true
pushback_include_ref = true     # effective only in puck_card mode
pause_during_prompt = true
download_chunk_bytes = 8192
max_download_bytes_per_sec = 2000000
retention_until_puck_delivered = true
card_poll_interval_ms = 1500    # LCD awake mount probe/card polling
```

Client config: Voice Lock/Archive UI state only; no key-transfer fields. AMOLED has no server config change; capability runtime.

---

## 12.1 Development order & gates (user requirement)

1. **Phase S — Server first (B1 → B2 → B3 → B4):** protocol/contracts, model/embedder/registry, segment+command gating/lock states/button FSM, enrollment teleprompter service (T1–T5, T7 protocol side), archive dual-storage strategies/APIs, all server tests + mock flows (mock puck/client fixtures). Biometric logic lives in the hub server; nothing in Mac client/puck computes embeddings or lock decisions in v1.
2. **Phase M — macOS client (B5 Voice Lock + Archive UI with teleprompter T6/T7; then U1 settings redesign after B5 functional, may overlap):** wire to real server/model; enroll Mac mic via teleprompter; verify **Gate G-Mac**: enrolling once activates enforcing immediately; owner words typed, foreign filtered + red indicator, commands owner-gated, per-device delete/disable, archive mode dialog/fallback, tests+build green. **Only after G-Mac passes move to puck.**
3. **Phase P — Puck firmware last (B6):** Espressif IDE setup + hardware P0 for LCD first, AMOLED second; create shared repo/flavors; port protocol/UI (T8), key, disable/unbind phrase UI, button/power/archive; hardware validation deferred here.
4. **Phase C — Calibration & polish (B7):** thresholds/per-mic conditions, AMOLED power/FPS, docs sync.

## 13. Milestones

| # | Scope | DoD |
|---|---|---|
| **B0 — Research/decisions (done)** | Research, GLM review, user decisions, AMOLED variant research | Docs `Biometric log/` + `device_s3/hardware/...` |
| **B1 — Contracts** | Protocol crate/fixtures/error codes/DB migrations/config; add `archive_storage` capability + `archive.storage.status/set/changed`, enrollment/test/button/lock/key messages (remove transfer); per-device delete/unbind/disable; storage policy fields; **`devices.list`/`hello_ok.devices`/`select_target explicit` с шайбы, `manual_puck_receiver`, `unknown_client`, `pucks.selected_client_id/pin_on_return`**; update canonical plans/knowledge per audit in 04 | Protocol tests/goldens + C++ parity spec; fmt/clippy |
| **B2 — Hub biometric core** | model manifest/fetch; Rust fbank/CMVN parity; `ort` embedder + Mock; envelope template/validation/centroid; registry/repository; CLI `biometric model/analyze/verify/show` (no transfer CLI); HTTP voiceprints/test/approve/reference; tests | Unit/integration tests; parity; Rust RSS/latency recorded |
| **B3 — Hub runtime gating + enrollment** | Segment mask gate integrated into prompt audio/ASR words; filtered preview/final/status; `biometric.state/result/lock`; exact-span command gate; USB button priority/button FSM toggle/PTT; enrollment teleprompter service/progress/quality gate/key delivery; disable/unbind voice-confirm test purpose; auth replace/approve; fail-open matrix; DB | Existing server tests + new; mock-flow same/diff speaker; command/button/USB priority tests; enrollment fixture tests; per-device delete/disable/unbind tests |
| **B4 — Hub archive storage strategies** | `ArchiveStoragePolicy` + `LocalArchiveStrategy` + `PuckCardArchiveStrategy`; `archive_storage` tracker/messages/endpoints; capability false→true dialog signal; mode fallback; explicit-enable backfill; conditional delete-local/ref/clear/epoch; per-device clear; push-back queue active only puck_card; tests with MockPuck (LCD) + MockAmoled (no TF) | Tests: AMOLED always mac_local no deliveries; LCD supported rules simulate insert/remove/full/format; enable/disable/fallback/backfill/no-copy-on-connect; ledger/ack/clear epoch; HTTP Range/puck endpoint; retention; concurrency immediate prompt |
| **B5 — macOS client Voice Lock + Archive UI (Phase M, before puck)** | English Voice Lock pane with reusable teleprompter UI/reducer (T6) and enrollment orchestration (T7); test; disable/delete this Mac; restore; folder; Archive pane storage status/capability dialog/enable/fallback warning/clear; HUD indicators; Dock tests; API integration | Existing 101 tests + new UI tests incl. teleprompter progress fixture replay; npm build; **Gate G-Mac**: live integration with real server/model on Mac mic — enroll once → enforcing immediately; owner typed / foreign filtered + red HUD; commands owner-gated; delete/disable; archive mode/dialog/fallback; no puck needed |
| **B6 — Puck firmware flavors (Phase P, LAST; start only after Gate G-Mac)** | Preceded by Espressif IDE setup + P0 hardware validation LCD first, then AMOLED (flavor second) + stress benchmarks; no puck work before Gate G-Mac. Reuse shared progress contract/T8 teleprompter reducer; Create shared repo/flavors (`board_api`, `app_core`, `ui_common`, `flavors/lcd_1_85b`, `flavors/amoled_1_75c`); shared protocol/UI/enrollment/animations; **three-screen UI per 04** (Main sine waves/battery arc/receiver ring/gear, Settings Voice Lock bind/unbind + TF-only archive toggle + mute, Teleprompter text colors/"Done"); server devices list + `select_target explicit`; LCD drivers + TfCardArchiveStorage capability; AMOLED CO5300/CST9217/AXP2101/QMI8658C + NoTfArchiveStorage (archive toggle **hidden**); key NVS/enroll/disable/unbind phrases; button USB priority/toggle/PTT; power/WoM per flavor; archive sync LCD only; teleprompter/animation dark AMOLED; host + on-device checklist | Host tests both flavors (SineWaveField/WordFlowLayout/hit-test/reducer); on-device: LCD key/archive capability/insert-free dialog signal/power-button/USB/toggle/lock confirm phrases/stress/screens/60fps budget; AMOLED dark sine-wave animation/audio-first/first-frame timing/PMU/USB detect/wake pins/no TF capability false/settings archive row hidden/stress/power; LED ring receiver list/selection/offline; both key persist and voice flows |
| **B7 — Calibration & polish** | Real owner/impostor/noise/distance calibration both device mics; thresholds update; AMOLED power/FPS measurements; docs sync (`01_research`, canonical plans/knowledge per audit); memory; TODOs review | Calibration table; thresholds finalized; stress/power results; all tests green |
| **U1 — Settings UI redesign (Phase M, after/parallel to B5 functional)** | Research tasks R-UI-1..6 + implementation 1–11 in `03` + revision §9: sidebar navigation (no buttons-as-tabs), grouped cards, window chrome/vibrancy, Voice Lock + Archive storage panes/dialogs, accessibility, screenshots light/dark, optional SwiftUI prototype gate | Tokens/IA; redesigned window build; existing client tests + new UI tests + npm build; manual macOS review; docs updated |

---

## 14. Test plan and acceptance criteria

- Protocol fixtures (archive_storage fields/status/set, lock/key/delete, enroll/test disable/unbind, button gestures; removed transfer absent); unknown-field tolerance; C++ parity.
- Template envelope/checksum/centroid/norm/invalid; hub auto-register self-contained puck key on fresh DB.
- Mask: mixed-speaker timeline fixtures (owner→foreign→owner), ordered emission, prior/uncertain/3 s window, boundary remask, `insufficient`, short prompt, statuses; commands exact span owner/foreign, idle no state; USB button priority (button prompt phrases typed as text; button press stops ambient prompt); button toggle/PTT/latches; battery/WoM states.
- Enrollment alignment/progress/finish/quality statuses; replacement auth voice-check/approve/timeout; disable/unbind phrase flows (ok/score_low/phrase_mismatch/insufficient/failed/timeout/no-key direct/re-enable); per-device delete isolation, no global unenroll, Mac delete direct.
- Archive dual strategy: AMOLED mock (hardware false/no slot) stays mac_local, no deliveries/dialogs; LCD capability matrix (no card/no slot? supported false; FAT32 write ok free ok → true; write fail/ro/full/format fail → false); false→true sends dialog signal; enable toggles puck NVS/status; mode switches mac_local↔puck_card; fallback on card removal/offline; explicit enable backfill vs no copy on connect; local cleanup after ack conditional; local clear offline epoch; mac_local clear Mac archive; reference only puck_card; multi-puck archive_puck_id; immediate next prompt concurrency; retention until ack.
- Regression: existing server/protocol/mac tests + npm build; fmt/clippy.
- Acceptance: biometric logic confirmed server-side (Mac client/puck only UI/audio/key agent); development order server→Mac→puck verified with Gate G-Mac documented before B6 start; teleprompter decomposition verified in stages: server T1–T5 + Mac T6/T7/T10 at Gate G-Mac (Mac renders same server progress fixtures — word states/sentence advance — and works with real model); puck T8/T9(C++ parity)/T10 completed in B6; fail-open silent no-key/no-lock; enrollment once per device → lock enforcing immediately (no advisory waiting); disable/unbind on puck requires phrase, fails keep state; exact-span stop limitation documented; per-device delete leaves other devices; Mac archive full in mac_local (incl. AMOLED); LCD card-ready false→true triggers enable dialog; enabled → puck_card with push-back; card removal/full falls back Mac for new prompts; connect alone copies nothing; clear archive works offline on LCD puck in puck_card and on Mac in mac_local; **AMOLED puck settings archive toggle hidden**; **puck three screens: smooth sine-wave animation during dictation, outer battery arc ~3 mm green→red, receiver ring from server devices list with selection/persistence/offline, gear→settings, settings bind/unbind + TF-only archive toggle + mute, teleprompter text/color progression/"Done"**; firmware builds from one repo two flavor folders; both boards pass key/audio/button/power/UI stress acceptance; settings UI System Settings style.

---

## 15. Risks / future / TODOs

- Calibration on real voices/noise per device; command span overlap limitation; microphone-domain differences Mac vs puck (no transfer by design; each device enrolls own voice).
- AMOLED display power/wake/init delay/burn-in/stress; no TF slot limits archive strategy; AXP2101 driver/pin differences; touch/IMU/wake pin remap; IDF/BSP compatibility for both flavors.
- Dual storage transitions (card removal/full/offline/new puck) and local copy deletion vs backup semantics; explicit-enable backfill; multi-puck owner; card unencrypted/FAT32 single point; local clear epoch sync.
- Replay/cloning non-goal; future adaptation/diagnostic/anti-spoofing; Windows client later.
- TODO confirm: backfill_on_enable, delete_local_after_puck_ack, default storage toggle off, card-ready dialog location, min_free threshold formula/polling, touch wake, button stop timeout, common IDF version; enrollment sentence wording; sync remaining canonical protocol/server/mac-client/device_s3 contracts in B1 (audit `05`); Dock committed `9036c3d`.

## Решения владельца 2027-01-02 (Voice Lock, реестр VL-1..VL-7, Q-08..Q-19, VL-65)

- **VL-1**: до B3 измерить ошибку живых word timestamps (p50/p95 на размеченных WAV + delayed-delta mock 400 мс); для точного span-гейта и привязки слов к окнам использовать `transcribe_file` с `word_timestamps` на кольцевом срезе ~3 с.
- **VL-2**: `uncertain = hold`; резолв следующим окном или 3-секундным окном; если снова uncertain — политика по умолчанию `prior` (`uncertain_policy` конфигурируемая); prior в начале = owner, после чужого сегмента = foreign. Табличный тест owner/uncertain/foreign/uncertain/owner.
- **VL-3**: хвостовое право-выровненное окно `[T−1.5, T]` на остановке; промпты <1.5 с или речь < `min_speech_ms` → исход `insufficient`, текст **emit** со статусом `insufficient`; правило начала до первого окна (сдвинутое полное окно до первого окна); тесты T=0.6/1.4/2.49/10.49 с.
- **VL-4**: единый гибрид: `enroll.begin` с опциональным `stream_id`; при открытом потоке временно отвести его под привязку, иначе открыть обычный поток привязки; общая логика ASR/прогресса, разная только обвязка жизненного цикла потока.
- **VL-5**: хаб владеет `lock_enabled` на `(source_kind, device_id)` с `revision` в реестре/БД; шайба кэширует, шлёт флаг+revision в `hello`; побеждает старшая revision; тесты офлайн-переключения, рестарта хаба, обеих сторон.
- **VL-6**: отложенное удаление на устройство: на `biometric.key` с удалённым `voiceprint_id` хаб отвечает `biometric.key.delete`, не регистрирует до ack; новый хаб без строки авторегистрирует.
- **VL-7**: текст привязки 65–75 слов (4–5 коротких или 3 длинных предложения); пороги `min_speech_ms=15 с` / `min_read_seconds=20 с` из одной константы; конфиг-тест `words/3.0 >= min_speech_ms`; пилот с 3 читателями до B3; при `can_finish=true` активируется Done, остаток текста остаётся видимым.
- **VL-8..VL-12**: окно с ближайшим центром/взвешивание по перекрытию; резолв-окно 3 с и правила порога/слов; окна с малой речью не мечатся чужими (низкоречевые окна → neutral/prior); старт окон от первой voiced фразы/pre-roll (anchor); финальный remask граничных слов около смены говорящего/uncertain, >40 сегментов → live mask.
- **VL-14/15**: live fallback только owner-verified слова; пустой ready (нет речи владельца) → `text:""`, `biometric.status="none"`, клиент стирает превью, `live_fallback` только из owner-verified слов, архив сохраняется.
- **VL-16/17/18/19**: PendingVerify/дедлайн до вердикта; команды threshold_cmd/min_speech; auto-enter суффикс оценивается отдельно от стоп-фразы; latency budget + quick Enter (сегменты/окна выдаются вовремя).
- **VL-21/22**: поля `biometric.result {coverage, foreign_ms, mean_score}` суммируются без двойного счёта, границы статусов verified/partial/none/insufficient/disabled/error заданы; `biometric.state` различает checking/pending, HUD объясняет задержку.
- **VL-23..VL-27**: окончание enrollment решает серверный `can_finish` в `enroll.progress`; сообщение `enroll.cancel`, `enroll.done{status:"aborted"}`; состояние `AwaitingApproval`, `enroll.approve{approved:false}`, таймеры/дисконнект; self-consistency leave-one-out с ≥6 чанками или фиксированным чанком 2–3 с.
- **VL-29..VL-63**: fuzzy-правила телепромптера (AND/OR определены, ≥4 букв fuzzy, последнее слово не прыгает вперёд); язык по умолчанию `en`; `pending_store` до подтверждения записи ключа + `biometric.key.deleted`; замена ключа только после привязки/подтверждения (Q-08 `key_changed`/approve, `device_key_absent`/`not_enrolled`); проверка source/device_id/hardware ключа; envelope как TEXT + колонки-индекс, byte-equal round-trip; контракт voiceprint.json: `purpose` опционален, `audio_sha256` определён, маппинг `hardware` (`HardwareKind`); `biometric.key.delete/deleted`, `pending_store`; удаление везде (ref+embedding+card copy, Q-14); при смене модели перевывод шаблонов из `enroll.flac`, старая модель до миграции всех источников (Q-13); пороги per-source `[biometric.thresholds.<source_kind>.<hardware>]`; disable фраза key word; fail-open notice; per-source lock display; `input_device` в `audio.begin`; `card_id`/epoch/ack по sha (VL-73..75); Q-15 копия ref на карту по умолчанию; Q-16 ack = запись+fsync+rename+read-back hash, Mac-копия удаляется после проверки и 72 ч grace, bulk не трогать, диалог называет объём и предлагает оставить копию, доставка ставится после upload оригинала/таймаута; Q-17 старые записи копируются только по явному запросу, тумблер архива на карту выключен, лимит `max(256 MiB, 5%)` + гистерезис возврата (например 7%); Q-18 калибровка разово в разработке до G-Mac на открытых многоголосых датасетах (пороги прошиты дефолтами для всех Mac, пользователь делает только enrollment, числовые критерии G-Mac на датасетах); Q-19 карта входит в G-Mac + runnable `mock-puck` CLI; `pushback_include_ref=false` по умолчанию.

### Контракт mock-puck CLI (B4, Q-19)

- Запуск: `mock-puck --hub ws://127.0.0.1:8720 --token <puck_token> --device-id puck-mock-01 --zone mac [--card-state present|absent|full|unavailable] [--card-dir DIR] [--ledger FILE] [--script FILE] [--no-archive]`.
- Подключение как `/ws/puck` (hello с `hardware=lcd_1_85b`, `capabilities.has_slot=true`, `archive_storage{supported,enabled,has_slot,reason,free_bytes,total_bytes,card_id,epoch,mode}`), ping/pong по контракту.
- Виртуальная карта: состояния `present` (writable FAT32, free ≥ лимита), `absent` (нет карты → `supported=false reason=no_card`), `full` (free ниже порога → `supported=false reason=low_space`), `unavailable` (ошибка монтирования/ввода-вывода → `reason=io_error`). Переключение состояний — команды stdin или `--script` (JSON-строки `{at_ms, action:"card_state"|"clear"|"ack_fail"|"download_fail"|"select", ...}`).
- Приём `archive.pending {delivery_id, sha256, size, path?}`: скачивание `GET /api/v1/prompts/{prompt_id}/audio` (или `path`) в `DIR/.tmp-<delivery_id>` → fsync → rename в итоговый путь → read-back SHA-256 → сравнение с `sha256`/`size` → только затем `archive.ack {delivery_id, sha256, size}`; при несовпадении/ошибке ack не отправляется, попытка помечается failed и повторяется по правилам хаба.
- Локальный ledger (append-only JSONL) хранит доставки и epoch; `clear` удаляет файлы по epoch/списку доставленных и шлёт `archive.cleared{epoch,cleared_at_ms}`; `archive.storage.status` шлётся при каждом изменении карты/тумблера и в hello.
- Используется в G-Mac (Q-19) и тестах хаба; не требует TF-железа и не меняет пользовательские данные (работает в `--card-dir`).
