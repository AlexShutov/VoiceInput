# Puck UI Spec (English) — three screens, sine-wave animation, receiver ring, settings, teleprompter

Authoritative English spec for Claude Part B. It summarizes and complements the canonical detailed plan copy `full_plan/device_s3/04-ui-touch-zones.md` (working copy; this English file is authoritative for product language and required files). Target platform: ESP32-S3, C++17 + LVGL, one firmware repo with two flavors:
- **LCD-1.85B**: 360×360 ST77916, CST816S touch, BQ27220 fuel gauge, TF card slot.
- **AMOLED-1.75C**: 466×466 CO5300, CST9217 touch, AXP2101 PMU, **no TF slot**.

Product UI, labels, prompts, messages and default language are **English** (`en`). No other localization is required for v1.

Privacy wording: opt-in local dictation app; only explicitly dictated prompts are saved; hands-free voice-command mode is opt-in and user-disableable with a visible screen indicator.

## 1. Screens and navigation

Three screens, managed by `ScreenRouter` (`ScreenId { Main, Settings, Teleprompter }`), transitions fade/slide 150–200 ms; screen off/wake shows `Main`; first touch while off only wakes the screen and does not activate a button; active recording/processing/teleprompter keeps screen on; screen timeout (default 15 s) applies outside recording/processing/teleprompter.

### MainScreen
- **Center**: live intersecting smooth sine-wave animation while dictating (`SineWaveField` model + `SineWaveRenderer` on an LVGL canvas/custom draw; see §3).
- **Outer ring**: circular battery arc at the largest radius, thickness **~3 mm** from `DisplayProfile` (`px_per_mm`: LCD ≈23 px, AMOLED ≈31 px; pixels from profile, not hard-coded in common code). Full circle or 330–360° arc; filled fraction = battery percent, gradient green → yellow → orange → red (full green `#34C759`, mid yellow `#FFD60A`, low orange `#FF9F0A`, nearly empty red `#FF453A`); dark track `#1C2430`; charging shows subtle pulse/bolt; thresholds ≤20% warning, ≤3% critical; smooth interpolation (~300 ms), updates ≤1 Hz.
- **Next ring toward center** (`r ∈ [0.63R, 0.83R]`): several circular-sector buttons to switch the **audio input receiver** (MacBook, Windows PC, etc.). Data comes from hub `hello_ok.devices` and `devices.list` (`client_id`, `name`, `os`, `zone`, `online`, `selected`). Render OS icon + short name (truncate with ellipsis, never overflow sector); selected = accent blue/cyan fill/outline + check; offline = dimmed + offline badge. Tap: optimistic highlight, persist `selected_client_id` in NVS, send `select_target {mode:"explicit", target_client_id, source:"puck_touch"}`; confirm via `target`/`devices.list`; rollback + toast on error (`unknown_client`/offline policy). 1 device = one wide sector; 2 devices = ~158° each; 3–4 equal sectors; >5 compact sectors + swipe/paging (MVP supports up to 4–6 gracefully). Heat/hit-test is polar (angle + radius), whole sector clickable.
- **Bottom**: small circular-sector button with a **gear icon** (angular gap ±22° around the bottom, same radial band `r∈[0.63R,0.83R]`), tap → `SettingsScreen`; pressed glow/scale 80 ms.
- Overlays: final text 3–5 s in center (truncate ~120 chars with ellipsis), short connection/target-offline/error toasts; wave color reflects `biometric.state` (owner green, foreign red, disabled/neutral blue) and hub `state` (idle/listening/recording/processing); idle has no red.

### SettingsScreen
Outer battery arc remains; receiver ring hidden; vertically scrollable card/list inside circular safe area; bottom sector = "Back" (home/back icon) → `MainScreen`.
Required controls (English labels):
1. **Voice Lock block** — status line ("Voice bound" / "Voice not bound", lock state); button **"Bind voice"** (or **"Re-bind voice"** when a template exists; starts `enroll.begin` → Teleprompter); button **"Unbind voice"** (enabled when template exists; voice-confirmed phrase through Teleprompter, e.g. "I confirm deleting the puck voiceprint"); canonical toggle/button **"Disable voice lock" / "Enable lock"** (disable requires teleprompter phrase "I confirm disabling biometric lock"; enable immediate, no phrase); disabled states/toasts if hub offline.
2. **Archive block** — toggle **"Archive all dictations"** (subtitle "Store archive on puck"), reflecting NVS `archive_storage_enabled`; **shown only if the puck has a TF card slot** (`archive_storage.hardware == true`, LCD); on AMOLED (`hardware=false`) the row is **hidden entirely**. On LCD without ready card (`supported=false`) show toggle disabled with hint ("Insert memory card", reason); when `supported=true` active; toggle writes NVS and sends `archive.storage.status`, hub applies mode `mac_local` ↔ `puck_card`; show free space if available.
3. Secondary: mute toggle **"Microphone muted"** (`mute.set`); optional language status (`en`). Nothing else required.

