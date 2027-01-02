use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use serde_json::json;
use tauri::menu::{MenuEvent, MenuId};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_autostart::ManagerExt as AutostartManagerExt;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use voiceinput_protocol::msg::{
    Activation, AudioBeginPayload, AudioEndPayload, AudioEndReason, ButtonAction, ButtonPayload,
    CancelPayload, CaptureStartPayload, CaptureStopPayload, ErrorPayload, HelloOkPayload,
    LanguagePayload, PreviewPayload, PromptStatus, RecordingFinalizedPayload,
    RecordingStartedPayload, ServerToClient, SourceInfo, SourceKind, StartedReason, StatePayload,
    StopReason, TargetPayload, TextAckPayload, TextPayload,
};
use voiceinput_protocol::PROTOCOL_VERSION;

use crate::activity::{spawn_power_watcher, MacActivityMonitor};
use crate::archive::{ArchiveSlice, ArchiveUploader};
use crate::capture::{CaptureController, EngineConfig, EngineEvent};
use crate::config::{self, ClientConfig};
use crate::dedup::PromptDedup;
use crate::hotkey::{
    HotkeyCaptured, HotkeyEvent, HotkeyRuntimeConfig, HotkeyService, MacHotkeyService,
};
use crate::injection::{
    ClipboardInjector, InjectMethod, InjectOptions, InjectReport, TextInjector,
};
use crate::logger;
use crate::platform_mac;
use crate::state::{CaptureUi, ClientUiState, ConnectionState, LastTextUi, PromptUi, UiError};
use crate::strategy::PowerSource;
use crate::tray::{update_tray, TrayHandles};
use crate::ws::{
    preferences_set_message, select_auto_message, select_self_message, set_language_message,
    ws_task, WsClientHandle,
};

#[derive(Debug, Clone, PartialEq, Eq)]
struct FocusSnapshot {
    pid: i32,
    bundle_id: Option<String>,
}

impl FocusSnapshot {
    fn capture() -> Option<Self> {
        platform_mac::frontmost_app().map(|app| Self {
            pid: app.pid,
            bundle_id: app.bundle_id,
        })
    }

    fn matches(&self, app: &platform_mac::FrontmostApp) -> bool {
        if self.pid != app.pid {
            return false;
        }
        match (&self.bundle_id, &app.bundle_id) {
            (Some(expected), Some(actual)) => expected == actual,
            _ => true,
        }
    }
}

#[derive(Debug, Clone)]
struct PromptMeta {
    prompt_id: String,
    stream_id: String,
    source_kind: SourceKind,
    source_id: String,
    archive_requested: bool,
    targets_self: bool,
    focus: Option<FocusSnapshot>,
}

#[derive(Debug, Clone)]
struct PendingStop {
    stream_id: String,
    reason: AudioEndReason,
    deadline: Instant,
}

#[derive(Debug, Clone)]
struct PreviewSlot {
    prompt_id: String,
    inserted: String,
    submitted: bool,
    sent_text: String,
    last_target: String,
    focus_pid: Option<i32>,
    updated_at: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PreviewUpdate {
    prompt_id: String,
    delete_chars: usize,
    insert_text: String,
    effective: String,
}

#[derive(Debug, Clone)]
struct FinalPlan {
    preview_submitted: bool,
    delete_chars: usize,
    text: String,
    promote: Option<PreviewUpdate>,
}

impl PreviewSlot {
    fn new(prompt_id: &str, focus_pid: Option<i32>) -> Self {
        Self {
            prompt_id: prompt_id.to_string(),
            inserted: String::new(),
            submitted: false,
            sent_text: String::new(),
            last_target: String::new(),
            focus_pid,
            updated_at: Instant::now(),
        }
    }

    fn effective_preview_text(&self, target: &str) -> String {
        if !self.submitted {
            return target.to_string();
        }
        let boundary = sent_boundary_byte_index(&self.sent_text, target);
        trim_continuation(&target[boundary..]).to_string()
    }

    fn reset_tracking(&mut self) {
        self.inserted.clear();
        self.submitted = false;
        self.sent_text.clear();
        self.last_target.clear();
        self.updated_at = Instant::now();
    }
}

/// Preview state is kept per `prompt_id` (MAC-01/MAC-02): one active slot owns
/// the text currently typed at the caret, other prompts wait in `held` until
/// the active prompt reaches a terminal outcome. Resets never emit Backspaces.
#[derive(Debug, Default)]
struct LivePreviewState {
    active: Option<PreviewSlot>,
    held: Vec<PreviewSlot>,
}

impl LivePreviewState {
    fn is_submitted_for(&self, prompt_id: &str) -> bool {
        self.active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id && s.submitted)
            .unwrap_or(false)
    }

    fn slot_mut(&mut self, prompt_id: &str) -> Option<&mut PreviewSlot> {
        if let Some(s) = self.active.as_mut() {
            if s.prompt_id == prompt_id {
                return Some(s);
            }
        }
        self.held.iter_mut().find(|s| s.prompt_id == prompt_id)
    }

    fn mark_submitted(&mut self) -> Option<String> {
        let slot = self.active.as_mut()?;
        if slot.inserted.is_empty() {
            return None;
        }
        let prompt_id = slot.prompt_id.clone();
        slot.submitted = true;
        slot.sent_text = if slot.last_target.is_empty() {
            slot.inserted.clone()
        } else {
            slot.last_target.clone()
        };
        slot.inserted.clear();
        slot.updated_at = Instant::now();
        Some(prompt_id)
    }

    fn promote_held(&mut self) -> Option<PreviewUpdate> {
        if self.active.is_some() || self.held.is_empty() {
            return None;
        }
        let mut slot = self.held.remove(0);
        let target = slot.last_target.clone();
        let effective = slot.effective_preview_text(&target);
        let (delete_chars, insert_text) = live_preview_delta("", &effective);
        slot.inserted = String::new();
        slot.updated_at = Instant::now();
        let prompt_id = slot.prompt_id.clone();
        self.active = Some(slot);
        Some(PreviewUpdate {
            prompt_id,
            delete_chars,
            insert_text,
            effective,
        })
    }

    /// Accept a preview for `prompt_id`. `None` means the prompt is held behind
    /// another active prompt (nothing should be typed yet).
    fn update_preview(
        &mut self,
        prompt_id: &str,
        target: &str,
        focus_pid: Option<i32>,
    ) -> Option<PreviewUpdate> {
        let same_active = self
            .active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id)
            .unwrap_or(false);
        if !same_active {
            if self.active.is_some() {
                if let Some(slot) = self.held.iter_mut().find(|s| s.prompt_id == prompt_id) {
                    slot.last_target = target.to_string();
                    slot.focus_pid = focus_pid.or(slot.focus_pid);
                    slot.updated_at = Instant::now();
                } else {
                    let mut slot = PreviewSlot::new(prompt_id, focus_pid);
                    slot.last_target = target.to_string();
                    self.held.push(slot);
                }
                return None;
            }
            let mut slot = PreviewSlot::new(prompt_id, focus_pid);
            slot.last_target = target.to_string();
            let effective = target.to_string();
            let (delete_chars, insert_text) = live_preview_delta("", &effective);
            self.active = Some(slot);
            return Some(PreviewUpdate {
                prompt_id: prompt_id.to_string(),
                delete_chars,
                insert_text,
                effective,
            });
        }
        let slot = self.active.as_mut()?;
        slot.focus_pid = focus_pid.or(slot.focus_pid);
        slot.last_target = target.to_string();
        slot.updated_at = Instant::now();
        let effective = slot.effective_preview_text(target);
        if slot.inserted == effective {
            return None;
        }
        let (delete_chars, insert_text) = live_preview_delta(&slot.inserted, &effective);
        Some(PreviewUpdate {
            prompt_id: prompt_id.to_string(),
            delete_chars,
            insert_text,
            effective,
        })
    }

    fn confirm_preview(&mut self, prompt_id: &str, effective: &str) {
        if let Some(slot) = self.slot_mut(prompt_id) {
            slot.inserted = effective.to_string();
        }
    }

    /// Atomically consume preview state for the final text. Focus state holds
    /// inject_lock so Enter cannot interleave.
    fn take_for_final(&mut self, prompt_id: &str, text: &str) -> FinalPlan {
        let active_matches = self
            .active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id)
            .unwrap_or(false);
        if active_matches {
            let slot = self.active.take().unwrap();
            let (preview_submitted, delete_chars, final_text) = if slot.submitted {
                let delete = slot.inserted.chars().count();
                let final_trimmed = text.trim();
                let boundary = sent_boundary_byte_index(&slot.sent_text, final_trimmed);
                let suffix = trim_continuation(&final_trimmed[boundary..]).to_string();
                (true, delete, suffix)
            } else {
                (false, slot.inserted.chars().count(), text.to_string())
            };
            let promote = self.promote_held();
            return FinalPlan {
                preview_submitted,
                delete_chars,
                text: final_text,
                promote,
            };
        }
        if let Some(pos) = self.held.iter().position(|s| s.prompt_id == prompt_id) {
            self.held.remove(pos);
            return FinalPlan {
                preview_submitted: false,
                delete_chars: 0,
                text: text.to_string(),
                promote: None,
            };
        }
        FinalPlan {
            preview_submitted: false,
            delete_chars: 0,
            text: text.to_string(),
            promote: None,
        }
    }

    /// Clear one prompt's state without Backspaces (terminal status, focus loss).
    fn reset_terminal(&mut self, prompt_id: &str) -> Option<PreviewUpdate> {
        let active_matches = self
            .active
            .as_ref()
            .map(|s| s.prompt_id == prompt_id)
            .unwrap_or(false);
        if active_matches {
            self.active = None;
            return self.promote_held();
        }
        if let Some(pos) = self.held.iter().position(|s| s.prompt_id == prompt_id) {
            self.held.remove(pos);
        }
        None
    }

    /// Connection drop / wake: clear all tracking without touching the field.
    fn reset_all(&mut self) {
        self.active = None;
        self.held.clear();
    }
}

fn normalized_words(text: &str) -> Vec<(String, usize, usize)> {
    let mut out: Vec<(String, usize, usize)> = Vec::new();
    let mut start: Option<usize> = None;
    let mut norm = String::new();
    for (idx, ch) in text.char_indices() {
        if ch.is_alphanumeric() {
            if start.is_none() {
                start = Some(idx);
            }
            for lower in ch.to_lowercase() {
                norm.push(lower);
            }
        } else if let Some(s) = start.take() {
            out.push((std::mem::take(&mut norm), s, idx));
        }
    }
    if let Some(s) = start {
        out.push((norm, s, text.len()));
    }
    out
}

