---
description: Generate a plan-review prompt
---

Generate a ready-to-use prompt for a frontier reasoning model to review the current VoiceInput plan.

Plan path: `$ARGUMENTS` (default `plans/PLAN.md`). If the argument is empty, use `plans/PLAN.md`.

Output only the prompt itself in one text block, with no commentary:

```text
You are a senior distributed-systems and embedded-device architect. Review and refine the VoiceInput voice-dictation plan from `<PLAN_PATH>` (the full plan text is also provided below the separator). The project is a monorepo: shared protocol (Rust crate `voiceinput-protocol`), hub server on a MacBook Pro 14-inch M1 Pro (Rust, local TinyASR/MLX ASR, SQLite WAL/FTS5, lossless FLAC archive, Hermes API), macOS and Windows clients (Tauri 2, Rust+TS, CoreAudio/WASAPI capture, text injection, TCC/UIPI permissions), ESP32-S3 puck firmware (ESP-IDF, ES7210/I2S stereo 16 kHz PCM16, 8 MB PSRAM, LVGL round UI, QMI8658A Wake-on-Motion, Wi-Fi WS, BLE control only). Review as a pre-implementation architect: find contradictions between protocol and components, missing dependencies/contracts/tests/edge cases, invalid assumptions about TinyASR, CoreAudio/WASAPI, PSRAM/power, Wi-Fi/BLE and OS permissions, and places where implementation would get stuck; fix and tighten. Preserve user decisions and plan thresholds unless technically impossible; if impossible, make the minimal correction and justify it in one sentence in the plan. Do not ask questions.

Think as deeply as needed internally. Output ONLY the complete final plan in Markdown in English: no preamble, explanations, questions, chain-of-thought or outer code fence; as compact as possible (tables/bullets, no repetition or filler) while fully implementation-ready — keep all key token values, thresholds, class/method/command names and checks. If the plan is already correct, return it with minimal edits. Minimize output tokens without losing technical detail.
```

Replace `<PLAN_PATH>` with the discovered plan path.
