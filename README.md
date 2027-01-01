<p align="center">
  <img src="docs/assets/banner.svg" alt="VoiceInput — local AI voice typing and dictation for macOS, Windows and ESP32-S3" width="100%">
</p>

<p align="center">
  <a href="https://github.com/AlexShutov/VoiceInput/stargazers"><img alt="GitHub stars" src="https://img.shields.io/github/stars/AlexShutov/VoiceInput?style=for-the-badge&logo=github&color=8b5cf6"></a>
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20ESP32--S3-0ea5e9?style=for-the-badge">
  <img alt="Stack" src="https://img.shields.io/badge/Rust%20%2B%20Tauri%202%20%2B%20MLX-111827?style=for-the-badge&logo=rust">
  <img alt="Local first" src="https://img.shields.io/badge/local--first%20%26%20private-22c55e?style=for-the-badge">
</p>

<h1 align="center">VoiceInput — fast, private, local voice typing &amp; AI dictation</h1>

<p align="center">
  <b>Speak. See the text appear live. Press a key — done.</b><br>
  A free, open-source, privacy-first alternative to <b>Wispr Flow</b>, <b>Superwhisper</b>, <b>macOS Dictation</b> and cloud speech-to-text tools.<br>
  Real-time streaming speech recognition on your own machine, multi-device routing, voice commands, automatic Enter, and a lossless searchable archive — no audio leaves your LAN.
</p>

---

## Why VoiceInput?

- **100% local &amp; offline speech-to-text.** Audio is processed by a local TinyASR model via `mlx-audio.server` on Apple Silicon — no cloud, no subscriptions, no API keys, no audio leaving your home network.
- **Live typing as you speak.** Streaming partial text is typed directly into the focused field and replaced with the final transcript using a minimal diff — no flicker, no full-field erase, no growing lag on long prompts.
- **Hands-free voice commands.** Start and stop dictation by voice («начало промпта» / «конец промпта»), finish and submit in one breath («конец промпта и ввод» → automatic Enter), or use a push-to-talk hotkey.
- **Multi-device by design.** A single local hub routes dictation between multiple Macs, Windows PCs and a dedicated ESP32-S3 microphone puck; switch the active target with one click.
- **Smart routing &amp; fallback.** Picks the active device automatically, falls back instantly if a microphone is unavailable, resumes streams after reconnect, and never drops the beginning of a phrase.
- **Lossless archive + full-text search.** Every prompt is stored as FLAC (lossless) plus transcript in SQLite with FTS5 — search, replay and export your entire dictation history.
- **Privacy-first and extensible.** Bearer-token roles, LAN-only protocol, clean Rust protocol crate, documented HTTP/WS APIs for agents and automation (Hermes).
- **Fast where it matters.** Streaming TinyASR with greedy live pass and beam-search final pass; benchmarked final pass ≈ **121 ms** for a 2.4 s prompt (≈ **19.9× realtime**) and ≈ **17× realtime** observed on a 28.4 s dictation under an active live stream.

> If VoiceInput saves your wrists or makes you faster, **star the repo** — it helps more people and AI agents discover a truly local alternative to cloud dictation.

## Highlights

| | VoiceInput |
|---|---|
| Speech recognition | Local TinyASR (`TelegramMessenger/TinyASR`, multilingual TinyASR pack) through MLX on Apple Silicon |
| Live feedback | Real-time streaming partials, minimal-diff live typing, instant final replacement |
| Voice commands | Start / stop phrases, auto-Enter phrase, cancellable, finite-state-machine guarded, repeated commands never restart a prompt |
| Devices | macOS app (ready), Windows app (in active development), ESP32-S3 touch puck (in active development) |
| Routing | Multi-client + hardware puck hub, auto target by activity, instant mic fallback, seamless reconnect/resume |
| Storage | Lossless FLAC archive + SQLite WAL + FTS5, HTTP API, JSONL export |
| Stack | Rust (Tokio/axum), Tauri 2, MLX / TinyASR, ESP-IDF + C++17 |
| Privacy | Fully local, LAN-only protocol, role-based tokens, no cloud dependency |
| Cost | Free and open source — self-hosted forever |

## How it works

```mermaid
flowchart LR
    subgraph Devices
        M["macOS app<br/>VoiceInput.app"]
        W["Windows app<br/>VoiceInput.exe (in progress)"]
        P["ESP32-S3 puck<br/>Waveshare 1.85B (in progress)"]
    end

    subgraph Hub["Local VoiceInput Hub (MacBook, Rust + axum)"]
        WS["WebSocket protocol :8720<br/>client + puck roles"]
        RT["Streaming session<br/>live partials + voice commands FSM"]
        BF["Beamforming / trim / final pass"]
        DB[("SQLite + FTS5<br/>FLAC archive")]
    end

    ASR["Local MLX ASR<br/>TinyASR /v1/realtime + final pass"]

    M --> WS
    W --> WS
    P --> WS
    WS --> RT --> ASR --> BF --> DB
    BF -->|"minimal-diff live preview + final text"| M
    BF -->|"text injection / Enter"| M
```

1. The active device streams 20 ms PCM frames over a local WebSocket.
2. The hub keeps a persistent streaming speech session, emits live partial previews, detects start/stop/auto-Enter voice commands through a finite-state machine, and routes the final transcript to the chosen target device.
3. The target app injects text into the focused field, replaces the live draft with the final text (or presses Enter for «конец промпта и ввод»), and acknowledges delivery.
4. Audio and transcript are archived losslessly for search, replay and export.

## Features