/// Byte index in `target` where the text already sent by Enter ends. Exact prefix
/// match is the fast path; otherwise word-level edit alignment tolerates ASR
/// revisions inside the sent part (inserted/replaced words or punctuation), so the
/// revised final transcript does not leave a garbled suffix in the input field.
fn sent_boundary_byte_index(sent: &str, target: &str) -> usize {
    if sent.is_empty() {
        return 0;
    }
    if target.starts_with(sent) {
        return sent.len();
    }
    if sent.starts_with(target) {
        return target.len();
    }
    let a = normalized_words(sent);
    let b = normalized_words(target);
    if a.is_empty() || b.is_empty() {
        return target.len();
    }
    let n = a.len();
    let m = b.len();
    let mut prev: Vec<u32> = (0..=m as u32).collect();
    let mut cur = vec![0u32; m + 1];
    for i in 1..=n {
        cur[0] = i as u32;
        for j in 1..=m {
            let sub = prev[j - 1] + u32::from(a[i - 1].0 != b[j - 1].0);
            let del = prev[j] + 1;
            let ins = cur[j - 1] + 1;
            cur[j] = sub.min(del).min(ins);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    let mut best_j = 0usize;
    let mut best_cost = u32::MAX;
    for (j, &cost) in prev.iter().enumerate() {
        if cost <= best_cost {
            best_cost = cost;
            best_j = j;
        }
    }
    if best_j == 0 {
        0
    } else if best_j >= m {
        target.len()
    } else {
        b[best_j - 1].2
    }
}

fn trim_continuation(text: &str) -> &str {
    text.trim_start_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | '.' | ';' | ':' | '!' | '?' | '—' | '–' | '-')
    })
}

#[derive(Debug, Default)]
struct CaptureRuntime {
    commands_stream: Option<String>,
    hotkey_stream: Option<String>,
    pending_stop: Option<PendingStop>,
    active_prompt: Option<PromptMeta>,
    recent_prompts: VecDeque<PromptMeta>,
    last_stream_id: Option<String>,
    last_stream_sample: u64,
    recording_started: Option<Instant>,
    pending_focus: Option<(String, FocusSnapshot)>,
    focus_cancelled: Option<String>,
}

impl CaptureRuntime {
    fn remember_prompt(&mut self, meta: PromptMeta) {
        if self.recent_prompts.len() >= 16 {
            self.recent_prompts.pop_front();
        }
        self.recent_prompts.push_back(meta);
    }

    fn prompt_meta(&self, prompt_id: &str) -> Option<PromptMeta> {
        self.recent_prompts
            .iter()
            .rev()
            .find(|p| p.prompt_id == prompt_id)
            .cloned()
    }

    fn clear_stream(&mut self, stream_id: &str) {
        if self.commands_stream.as_deref() == Some(stream_id) {
            self.commands_stream = None;
        }
        if self.hotkey_stream.as_deref() == Some(stream_id) {
            self.hotkey_stream = None;
        }
        if self
            .pending_stop
            .as_ref()
            .map(|p| p.stream_id == stream_id)
            .unwrap_or(false)
        {
            self.pending_stop = None;
        }
    }

    fn has_active_stream(&self) -> bool {
        self.commands_stream.is_some() || self.hotkey_stream.is_some()
    }
}

fn describe_focus(snapshot: Option<&FocusSnapshot>) -> String {
    match snapshot {
        Some(f) => format!(
            "pid={} bundle={}",
            f.pid,
            f.bundle_id.as_deref().unwrap_or("-")
        ),
        None => "none".to_string(),
    }
}

fn describe_frontmost(app: Option<&platform_mac::FrontmostApp>) -> String {
    match app {
        Some(a) => format!(
            "pid={} bundle={} name={}",
            a.pid,
            a.bundle_id.as_deref().unwrap_or("-"),
            a.name.as_deref().unwrap_or("-")
        ),
        None => "none".to_string(),
    }
}

fn focus_matches_current(expected: Option<&FocusSnapshot>) -> bool {
    let Some(expected) = expected else {
        return true;
    };
    match platform_mac::frontmost_app() {
        Some(app) => expected.matches(&app),
        None => false,
    }
}

fn prompt_focus(state: &Arc<AppState>, prompt_id: &str) -> Option<FocusSnapshot> {
    let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
    runtime
        .prompt_meta(prompt_id)
        .filter(|m| m.targets_self)
        .and_then(|m| m.focus)
}

fn clear_live_state_only(state: &Arc<AppState>, prompt_id: &str) {
    let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
    let _ = g.reset_terminal(prompt_id);
}

async fn cancel_for_focus_loss(state: &Arc<AppState>, prompt_id: &str) {
    let (stream_id, is_hotkey) = {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if runtime.focus_cancelled.as_deref() == Some(prompt_id) {
            return;
        }
        runtime.focus_cancelled = Some(prompt_id.to_string());
        let meta = runtime.prompt_meta(prompt_id);
        let stream = meta.map(|m| m.stream_id);
        let hotkey = stream
            .as_deref()
            .map(|sid| runtime.hotkey_stream.as_deref() == Some(sid))
            .unwrap_or(false);
        (stream, hotkey)
    };
    clear_live_state_only(state, prompt_id);
    state
        .ws
        .send(voiceinput_protocol::msg::ClientToServer::Cancel(
            CancelPayload {
                prompt_id: Some(prompt_id.to_string()),
            },
        ));
    if is_hotkey {
        let stopped = {
            let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let stream = runtime.hotkey_stream.take();
            runtime.recording_started = None;
            stream
        };
        if let Some(sid) = stopped {
            state
                .capture
                .stop_stream(Some(sid), AudioEndReason::Cancelled);
        }
        if let Ok(svc) = state.hotkey.lock() {
            let _ = svc.force_reset_recording();
        }
    }
    let capture_ui = {
        let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if runtime.commands_stream.is_some() {
            CaptureUi::CommandsStreaming
        } else {
            CaptureUi::Off
        }
    };
    state.mutate_ui(|ui| ui.capture = capture_ui);
    let expected = prompt_focus(state, prompt_id);
    let current = platform_mac::frontmost_app();
    logger::info(
        "focus.cancel",
        format!(
            "prompt_id={prompt_id} stream_id={} hotkey={is_hotkey} expected={} current={}",
            stream_id.as_deref().unwrap_or("-"),
            describe_focus(expected.as_ref()),
            describe_frontmost(current.as_ref()),
        ),
    );
    state.emit_toast("Фокус сменился — диктовка отменена");
    state.emit_hud("Фокус сменился — диктовка отменена", "");
}

pub struct BackgroundReceivers {
    pub ws_cmd_rx: UnboundedReceiver<crate::ws::WsCommand>,
    pub engine_events_rx: UnboundedReceiver<EngineEvent>,
    pub hotkey_events_rx: UnboundedReceiver<HotkeyEvent>,
    pub hotkey_capture_rx: UnboundedReceiver<HotkeyCaptured>,
    pub power_rx: UnboundedReceiver<PowerSource>,
    pub system_power_rx: UnboundedReceiver<platform_mac::SystemPowerEvent>,
}

pub struct AppState {
    pub cfg_path: PathBuf,
    pub cfg: RwLock<ClientConfig>,
    pub ui: RwLock<ClientUiState>,
    ui_version: AtomicU64,
    pub app_handle: AppHandle,
    pub ws: WsClientHandle,
    connected: AtomicBool,
    pending_select: AtomicU8,
    pub capture: CaptureController,
    runtime: Mutex<CaptureRuntime>,
    pub hotkey: Mutex<MacHotkeyService>,
    hotkey_event_tx: UnboundedSender<HotkeyEvent>,
    pub injector: Arc<dyn TextInjector>,
    dedup: Mutex<PromptDedup>,
    uploader: Mutex<ArchiveUploader>,
    pub activity: Arc<MacActivityMonitor>,
    inject_lock: tokio::sync::Mutex<()>,
    live_preview: Mutex<LivePreviewState>,
    tray: Mutex<Option<TrayHandles>>,
    hud_generation: Arc<AtomicU64>,
}

