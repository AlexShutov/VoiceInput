# claude_plan — plan snapshot and task package for Claude (frontier model)

Snapshot of the VoiceInput plan as of 2027-01-01, after the puck UI update (three screens, sine-wave animation, receiver selection), hub receiver-list protocol, and plan language decision: **English everywhere** (UI, prompts, voice commands, enrollment sentences, default ASR language `en`). Intended for a code-grounded architecture review by Claude (pulling real source from GitHub) and optionally for implementing the puck screen design files.

## Files

| File | Purpose |
|---|---|
| `CLAUDE.md` | **Mandatory instructions for Claude** (read first): clone/pull the GitHub repo, analyze only real code, confirm findings with `file:line`, write the report to the final plan/file, token/output rules. |
| `CLAUDE_PROMPT.md` | Ready final prompt for Claude: full architecture analysis + Mac code audit from GitHub (Part A) + puck UI design files implementation (Part B). |
| `FULL_PLAN.md` | Consolidated English core plan snapshot (general plan, Voice Lock, three-screen puck UI, protocol, hub, Windows summary, open blockers). Single-file upload for chat; full copies are in `full_plan/`. |
| `PUCK_UI_SPEC_EN.md` | Authoritative English spec for the three puck screens, geometry/colors/animation budget, data contracts, file layout and host tests. |
| `full_plan/` | Full copies of canonical component plans at 2027-01-01: `PLAN.md`, `biometric/{README,02,03,04}.md`, `protocol/01–05 + PLAN`, `server/01–06 + PLAN`, `device_s3/01–08 + PLAN`, `mac-client/01–04 + PLAN`, `windows-client/01–05 + PLAN`. |
| `references/` | Previous GLM review reports (context, not truth; Claude verifies independently). |
| `SELF_REVIEW.md` | Our second-pass whole-plan analysis after the new puck UI/receiver requirements: changes made, contradictions fixed, remaining questions for Claude. |
| `CLAUDE_REVIEW.md` | **Created by Claude:** full architecture/code review report with fixes (plus `## CLAUDE ARCHITECT REVIEW` appended to `FULL_PLAN.md`). |

## Quick start for Claude

1. Read `CLAUDE.md` and `README.md`.
2. Clone/update **https://github.com/AlexShutov/VoiceInput.git** (`main`), pin the commit SHA — never start Mac code/bug analysis without it.
3. Read `FULL_PLAN.md` and `PUCK_UI_SPEC_EN.md`; consult files in `full_plan/` for details (`device_s3/04-ui-touch-zones.md`, `biometric/`, `protocol/03`, `server/04`).
4. Execute the task from `CLAUDE_PROMPT.md`; write results to `CLAUDE_REVIEW.md` (+ section in `FULL_PLAN.md`); for the UI task create files in `device_s3/firmware/components/ui_common/...` of the repository clone.

## What changed on 2027-01-01 (review context)

- Puck main screen: live intersecting smooth sine waves during dictation; outer battery circular arc ~3 mm thick (green → red); ring of sector buttons to switch the audio input receiver (list supplied by the hub); bottom small gear sector → settings screen.
- Settings screen: Voice Lock bind/unbind buttons (+ canonical disable/enable phrase flow and mute); toggle "Save all recordings", visible only on the flavor with a TF card slot (hidden on AMOLED).
- Teleprompter screen: text in sentences filling most of the screen; unread words light sky blue → recognized/read words darker blue; "Done".
- Hub/protocol: known receiver registry + `hello_ok.devices` / `devices.list` broadcast; puck selects a receiver with `select_target explicit` (`manual_puck_receiver`, NVS `selected_client_id`, `unknown_client`); `zone.set` kept as legacy.
- Product language decisions: English everywhere; default ASR language `en`; English enrollment sentences and command phrases.
- UI files requested from Claude: see `PUCK_UI_SPEC_EN.md` §8.

## Constraints and known open items

- Mac client, server, and protocol are implemented; Windows client and puck firmware code do not exist yet (puck UI files are Claude's Part B task).
- Known open blockers from GLM round 2 review remain unresolved in the Voice Lock plan (see `references/glm_review_r2_pass1_v2.md` §8 HANDOFF): uncertain semantics/§7.1, head/tail/pre-roll, enrollment over the commands stream / single Mac capture session, disabled authority/delete direction, `voiceprint.json` contract, calibration before G-Mac. Do not treat them as closed without verification.
