# VoiceInput server + protocol runbook

## Layout
- `protocol/rust/voiceinput-protocol` — crate `voiceinput-protocol` (edition 2024, serde): constants, binary audio frames, WS message types (client↔server, puck↔server), HTTP DTOs, ids, errors, `Validate` trait, unit + proptest tests.
- `server/` — crate `voice-input-server` (Rust, axum/tokio, rusqlite bundled FTS5, flacenc/claxon, reqwest, tokio-tungstenite): WS `/ws/client`, `/ws/puck`, HTTP API `/api/v1/*`, hub engine actor (routing, audio pipeline, commands, delivery), FLAC/WAV archive + SQLite WAL/FTS5, MLX adversarial ASR adapter + supervisor, CLI.
- `server/tests/fixtures/*.wav` — small Russian speech fixtures generated via macOS `say -v Milena` + `afconvert` (16 kHz mono PCM16), used by real MLX tests/bench.
- `server/launchd/com.alex.voiceinput.server.plist`, `server/scripts/{install,uninstall,fetch-models}.sh`, `server/config.example.toml`.

## Data / config / tokens
- Default data dir: `~/Library/Application Support/VoiceInputServer` (`VOICEINPUT_DATA_DIR` overrides). Config: `$DATA/config.toml` (`--config` or `VOICEINPUT_CONFIG` overrides).
- User-facing archive root: **`~/Documents/voice/input`** (`[storage].prompts_dir`; empty = this default). Per local day `YYYY-MM-DD/` it stores flat prompt files `<HHMMSS>_<prompt_id>.flac|.wav` (archive), `<HHMMSS>_<prompt_id>_asr.wav` (16 kHz mono for ASR) and an accumulated **`transcriptions.txt`** with one timestamped paragraph per prompt (`[YYYY-MM-DD HH:MM:SS] text`, blank line between entries; failed prompts get `[не распознано: error_code]`). Files can be opened/listened/deleted manually; deleting audio returns 404 from API while SQLite text/search stays intact. Legacy `$DATA/audio/prompts/<id>/...` is migrated once on startup and existing ready transcripts are appended to the day's text file. Upload staging stays in `$DATA/audio/tmp`.
- On first `serve` (or CLI needing config) `config.toml` is created with randomly generated `client_token`, `puck_token`, `hermes_token` (base64url 32B) and mode `0600`; tokens are never logged. `voice-input-server tokens generate` prints fresh tokens as JSON without modifying config.
- `voice-input-server models fetch` streams `models/en-ru-uk.tzf.gz` to `$DATA/models/hf/` (no big RAM buffers), verifies SHA-256, writes `$DATA/models/manifest.json` with HF revision, pack SHA-256/size, runtime/checkpoint SHA-256 from HF manifest, mlx-audio version/git commit, languages.
- `voice-input-server doctor [--json]` checks config, dirs, SQLite/FTS5, manifest, MLX `/v1/models`; never prints tokens.

## ASR / MLX
- Target: `mlx-audio.server` on `http://127.0.0.1:8731` (python from `$DATA/mlx-venv/bin/python`). TinyASR `TelegramMessenger/TinyASR` pack `en-ru-uk` with HF cache at `$DATA/mlx-cache`.
- Note: PyPI wheel mlx-audio 0.6.13 lacked TinyASR; the venv was updated from upstream git main commit `264110a753ae37f31c6813e23ee1ed5ea90e5326` (still version 0.6.13) where `mlx_audio.stt.models.tinyasr` exists. Reinstall if the venv is recreated:
  `GIT_TERMINAL_PROMPT=0 "$DATA/mlx-venv/bin/pip" install --no-deps --force-reinstall "git+https://github.com/Blaizzy/mlx-audio.git@264110a753ae37f31c6813e23ee1ed5ea90e5326"`
- Final pass: `POST /v1/audio/transcriptions` (multipart WAV 16k mono, `language=ru`, `response_format=verbose_json`, `word_timestamps=true`); TinyASR default beam is 4 (endpoint has no beam parameter).
- Live streaming (current): persistent TinyASR `StreamingSession` over WS `/v1/realtime?model=TelegramMessenger/TinyASR&language=ru`; adapter sends PCM16 in 60 ms chunks, deltas give `Partial{preview_only:true}`, authoritative snapshots every ~260 ms give `Partial{preview_only:false}` for command detection, `finish()` commits and yields `Commit`; word timestamps compensate ~0.6 s streaming delay via delta arrival checkpoints. Language `ru` requires the venv patch `server/scripts/patch_mlx_realtime_language.py`. Legacy `/v1/audio/transcriptions/realtime` + `patch_mlx_partials.py` are obsolete for live.
- Supervisor (`MlxSupervisor` in `src/asr/supervisor.rs`): adopts an already healthy external server on 8731, otherwise spawns `python -m mlx_audio.server --host 127.0.0.1 --port 8731 --log-dir $DATA/logs` with stdout/stderr `$DATA/logs/mlx-audio.log`, pid `$DATA/run/mlx-audio.pid`, `HF_HOME=$DATA/mlx-cache`, warms model via `POST /v1/models?model_name=...`, health checks every `mlx_health_interval_ms`, exponential restart backoff 1→2→…≤30 s, 10-minute restart-loop guard, status fields (`mlx_pid`, `mlx_restarts`, `mlx_last_error`, `mlx_rss_bytes`, `asr.ready`) exposed in `/api/v1/status`.

