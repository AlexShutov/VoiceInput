use serde::{Deserialize, Serialize};

use crate::logger;
use crate::platform_mac::{self, MicrophoneAuth};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    Microphone,
    Accessibility,
    InputMonitoring,
}

impl PermissionKind {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "microphone" | "mic" => Some(Self::Microphone),
            "accessibility" | "ax" => Some(Self::Accessibility),
            "input_monitoring" | "inputmonitoring" | "listen_event" => Some(Self::InputMonitoring),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::Accessibility => "accessibility",
            Self::InputMonitoring => "input_monitoring",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PermissionStatus {
    pub microphone: String,
    pub accessibility: bool,
    pub input_monitoring: bool,
}

impl PermissionStatus {
    pub fn current() -> Self {
        let mic = match platform_mac::microphone_authorization_status() {
            MicrophoneAuth::Authorized => "authorized",
            MicrophoneAuth::Denied => "denied",
            MicrophoneAuth::Restricted => "restricted",
            MicrophoneAuth::NotDetermined => "not_determined",
        };
        Self {
            microphone: mic.to_string(),
            accessibility: platform_mac::accessibility_trusted(),
            input_monitoring: platform_mac::input_monitoring_granted(),
        }
    }

    pub fn request(kind: PermissionKind) -> Self {
        match kind {
            PermissionKind::Microphone => {
                platform_mac::request_microphone_access();
            }
            PermissionKind::Accessibility => {
                let _ = platform_mac::accessibility_trusted_with_prompt();
            }
            PermissionKind::InputMonitoring => {
                let _ = platform_mac::request_input_monitoring();
            }
        }
        let status = Self::current();
        logger::info(
            "permission.request",
            format!(
                "kind={} mic={} ax={} im={}",
                kind.as_str(),
                status.microphone,
                status.accessibility,
                status.input_monitoring
            ),
        );
        status
    }

    pub fn open_settings(kind: PermissionKind) -> Result<(), String> {
        platform_mac::open_permission_pane(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_kind_roundtrip() {
        for kind in [
            PermissionKind::Microphone,
            PermissionKind::Accessibility,
            PermissionKind::InputMonitoring,
        ] {
            let text = kind.as_str();
            assert_eq!(PermissionKind::parse(text), Some(kind));
            let json = serde_json::to_string(&kind).expect("ser");
            assert_eq!(json, format!("\"{text}\""));
        }
        assert_eq!(PermissionKind::parse("unknown"), None);
    }
}