impl AppState {
    pub fn new(
        app_handle: AppHandle,
        cfg_path: PathBuf,
        cfg: ClientConfig,
        tray: Option<TrayHandles>,
    ) -> (Arc<Self>, BackgroundReceivers) {
        let initial_power = platform_mac::current_power_source();
        let engine_cfg = EngineConfig {
            capture: crate::capture::CaptureConfig {
                device: cfg.capture.device_id.clone(),
                target_sample_rate: voiceinput_protocol::SAMPLE_RATE_HZ,
                frame_ms: voiceinput_protocol::FRAME_MS,
                channels_stream: 1,
                pre_roll_ms: cfg.capture.pre_roll_ms,
            },
            warm_policy: crate::strategy::MicWarmPolicy::parse(&cfg.capture.mic_warm_policy),
            archive_ring_ms: cfg.capture.archive_ring_ms,
        };
        let (capture, engine_events_rx) = CaptureController::spawn(engine_cfg, initial_power);
        let (ws_tx, ws_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (hotkey_event_tx, hotkey_events_rx) = tokio::sync::mpsc::unbounded_channel();
        let (hotkey_capture_tx, hotkey_capture_rx) = tokio::sync::mpsc::unbounded_channel();
        let (power_tx, power_rx) = tokio::sync::mpsc::unbounded_channel();
        let (system_power_tx, system_power_rx) =
            tokio::sync::mpsc::unbounded_channel::<platform_mac::SystemPowerEvent>();

        let mut hotkey_service = MacHotkeyService::new(HotkeyRuntimeConfig::from(&cfg.hotkey));
        hotkey_service.set_capture_sender(hotkey_capture_tx.clone());

        let uploader = ArchiveUploader::new(
            cfg.server.http_base.clone(),
            cfg.server.client_token.clone(),
            cfg.client_id.clone(),
        );
        uploader.cleanup_old_cache(Duration::from_secs(3600), 500 * 1024 * 1024);

        let activity = Arc::new(MacActivityMonitor::new());
        let permissions = crate::permissions::PermissionStatus::current();
        logger::info(
            "permissions",
            format!(
                "mic={} ax={} im={}",
                permissions.microphone, permissions.accessibility, permissions.input_monitoring
            ),
        );
        let ui = ClientUiState {
            language: cfg.language.preferred.clone(),
            voice_commands: cfg.language.voice_commands_on_builtin_mic,
            hotkey_label: Some(cfg.hotkey.label.clone()),
            permissions,
            ..ClientUiState::default()
        };

        let state = Arc::new(Self {
            cfg_path,
            cfg: RwLock::new(cfg),
            ui: RwLock::new(ui),
            ui_version: AtomicU64::new(1),
            app_handle,
            ws: WsClientHandle::new(ws_tx),
            connected: AtomicBool::new(false),
            pending_select: AtomicU8::new(0),
            capture,
            runtime: Mutex::new(CaptureRuntime::default()),
            hotkey: Mutex::new(hotkey_service),
            hotkey_event_tx,
            injector: Arc::new(ClipboardInjector::mac()),
            live_preview: Mutex::new(LivePreviewState::default()),
            dedup: Mutex::new(PromptDedup::default()),
            uploader: Mutex::new(uploader),
            activity,
            inject_lock: tokio::sync::Mutex::new(()),
            tray: Mutex::new(tray),
            hud_generation: Arc::new(AtomicU64::new(0)),
        });

        state.ensure_hotkey_started();
        spawn_power_watcher(power_tx);
        platform_mac::spawn_system_power_monitor(system_power_tx);

        let receivers = BackgroundReceivers {
            ws_cmd_rx,
            engine_events_rx,
            hotkey_events_rx,
            hotkey_capture_rx,
            power_rx,
            system_power_rx,
        };
        (state, receivers)
    }

    pub fn config_snapshot(&self) -> ClientConfig {
        self.cfg.read().map(|c| c.clone()).unwrap_or_default()
    }

    pub fn ui_snapshot(&self) -> ClientUiState {
        self.ui.read().map(|u| u.clone()).unwrap_or_default()
    }

    pub fn mutate_ui<F: FnOnce(&mut ClientUiState)>(&self, f: F) {
        if let Ok(mut ui) = self.ui.write() {
            f(&mut ui);
        }
        self.ui_version.fetch_add(1, Ordering::Relaxed);
    }

    pub fn bump_ui(&self) {
        self.ui_version.fetch_add(1, Ordering::Relaxed);
    }

    pub fn set_activity_unavailable(&self, unavailable: bool) {
        let current = self
            .ui
            .read()
            .map(|u| u.activity_unavailable)
            .unwrap_or(false);
        if current != unavailable {
            self.mutate_ui(|ui| ui.activity_unavailable = unavailable);
        }
    }

    pub fn emit_state_now(&self) {
        let ui = self.ui_snapshot();
        let cfg = self.config_snapshot();
        let _ = self.app_handle.emit("client://state", &ui);
        self.update_tray(&ui, &cfg);
    }

    pub fn update_tray(&self, ui: &ClientUiState, cfg: &ClientConfig) {
        if let Ok(guard) = self.tray.lock() {
            if let Some(handles) = guard.as_ref() {
                update_tray(handles, ui, cfg);
            }
        }
    }

    pub fn emit_toast(&self, text: &str) {
        let _ = self.app_handle.emit("client://toast", text);
    }

    pub fn emit_hud(&self, text: &str, kind: &str) {
        let payload = json!({ "text": text, "kind": kind });
        let _ = self.app_handle.emit_to("hud", "client://hud", payload);
        let gen = self.hud_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let app = self.app_handle.clone();
        let generation = Arc::clone(&self.hud_generation);
        tauri::async_runtime::spawn(async move {
            let Some(window) = app.get_webview_window("hud") else {
                return;
            };
            if let Ok(Some(monitor)) = window.current_monitor() {
                let scale = monitor.scale_factor();
                let width = monitor.size().width as f64 / scale;
                let _ = window
                    .set_position(tauri::LogicalPosition::new((width - 360.0).max(0.0), 40.0));
            }
            let _ = window.show();
            tokio::time::sleep(Duration::from_millis(1550)).await;
            if generation.load(Ordering::Relaxed) == gen {
                let _ = window.hide();
            }
        });
    }

    pub fn connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn select_self(&self) {
        logger::info("target.select_self", "ручной выбор этого Mac");
        if self.connected() {
            self.ws.send(select_self_message());
        } else {
            self.pending_select.store(1, Ordering::Relaxed);
        }
    }

    pub fn select_auto(&self) {
        logger::info("target.select_auto", "авто-выбор по активности");
        if self.connected() {
            self.ws.send(select_auto_message());
        } else {
            self.pending_select.store(2, Ordering::Relaxed);
        }
    }

    pub fn set_language(&self, language: &str) -> Result<(), String> {
        if language != "ru" && language != "en" {
            return Err(format!("язык '{language}' не поддерживается"));
        }
        let mut cfg = self.config_snapshot();
        cfg.language.preferred = language.to_string();
        let saved = self.save_config_internal(cfg)?;
        self.mutate_ui(|ui| ui.language = saved.language.preferred.clone());
        if self.connected() {
            self.ws.send(set_language_message(language));
        }
        Ok(())
    }

    pub fn set_voice_commands(&self, enabled: bool) -> Result<(), String> {
        let mut cfg = self.config_snapshot();
        if cfg.language.voice_commands_on_builtin_mic == enabled {
            return Ok(());
        }
        cfg.language.voice_commands_on_builtin_mic = enabled;
        let saved = self.save_config_internal(cfg)?;
        self.mutate_ui(|ui| ui.voice_commands = enabled);
        if self.connected() {
            self.ws.send(preferences_set_message(
                saved.language.voice_commands_on_builtin_mic,
            ));
        }
        Ok(())
    }

    pub fn save_config(&self, mut new_cfg: ClientConfig) -> Result<ClientConfig, String> {
        new_cfg = new_cfg.normalized();
        new_cfg.validate()?;
        self.save_config_internal(new_cfg)
    }

    fn save_config_internal(&self, normalized: ClientConfig) -> Result<ClientConfig, String> {
        let old = self.config_snapshot();
        config::save_atomic(&self.cfg_path, &normalized)?;
        if let Ok(mut guard) = self.cfg.write() {
            *guard = normalized.clone();
        }
        if old.server.http_base != normalized.server.http_base
            || old.server.client_token != normalized.server.client_token
            || old.client_id != normalized.client_id
        {
            if let Ok(mut uploader) = self.uploader.lock() {
                *uploader = ArchiveUploader::new(
                    normalized.server.http_base.clone(),
                    normalized.server.client_token.clone(),
                    normalized.client_id.clone(),
                );
            }
        }
        if old.capture != normalized.capture {
            let engine_cfg = EngineConfig {
                capture: crate::capture::CaptureConfig {
                    device: normalized.capture.device_id.clone(),
                    target_sample_rate: voiceinput_protocol::SAMPLE_RATE_HZ,
                    frame_ms: voiceinput_protocol::FRAME_MS,
                    channels_stream: 1,
                    pre_roll_ms: normalized.capture.pre_roll_ms,
                },
                warm_policy: crate::strategy::MicWarmPolicy::parse(
                    &normalized.capture.mic_warm_policy,
                ),
                archive_ring_ms: normalized.capture.archive_ring_ms,
            };
            self.capture.configure(engine_cfg);
        }
        if old.hotkey != normalized.hotkey {
            let runtime_cfg = HotkeyRuntimeConfig::from(&normalized.hotkey);
            if let Ok(mut svc) = self.hotkey.lock() {
                let _ = svc.update_config(runtime_cfg.clone());
                if normalized.hotkey.enabled {
                    if !svc.is_active() {
                        drop(svc);
                        self.ensure_hotkey_started();
                    }
                } else {
                    svc.stop();
                }
            }
            self.mutate_ui(|ui| ui.hotkey_label = Some(normalized.hotkey.label.clone()));
        }
        if old.language.voice_commands_on_builtin_mic
            != normalized.language.voice_commands_on_builtin_mic
        {
            self.mutate_ui(|ui| {
                ui.voice_commands = normalized.language.voice_commands_on_builtin_mic;
            });
            if self.connected() {
                self.ws.send(preferences_set_message(
                    normalized.language.voice_commands_on_builtin_mic,
                ));
            }
        }
        if old.language.preferred != normalized.language.preferred && self.connected() {
            self.ws
                .send(set_language_message(&normalized.language.preferred));
        }
        if old.ui.show_in_dock != normalized.ui.show_in_dock {
            let policy = if normalized.ui.show_in_dock {
                tauri::ActivationPolicy::Regular
            } else {
                tauri::ActivationPolicy::Accessory
            };
            let _ = self.app_handle.set_activation_policy(policy);
        }
        if old.ui.launch_at_login != normalized.ui.launch_at_login {
            let autolaunch = self.app_handle.autolaunch();
            let result = if normalized.ui.launch_at_login {
                autolaunch.enable()
            } else {
                autolaunch.disable()
            };
            if let Err(err) = result {
                logger::warn("autostart.update", format!("error={err}"));
            }
        }
        if old.logging.level != normalized.logging.level {
            logger::set_level(&normalized.logging.level);
        }
        logger::info(
            "config.saved",
            format!(
                "name={} ws_url={} token={} hotkey={} capture={} dock={}",
                normalized.name,
                normalized.server.ws_url,
                config::redact_token(&normalized.server.client_token),
                normalized.hotkey.label,
                normalized.capture.mic_warm_policy,
                normalized.ui.show_in_dock
            ),
        );
        let _ = self.app_handle.emit("client://config", &normalized);
        self.bump_ui();
        Ok(normalized)
    }

    pub fn ensure_hotkey_started(&self) {
        let cfg = self.config_snapshot();
        if !cfg.hotkey.enabled {
            return;
        }
        let ok = self.hotkey.lock().map(|s| s.is_active()).unwrap_or(false);
        if ok {
            return;
        }
        let permissions = crate::permissions::PermissionStatus::current();
        if !permissions.accessibility && !permissions.input_monitoring {
            logger::debug(
                "hotkey.wait_permission",
                "нет Accessibility/Input Monitoring",
            );
            return;
        }
        let tx = self.hotkey_event_tx.clone();
        let last_input = self.activity.last_input_handle();
        if let Ok(mut svc) = self.hotkey.lock() {
            match svc.start_with_capture(tx, last_input) {
                Ok(()) => logger::info("hotkey.active", "хоткей запущен"),
                Err(err) => logger::warn("hotkey.start_failed", err.to_string()),
            }
        }
    }

    pub fn begin_hotkey_capture(&self) -> Result<(), String> {
        self.ensure_hotkey_started();
        if let Ok(mut svc) = self.hotkey.lock() {
            return svc.begin_capture().map_err(|e| e.to_string());
        }
        Err("сервис хоткея недоступен".to_string())
    }

    pub fn handle_hotkey_captured(&self, captured: HotkeyCaptured) {
        let mut cfg = self.config_snapshot();
        cfg.hotkey.keycode = captured.keycode;
        cfg.hotkey.is_modifier = captured.is_modifier;
        cfg.hotkey.side = captured.side.clone();
        cfg.hotkey.label = captured.label.clone();
        cfg.hotkey.modifiers = captured.modifiers;
        match self.save_config(cfg) {
            Ok(saved) => {
                logger::info(
                    "hotkey.captured",
                    format!(
                        "keycode={} label={} modifier={}",
                        saved.hotkey.keycode, saved.hotkey.label, saved.hotkey.is_modifier
                    ),
                );
                let payload = json!({
                    "keycode": captured.keycode,
                    "is_modifier": captured.is_modifier,
                    "side": captured.side,
                    "label": captured.label,
                });
                let _ = self.app_handle.emit("client://hotkey_captured", payload);
                self.emit_toast(&format!("Хоткей: {}", saved.hotkey.label));
            }
            Err(err) => logger::warn("hotkey.capture_save_failed", err),
        }
    }

    pub fn handle_hotkey_event(&self, event: HotkeyEvent) {
        match event {
            HotkeyEvent::Start { press_id, via_hold } => self.hotkey_start(press_id, via_hold),
            HotkeyEvent::Stop {
                press_id,
                hold_ms,
                via_hold,
            } => self.hotkey_stop(press_id, hold_ms, via_hold),
            HotkeyEvent::Cancel => self.hotkey_cancel(),
            HotkeyEvent::Submit => self.handle_submit_key(),
        }
    }

    fn handle_submit_key(&self) {
        let mut g = self.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prompt_id) = g.mark_submitted() {
            logger::info(
                "preview.submitted",
                format!(
                    "prompt_id={prompt_id}; отправленная часть исключена, продолжение печатается дальше"
                ),
            );
        }
    }