## Commands
```
voice-input-server serve [--config PATH] [--port N] [--bind IP]
voice-input-server doctor [--json]
voice-input-server models fetch | models list
voice-input-server tokens generate | tokens check
voice-input-server db migrate | db stats
voice-input-server version
```
`serve` holds a single-instance flock on `$DATA/run/server.lock`, binds `0.0.0.0:8720` by default, logs JSON-ish lines to daily `$DATA/logs/server.log.YYYY-MM-DD` (no tokens), handles SIGINT/SIGTERM gracefully: stops accepting connections, finalizes an active recording within 2 s as `status=ready, truncated=true, error.code=server_shutdown` (live-fallback text, archive best-effort), broadcasts `recording.finalized`, sends `capture.stop {reason:"server_shutdown"}`, closes every WS with code **4413** `server_shutdown`, waits briefly for close frames, stops the supervisor child and removes the pid file.

## LaunchAgent
- `server/launchd/com.alex.voiceinput.server.plist` (label `com.alex.voiceinput.server`, RunAtLoad, KeepAlive dict `SuccessfulExit=false/NetworkState=false`, ThrottleInterval 5, ProcessType Standard, logs `$DATA/logs/launchd.{out,err}.log`).
- `server/scripts/install.sh` builds release, renders plist for current `$HOME`/repo paths (backs up existing plist), `launchctl bootstrap gui/$UID`.
- `server/scripts/uninstall.sh [--purge]` bootouts, backs up/removes plist, keeps data unless `--purge`.
- `server/scripts/fetch-models.sh` wraps `models fetch` (builds if needed).

## API / WS summary
- Auth: `Authorization: Bearer <token>`; WS also accepts `?token=` (puck query token). Role tokens: client_token (clients HTTP+WS), puck_token (puck WS), hermes_token (Hermes HTTP, ready prompts only).
- `/health` (loopback without token when `http.health_public=false`), `/api/v1/status`, `/api/v1/prompts` (`since_seq` / `since_updated_seq` cursor rules, `since_updated_seq` disables status filter by default and returns all statuses for client; Hermes sees ready only), `/prompts/{id}`, `/prompts/{id}/audio` Range, `/prompts/{id}/asr-audio` Range, PUT `/prompts/{id}/archive-audio` (`audio/flac`/`audio/wav`, streaming to tmp, sha256 check, idempotent same sha, mismatch > tolerance flag; WAV stored as `.wav`, FLAC stored as `.flac`), `/search` (FTS5 unicode61 + prefix for tokens ≥3 chars, HTML-escaped snippet with `<mark>`, bm25, rate limit), `/export.jsonl` (`X-Next-Since-Seq`, keeps previous cursor on empty page), `/clients`, `/pucks`, POST `/target`, POST `/language`, GET `/config/public`.
- WS: hello/hello_ok first, capture.start/stop, audio.begin/end, binary 20-byte LE headers frames (max 4096 bytes; > closes 1009), bad frame ×3 closes stream with error bad_frame, ping/pong, idle/hello timeouts (4408), protocol version 2 closes 4402, duplicate connection closes old 4403. Routing: auto by activity with hysteresis/debounce, pinned target auto-resets when pinned client goes offline, one-shot triggers don't change mode, puck priority in matching zone, USB puck listens commands and ignores button for recording, battery puck button toggle, client commands-stream button override, fresh button/hotkey streams, source_lost grace + resume via `resume_of_stream_id`, cancel, delivery text→text.ack (5s timeout → unknown, no redelivery after reconnect D20).

## Tests / bench
- Protocol: `cd protocol/rust/voiceinput-protocol && cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
- Server: `cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`
- Real MLX tests/bench require `mlx-audio.server` up on 8731 with TinyASR loaded (they skip gracefully otherwise):
  `cargo test --release --test real_mlx real_mlx_bench -- --ignored --nocapture`

- Live ASR uses `/v1/realtime?model=...&language=ru` (persistent TinyASR StreamingSession, manual commit): apply `python3 server/scripts/patch_mlx_realtime_language.py` to venv `server.py` once (and again after venv recreation), restart MLX. `server/scripts/patch_mlx_partials.py` is an obsolete historical patch for the old `/v1/audio/transcriptions/realtime` endpoint — harmless, not required for live.

- Protocol golden fixtures: `protocol/fixtures/v1/*.json` are generated by `cargo run --example gen_fixtures -- ../../fixtures/v1` from `protocol/rust/voiceinput-protocol` and checked by `tests/fixtures.rs`. Protocol now has 26 tests, server 79 tests (61 unit + 2 http_limits + 12 mock_flows + 3 real_mlx + 1 supervisor; 1 ignored bench).
