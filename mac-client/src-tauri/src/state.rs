use serde::{Deserialize, Serialize};

use voiceinput_protocol::msg::{HubState, SourceInfo, TargetRef};

use crate::permissions::PermissionStatus;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConnectionState {
    #[default]
    Connecting,
    Connected,
    Reconnecting {
        attempt: u32,
    },
    Disconnected {
        error: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CaptureUi {
    #[default]
    Off,
    CommandsStreaming,
    PromptRecording,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptUi {
    pub prompt_id: String,
    pub started_at_ms: Option<u64>,
    pub elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastTextUi {
    pub prompt_id: String,
    pub text: String,
    pub delivery: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientUiState {
    pub connection: ConnectionState,
    pub server_version: Option<String>,
    pub protocol_version: Option<u16>,
    pub target: Option<TargetRef>,
    pub is_target: bool,
    pub source: Option<SourceInfo>,
    pub hub_state: HubState,
    pub active_prompt: Option<PromptUi>,
    pub language: String,
    pub allowed_languages: Vec<String>,
    pub recording_elapsed_ms: Option<u64>,
    pub last_text: Option<LastTextUi>,
    pub capture: CaptureUi,
    pub permissions: PermissionStatus,
    pub last_error: Option<UiError>,
    pub activity_unavailable: bool,
    pub hotkey_label: Option<String>,
    pub voice_commands: bool,
}

impl Default for ClientUiState {
    fn default() -> Self {
        Self {
            connection: ConnectionState::Connecting,
            server_version: None,
            protocol_version: None,
            target: None,
            is_target: false,
            source: None,
            hub_state: HubState::Idle,
            active_prompt: None,
            language: "ru".to_string(),
            allowed_languages: vec!["ru".to_string(), "en".to_string()],
            recording_elapsed_ms: None,
            last_text: None,
            capture: CaptureUi::Off,
            permissions: PermissionStatus::current(),
            last_error: None,
            activity_unavailable: false,
            hotkey_label: Some("Правый Option".to_string()),
            voice_commands: false,
        }
    }
}

impl ClientUiState {
    pub fn refresh_permissions(&mut self) {
        self.permissions = PermissionStatus::current();
    }

    pub fn set_connection(&mut self, connection: ConnectionState) {
        self.connection = connection;
    }

    pub fn effective_target_view(&self) -> TargetView {
        let mode = self
            .target
            .as_ref()
            .and_then(|t| t.mode)
            .map(|m| match m {
                voiceinput_protocol::msg::TargetMode::Pinned => TargetModeView::Pinned,
                voiceinput_protocol::msg::TargetMode::Auto => TargetModeView::Auto,
            })
            .unwrap_or(TargetModeView::Auto);
        TargetView {
            mode,
            is_target: self.is_target,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetModeView {
    Auto,
    Pinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetView {
    pub mode: TargetModeView,
    pub is_target: bool,
}

/// Краткое описание состояния для трея/меню (без содержимого текстов).
pub fn menu_status_lines(ui: &ClientUiState, server_name: Option<&str>) -> (String, String) {
    let connection = match &ui.connection {
        ConnectionState::Connected => "подключено".to_string(),
        ConnectionState::Connecting => "подключение…".to_string(),
        ConnectionState::Reconnecting { attempt } => format!("переподключение ({attempt})"),
        ConnectionState::Disconnected { .. } => "сервер не запущен".to_string(),
    };
    let target = match &ui.target {
        None => format!("Цель: — ({connection})"),
        Some(t) => {
            let name = t.name.clone().unwrap_or_else(|| "неизвестно".to_string());
            let source = ui
                .source
                .as_ref()
                .map(|s| s.kind.wire().to_string())
                .or_else(|| t.source_kind.map(|k| k.wire().to_string()))
                .unwrap_or_else(|| "—".to_string());
            match t.mode {
                Some(voiceinput_protocol::msg::TargetMode::Pinned) => {
                    if ui.is_target {
                        format!("Цель: этот Mac ({source})")
                    } else {
                        format!("Цель: {name} ({source})")
                    }
                }
                _ => {
                    if ui.is_target {
                        format!("Авто: этот Mac ({source})")
                    } else {
                        format!("Авто: {name} ({source})")
                    }
                }
            }
        }
    };
    let _ = server_name;
    let state = match &ui.hub_state {
        HubState::Idle => "Ожидание".to_string(),
        HubState::Listening => "Слушаю".to_string(),
        HubState::Recording => match ui.recording_elapsed_ms {
            Some(ms) => format!("Запись {}:{:02}", ms / 60_000, (ms % 60_000) / 1000),
            None => "Запись".to_string(),
        },
        HubState::Processing => "Обработка…".to_string(),
    };
    (target, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_state_serializes_for_ui() {
        let v = serde_json::to_value(ConnectionState::Reconnecting { attempt: 3 }).expect("ser");
        assert_eq!(v["kind"], "reconnecting");
        assert_eq!(v["attempt"], 3);
        let v = serde_json::to_value(ConnectionState::Connecting).expect("ser");
        assert_eq!(v["kind"], "connecting");
    }

    #[test]
    fn capture_ui_serializes_snake_case() {
        assert_eq!(
            serde_json::to_value(CaptureUi::CommandsStreaming).expect("ser"),
            serde_json::json!("commands_streaming")
        );
        assert_eq!(
            serde_json::to_value(CaptureUi::PromptRecording).expect("ser"),
            serde_json::json!("prompt_recording")
        );
    }

    #[test]
    fn menu_status_for_pinned_self() {
        let ui = ClientUiState {
            connection: ConnectionState::Connected,
            is_target: true,
            target: Some(TargetRef {
                mode: Some(voiceinput_protocol::msg::TargetMode::Pinned),
                client_id: Some("7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10".to_string()),
                name: Some("MacBook".to_string()),
                zone: Some("mac".to_string()),
                source_kind: Some(voiceinput_protocol::msg::SourceKind::Puck),
                source_id: Some("puck-01".to_string()),
                reason: Some(voiceinput_protocol::msg::TargetReason::ManualSelf),
            }),
            ..ClientUiState::default()
        };
        let (target, state) = menu_status_lines(&ui, None);
        assert!(target.contains("этот Mac"));
        assert!(target.contains("puck"));
        assert_eq!(state, "Ожидание");
    }

    #[test]
    fn menu_status_for_recording_elapsed() {
        let ui = ClientUiState {
            hub_state: HubState::Recording,
            recording_elapsed_ms: Some(3000),
            ..ClientUiState::default()
        };
        let (_, state) = menu_status_lines(&ui, None);
        assert_eq!(state, "Запись 0:03");
    }

    #[test]
    fn ui_state_serializes_expected_fields() {
        let ui = ClientUiState::default();
        let v = serde_json::to_value(&ui).expect("ser");
        assert!(v.get("connection").is_some());
        assert!(v.get("hub_state").is_some());
        assert!(v.get("permissions").is_some());
        assert_eq!(v["hub_state"], "idle");
        assert!(v["voice_commands"].is_boolean());
    }
}
