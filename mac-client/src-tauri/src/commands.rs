use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use crate::app::AppState;
use crate::config::ClientConfig;
use crate::logger::{self, LogEvent};
use crate::permissions::{PermissionKind, PermissionStatus};
use crate::state::{ClientUiState, UiError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerCheck {
    pub ok: bool,
    pub version: Option<String>,
    pub ws_ok: bool,
    pub message: String,
}

#[tauri::command]
pub fn get_ui_state(state: State<'_, std::sync::Arc<AppState>>) -> ClientUiState {
    let mut ui = state.ui_snapshot();
    ui.permissions = PermissionStatus::current();
    ui
}

#[tauri::command]
pub fn get_config(state: State<'_, std::sync::Arc<AppState>>) -> ClientConfig {
    state.config_snapshot()
}

#[tauri::command]
pub fn save_config(
    state: State<'_, std::sync::Arc<AppState>>,
    cfg: ClientConfig,
) -> Result<ClientConfig, String> {
    let saved = state.save_config(cfg)?;
    let mut ui = state.ui_snapshot();
    ui.permissions = PermissionStatus::current();
    ui.hotkey_label = Some(saved.hotkey.label.clone());
    ui.voice_commands = saved.language.voice_commands_on_builtin_mic;
    Ok(saved)
}

#[tauri::command]
pub async fn select_self(state: State<'_, std::sync::Arc<AppState>>) -> Result<(), String> {
    state.select_self();
    Ok(())
}

#[tauri::command]
pub async fn select_auto(state: State<'_, std::sync::Arc<AppState>>) -> Result<(), String> {
    state.select_auto();
    Ok(())
}

#[tauri::command]
pub async fn set_language(
    state: State<'_, std::sync::Arc<AppState>>,
    language: String,
) -> Result<(), String> {
    state.set_language(&language)
}

#[tauri::command]
pub async fn set_voice_commands(
    state: State<'_, std::sync::Arc<AppState>>,
    enabled: bool,
) -> Result<(), String> {
    state.set_voice_commands(enabled)
}

#[tauri::command]
pub async fn check_server(
    state: State<'_, std::sync::Arc<AppState>>,
) -> Result<ServerCheck, String> {
    let cfg = state.config_snapshot();
    let health_url = format!("{}/health", cfg.server.http_base.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| format!("http client: {e}"))?;
    let (health_ok, version, message) = match client.get(&health_url).send().await {
        Ok(resp) => {
            let status = resp.status();
            match resp.json::<serde_json::Value>().await {
                Ok(value) => {
                    let ok = value.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                    let version = value
                        .get("version")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let message = if ok {
                        "сервер отвечает".to_string()
                    } else {
                        format!("/health вернул HTTP {}", status.as_u16())
                    };
                    (ok, version, message)
                }
                Err(err) => (false, None, format!("/health не JSON: {err}")),
            }
        }
        Err(err) => (false, None, format!("сервер недоступен: {err}")),
    };
    let ws_ok = check_ws_handshake(&cfg).await;
    let message = if !ws_ok && health_ok {
        "WS handshake не удался".to_string()
    } else {
        message
    };
    Ok(ServerCheck {
        ok: health_ok && ws_ok,
        version,
        ws_ok,
        message,
    })
}

async fn check_ws_handshake(cfg: &ClientConfig) -> bool {
    let Ok(mut request) = cfg.server.ws_url.clone().into_client_request() else {
        return false;
    };
    if let Ok(value) = HeaderValue::from_str(&format!("Bearer {}", cfg.server.client_token)) {
        request.headers_mut().insert("Authorization", value);
    }
    let timeout_ms = cfg.server.connect_timeout_ms;
    match tokio::time::timeout(
        Duration::from_millis(timeout_ms),
        tokio_tungstenite::connect_async(request),
    )
    .await
    {
        Ok(Ok((mut ws, _))) => {
            let _ = ws.close(None).await;
            true
        }
        _ => false,
    }
}

#[tauri::command]
pub async fn list_capture_devices() -> Result<Vec<crate::capture::CaptureDeviceInfo>, String> {
    tokio::task::spawn_blocking(crate::capture::list_capture_devices)
        .await
        .map_err(|e| format!("spawn_blocking: {e}"))
}

#[tauri::command]
pub async fn test_microphone(
    app: AppHandle,
    state: State<'_, std::sync::Arc<AppState>>,
    device_id: Option<String>,
) -> Result<(), String> {
    let (level_tx, mut level_rx) = tokio::sync::mpsc::unbounded_channel::<f32>();
    let app_clone = app.clone();
    let forwarder = tauri::async_runtime::spawn(async move {
        while let Some(level) = level_rx.recv().await {
            let _ = app_clone.emit("client://mic_level", level);
        }
    });
    let _ = &state;
    let result = crate::capture::test_microphone(device_id, level_tx).await;
    let _ = forwarder.await;
    result
}

#[tauri::command]
pub async fn begin_hotkey_capture(
    state: State<'_, std::sync::Arc<AppState>>,
) -> Result<(), String> {
    state.begin_hotkey_capture()
}

#[tauri::command]
pub fn get_permission_status(state: State<'_, std::sync::Arc<AppState>>) -> PermissionStatus {
    let status = PermissionStatus::current();
    let mut ui = state.ui_snapshot();
    ui.permissions = status.clone();
    status
}

#[tauri::command]
pub async fn request_permission(
    state: State<'_, std::sync::Arc<AppState>>,
    kind: PermissionKind,
) -> Result<PermissionStatus, String> {
    let status = PermissionStatus::request(kind);
    state.mutate_ui(|ui| {
        ui.permissions = status.clone();
    });
    if matches!(
        kind,
        PermissionKind::Accessibility | PermissionKind::InputMonitoring
    ) {
        state.ensure_hotkey_started();
    }
    Ok(status)
}

#[tauri::command]
pub async fn open_permission_settings(kind: PermissionKind) -> Result<(), String> {
    PermissionStatus::open_settings(kind)
}

#[tauri::command]
pub fn get_recent_events(
    state: State<'_, std::sync::Arc<AppState>>,
    limit: usize,
) -> Vec<LogEvent> {
    let _ = &state;
    logger::recent(limit.min(200))
}

#[tauri::command]
pub async fn open_logs() -> Result<(), String> {
    let dir = crate::config::log_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create_dir_all: {e}"))?;
    let status = std::process::Command::new("open")
        .arg(&dir)
        .status()
        .map_err(|e| format!("open: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err("не удалось открыть папку логов".to_string())
    }
}

#[tauri::command]
pub async fn quit_app(
    app: AppHandle,
    state: State<'_, std::sync::Arc<AppState>>,
) -> Result<(), String> {
    state.shutdown().await;
    app.exit(0);
    Ok(())
}

#[allow(dead_code)]
fn _touch_error() -> UiError {
    UiError {
        code: String::new(),
        message: String::new(),
    }
}