    fn hotkey_start(&self, press_id: u32, via_hold: bool) {
        let (commands_stream, hotkey_stream) = {
            let runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (
                runtime.commands_stream.clone(),
                runtime.hotkey_stream.clone(),
            )
        };
        let press_focus = FocusSnapshot::capture();
        if let Some(commands_stream) = commands_stream.clone() {
            if let Some(focus) = press_focus {
                let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.pending_focus = Some((commands_stream, focus));
            }
            let action = if via_hold {
                ButtonAction::Down
            } else {
                ButtonAction::Tap
            };
            let payload = ButtonPayload {
                action,
                press_id: Some(press_id),
                hold_ms: if via_hold { None } else { Some(0) },
                gesture: None,
            };
            self.ws
                .send(voiceinput_protocol::msg::ClientToServer::Button(payload));
            logger::info(
                "hotkey.button",
                format!(
                    "action={} press_id={press_id}",
                    if via_hold { "down" } else { "tap" }
                ),
            );
            return;
        }
        if hotkey_stream.is_some() {
            return;
        }
        if !self.connected() {
            self.emit_toast("Сервер недоступен");
            self.emit_hud("Сервер недоступен", "");
            return;
        }
        let cfg = self.config_snapshot();
        let stream_id = uuid::Uuid::new_v4().to_string();
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            runtime.hotkey_stream = Some(stream_id.clone());
            runtime.last_stream_id = Some(stream_id.clone());
            runtime.last_stream_sample = 0;
            runtime.pending_focus = press_focus.map(|f| (stream_id.clone(), f));
        }
        self.mutate_ui(|ui| ui.capture = CaptureUi::PromptRecording);
        let frame_ms = voiceinput_protocol::FRAME_MS;
        self.capture.start_stream(
            stream_id.clone(),
            Activation::Hotkey,
            cfg.capture.pre_roll_ms,
            frame_ms,
        );
        logger::info(
            "hotkey.start",
            format!(
                "stream_id={stream_id} via={}",
                if via_hold { "hold" } else { "tap" }
            ),
        );
    }

    fn hotkey_stop(&self, press_id: u32, hold_ms: u32, via_hold: bool) {
        let (commands_stream, hotkey_stream) = {
            let runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (
                runtime.commands_stream.clone(),
                runtime.hotkey_stream.clone(),
            )
        };
        if commands_stream.is_some() {
            let action = if via_hold {
                ButtonAction::Up
            } else {
                ButtonAction::Tap
            };
            let payload = ButtonPayload {
                action,
                press_id: Some(press_id),
                hold_ms: Some(hold_ms),
                gesture: None,
            };
            self.ws
                .send(voiceinput_protocol::msg::ClientToServer::Button(payload));
            logger::info(
                "hotkey.button",
                format!(
                    "action={} press_id={press_id} hold_ms={hold_ms}",
                    if via_hold { "up" } else { "tap" }
                ),
            );
            return;
        }
        if let Some(stream_id) = hotkey_stream {
            {
                let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.hotkey_stream = None;
                if runtime
                    .pending_focus
                    .as_ref()
                    .map(|(sid, _)| sid == &stream_id)
                    .unwrap_or(false)
                {
                    runtime.pending_focus = None;
                }
            }
            self.capture
                .stop_stream(Some(stream_id.clone()), AudioEndReason::HotkeyReleased);
            logger::info(
                "hotkey.stop",
                format!("stream_id={stream_id} hold_ms={hold_ms}"),
            );
        }
    }

    fn hotkey_cancel(&self) {
        let (commands_stream, hotkey_stream, prompt_id) = {
            let runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            (
                runtime.commands_stream.clone(),
                runtime.hotkey_stream.clone(),
                runtime.active_prompt.as_ref().map(|p| p.prompt_id.clone()),
            )
        };
        let payload = CancelPayload { prompt_id };
        self.ws
            .send(voiceinput_protocol::msg::ClientToServer::Cancel(payload));
        logger::info(
            "hotkey.cancel",
            format!(
                "commands={} hotkey={}",
                commands_stream.is_some(),
                hotkey_stream.is_some()
            ),
        );
        if let Some(stream_id) = hotkey_stream {
            {
                let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.hotkey_stream = None;
                runtime.recording_started = None;
                if runtime
                    .pending_focus
                    .as_ref()
                    .map(|(sid, _)| sid == &stream_id)
                    .unwrap_or(false)
                {
                    runtime.pending_focus = None;
                }
            }
            self.capture
                .stop_stream(Some(stream_id), AudioEndReason::Cancelled);
            self.mutate_ui(|ui| ui.capture = CaptureUi::Off);
        }
    }

    pub fn on_system_will_sleep(&self) {
        logger::info("power.sleep", "сон системы: закрываю микрофон");
        self.capture.system_sleep();
    }

    pub fn recover_after_wake(&self) {
        logger::info("power.wake", "пробуждение: сброс захвата, хоткея и WS");
        {
            let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            runtime.commands_stream = None;
            runtime.hotkey_stream = None;
            runtime.pending_stop = None;
            runtime.active_prompt = None;
            runtime.recording_started = None;
            runtime.pending_focus = None;
            runtime.focus_cancelled = None;
        }
        self.live_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset_all();
        self.mutate_ui(|ui| ui.capture = CaptureUi::Off);
        self.capture.system_wake();
        if let Ok(mut svc) = self.hotkey.lock() {
            svc.recover_after_wake();
        }
        self.ws.reconnect();
    }

    pub fn on_ws_disconnected(&self) {
        self.connected.store(false, Ordering::Relaxed);
        self.live_preview
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .reset_all();
        let active = {
            let mut runtime = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let had = runtime.has_active_stream();
            runtime.commands_stream = None;
            runtime.hotkey_stream = None;
            runtime.pending_stop = None;
            runtime.recording_started = None;
            had
        };
        if active {
            self.capture.stop_stream(None, AudioEndReason::Error);
            self.mutate_ui(|ui| ui.capture = CaptureUi::Off);
        }
        if let Ok(svc) = self.hotkey.lock() {
            let _ = svc.force_reset_recording();
        }
        logger::info("ws.disconnected", "соединение потеряно");
    }

    pub fn engine_config_from(&self) -> EngineConfig {
        let cfg = self.config_snapshot();
        EngineConfig {
            capture: crate::capture::CaptureConfig {
                device: cfg.capture.device_id.clone(),
                target_sample_rate: voiceinput_protocol::SAMPLE_RATE_HZ,
                frame_ms: voiceinput_protocol::FRAME_MS,
                channels_stream: 1,
                pre_roll_ms: cfg.capture.pre_roll_ms,
            },
            warm_policy: crate::strategy::MicWarmPolicy::parse(&cfg.capture.mic_warm_policy),
            archive_ring_ms: cfg.capture.archive_ring_ms,
        }
    }

    pub fn uploader(&self) -> ArchiveUploader {
        self.uploader.lock().map(|u| u.clone()).unwrap_or_else(|_| {
            let cfg = self.config_snapshot();
            ArchiveUploader::new(cfg.server.http_base, cfg.server.client_token, cfg.client_id)
        })
    }

    pub async fn shutdown(&self) {
        let active = self
            .runtime
            .lock()
            .map(|r| r.has_active_stream())
            .unwrap_or(false);
        if active {
            self.capture
                .stop_stream(None, AudioEndReason::ServerRequest);
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        self.ws.shutdown();
        tokio::time::sleep(Duration::from_millis(60)).await;
        self.capture.shutdown();
        logger::info("app.shutdown", "клиент завершает работу");
    }
}

pub fn spawn_background_tasks(state: Arc<AppState>, mut rx: BackgroundReceivers) {
    platform_mac::start_focus_tracker();
    let ws_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        ws_task(ws_state, rx.ws_cmd_rx).await;
    });
    let engine_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.engine_events_rx.recv().await {
            handle_engine_event(&engine_state, event);
        }
    });
    let hotkey_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.hotkey_events_rx.recv().await {
            hotkey_state.handle_hotkey_event(event);
        }
    });
    let capture_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        while let Some(captured) = rx.hotkey_capture_rx.recv().await {
            capture_state.handle_hotkey_captured(captured);
        }
    });
    let power_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        while let Some(power) = rx.power_rx.recv().await {
            power_state.capture.power_change(power);
        }
    });
    let sys_power_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        let mut last_wake: Option<Instant> = None;
        while let Some(event) = rx.system_power_rx.recv().await {
            handle_system_power_event(&sys_power_state, event, &mut last_wake);
        }
    });
    let house_state = Arc::clone(&state);
    tauri::async_runtime::spawn(async move {
        housekeeping_task(house_state).await;
    });
}

fn handle_system_power_event(
    state: &Arc<AppState>,
    event: platform_mac::SystemPowerEvent,
    last_wake: &mut Option<Instant>,
) {
    match event {
        platform_mac::SystemPowerEvent::WillSleep => {
            *last_wake = None;
            state.on_system_will_sleep();
        }
        platform_mac::SystemPowerEvent::SleepCancelled => {
            logger::info("power.sleep_cancelled", "сон отменён системой");
            *last_wake = Some(Instant::now());
            state.recover_after_wake();
        }
        platform_mac::SystemPowerEvent::Wake => {
            if last_wake
                .map(|t| t.elapsed() < Duration::from_secs(3))
                .unwrap_or(false)
            {
                logger::debug("power.wake_dup", "повторное событие пробуждения");
                return;
            }
            *last_wake = Some(Instant::now());
            state.recover_after_wake();
        }
        platform_mac::SystemPowerEvent::ScreenLocked => {
            logger::info("screen.locked", "экран заблокирован");
        }
        platform_mac::SystemPowerEvent::ScreenUnlocked => {
            let tap_ok = state
                .hotkey
                .lock()
                .map(|svc| svc.reassert_event_tap())
                .unwrap_or(false);
            logger::info(
                "screen.unlocked",
                format!("экран разблокирован tap_ok={tap_ok}"),
            );
        }
    }
}

