use crate::error::{ErrorCode, ProtocolError};
pub use crate::msg::ErrorDetail;
use crate::msg::{DeliveryStatus, HubState, PromptStatus, ServerCaps, SourceKind, TargetRef};
use crate::{PROTOCOL_VERSION, Validate};
use serde::{Deserialize, Serialize};

/// HTTP error body: `{"v":1,"error":{"code":"...","message":"...","details":{...}}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub v: u16,
    pub error: ErrorDetail,
}

impl ErrorBody {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            error: ErrorDetail::new(code, message),
        }
    }

    pub fn from_protocol(err: &ProtocolError) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            error: ErrorDetail::from_error(err),
        }
    }

    pub fn from_code(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(code.as_str(), message)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub ok: bool,
    pub service: String,
    pub version: String,
    pub uptime_s: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AsrStatus {
    pub ready: bool,
    pub engine: String,
    pub model: String,
    #[serde(default)]
    pub model_revision: Option<String>,
    #[serde(default)]
    pub threads: Option<u32>,
    pub languages: Vec<String>,
    pub active_sessions: u32,
    pub jobs_queued: u32,
    #[serde(default)]
    pub backend: Option<String>,
    #[serde(default)]
    pub mlx_pid: Option<u32>,
    #[serde(default)]
    pub mlx_restarts: u32,
    #[serde(default)]
    pub mlx_last_error: Option<String>,
    #[serde(default)]
    pub mlx_rss_bytes: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientStatus {
    pub client_id: String,
    pub name: String,
    pub os: String,
    pub zone: String,
    pub online: bool,
    #[serde(default)]
    pub idle_ms: Option<u32>,
    pub last_seen_at_ms: u64,
    pub capturing: bool,
    #[serde(default)]
    pub app_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PuckStatus {
    pub device_id: String,
    #[serde(default)]
    pub name: Option<String>,
    pub zone: String,
    pub online: bool,
    #[serde(default)]
    pub battery_percent: Option<u8>,
    #[serde(default)]
    pub charging: Option<bool>,
    #[serde(default)]
    pub power_state: Option<String>,
    #[serde(default)]
    pub fw_version: Option<String>,
    pub last_seen_at_ms: u64,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveSourceDto {
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StorageStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub db_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_dir: Option<String>,
    pub archive_bytes: u64,
    pub prompts: u64,
    #[serde(default)]
    pub free_bytes: Option<u64>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LimitsStatus {
    pub max_prompt_ms: u64,
    pub max_frame_bytes: u32,
    pub max_archive_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusDto {
    pub v: u16,
    pub server_time_ms: u64,
    pub version: String,
    pub protocol_version: u16,
    pub asr: AsrStatus,
    pub state: HubState,
    pub language: String,
    pub allowed_languages: Vec<String>,
    pub target: TargetRef,
    pub pinned: bool,
    pub clients: Vec<ClientStatus>,
    pub pucks: Vec<PuckStatus>,
    #[serde(default)]
    pub active_source: Option<ActiveSourceDto>,
    #[serde(default)]
    pub active_prompt_id: Option<String>,
    #[serde(default)]
    pub storage: Option<StorageStatus>,
    pub limits: LimitsStatus,
    #[serde(default)]
    pub server_caps: Option<ServerCaps>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ArchiveInfo {
    pub available: bool,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub channels: Option<u8>,
    #[serde(default)]
    pub bits: Option<u8>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub audio_url: Option<String>,
    #[serde(default)]
    pub archive_mismatch: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WordDto {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptDto {
    pub transcript_id: String,
    pub text: String,
    pub language: String,
    pub model: String,
    pub updated_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<WordDto>>,
    #[serde(default)]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptDto {
    pub seq: u64,
    pub updated_seq: u64,
    pub id: String,
    pub kind: String,
    pub status: PromptStatus,
    pub created_at_ms: u64,
    pub started_at_ms: u64,
    #[serde(default)]
    pub ended_at_ms: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    pub language: String,
    pub source_kind: String,
    pub source_id: String,
    #[serde(default)]
    pub target_client_id: Option<String>,
    #[serde(default)]
    pub target_zone: Option<String>,
    pub activation: String,
    pub delivery_status: DeliveryStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_error: Option<String>,
    pub truncated: bool,
    #[serde(default)]
    pub archive: ArchiveInfo,
    #[serde(default)]
    pub transcript: Option<TranscriptDto>,
    #[serde(default)]
    pub error: Option<ErrorDetail>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageInfo {
    pub count: usize,
    pub next_since_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_since_updated_seq: Option<u64>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptPage {
    pub v: u16,
    pub items: Vec<PromptDto>,
    pub page: PageInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetDto {
    pub role: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_rel: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PromptDetailResponse {
    pub v: u16,
    pub prompt: PromptDto,
    pub assets: Vec<AssetDto>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchItem {
    pub prompt_id: String,
    pub seq: u64,
    pub created_at_ms: u64,
    pub language: String,
    pub source_kind: String,
    #[serde(default)]
    pub zone: Option<String>,
    pub snippet: String,
    #[serde(default)]
    pub audio_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResponse {
    pub v: u16,
    pub query: String,
    pub total: u64,
    pub items: Vec<SearchItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientsResponse {
    pub v: u16,
    pub clients: Vec<ClientStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevicesResponse {
    pub v: u16,
    pub devices: Vec<crate::msg::DeviceEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PucksResponse {
    pub v: u16,
    pub pucks: Vec<PuckStatus>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UploadArchiveInfo {
    pub source: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UploadArchiveResponse {
    pub v: u16,
    pub prompt_id: String,
    pub archive: UploadArchiveInfo,
    pub archive_mismatch: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LanguageResponse {
    pub v: u16,
    pub language: String,
    pub allowed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigPublic {
    pub v: u16,
    pub server_version: String,
    pub protocol_version: u16,
    pub allowed_languages: Vec<String>,
    pub max_prompt_ms: u64,
    pub max_frame_bytes: u32,
    pub max_archive_bytes: u64,
    pub fts_prefix: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetRequest {
    pub mode: String,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub caller_client_id: Option<String>,
}

impl Validate for TargetRequest {
    fn validate(&self) -> Result<(), ProtocolError> {
        match self.mode.as_str() {
            "self" => {
                let id = self.caller_client_id.as_deref().ok_or_else(|| {
                    ProtocolError::validation("caller_client_id", "required for mode self")
                })?;
                crate::ids::validate_uuid(id)
                    .map_err(|e| ProtocolError::validation("caller_client_id", e.message))?;
            }
            "auto" => {}
            "explicit" => {
                let id = self.client_id.as_deref().ok_or_else(|| {
                    ProtocolError::validation("client_id", "required for mode explicit")
                })?;
                crate::ids::validate_uuid(id)
                    .map_err(|e| ProtocolError::validation("client_id", e.message))?;
            }
            other => {
                return Err(ProtocolError::validation(
                    "mode",
                    format!("invalid mode {other}"),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LanguageRequest {
    pub language: String,
}

impl Validate for LanguageRequest {
    fn validate(&self) -> Result<(), ProtocolError> {
        if !matches!(self.language.as_str(), "ru" | "en") {
            return Err(ProtocolError::new(
                ErrorCode::LanguageUnsupported,
                format!("unsupported language {}", self.language),
            ));
        }
        Ok(())
    }
}

/// Query parameters for GET /api/v1/prompts (all optional; defaults applied by server).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PromptQueryParams {
    pub since_seq: Option<u64>,
    pub until_seq: Option<u64>,
    pub since_updated_seq: Option<u64>,
    pub limit: Option<u32>,
    pub status: Option<String>,
    pub kind: Option<String>,
    pub source_kind: Option<String>,
    pub zone: Option<String>,
    pub language: Option<String>,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    pub include: Option<String>,
}

impl PromptQueryParams {
    pub fn include_set(&self) -> Vec<String> {
        let raw = self.include.as_deref().unwrap_or("transcript");
        raw.split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn wants(&self, item: &str) -> bool {
        self.include_set().iter().any(|s| s == item)
    }

    /// Effective query mode per protocol/04 §5 rules.
    pub fn use_updated_mode(&self) -> bool {
        self.since_updated_seq.is_some() && self.since_seq.is_none() && self.status.is_none()
    }
}

/// Query parameters for GET /api/v1/search.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SearchQueryParams {
    pub q: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    pub language: Option<String>,
    pub zone: Option<String>,
    pub source_kind: Option<String>,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    pub order: Option<String>,
}

/// Query parameters for GET /api/v1/export.jsonl.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportQueryParams {
    pub since_seq: Option<u64>,
    pub limit: Option<u32>,
    pub include: Option<String>,
}

/// Legacy alias expected by some docs: status DTO exported as `StatusDto`.
pub type Status = StatusDto;

// Silence unused import warning if SourceKind is not directly referenced.
const _: Option<SourceKind> = None;