### Voice typing &amp; dictation
- Push-to-talk hotkey (right Option on macOS, configurable hold / double-tap / both, Esc cancels).
- Continuous voice-commands mode with phrase detection and finite-state command handling.
- Real-time live preview typed into the focused field with minimal-diff updates (no erase-and-retype, no quadratic slowdown on long prompts).
- Focus-safe insertion: if you switch to another application mid-dictation, the prompt is cancelled instead of typing into the wrong window.
- Auto-Enter by voice: finish with «конец промпта и ввод» and the text is inserted **and submitted** automatically.
- No duplicate text after pressing Enter during a live preview.

### Hub, routing &amp; archive
- Multi-device hub: clients + ESP32 puck, target selection (auto / pinned), zones (mac / win).
- Instant microphone fallback when a source reports `audio_unavailable` / `mic_unavailable` (no timeout stall).
- Streaming resume after reconnect with discontinuity markers and 90 s grace.
- Graceful server shutdown: active prompt finalized, clients notified, WebSocket closed cleanly (`4413`).
- Lossless FLAC archive (48 kHz original or 16 kHz hub audio), SQLite FTS5 search, HTTP API, JSONL export, Hermes integration.
- Built-in privacy: no TLS needed on home LAN, hashed role tokens, no tokens in logs.

### Hardware puck (ESP32-S3)
- Waveshare ESP32-S3-Touch-LCD-1.85B: stereo 16 kHz PCM16 over Wi-Fi, round LVGL UI with macOS/Windows sectors, touch wake, button recording, deep-sleep power management, Wake-on-Motion (roadmap), BLE control (roadmap).
- Fixed Rev1.1 pin map and documented power design — no guesswork.

## Comparison

| Feature | **VoiceInput** | Wispr Flow | Superwhisper | macOS Dictation | Whisper CLI |
|---|:---:|:---:|:---:|:---:|:---:|
| Fully local / offline | **Yes** | No (cloud) | Partial | Partial | Yes |
| Real-time streaming live typing | **Yes** | Yes | Yes | Yes | No |
| Multi-device routing hub | **Yes** | No | No | No | No |
| Dedicated hardware puck | **Roadmap** | No | No | No | No |
| Voice start/stop + auto-Enter commands | **Yes** | Limited | No | No | No |
| Lossless archive + FTS search | **Yes** | No | No | No | No |
| Self-hosted / open protocol | **Yes** | No | No | No | Yes |
| Free &amp; open source | **Yes** | Freemium | Freemium | Free | Yes |

## Repository layout

| Path | Component | Status |
|---|---|---|
| `protocol/` | Shared wire protocol + Rust crate `voiceinput-protocol` + golden fixtures | Production-ready, tested |
| `server/` | `voice-input-server` (Rust, axum/Tokio, LaunchAgent, TinyASR/MLX, SQLite/FTS5, FLAC archive) | Production-ready, tested |
| `mac-client/` | `VoiceInput.app` (Tauri 2, live preview, focus-safe insertion, voice commands, auto-Enter) | Production-ready, installed and tested |
| `windows-client/` | `VoiceInput.exe` (Tauri 2, WASAPI, tray, hotkeys, injection) | In development |
| `device_s3/` | ESP32-S3 puck firmware + hardware Rev1.1 pin map & power design | In development |
| `knowledge/`, `plans/` | Engineering knowledge base and component contracts (working docs) | Living docs |

## Quick start (macOS hub)

```bash
# 1. Clone
git clone https://github.com/AlexShutov/VoiceInput.git
cd VoiceInput

# 2. Build & install the local server (LaunchAgent, port 8720)
bash server/scripts/install.sh

# 3. Build the macOS client app
bash mac-client/scripts/build_app.sh
open mac-client/src-tauri/target/release/bundle/macos/VoiceInput.app
```

Requirements: macOS on Apple Silicon, Rust toolchain, Tauri 2 prerequisites, Python MLX environment (`server/scripts/` sets it up). Detailed setup, tokens, MLX model installation and troubleshooting live in [`server/docs/RUNBOOK.md`](server/docs/RUNBOOK.md).

## Roadmap

- [x] Protocol, local hub, streaming ASR, voice commands FSM, lossless archive
- [x] macOS client: live typing, focus tracking, automatic Enter, push-to-talk
- [x] Graceful shutdown, instant source fallback, resume after reconnect
- [ ] Windows client: WASAPI capture, tray, hotkeys, injection parity
- [ ] ESP32-S3 puck: stereo capture, round LVGL, touch/button wake, deep sleep, WoM
- [ ] BLE provisioning / control, ambient room mode, MLX slot pool

## FAQ

**Is VoiceInput really local?** Yes — speech recognition, command parsing, routing and archive run on your own machine/LAN. No cloud account is required.

**Does it work with any app?** Yes — the macOS client injects text into whatever app has focus (editors, terminals, browsers, messengers, Notes, Telegram), with clipboard-paste or Unicode-typing fallback.

**What about Windows and the hardware puck?** The protocol and hub already support them; clients/firmware are in active development in this monorepo.

**Which speech model does it use?** TinyASR (multilingual TinyASR pack) running locally through MLX on Apple Silicon, with a streaming live pass and a higher-quality final pass.

**Can I search old dictations?** Yes — every prompt is archived losslessly (FLAC + transcript) in SQLite with full-text search and export/API access.

**Keywords:** local voice typing, offline speech-to-text, AI dictation, macOS voice input, Windows voice typing, ESP32-S3 microphone, open-source Wispr Flow alternative, Superwhisper alternative, Whisper alternative, Rust speech recognition, TinyASR, MLX, voice commands, multi-device dictation, privacy-first productivity.

---

<p align="center"><i>VoiceInput — because your voice should stay yours.</i></p>