fn handle_engine_event(state: &Arc<AppState>, event: EngineEvent) {
    match event {
        EngineEvent::StreamStarted {
            stream_id,
            activation,
            pre_roll_ms,
            native_sample_rate,
            native_channels,
        } => {
            let cfg = state.config_snapshot();
            let started_reason = match activation {
                Activation::Commands => StartedReason::ServerRequest,
                Activation::Button => StartedReason::Button,
                Activation::Hotkey => StartedReason::Hotkey,
                Activation::Enrollment => StartedReason::ServerRequest,
                Activation::Unknown => StartedReason::ServerRequest,
            };
            let payload = AudioBeginPayload {
                stream_id: stream_id.clone(),
                activation,
                started_reason: Some(started_reason),
                channels: 1,
                sample_rate: 16_000,
                frame_ms: 20,
                pre_roll_ms: Some(pre_roll_ms),
                resume_of_stream_id: None,
                language_hint: Some(cfg.language.preferred.clone()),
                input_device: None,
                session_id: None,
            };
            state
                .ws
                .send(voiceinput_protocol::msg::ClientToServer::AudioBegin(
                    payload,
                ));
            logger::info(
                "capture.audio_begin",
                format!(
                    "stream_id={stream_id} activation={} pre_roll_ms={pre_roll_ms} native={native_sample_rate}Hz/{}ch",
                    match activation {
                        Activation::Commands => "commands",
                        Activation::Button => "button",
                        Activation::Hotkey => "hotkey",
                        Activation::Enrollment => "enrollment",
                        Activation::Unknown => "unknown",
                    },
                    native_channels
                ),
            );
        }
        EngineEvent::Frame {
            stream_id,
            info,
            bytes,
        } => {
            {
                let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
                if runtime.commands_stream.as_deref() == Some(stream_id.as_str())
                    || runtime.hotkey_stream.as_deref() == Some(stream_id.as_str())
                    || runtime.last_stream_id.as_deref() == Some(stream_id.as_str())
                {
                    runtime.last_stream_id = Some(stream_id.clone());
                    runtime.last_stream_sample = info.first_sample + info.samples as u64;
                }
            }
            if !state.ws.send_binary(bytes) {
                logger::debug("capture.frame_send", "канал WS недоступен");
            }
        }
        EngineEvent::StreamEnded {
            stream_id,
            reason,
            frames,
        } => {
            state
                .ws
                .send(voiceinput_protocol::msg::ClientToServer::AudioEnd(
                    AudioEndPayload {
                        stream_id: stream_id.clone(),
                        reason,
                    },
                ));
            let mut ui_off = false;
            {
                let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.clear_stream(&stream_id);
                if !runtime.has_active_stream() {
                    ui_off = true;
                }
            }
            if ui_off {
                state.mutate_ui(|ui| ui.capture = CaptureUi::Off);
            } else {
                state.bump_ui();
            }
            logger::info(
                "capture.audio_end",
                format!("stream_id={stream_id} reason={reason:?} frames={frames}"),
            );
        }
        EngineEvent::Error {
            code,
            message,
            stream_id,
        } => {
            logger::warn(
                "capture.error",
                format!(
                    "code={code} stream_id={} message={message}",
                    stream_id.as_deref().unwrap_or("-")
                ),
            );
            if let Some(sid) = &stream_id {
                let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.clear_stream(sid);
                if !runtime.has_active_stream() {
                    state.mutate_ui(|ui| ui.capture = CaptureUi::Off);
                }
            }
            state.mutate_ui(|ui| {
                ui.last_error = Some(UiError {
                    code: code.clone(),
                    message: message.clone(),
                });
            });
            let details = match &stream_id {
                Some(sid) => json!({ "stream_id": sid }),
                None => json!({}),
            };
            state.ws.send_error(&code, message.clone(), details);
            if code == "mic_unavailable" {
                state.emit_toast(&format!("Микрофон недоступен: {message}"));
                state.emit_hud("Микрофон недоступен", "");
            }
        }
        EngineEvent::MicOpened { .. } | EngineEvent::MicClosed => {}
    }
}

pub async fn handle_server_message(state: Arc<AppState>, msg: ServerToClient) {
    match msg {
        ServerToClient::HelloOk(payload) => handle_hello_ok(&state, payload).await,
        ServerToClient::Target(payload) => handle_target(&state, payload),
        ServerToClient::State(payload) => handle_state(&state, payload),
        ServerToClient::RecordingStarted(payload) => handle_recording_started(&state, payload),
        ServerToClient::RecordingFinalized(payload) => {
            handle_recording_finalized(&state, payload).await
        }
        ServerToClient::Text(payload) => handle_text(&state, payload).await,
        ServerToClient::Preview(payload) => handle_preview(&state, payload).await,
        ServerToClient::CaptureStart(payload) => handle_capture_start(&state, payload),
        ServerToClient::CaptureStop(payload) => handle_capture_stop(&state, payload),
        ServerToClient::Language(payload) => handle_language(&state, payload),
        ServerToClient::Error(payload) => handle_error(&state, payload),
        ServerToClient::Pong(_) => {}
        ServerToClient::DevicesList(_)
        | ServerToClient::PromptSegment(_)
        | ServerToClient::EnrollText(_)
        | ServerToClient::EnrollProgress(_)
        | ServerToClient::EnrollDone(_)
        | ServerToClient::EnrollApproveRequired(_)
        | ServerToClient::EnrollApproved(_)
        | ServerToClient::BiometricLock(_)
        | ServerToClient::BiometricState(_)
        | ServerToClient::BiometricResult(_)
        | ServerToClient::BiometricDisabledSet(_)
        | ServerToClient::BiometricTestReady(_)
        | ServerToClient::BiometricTestResult(_)
        | ServerToClient::ArchiveStorageSet(_)
        | ServerToClient::ArchiveStorageChanged(_)
        | ServerToClient::ArchivePending(_)
        | ServerToClient::ArchiveCleared(_) => {}
    }
}

async fn handle_hello_ok(state: &Arc<AppState>, payload: HelloOkPayload) {
    state.connected.store(true, Ordering::Relaxed);
    let cfg = state.config_snapshot();
    let is_target = payload
        .target
        .as_ref()
        .and_then(|t| t.client_id.as_deref())
        .map(|id| id == cfg.client_id.as_str())
        .unwrap_or(false);
    let active_prompt = payload.active_prompt_id.clone().map(|prompt_id| PromptUi {
        prompt_id,
        started_at_ms: None,
        elapsed_ms: None,
    });
    state.mutate_ui(|ui| {
        ui.connection = ConnectionState::Connected;
        ui.protocol_version = payload.protocol_version.or(Some(PROTOCOL_VERSION));
        ui.hub_state = payload.state;
        ui.language = payload.language.clone();
        ui.allowed_languages = payload.allowed_languages.clone();
        ui.target = payload.target.clone();
        ui.is_target = is_target;
        ui.source = payload.source.clone();
        ui.active_prompt = active_prompt;
        ui.voice_commands = cfg.language.voice_commands_on_builtin_mic;
        ui.permissions = crate::permissions::PermissionStatus::current();
    });
    logger::info(
        "ws.hello_ok",
        format!(
            "state={:?} language={} target_self={} session={}",
            payload.state, payload.language, is_target, payload.session_id
        ),
    );
    let pending = state.pending_select.swap(0, Ordering::Relaxed);
    if pending == 1 {
        state.ws.send(select_self_message());
    } else if pending == 2 {
        state.ws.send(select_auto_message());
    }
    spawn_server_version_check(Arc::clone(state));
}

fn spawn_server_version_check(state: Arc<AppState>) {
    let cfg = state.config_snapshot();
    tauri::async_runtime::spawn(async move {
        let client = match reqwest::Client::builder()
            .timeout(Duration::from_secs(2))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let url = format!("{}/health", cfg.server.http_base.trim_end_matches('/'));
        if let Ok(resp) = client.get(url).send().await {
            if let Ok(value) = resp.json::<serde_json::Value>().await {
                if let Some(version) = value.get("version").and_then(|v| v.as_str()) {
                    let version = version.to_string();
                    state.mutate_ui(|ui| ui.server_version = Some(version));
                }
            }
        }
    });
}

fn handle_target(state: &Arc<AppState>, payload: TargetPayload) {
    let cfg = state.config_snapshot();
    let is_target = payload
        .target
        .client_id
        .as_deref()
        .map(|id| id == cfg.client_id.as_str())
        .unwrap_or(false);
    let source = if payload.target.source_kind.is_some() && payload.target.source_id.is_some() {
        Some(SourceInfo {
            kind: payload.target.source_kind.unwrap_or(SourceKind::MacMic),
            id: payload.target.source_id.clone().unwrap_or_default(),
            online: true,
            zone: payload.target.zone.clone(),
        })
    } else {
        None
    };
    state.mutate_ui(|ui| {
        ui.target = Some(payload.target.clone());
        ui.is_target = is_target;
        if source.is_some() {
            ui.source = source;
        }
    });
    let ui = state.ui_snapshot();
    let (target_line, _) = crate::state::menu_status_lines(&ui, None);
    state.emit_hud(&target_line, "");
    logger::info(
        "ws.target",
        format!(
            "mode={:?} is_target={} source={:?} reason={}",
            payload.target.mode, is_target, payload.target.source_kind, payload.changed_reason
        ),
    );
}

fn handle_state(state: &Arc<AppState>, payload: StatePayload) {
    let prompt_id = payload.prompt_id.clone();
    let is_recording = payload.state == voiceinput_protocol::msg::HubState::Recording;
    let source = match (payload.source_kind, payload.source_id.clone()) {
        (Some(kind), Some(id)) => Some(SourceInfo {
            kind,
            id,
            online: true,
            zone: payload.zone.clone(),
        }),
        _ => None,
    };
    {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if is_recording && runtime.recording_started.is_none() {
            runtime.recording_started = Some(Instant::now());
        }
        if !is_recording && payload.state != voiceinput_protocol::msg::HubState::Processing {
            runtime.recording_started = None;
        }
    }
    state.mutate_ui(|ui| {
        ui.hub_state = payload.state;
        ui.language = payload.language.clone();
        if let Some(src) = source {
            ui.source = Some(src);
        }
        match &prompt_id {
            Some(id) => {
                let started = ui
                    .active_prompt
                    .as_ref()
                    .filter(|p| &p.prompt_id == id)
                    .and_then(|p| p.started_at_ms);
                ui.active_prompt = Some(PromptUi {
                    prompt_id: id.clone(),
                    started_at_ms: started,
                    elapsed_ms: ui.recording_elapsed_ms,
                });
            }
            None => {
                if !matches!(
                    payload.state,
                    voiceinput_protocol::msg::HubState::Recording
                        | voiceinput_protocol::msg::HubState::Processing
                ) {
                    ui.active_prompt = None;
                    ui.recording_elapsed_ms = None;
                }
            }
        }
    });
}

fn handle_recording_started(state: &Arc<AppState>, payload: RecordingStartedPayload) {
    let cfg = state.config_snapshot();
    let targets_self = payload.target_client_id.as_deref() == Some(cfg.client_id.as_str())
        || (payload.target_client_id.is_none()
            && payload.source_kind == SourceKind::MacMic
            && payload.source_id == cfg.client_id);
    let pending_focus = {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if runtime
            .pending_focus
            .as_ref()
            .map(|(sid, _)| sid == &payload.stream_id)
            .unwrap_or(false)
        {
            runtime.pending_focus.take().map(|(_, f)| f)
        } else {
            None
        }
    };
    let focus = if targets_self {
        pending_focus.or_else(FocusSnapshot::capture)
    } else {
        None
    };
    let meta = PromptMeta {
        prompt_id: payload.prompt_id.clone(),
        stream_id: payload.stream_id.clone(),
        source_kind: payload.source_kind,
        source_id: payload.source_id.clone(),
        archive_requested: payload.archive_upload_requested,
        targets_self,
        focus,
    };
    {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        runtime.active_prompt = Some(meta.clone());
        runtime.remember_prompt(meta);
        runtime.recording_started = Some(Instant::now());
        runtime.focus_cancelled = None;
    }
    let is_ours_fresh = payload.source_kind == SourceKind::MacMic
        && payload.source_id == cfg.client_id
        && state
            .runtime
            .lock()
            .map(|r| r.hotkey_stream.as_deref() == Some(payload.stream_id.as_str()))
            .unwrap_or(false);
    state.mutate_ui(|ui| {
        ui.hub_state = voiceinput_protocol::msg::HubState::Recording;
        ui.active_prompt = Some(PromptUi {
            prompt_id: payload.prompt_id.clone(),
            started_at_ms: Some(payload.started_at_ms),
            elapsed_ms: Some(0),
        });
        ui.recording_elapsed_ms = Some(0);
        if is_ours_fresh {
            ui.capture = CaptureUi::PromptRecording;
        }
    });
    logger::info(
        "recording.started",
        format!(
            "prompt_id={} stream_id={} source={} archive={}",
            payload.prompt_id,
            payload.stream_id,
            payload.source_kind.wire(),
            payload.archive_upload_requested
        ),
    );
}