### TeleprompterScreen
- Same visual frame: dark background, outer battery arc, subtle background sine waves (low alpha/slower, must not hurt readability); receiver ring hidden/collapsed so **text fills almost the whole screen**.
- Text from server (`enroll.text` / `enroll.progress`): multiple sentences shown together if they fit; word-wrapped lines; sentence spacing; font size auto-fit with minimum readable size (LCD ~22–28 px, AMOLED ~26–32 px); if overflow, show current sentence + next, smooth scroll/advance, never clip or split words; `WordFlowLayout` host-tested on long English sentences for 360/466 circles.
- Word colors: `unread` light sky blue `#9EDCFF`; `read` darker blue `#2563EB`/`#1D4ED8`; `current` accent `#3B82F6` + underline/glow; smooth 80–150 ms color transitions; word objects created once per sentence, only styles/colors updated on progress (no recreation per frame).
- Bottom sector button **"Done"** (checkmark + label), enabled after min speech/time per model; tap sends `enroll.finish`; small secondary cancel/back affordance. States: preparing loader, waiting server, processing (slower waves/spinner), errors (`phrase_mismatch`, `score_low`, `insufficient_speech`, `failed`, timeout) in English with retry/back, `enroll.approve_required` waiting notice (approval happens on trusted client), return to Settings after done/error/cancel. Reuse same screen for confirmation phrases (`disable_lock`, `unbind`, `check`).

## 2. Theme and performance

Dark theme both flavors (AMOLED dark-first, black background); palette in `ThemeProfile`: background `#05070D`/`#000000`, text `#F2F6FF`, battery colors above, receiver accent `#5AC8FA`/`#64D2FF`, offline `#6B7685`, teleprompter colors above. No full-screen flashes; smooth crossfades 150–300 ms.

- Double-buffered framebuffer in PSRAM (LCD 360×360×2 bytes×2, AMOLED 466×466×2×2); LVGL only from `ui_task` under `LvLock`; create objects once, update styles/text only.
- Animation: 30 fps baseline LCD, 30–60 fps AMOLED per measured budget; sine-wave render target ≤6–8 ms/frame LCD, ≤8–10 ms/frame AMOLED; full UI frame ≤16 ms at 30 fps with audio + Wi-Fi active. No malloc/free per frame; precomputed sin LUT (1024), polyline points step 2–4 px, 2–3 layers per wave (wide alpha glow + 2–4 px stroke), circular clip, RGB565; dirty-region invalidate only canvas; timer stopped when screen off; tick uses `esp_timer_get_time()` with clamped `dt ≤ 50 ms`; phases continue smoothly on state changes.

## 3. SineWaveField / Renderer model

- `N=4` waves (3–5 configurable in `AnimationProfile`): `y_i(x,t)=offset_i + A_i(t)*sin(k_i*x_norm + ω_i*t + φ_i + m_i*sin(ω_m_i*t))`, different frequencies/speeds/offsets so curves intersect; slight phase/amplitude modulation for "living" motion.
- Amplitude follows state smoothly: recording full amplitude scaled by smoothed RMS/level (attack ~80 ms, release ~300 ms); idle/listening low (0.15–0.25 of max); processing converges/damps; color/energy interpolated (owner green, foreign red, neutral blue; no red in idle); `tick(dt)` deterministic, no allocations.
- Renderer: canvas/custom LVGL object in PSRAM (~0.58R circle: ~210×210 LCD / ~270×270 AMOLED), double buffer/direct canvas buffer, invalidate only canvas; no full-screen redraw; stop timer when screen off; wake resumes smoothly.

## 4. Geometry summary

- `R = min(w,h)/2`, center `(cx,cy)`; `DisplayProfile {width,height,px_per_mm,outer_margin_px,arc_thickness_px,fps_cap,safe_radius,dark_theme}` per flavor.
- Battery arc: radial band at outer edge, thickness `arc_thickness_px` (~3 mm).
- Receiver/gear ring: `r ∈ [0.63R, 0.83R]`; bottom ±22° reserved for gear/back/Done.
- Wave canvas center: `r ≤ 0.58R`.
- Settings content: inside `r ≤ ~0.78R`, scrollable, bottom button fixed.
- Teleprompter text area: inside battery arc with margins, excluding bottom button; "almost whole screen".

## 5. Models and C++ interfaces (guidance)

Use C++17, RAII, OOP, explicit GoF patterns as in repo methodology; no god objects; LVGL only from `ui_task` under `LvLock`; network/server actions only through `IUiActions` Command queue (UI never calls network directly). Suggested `UiModel` fields: `screen`, `hub_state`, `receivers`, `selected_client_id`, `pending_client_id`, `target_online`, `server_connected`, `muted`, `language="en"`, `battery_percent`, `charging`, `archive_slot_present`, `archive_supported`, `archive_enabled`, `archive_reason`, `biometric_enrolled`, `biometric_lock_enabled`, `biometric_state`, `recording_ms`, `rms_level`, `final_text`, `teleprompter`, `error_text`.

