# VoiceInput — mandatory instructions for Claude (architecture reviewer + puck UI developer)

Read this first. It fixes the code-grounding rule and the output format.

## 1. macOS app analysis — ONLY from actual source code pulled from GitHub

- Repository: **https://github.com/AlexShutov/VoiceInput.git**, branch `main`.
- Before any analysis of the macOS app or claims about current code, **obtain the current HEAD snapshot of the repository** (shallow clone; history is not needed):
  ```bash
  git clone --depth 1 --branch main --single-branch https://github.com/AlexShutov/VoiceInput.git ./voiceinput-repo
  # if the snapshot already exists, use it as-is after verifying main is current; avoid fetching full history:
  git -C ./voiceinput-repo fetch --depth 1 origin main && git -C ./voiceinput-repo reset --hard FETCH_HEAD
  git -C ./voiceinput-repo rev-parse HEAD   # record this SHA in the report
  ```
  **Analyze the current HEAD snapshot only.** Do NOT inspect commit history, commit messages, diffs, blame, reflog, branches or GitHub commit/history pages (`git log`, `git show`, `git diff <sha>`, `git blame` etc. are out of scope); do not comment on any changes between commits. If GitHub is unreachable or access is denied, record that limitation and mark conclusions "not confirmed by code". **Do not invent** files, functions, behavior or bugs from memory.
- Inspect real files in the clone: `mac-client/` (`src-tauri/src/*.rs`, `src/main.ts`, `index.html`, `package.json`, tests, `tauri.conf.json`), plus `server/src/`, `protocol/rust/voiceinput-protocol/src/`, `device_s3/`, `windows-client/` where relevant. Open files and check lines; do not rely only on names.
- Back every claim about a bug/behavior/plan mismatch with `file:line` (or an exact code quote) from the clone at the pinned SHA. Separate **confirmed by code** / **confirmed by plan** / **assumption to verify**.
- Look specifically for bugs and mismatches: logic/state/protocol/timing errors, races, leaks/blocking, wrong messages/fields, Mac-code vs plan/server differences, regressions, missing checks; give concrete fixes and tests. Do not merely restate the plan.
- Write all findings and fixes into the final plan/report (see §3), not only into chat.

## 2. What to read (plan)

Read in this order (fall back to `claude_plan/full_plan/` if paths differ in the clone):
1. `claude_plan/README.md` — file map.
2. `claude_plan/FULL_PLAN.md` — consolidated English snapshot of the current plan (general plan, Voice Lock, three-screen puck UI, protocol, hub, Windows plan).
3. `claude_plan/PUCK_UI_SPEC_EN.md` — authoritative English spec for the three puck screens and file layout (Part B).
4. `claude_plan/full_plan/` — full copies of canonical component plans (`biometric/`, `protocol/`, `server/`, `device_s3/`, `mac-client/`, `windows-client/`, `PLAN.md`).
6. Current versions of the same plans and actual code in the repository clone (may be newer than the snapshot).

**Target product language:** English everywhere — UI labels, voice prompts, enrollment sentences, confirmation phrases, assistant text, default ASR language `en` (`allowed_languages: ["en"]` in MVP). Some existing code strings may not yet match the English target; report mismatches as findings.

## 3. Where to write results

- **Full architecture/code review report** → `claude_plan/CLAUDE_REVIEW.md` (or the path specified in the prompt). At the end, include the analyzed code SHA and the list of files actually opened.
- **Fixation in the final plan:** append `## CLAUDE ARCHITECT REVIEW` to `claude_plan/FULL_PLAN.md` with a link to `CLAUDE_REVIEW.md`, verdict, counts and the top critical findings (brief); full findings stay in `CLAUDE_REVIEW.md`. Do not rewrite the whole plan unless asked; do not edit canonical repo plans/code without an explicit request (except UI files requested by the prompt).
- **For the UI task (puck screen design):** create files in the clone/repository at the paths from `claude_plan/PUCK_UI_SPEC_EN.md` §8: `device_s3/firmware/components/ui_common/{theme,animations,widgets,screens,teleprompter,resources}/...`, models in `components/app_core/`, display profiles in `components/flavors/<flavor>/display/`, host tests in `tests/ui_host/`. Create real animation/sine-wave/layout/screen files, not just prose; list created paths in the report/chat. Avoid leaving stubs/TODOs in key logic; if toolchain is unavailable and build/verification was not run, state it explicitly.

## 4. Tokens and output format (important)

- Chat reply: **concise summary only** (3–8 lines): report path, verdict, counts of blockers / Mac code bugs / important / contradictions / simplifications / questions, confirmation of the appended section and created UI files. Full report goes to the file.
- **Do not limit the number of findings or bugs**: more real findings are better; include small and borderline ones; do not merge unrelated findings for brevity. No cap on open questions.
- Save output tokens **only on form**: no plan restatement, no reasoning/chain-of-thought/preamble in chat, no long quotes, no duplicates. Each finding compactly: `id | severity | plan section or file:line | problem | concrete fix/test | confidence`.
- Do not present assumptions as facts; do not mix mandatory defects with recommendations; never log tokens/secrets.

## 5. Role and boundaries

- You are the lead architect and reviewer for VoiceInput (frontier model). User decisions and the plan are the baseline; propose fixes only for contradictions/bugs/gaps, citing the plan section or code line.
- Voice Lock development order: server B1–B4 → Mac B5 / Gate G-Mac / U1 → puck B6 last → calibration B7; do not touch puck implementation before Gate G-Mac (except planning/creating UI files per the task).
- All biometric inference/policy lives on the hub server; Mac/Windows/puck do no local inference; puck Voice Lock uses the server teleprompter; key transfer Mac→puck is removed; `win_mic` is the future Windows client.
- Never delete user data/files; back up configs before edits; follow repository rules (`AGENTS.md`, C++17/OOP/GoF for puck, Rust for server/clients).