async fn handle_recording_finalized(state: &Arc<AppState>, payload: RecordingFinalizedPayload) {
    let cfg = state.config_snapshot();
    let meta = {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let meta = runtime.prompt_meta(&payload.prompt_id);
        if runtime
            .active_prompt
            .as_ref()
            .map(|p| p.prompt_id == payload.prompt_id)
            .unwrap_or(false)
        {
            runtime.active_prompt = None;
        }
        runtime.recording_started = None;
        let pending = runtime.pending_stop.clone();
        let stop_now = pending
            .as_ref()
            .filter(|p| p.stream_id == payload.stream_id)
            .cloned();
        if let Some(stop) = stop_now.as_ref() {
            runtime.pending_stop = None;
            runtime.clear_stream(&stop.stream_id);
        }
        let fallback_sample =
            if runtime.last_stream_id.as_deref() == Some(payload.stream_id.as_str()) {
                runtime.last_stream_sample
            } else {
                0
            };
        (meta, stop_now, fallback_sample)
    };
    let (meta, stop_now, fallback_sample) = meta;
    if let Some(stop) = stop_now {
        state
            .capture
            .stop_stream(Some(stop.stream_id.clone()), stop.reason);
    }
    let capture_ui = {
        let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        if runtime.commands_stream.is_some() {
            CaptureUi::CommandsStreaming
        } else if runtime.hotkey_stream.is_some() {
            CaptureUi::PromptRecording
        } else {
            CaptureUi::Off
        }
    };
    state.mutate_ui(|ui| {
        if ui
            .active_prompt
            .as_ref()
            .map(|p| p.prompt_id == payload.prompt_id)
            .unwrap_or(false)
        {
            ui.active_prompt = None;
        }
        ui.recording_elapsed_ms = None;
        ui.capture = capture_ui;
    });
    logger::info(
        "recording.finalized",
        format!(
            "prompt_id={} status={} duration_ms={} delivery={}",
            payload.prompt_id,
            voiceinput_protocol::msg::prompt_status_str(payload.status),
            payload.duration_ms,
            voiceinput_protocol::msg::delivery_status_str(payload.delivery_status)
        ),
    );

    if payload.status != PromptStatus::Ready {
        clear_live_preview(state, &payload.prompt_id).await;
        return;
    }
    let Some(meta) = meta else {
        return;
    };
    let ours = meta.source_kind == SourceKind::MacMic && meta.source_id == cfg.client_id;
    if !ours
        || !meta.archive_requested
        || !cfg.capture.archive_upload_enabled
        || !payload.archive_upload_expected
    {
        return;
    }
    let (start, end) = match (payload.record_start_sample, payload.record_end_sample) {
        (Some(s), Some(e)) if e > s => (s, e),
        _ => {
            let end_samples = payload.duration_ms.saturating_mul(16);
            let end = fallback_sample.max(end_samples);
            let start = end.saturating_sub(end_samples);
            logger::warn(
                "archive.bounds_fallback",
                format!("prompt_id={} start={start} end={end}", payload.prompt_id),
            );
            (start, end)
        }
    };
    let upload_state = Arc::clone(state);
    let prompt_id = payload.prompt_id.clone();
    tauri::async_runtime::spawn(async move {
        archive_upload_task(upload_state, prompt_id, start, end).await;
    });
}

async fn archive_upload_task(state: Arc<AppState>, prompt_id: String, start: u64, end: u64) {
    let slice: Result<ArchiveSlice, _> = state.capture.snapshot_archive(start, end);
    let slice = match slice {
        Ok(slice) => slice,
        Err(err) => {
            logger::warn(
                "archive.slice_missing",
                format!("prompt_id={prompt_id} start={start} end={end} error={err}; загружаем доступный остаток кольца"),
            );
            match state.capture.snapshot_available_archive() {
                Ok(fallback) => fallback,
                Err(fallback_err) => {
                    logger::warn(
                        "archive.upload_skipped",
                        format!("prompt_id={prompt_id} error={fallback_err}"),
                    );
                    return;
                }
            }
        }
    };
    let uploader = state.uploader();
    match uploader.upload_flac(&prompt_id, slice).await {
        Ok(result) => {
            logger::info(
                "archive.uploaded",
                format!(
                    "prompt_id={prompt_id} status={} bytes={} mismatch={} attempts={}",
                    result.status_code, result.size_bytes, result.archive_mismatch, result.attempts
                ),
            );
        }
        Err(err) => {
            logger::warn(
                "archive.upload_failed",
                format!("prompt_id={prompt_id} error={err}"),
            );
        }
    }
}