`IUiActions`: `onReceiverSelected(client_id)`, `onOpenSettings()`, `onNavigateBack()`, `onVoiceLockBind()`, `onVoiceLockUnbind()`, `onVoiceLockDisableToggle(bool disable)`, `onArchiveToggle(bool enabled)`, `onMuteToggled(bool muted)`, `onTeleprompterFinish()`, `onTeleprompterCancel()`, `onScreenWakeRequest()`.

Server events handled by `UiController` (Observer): `hello_ok` (with `devices`, `selected_client_id`, `zone`, `target`, `muted`, `archive_storage`, lock state), `devices.list`, `target`, `zone.updated`, `state`, `language`, `preview`, `recording.started`, `recording.finalized`, `enroll.text/progress/done/approve_required`, `biometric.test.ready/result`, `biometric.lock/state`, `archive.storage.status/set`, `error`, `pong`. Actions send: `select_target explicit`, `enroll.*`, `biometric.test.*`, `archive.storage.status`, `mute.set`, `button`, `audio.begin/end`.

## 6. File layout to create (Part B)

```
device_s3/firmware/components/ui_common/
  theme/ThemeProfile.h/.cpp
  animations/SineWaveField.h/.cpp      # LVGL-independent model, host-testable
  animations/SineWaveRenderer.h/.cpp   # LVGL canvas/custom draw, LUT/glow/AA, dirty region
  widgets/BatteryArc.h/.cpp
  widgets/SectorButton.h/.cpp          # polar hit-test, pressed animation
  widgets/ReceiverRing.h/.cpp
  widgets/BottomSectorButton.h/.cpp    # gear / back / Done
  screens/ScreenRouter.h/.cpp
  screens/MainScreen.h/.cpp
  screens/SettingsScreen.h/.cpp
  screens/TeleprompterScreen.h/.cpp
  teleprompter/WordFlowLayout.h/.cpp
  resources/icons/                     # gear, mac, windows, wifi/no-server, mic/mute, check, back
  resources/fonts/                     # Latin/digits/symbols subset at needed sizes
device_s3/firmware/components/app_core/
  ui_model/ReceiverListModel.h/.cpp
  teleprompter/TeleprompterModel.h/.cpp
device_s3/firmware/components/flavors/<flavor>/display/  # DisplayProfile per flavor
device_s3/firmware/tests/ui_host/      # host tests (can be placed under firmware/tests/ui_host/)
```

No `#ifdef BOARD_*` in `ui_common`; dimensions/radii via `DisplayProfile`/scale from 360 base (AMOLED scale 466/360 or profile constants). Create real files, not stubs.

## 7. Host tests required

- `SineWaveField`: deterministic ticks, phase continuity across dt/wake, smooth amplitude on RMS/state changes (no abrupt jumps), dt clamp, no NaN/overflow, colors idle/recording/owner/foreign, LUT bounds.
- `WordFlowLayout`: wrapping long English sentences (3-sentence enrollment script), no word splits, circle bounds for 360 and 466, font auto-fit, sentence scrolling, multiple sentences visible, empty/long text.
- `TeleprompterModel`: reducer unread→current→read on progress fixtures (normal/fast/slow, skips/repeats, sentence advance, manual finish, errors, approve/timeout) matching Mac TS fixtures.
- Polar hit-test for receiver/gear/bottom sectors on both resolutions (edges, angles, radii, any point in sector), touch scaling, no false press on wake touch.
- `ReceiverListModel`: 1/2/3/4/6 receivers, long names, offline/online, selected/pending, error rollback, `devices.list` updates without unnecessary object recreation.
- `BatteryArc`: percent→angle/color at 0/3/20/50/100, charging pulse, smooth interpolation, no redraw when unchanged.
- Archive toggle visibility: hidden when hardware=false (AMOLED), disabled when supported=false (LCD), visible when slot present.
- Screen router: Main↔Settings↔Teleprompter transitions, return after success/error/cancel, screen timeout/wake, animation timer idle when off.

## 8. Acceptance highlights

Visual: three screens; smooth intersecting sine waves; battery arc ~3 mm with correct gradient; receiver ring (2 devices MacBook/Windows PC; offline style; tap selects and confirms); gear → settings; settings bind/unbind + TF-only archive toggle + mute; AMOLED archive row absent; teleprompter displays multiple sentences almost full screen, word colors progress light sky blue→darker blue, "Done" works. Performance measured on both flavors during audio+Wi-Fi+animation/teleprompter; no dropped frames/tears/leaks; screen off does not draw. All labels/messages English.
