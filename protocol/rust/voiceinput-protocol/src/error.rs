use serde::{Deserialize, Serialize};
use std::fmt;

/// Unified error code registry v1 (protocol/05).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    AuthFailed,
    Forbidden,
    ProtocolVersionUnsupported,
    BadMessage,
    BadFrame,
    UnknownType,
    HelloTimeout,
    IdleTimeout,
    DuplicateConnection,
    UnexpectedMessage,
    MicUnavailable,
    AudioUnavailable,
    Muted,
    NoTarget,
    TargetOffline,
    SourceUnavailable,
    RecordingTooLong,
    RecordingCancelled,
    EmptyAudio,
    SourceLost,
    AsrBusy,
    AsrError,
    AsrNotReady,
    LanguageUnsupported,
    ValidationFailed,
    BadAudio,
    UnsupportedMediaType,
    PayloadTooLarge,
    NotFound,
    AudioNotReady,
    Conflict,
    StorageError,
    ServerRestart,
    RateLimited,
    ServerShutdown,
    InternalError,
    UnknownClient,
    EnrollFailed,
    PuckOffline,
    #[serde(other)]
    Unknown,
}

impl ErrorCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorCode::AuthFailed => "auth_failed",
            ErrorCode::Forbidden => "forbidden",
            ErrorCode::ProtocolVersionUnsupported => "protocol_version_unsupported",
            ErrorCode::BadMessage => "bad_message",
            ErrorCode::BadFrame => "bad_frame",
            ErrorCode::UnknownType => "unknown_type",
            ErrorCode::HelloTimeout => "hello_timeout",
            ErrorCode::IdleTimeout => "idle_timeout",
            ErrorCode::DuplicateConnection => "duplicate_connection",
            ErrorCode::UnexpectedMessage => "unexpected_message",
            ErrorCode::MicUnavailable => "mic_unavailable",
            ErrorCode::AudioUnavailable => "audio_unavailable",
            ErrorCode::Muted => "muted",
            ErrorCode::NoTarget => "no_target",
            ErrorCode::TargetOffline => "target_offline",
            ErrorCode::SourceUnavailable => "source_unavailable",
            ErrorCode::RecordingTooLong => "recording_too_long",
            ErrorCode::RecordingCancelled => "recording_cancelled",
            ErrorCode::EmptyAudio => "empty_audio",
            ErrorCode::SourceLost => "source_lost",
            ErrorCode::AsrBusy => "asr_busy",
            ErrorCode::AsrError => "asr_error",
            ErrorCode::AsrNotReady => "asr_not_ready",
            ErrorCode::LanguageUnsupported => "language_unsupported",
            ErrorCode::ValidationFailed => "validation_failed",
            ErrorCode::BadAudio => "bad_audio",
            ErrorCode::UnsupportedMediaType => "unsupported_media_type",
            ErrorCode::PayloadTooLarge => "payload_too_large",
            ErrorCode::NotFound => "not_found",
            ErrorCode::AudioNotReady => "audio_not_ready",
            ErrorCode::Conflict => "conflict",
            ErrorCode::StorageError => "storage_error",
            ErrorCode::ServerRestart => "server_restart",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::ServerShutdown => "server_shutdown",
            ErrorCode::InternalError => "internal_error",
            ErrorCode::UnknownClient => "unknown_client",
            ErrorCode::EnrollFailed => "enroll_failed",
            ErrorCode::PuckOffline => "puck_offline",
            ErrorCode::Unknown => "unknown",
        }
    }

    /// Default HTTP status for HTTP API errors.
    pub fn http_status(&self) -> u16 {
        match self {
            ErrorCode::AuthFailed => 401,
            ErrorCode::Forbidden => 403,
            ErrorCode::ProtocolVersionUnsupported
            | ErrorCode::BadMessage
            | ErrorCode::LanguageUnsupported
            | ErrorCode::ValidationFailed
            | ErrorCode::BadAudio => 400,
            ErrorCode::UnsupportedMediaType => 415,
            ErrorCode::PayloadTooLarge => 413,
            ErrorCode::NotFound => 404,
            ErrorCode::NoTarget | ErrorCode::Conflict | ErrorCode::AudioNotReady => 409,
            ErrorCode::RateLimited => 429,
            ErrorCode::AsrBusy | ErrorCode::AsrNotReady => 503,
            ErrorCode::StorageError => 507,
            ErrorCode::TargetOffline => 409,
            ErrorCode::ServerShutdown => 503,
            ErrorCode::UnknownClient => 404,
            ErrorCode::EnrollFailed | ErrorCode::PuckOffline => 409,
            _ => 500,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Protocol error with machine-readable code, message and optional details.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub details: serde_json::Value,
    /// Optional offending field name (`details.field` on the wire).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

impl ProtocolError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: serde_json::Value::Null,
            field: None,
        }
    }

    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = details;
        self
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        let field = field.into();
        self.field = Some(field.clone());
        if !self.details.is_object() {
            self.details = serde_json::json!({});
        }
        if let Some(obj) = self.details.as_object_mut() {
            obj.insert("field".to_string(), serde_json::Value::String(field));
        }
        self
    }

    pub fn bad_message(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadMessage, message).with_field(field)
    }

    pub fn bad_frame(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadFrame, message)
    }

    pub fn validation(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ValidationFailed, message).with_field(field)
    }

    pub fn unexpected_message(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnexpectedMessage, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InternalError, message)
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ProtocolError {}