/// Differences live preview in the focused field: keep the common prefix and only
/// delete/type the differing suffix. Avoids visible erase+retype and O(n^2) typing when
/// ASR revises earlier words/punctuation as the prompt grows.
fn live_preview_delta(old: &str, target: &str) -> (usize, String) {
    if old == target {
        return (0, String::new());
    }
    let old_chars: Vec<char> = old.chars().collect();
    let target_chars: Vec<char> = target.chars().collect();
    let common = old_chars
        .iter()
        .zip(target_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let delete_chars = old_chars.len().saturating_sub(common);
    let insert_text: String = target_chars[common..].iter().collect();
    (delete_chars, insert_text)
}

async fn handle_preview(state: &Arc<AppState>, payload: PreviewPayload) {
    let target = payload.text.trim().to_string();
    if target.is_empty() {
        return;
    }
    let expected_focus = prompt_focus(state, &payload.prompt_id);
    if expected_focus.is_some() && !focus_matches_current(expected_focus.as_ref()) {
        cancel_for_focus_loss(state, &payload.prompt_id).await;
        return;
    }
    let expected_focus_pid = expected_focus.as_ref().map(|f| f.pid);
    let _guard = state.inject_lock.lock().await;
    let update = {
        let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        g.update_preview(&payload.prompt_id, &target, expected_focus_pid)
    };
    let Some(update) = update else {
        // Held behind another active prompt (MAC-01) or no change.
        return;
    };
    let delete_chars = update.delete_chars;
    let insert_text = update.insert_text.clone();
    let injector = Arc::clone(&state.injector);
    let insert_clone = insert_text.clone();
    let report = match tokio::task::spawn_blocking(move || {
        injector.replace_live(delete_chars, &insert_clone, expected_focus_pid)
    })
    .await
    {
        Ok(report) => report,
        Err(err) => InjectReport {
            ok: false,
            method_used: "live_preview".to_string(),
            error: Some(format!("injection_task_failed: {err}")),
        },
    };
    if report.ok {
        let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        g.confirm_preview(&payload.prompt_id, &update.effective);
    } else if report.error.as_deref() == Some("focus_lost")
        && !focus_matches_current(expected_focus.as_ref())
    {
        drop(_guard);
        cancel_for_focus_loss(state, &payload.prompt_id).await;
        return;
    }
    logger::debug(
        "ws.preview",
        format!(
            "prompt_id={} len={} ok={} insert={} delete={}",
            payload.prompt_id,
            target.chars().count(),
            report.ok,
            insert_text.chars().count(),
            delete_chars
        ),
    );
}

async fn inject_promoted_preview(state: &Arc<AppState>, promote: PreviewUpdate) {
    let expected_pid = prompt_focus(state, &promote.prompt_id)
        .as_ref()
        .map(|f| f.pid);
    let injector = Arc::clone(&state.injector);
    let insert = promote.insert_text.clone();
    let delete = promote.delete_chars;
    let report = tokio::task::spawn_blocking(move || {
        injector.replace_live(delete, &insert, expected_pid)
    })
    .await;
    if matches!(report, Ok(ref r) if r.ok) {
        let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        g.confirm_preview(&promote.prompt_id, &promote.effective);
    }
}

async fn clear_live_preview(state: &Arc<AppState>, prompt_id: &str) {
    // MAC-02: terminal status clears tracking without Backspaces; the typed
    // preview stays in the user's field, and any held prompt becomes active.
    let promote = {
        let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        g.reset_terminal(prompt_id)
    };
    if let Some(p) = promote {
        inject_promoted_preview(state, p).await;
    }
}

async fn handle_text(state: &Arc<AppState>, payload: TextPayload) {
    let cfg = state.config_snapshot();
    let duplicate = state
        .dedup
        .lock()
        .map(|mut d| d.seen_before(&payload.prompt_id))
        .unwrap_or(false);
    let configured_method = InjectMethod::parse(&cfg.injection.method);
    if duplicate {
        logger::info("text.duplicate", format!("prompt_id={}", payload.prompt_id));
        let ack = TextAckPayload {
            prompt_id: payload.prompt_id.clone(),
            ok: true,
            method: Some(configured_method.as_str().to_string()),
            duplicate: Some(true),
            error: None,
        };
        state
            .ws
            .send(voiceinput_protocol::msg::ClientToServer::TextAck(ack));
        return;
    }
    let _guard = state.inject_lock.lock().await;
    let expected_focus = prompt_focus(state, &payload.prompt_id);
    let expected_focus_pid = expected_focus.as_ref().map(|f| f.pid);
    // Read and reset the preview state in one critical section: an Enter arriving
    // concurrently either marks the prompt submitted before this reset (suffix path)
    // or sees a cleared state afterwards (no-op), never both "not submitted" and a
    // later re-injection of the same prompt.
    let plan = {
        let mut g = state.live_preview.lock().unwrap_or_else(|e| e.into_inner());
        g.take_for_final(&payload.prompt_id, &payload.text)
    };
    let preview_submitted = plan.preview_submitted;
    let preview_delete = plan.delete_chars;
    let final_text = plan.text.clone();
    if preview_submitted && final_text.is_empty() {
        if preview_delete > 0 {
            let injector = Arc::clone(&state.injector);
            let _ = tokio::task::spawn_blocking(move || {
                injector.replace_live(preview_delete, "", expected_focus_pid)
            })
            .await;
        }
        logger::info(
            "text.delivered",
            format!(
                "prompt_id={} method=preview_submitted (Enter до финала)",
                payload.prompt_id
            ),
        );
        let ack = TextAckPayload {
            prompt_id: payload.prompt_id.clone(),
            ok: true,
            method: Some(InjectMethod::UnicodeTyping.as_str().to_string()),
            duplicate: Some(false),
            error: None,
        };
        state
            .ws
            .send(voiceinput_protocol::msg::ClientToServer::TextAck(ack));
        state.mutate_ui(|ui| {
            ui.last_text = Some(LastTextUi {
                prompt_id: payload.prompt_id.clone(),
                text: payload.text.clone(),
                delivery: "delivered".to_string(),
                error: None,
            });
        });
        if let Some(promote) = plan.promote {
            inject_promoted_preview(state, promote).await;
        }
        return;
    }
    if !payload.inject {
        logger::info(
            "text.no_inject",
            format!(
                "prompt_id={} len={}",
                payload.prompt_id,
                payload.text.chars().count()
            ),
        );
        let ack = TextAckPayload {
            prompt_id: payload.prompt_id.clone(),
            ok: true,
            method: Some(configured_method.as_str().to_string()),
            duplicate: Some(false),
            error: None,
        };
        state
            .ws
            .send(voiceinput_protocol::msg::ClientToServer::TextAck(ack));
        state.mutate_ui(|ui| {
            ui.last_text = Some(LastTextUi {
                prompt_id: payload.prompt_id.clone(),
                text: payload.text.clone(),
                delivery: "shown".to_string(),
                error: None,
            });
        });
        return;
    }
    let opts = InjectOptions {
        method: configured_method,
        restore_clipboard: cfg.injection.restore_clipboard,
        restore_delay_ms: cfg.injection.restore_delay_ms,
        unicode_char_delay_ms: cfg.injection.unicode_char_delay_ms,
        expected_focus_pid,
    };
    if cfg.logging.log_transcripts {
        logger::debug(
            "text.inject",
            format!(
                "prompt_id={} len={}",
                payload.prompt_id,
                final_text.chars().count()
            ),
        );
    }
    let injector = Arc::clone(&state.injector);
    let text = final_text.clone();
    let injector_for_enter = Arc::clone(&state.injector);
    let payload_auto_enter = payload.auto_enter;
    let (report, enter_pressed) = match tokio::task::spawn_blocking(move || {
        if preview_delete > 0 {
            let _ = injector.replace_live(preview_delete, "", expected_focus_pid);
        }
        let report = injector.inject(&text, &opts);
        let pressed = if report.ok && payload_auto_enter {
            injector_for_enter.press_enter(expected_focus_pid)
        } else {
            false
        };
        (report, pressed)
    })
    .await
    {
        Ok((report, pressed)) => (report, pressed),
        Err(err) => (
            InjectReport {
                ok: false,
                method_used: "clipboard_fallback".to_string(),
                error: Some(format!("injection_task_failed: {err}")),
            },
            false,
        ),
    };
    let ack = TextAckPayload {
        prompt_id: payload.prompt_id.clone(),
        ok: report.ok,
        method: Some(report.method_used.clone()),
        duplicate: Some(false),
        error: report.error.clone(),
    };
    state
        .ws
        .send(voiceinput_protocol::msg::ClientToServer::TextAck(ack));
    if let Some(promote) = plan.promote.clone() {
        inject_promoted_preview(state, promote).await;
    }
    state.mutate_ui(|ui| {
        ui.last_text = Some(LastTextUi {
            prompt_id: payload.prompt_id.clone(),
            text: payload.text.clone(),
            delivery: if report.ok { "delivered" } else { "failed" }.to_string(),
            error: report.error.clone(),
        });
    });
    if report.ok {
        logger::info(
            "text.delivered",
            format!(
                "prompt_id={} method={}{}{}",
                payload.prompt_id,
                report.method_used,
                if preview_submitted {
                    " after_submit=true"
                } else {
                    ""
                },
                if payload_auto_enter {
                    if enter_pressed {
                        " auto_enter=true pressed"
                    } else {
                        " auto_enter=true press_failed"
                    }
                } else {
                    ""
                }
            ),
        );
        if payload_auto_enter && !enter_pressed {
            logger::warn(
                "text.auto_enter_failed",
                format!("prompt_id={}", payload.prompt_id),
            );
            state.emit_toast("Текст вставлен, но Enter не нажат — проверьте фокус");
        }
    } else {
        logger::warn(
            "text.delivery_failed",
            format!(
                "prompt_id={} method={} error={}",
                payload.prompt_id,
                report.method_used,
                report.error.as_deref().unwrap_or("-")
            ),
        );
        state.emit_toast("Текст скопирован в буфер — нажмите Cmd+V");
        state.emit_hud("Текст скопирован в буфер — нажмите Cmd+V", "");
    }
}

fn handle_capture_start(state: &Arc<AppState>, payload: CaptureStartPayload) {
    if !matches!(payload.activation, Activation::Commands) {
        logger::warn(
            "capture.start_unexpected_activation",
            format!("activation={:?}", payload.activation),
        );
    }
    let old_stream = {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        let old = runtime.commands_stream.clone();
        runtime.commands_stream = Some(payload.stream_id.clone());
        runtime.last_stream_id = Some(payload.stream_id.clone());
        runtime.last_stream_sample = 0;
        runtime.pending_stop = None;
        old
    };
    if let Some(old) = old_stream {
        if old != payload.stream_id {
            state
                .capture
                .stop_stream(Some(old), AudioEndReason::TargetChanged);
        }
    }
    state.mutate_ui(|ui| ui.capture = CaptureUi::CommandsStreaming);
    state.capture.start_stream(
        payload.stream_id.clone(),
        Activation::Commands,
        payload.pre_roll_ms,
        payload.frame_ms,
    );
    logger::info(
        "capture.start",
        format!(
            "stream_id={} pre_roll_ms={} rate={} frame_ms={}",
            payload.stream_id, payload.pre_roll_ms, payload.sample_rate, payload.frame_ms
        ),
    );
}

fn map_stop_reason(reason: StopReason) -> AudioEndReason {
    match reason {
        StopReason::TargetChanged | StopReason::PuckPriority => AudioEndReason::TargetChanged,
        StopReason::CommandsDisabled | StopReason::ServerShutdown => AudioEndReason::ServerRequest,
        StopReason::Muted => AudioEndReason::Muted,
        StopReason::Error => AudioEndReason::Error,
        StopReason::Enrollment => AudioEndReason::ServerRequest,
        StopReason::Unknown => AudioEndReason::Error,
    }
}

fn handle_capture_stop(state: &Arc<AppState>, payload: CaptureStopPayload) {
    let mapped = map_stop_reason(payload.reason);
    let recording_on_stream = {
        let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        runtime
            .active_prompt
            .as_ref()
            .map(|p| p.stream_id == payload.stream_id)
            .unwrap_or(false)
    };
    if recording_on_stream {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        runtime.pending_stop = Some(PendingStop {
            stream_id: payload.stream_id.clone(),
            reason: mapped,
            deadline: Instant::now() + Duration::from_secs(5),
        });
        logger::info(
            "capture.stop_deferred",
            format!(
                "stream_id={} reason={:?}",
                payload.stream_id, payload.reason
            ),
        );
        return;
    }
    {
        let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
        runtime.clear_stream(&payload.stream_id);
    }
    state
        .capture
        .stop_stream(Some(payload.stream_id.clone()), mapped);
    let ui_off = state
        .runtime
        .lock()
        .map(|r| !r.has_active_stream())
        .unwrap_or(true);
    if ui_off {
        state.mutate_ui(|ui| ui.capture = CaptureUi::Off);
    }
    logger::info(
        "capture.stop",
        format!(
            "stream_id={} reason={:?}",
            payload.stream_id, payload.reason
        ),
    );
}

fn handle_language(state: &Arc<AppState>, payload: LanguagePayload) {
    state.mutate_ui(|ui| {
        ui.language = payload.language.clone();
        ui.allowed_languages = payload.allowed.clone();
    });
    logger::info(
        "ws.language",
        format!(
            "language={} allowed={:?}",
            payload.language, payload.allowed
        ),
    );
}

fn handle_error(state: &Arc<AppState>, payload: ErrorPayload) {
    logger::warn(
        "ws.error",
        format!("code={} message={}", payload.code, payload.message),
    );
    state.mutate_ui(|ui| {
        ui.last_error = Some(UiError {
            code: payload.code.clone(),
            message: payload.message.clone(),
        });
    });
    if payload.code == "conflict" {
        state.emit_toast("Занято");
        state.emit_hud("Занято", "");
        let hotkey_stream = {
            let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let stream = runtime.hotkey_stream.take();
            runtime.recording_started = None;
            stream
        };
        if let Some(stream_id) = hotkey_stream {
            state
                .capture
                .stop_stream(Some(stream_id), AudioEndReason::Cancelled);
            state.mutate_ui(|ui| ui.capture = CaptureUi::Off);
        }
        if let Ok(svc) = state.hotkey.lock() {
            let _ = svc.force_reset_recording();
        }
    } else {
        state.emit_toast(&format!("{}: {}", payload.code, payload.message));
    }
}

async fn housekeeping_task(state: Arc<AppState>) {
    let mut ticker = tokio::time::interval(Duration::from_millis(100));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut emitted_version = 0u64;
    let mut last_retry = Instant::now() - Duration::from_secs(10);
    loop {
        ticker.tick().await;
        // дедлайн отложенной остановки commands-потока (5 с после recording.finalized)
        let expired = {
            let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let expired = runtime
                .pending_stop
                .as_ref()
                .map(|p| Instant::now() >= p.deadline)
                .unwrap_or(false);
            if expired {
                runtime.pending_stop.take()
            } else {
                None
            }
        };
        if let Some(stop) = expired {
            {
                let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
                runtime.clear_stream(&stop.stream_id);
            }
            state
                .capture
                .stop_stream(Some(stop.stream_id.clone()), stop.reason);
            logger::warn(
                "capture.stop_deadline",
                format!("stream_id={}", stop.stream_id),
            );
            let ui_off = state
                .runtime
                .lock()
                .map(|r| !r.has_active_stream())
                .unwrap_or(true);
            if ui_off {
                state.mutate_ui(|ui| ui.capture = CaptureUi::Off);
            }
        }
        // активная диктовка отменяется при смене фокусного приложения
        let active_focus = {
            let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            runtime
                .active_prompt
                .as_ref()
                .filter(|m| {
                    m.targets_self
                        && m.focus.is_some()
                        && runtime.focus_cancelled.as_deref() != Some(m.prompt_id.as_str())
                })
                .map(|m| (m.prompt_id.clone(), m.focus.clone()))
        };
        if let Some((prompt_id, focus)) = active_focus {
            if !focus_matches_current(focus.as_ref()) {
                cancel_for_focus_loss(&state, &prompt_id).await;
            }
        }
        // локальный таймер записи для UI (обновляем раз в 0.5 c)
        let elapsed_changed = {
            let mut runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(started) = runtime.recording_started {
                let elapsed_ms = started.elapsed().as_millis() as u64;
                let rounded = elapsed_ms / 500 * 500;
                let current = state
                    .ui
                    .read()
                    .map(|u| u.recording_elapsed_ms)
                    .unwrap_or(None);
                current != Some(rounded)
            } else {
                let current = state
                    .ui
                    .read()
                    .map(|u| u.recording_elapsed_ms)
                    .unwrap_or(None);
                if current.is_some() {
                    runtime.recording_started = None;
                    true
                } else {
                    false
                }
            }
        };
        if elapsed_changed {
            let runtime = state.runtime.lock().unwrap_or_else(|e| e.into_inner());
            let elapsed = runtime
                .recording_started
                .map(|s| s.elapsed().as_millis() as u64 / 500 * 500);
            drop(runtime);
            state.mutate_ui(|ui| ui.recording_elapsed_ms = elapsed);
        }
        // периодическая попытка запустить хоткей (после выдачи разрешений)
        if last_retry.elapsed() >= Duration::from_secs(2) {
            last_retry = Instant::now();
            state.ensure_hotkey_started();
        }
        let version = state.ui_version.load(Ordering::Relaxed);
        if version != emitted_version {
            emitted_version = version;
            state.emit_state_now();
        }
    }
}

pub fn handle_menu_event(app: &AppHandle, event: MenuEvent) {
    let id: &MenuId = event.id();
    let id_str = id.as_ref();
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    let state = state.inner().clone();
    match id_str {
        "select_self" => state.select_self(),
        "select_auto" => state.select_auto(),
        "voice_commands" => {
            let enabled = !state
                .config_snapshot()
                .language
                .voice_commands_on_builtin_mic;
            if let Err(err) = state.set_voice_commands(enabled) {
                logger::warn("menu.voice_commands", err);
            }
        }
        "settings" => {
            let cfg = state.config_snapshot();
            if !cfg.ui.show_in_dock {
                let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
            }
            if let Some(window) = app.get_webview_window("settings") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }
        "quit" => {
            let state_clone = state.clone();
            let app_clone = app.clone();
            tauri::async_runtime::spawn(async move {
                state_clone.shutdown().await;
                app_clone.exit(0);
            });
        }
        other => logger::debug("menu.event", format!("id={other}")),
    }
}

/// Вызывается при RunEvent::Reopen (клик по иконке в Dock).
pub fn handle_reopen(app: &AppHandle) {
    let Some(state) = app.try_state::<Arc<AppState>>() else {
        return;
    };
    let state = state.inner().clone();
    logger::info("dock.reopen", "клик по иконке в Dock");
    state.select_self();
    let cfg = state.config_snapshot();
    if !cfg.ui.show_in_dock {
        let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    }
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg(test)]
mod focus_tests {
    use super::*;

    fn app(pid: i32, bundle: Option<&str>) -> platform_mac::FrontmostApp {
        platform_mac::FrontmostApp {
            pid,
            bundle_id: bundle.map(str::to_string),
            name: None,
        }
    }

    #[test]
    fn focus_snapshot_matches_same_process() {
        let snap = FocusSnapshot {
            pid: 111,
            bundle_id: Some("com.apple.TextEdit".into()),
        };
        assert!(snap.matches(&app(111, Some("com.apple.TextEdit"))));
        assert!(snap.matches(&app(111, None)));
    }

    fn active_effective(s: &LivePreviewState, target: &str) -> String {
        s.active
            .as_ref()
            .map(|slot| slot.effective_preview_text(target))
            .unwrap_or_default()
    }

    #[test]
    fn submitted_preview_continues_after_enter_and_tolerates_asr_revisions() {
        let mut s = LivePreviewState::default();
        let u = s
            .update_preview("p1", "Первое сообщение", Some(1))
            .expect("typed");
        s.confirm_preview("p1", &u.effective);
        assert_eq!(s.mark_submitted().as_deref(), Some("p1"));
        assert!(s.active.as_ref().unwrap().inserted.is_empty());
        assert!(s.is_submitted_for("p1"));
        assert!(!s.is_submitted_for("p2"));
        assert_eq!(active_effective(&s, "Первое сообщение"), "");
        assert_eq!(
            active_effective(&s, "Первое сообщение, второе"),
            "второе"
        );
        assert_eq!(active_effective(&s, "Первое изменённое сообщение"), "");
        assert_eq!(
            active_effective(&s, "Первое изменённое сообщение. Второе"),
            "Второе"
        );
        assert_eq!(s.mark_submitted(), None);
        s.confirm_preview("p1", "второе");
        s.active.as_mut().unwrap().last_target = "Первое сообщение, второе".into();
        assert_eq!(s.mark_submitted().as_deref(), Some("p1"));
        assert!(s.active.as_ref().unwrap().inserted.is_empty());
        assert_eq!(active_effective(&s, "Первое сообщение, второе"), "");
        assert_eq!(
            active_effective(&s, "Первое сообщение, второе. Третье"),
            "Третье"
        );
        s.reset_all();
        let u2 = s.update_preview("p2", "y", Some(1)).expect("typed");
        assert_eq!(u2.insert_text, "y");
        assert!(!s.is_submitted_for("p2"));
        assert_eq!(active_effective(&s, "y"), "y");
    }

    #[test]
    fn quick_enter_and_final_race_orders_do_not_duplicate() {
        let sent = "тестовый промт";
        let final_text = "Тестовый промт.";
        let mut a = LivePreviewState::default();
        let u = a.update_preview("p1", sent, None).unwrap();
        a.confirm_preview("p1", &u.effective);
        assert_eq!(a.mark_submitted().as_deref(), Some("p1"));
        let plan = a.take_for_final("p1", final_text);
        assert!(plan.preview_submitted);
        assert_eq!(plan.delete_chars, 0);
        assert!(plan.text.is_empty());
        assert_eq!(a.mark_submitted(), None);

        let mut b = LivePreviewState::default();
        let u = b.update_preview("p1", sent, None).unwrap();
        b.confirm_preview("p1", &u.effective);
        let plan = b.take_for_final("p1", final_text);
        assert!(!plan.preview_submitted);
        assert_eq!(plan.delete_chars, sent.chars().count());
        assert_eq!(plan.text, final_text);
        assert_eq!(b.mark_submitted(), None);
    }

    fn apply_update(field: &mut String, upd: &PreviewUpdate) {
        let mut chars: Vec<char> = field.chars().collect();
        let keep = chars.len().saturating_sub(upd.delete_chars);
        chars.truncate(keep);
        field.clear();
        field.extend(chars);
        field.push_str(&upd.insert_text);
    }

    /// Simulates the field operations of handle_preview/handle_text.
    fn simulate(mut state: LivePreviewState, events: Vec<(&str, &str, Option<&str>)>) -> (String, usize) {
        let mut field = String::new();
        let mut backspaces = 0usize;
        for (kind, payload, arg) in events {
            match kind {
                "preview" => {
                    if let Some(u) = state.update_preview(payload, payload, None) {
                        backspaces += u.delete_chars;
                        apply_update(&mut field, &u);
                        state.confirm_preview(payload, &u.effective);
                    }
                }
                "text" => {
                    let plan = state.take_for_final(payload, arg.unwrap_or(payload));
                    if plan.delete_chars > 0 {
                        backspaces += plan.delete_chars;
                        let mut chars: Vec<char> = field.chars().collect();
                        let keep = chars.len().saturating_sub(plan.delete_chars);
                        chars.truncate(keep);
                        field = chars.into_iter().collect();
                    }
                    field.push_str(&plan.text);
                    if let Some(p) = plan.promote {
                        backspaces += p.delete_chars;
                        apply_update(&mut field, &p);
                        state.confirm_preview(&p.prompt_id, &p.effective);
                    }
                }
                "terminal" => {
                    if let Some(p) = state.reset_terminal(payload) {
                        backspaces += p.delete_chars;
                        apply_update(&mut field, &p);
                        state.confirm_preview(&p.prompt_id, &p.effective);
                    }
                }
                _ => {}
            }
        }
        (field, backspaces)
    }

    #[test]
    fn mac01_preview_b_held_until_a_final_gives_a_then_b() {
        let state = LivePreviewState::default();
        let (field, _) = simulate(
            state,
            vec![
                ("preview", "First prompt", None),
                ("preview", "Second prompt", None),
                ("text", "First prompt", Some("First prompt.")),
                ("preview", "Second prompt", None),
                ("text", "Second prompt", Some("Second prompt.")),
            ],
        );
        assert_eq!(field, "First prompt.Second prompt.");
    }

    #[test]
    fn mac01_final_a_then_preview_b_starts_from_empty_inserted() {
        let state = LivePreviewState::default();
        let (field, _) = simulate(
            state,
            vec![
                ("preview", "Alpha", None),
                ("preview", "Beta", None),
                ("text", "Alpha", Some("Alpha")),
                ("preview", "Beta", None),
                ("text", "Beta", Some("Beta")),
            ],
        );
        assert_eq!(field, "AlphaBeta");
    }

    #[test]
    fn mac02_resets_without_backspaces() {
        let mut state = LivePreviewState::default();
        let u = state.update_preview("p1", "draft", None).unwrap();
        state.confirm_preview("p1", &u.effective);
        let promote = state.reset_terminal("p1");
        assert!(promote.is_none());
        assert!(state.active.is_none());
        let mut field = "Important existing paragraph".to_string();
        // next prompt previews after reset must start from empty inserted -> zero Backspaces
        let u2 = state.update_preview("p2", "hi", None).unwrap();
        assert_eq!(u2.delete_chars, 0);
        apply_update(&mut field, &u2);
        state.confirm_preview("p2", &u2.effective);
        state.reset_all();
        let u3 = state.update_preview("p3", "x", None).unwrap();
        assert_eq!(u3.delete_chars, 0);
    }

    #[test]
    fn mac02_disconnect_during_preview_then_new_prompt_zero_backspaces() {
        assert_eq!(
            simulate(
                LivePreviewState::default(),
                vec![
                    ("preview", "draft", None),
                    ("reset_all", "", None),
                    ("preview", "new", None),
                    ("text", "new", Some("new")),
                ],
            )
            .1,
            0
        );
    }

    #[test]
    fn sent_boundary_tolerates_mid_sentence_insert_and_keeps_real_continuation() {
        let sent = "Только что был баг, и я удивляюсь, как вообще могло получиться.";
        let revised = "Только что был баг, и я удивляюсь, как так вообще могло получиться.";
        assert_eq!(sent_boundary_byte_index(sent, revised), revised.len());
        let continued =
            "Только что был баг, и я удивляюсь, как так вообще могло получиться. Дальше текст";
        assert_eq!(
            trim_continuation(&continued[sent_boundary_byte_index(sent, continued)..]),
            "Дальше текст"
        );
    }

    #[test]
    fn focus_snapshot_rejects_switched_process_or_bundle() {
        let snap = FocusSnapshot {
            pid: 111,
            bundle_id: Some("com.apple.TextEdit".into()),
        };
        assert!(!snap.matches(&app(222, Some("com.apple.TextEdit"))));
        assert!(!snap.matches(&app(111, Some("com.alex.voiceinput.mac"))));
        let no_bundle = FocusSnapshot {
            pid: 111,
            bundle_id: None,
        };
        assert!(no_bundle.matches(&app(111, Some("anything"))));
        assert!(!no_bundle.matches(&app(222, Some("anything"))));
    }
}

#[cfg(test)]
mod preview_delta_tests {
    use super::*;

    #[test]
    fn preview_delta_appends_only_suffix() {
        assert_eq!(
            live_preview_delta("Открой", "Открой файл"),
            (0, " файл".to_string())
        );
    }

    #[test]
    fn preview_delta_replaces_changed_suffix_without_full_erase() {
        let old = "Я тестирую длинный промпт, он растёт";
        let new = "Я тестирую длинный промпт. Он растёт дальше";
        let (del, ins) = live_preview_delta(old, new);
        // common prefix "Я тестирую длинный промпт" -> delete only tail, type new tail
        assert!(del < old.chars().count());
        assert_eq!(del, ", он растёт".chars().count());
        assert_eq!(ins, ". Он растёт дальше");
    }

    #[test]
    fn preview_delta_shrinks_when_tail_removed() {
        assert_eq!(
            live_preview_delta("начало конец", "начало"),
            (6, String::new())
        );
        assert_eq!(live_preview_delta("", "текст"), (0, "текст".to_string()));
        assert_eq!(live_preview_delta("текст", "текст"), (0, String::new()));
    }
}
