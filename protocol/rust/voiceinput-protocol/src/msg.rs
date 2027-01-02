pub use crate::error::{ErrorCode, ProtocolError};
use crate::ids::{client_language_allowed, is_valid_device_id, is_valid_uuid, validate_uuid};
use crate::validate_envelope;
use crate::{PROTOCOL_VERSION, Validate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Common WS JSON envelope: `{v, type, request_id?, ts_ms?, payload:{...}}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsEnvelope {
    pub v: u16,
    #[serde(rename = "type")]
    pub typ: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts_ms: Option<u64>,
    #[serde(default)]
    pub payload: Value,
}

impl WsEnvelope {
    pub fn new(
        typ: impl Into<String>,
        request_id: Option<String>,
        ts_ms: Option<u64>,
        payload: Value,
    ) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            typ: typ.into(),
            request_id,
            ts_ms,
            payload,
        }
    }

    pub fn validate(&self) -> Result<(), ProtocolError> {
        validate_envelope(self.v, &self.typ)?;
        if !self.payload.is_object() {
            return Err(ProtocolError::bad_message(
                "payload",
                "payload must be a JSON object",
            ));
        }
        Ok(())
    }
}

pub fn parse_envelope_str(s: &str) -> Result<WsEnvelope, ProtocolError> {
    let env: WsEnvelope = serde_json::from_str(s).map_err(|e| {
        ProtocolError::bad_message("envelope", format!("invalid JSON envelope: {e}"))
    })?;
    env.validate()?;
    Ok(env)
}

pub fn make_envelope<T: Serialize>(
    typ: &str,
    request_id: Option<String>,
    ts_ms: Option<u64>,
    payload: &T,
) -> Result<WsEnvelope, ProtocolError> {
    let payload = serde_json::to_value(payload)
        .map_err(|e| ProtocolError::internal(format!("serialize payload failed: {e}")))?;
    Ok(WsEnvelope::new(typ, request_id, ts_ms, payload))
}

fn decode_payload<T: for<'de> Deserialize<'de> + Validate>(
    env: &WsEnvelope,
    typ: &str,
) -> Result<T, ProtocolError> {
    if env.typ != typ {
        return Err(ProtocolError::bad_message(
            "type",
            format!("expected {typ}, got {}", env.typ),
        ));
    }
    let value = serde_json::from_value::<T>(env.payload.clone()).map_err(|e| {
        ProtocolError::bad_message("payload", format!("invalid {typ} payload: {e}"))
    })?;
    value.validate()?;
    Ok(value)
}

// ---------- shared enums ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetMode {
    Auto,
    Pinned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectMode {
    SelfTarget,
    Auto,
    Explicit,
}

impl SelectMode {
    pub fn wire(&self) -> &'static str {
        match self {
            SelectMode::SelfTarget => "self",
            SelectMode::Auto => "auto",
            SelectMode::Explicit => "explicit",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    Commands,
    Button,
    Hotkey,
    Enrollment,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartedReason {
    ServerRequest,
    Hotkey,
    Button,
    MotionWake,
    ManualWake,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioEndReason {
    HotkeyReleased,
    ButtonReleased,
    Cancelled,
    Sleep,
    Muted,
    TargetChanged,
    Error,
    ServerRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonAction {
    Tap,
    Down,
    Up,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonGesture {
    PushToTalk,
    Toggle,
    #[serde(other)]
    Unknown,
}

/// Hardware family reported by a puck (and computer marker). Legacy free-form strings decode to Unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum HardwareKind {
    #[serde(
        rename = "lcd_1_85b",
        alias = "waveshare_esp32s3_touch_lcd_1_85b",
        alias = "lcd185b"
    )]
    Lcd185b,
    #[serde(rename = "amoled_1_75c", alias = "amoled175c")]
    Amoled175c,
    #[serde(rename = "computer", alias = "macos", alias = "windows")]
    Computer,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OsKind {
    Macos,
    Windows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerSource {
    Usb,
    Battery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AwakeReason {
    ColdBoot,
    Button,
    Touch,
    Motion,
    Charging,
    Manual,
    WifiReconnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    TargetChanged,
    PuckPriority,
    CommandsDisabled,
    Muted,
    ServerShutdown,
    Error,
    Enrollment,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HubState {
    #[default]
    Idle,
    Listening,
    Recording,
    Processing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptStatus {
    Recording,
    Processing,
    Ready,
    Failed,
    Cancelled,
}

pub fn prompt_status_str(s: PromptStatus) -> &'static str {
    match s {
        PromptStatus::Recording => "recording",
        PromptStatus::Processing => "processing",
        PromptStatus::Ready => "ready",
        PromptStatus::Failed => "failed",
        PromptStatus::Cancelled => "cancelled",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Pending,
    Delivered,
    Failed,
    NoTarget,
    NotRequired,
    #[serde(other)]
    Unknown,
}

pub fn delivery_status_str(s: DeliveryStatus) -> &'static str {
    match s {
        DeliveryStatus::Pending => "pending",
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Failed => "failed",
        DeliveryStatus::Unknown => "unknown",
        DeliveryStatus::NoTarget => "no_target",
        DeliveryStatus::NotRequired => "not_required",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Puck,
    MacMic,
    WinMic,
    #[serde(other)]
    Unknown,
}

impl SourceKind {
    pub fn wire(&self) -> &'static str {
        match self {
            SourceKind::Puck => "puck",
            SourceKind::MacMic => "mac_mic",
            SourceKind::WinMic => "win_mic",
            SourceKind::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetReason {
    ManualSelf,
    ManualExplicit,
    ManualPuckReceiver,
    ManualPuckZone,
    AutoActivity,
    FallbackDefault,
    TargetOffline,
    #[serde(other)]
    Unknown,
}

// ---------- common payload types ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Preferences {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_commands: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl Preferences {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(lang) = &self.language
            && !client_language_allowed(lang)
        {
            return Err(ProtocolError::bad_message(
                "preferences.language",
                format!("unsupported client language: {lang}"),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ClientCapabilities {
    #[serde(default)]
    pub audio_capture: bool,
    #[serde(default)]
    pub archive_upload: bool,
    #[serde(default)]
    pub injection: bool,
    #[serde(default)]
    pub hotkey_ptt: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ServerCaps {
    #[serde(default)]
    pub stereo_mics: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_flac: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fts_search: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_select: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biometric: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PuckCapabilities {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stereo: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_channels: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touch: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imu_wake: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ble: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_slot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biometric: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct TargetRef {
    pub mode: Option<TargetMode>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub zone: Option<String>,
    #[serde(default)]
    pub source_kind: Option<SourceKind>,
    #[serde(default)]
    pub source_id: Option<String>,
    pub reason: Option<TargetReason>,
}

impl Validate for TargetRef {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.mode.is_none() {
            return Err(ProtocolError::bad_message(
                "mode",
                "target mode is required",
            ));
        }
        if let Some(id) = &self.client_id {
            validate_uuid(id)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceInfo {
    pub kind: SourceKind,
    pub id: String,
    pub online: bool,
    pub zone: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BatteryState {
    pub percent: u8,
    #[serde(default)]
    pub charging: Option<bool>,
    #[serde(default)]
    pub voltage_mv: Option<u32>,
    /// Current power source; may accompany periodic `battery` updates (HUB-22).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_source: Option<PowerSource>,
}

impl Validate for BatteryState {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.percent > 100 {
            return Err(ProtocolError::bad_message(
                "battery.percent",
                "percent must be 0..100",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorDetail {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub details: Value,
}

impl ErrorDetail {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            details: Value::Object(Default::default()),
        }
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = details;
        self
    }

    pub fn from_error(err: &ProtocolError) -> Self {
        Self {
            code: err.code.as_str().to_string(),
            message: err.message.clone(),
            details: if err.details.is_null() {
                match &err.field {
                    Some(f) => json!({ "field": f }),
                    None => Value::Object(Default::default()),
                }
            } else {
                err.details.clone()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivationConfig {
    pub commands_enabled: bool,
    pub button_enabled: bool,
    pub screen_timeout_s: u32,
    pub voice_listen_requires_usb: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub recording_ms: u64,
    pub asr_audio_ms: u64,
}

// ---------- client -> server ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClientHello {
    pub client_id: String,
    pub name: String,
    pub os: OsKind,
    pub zone: String,
    #[serde(default)]
    pub app_version: Option<String>,
    pub boot_id: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub preferences: Option<Preferences>,
    #[serde(default)]
    pub capabilities: Option<ClientCapabilities>,
}

impl Validate for ClientHello {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.client_id)
            .map_err(|e| ProtocolError::bad_message("client_id", e.message))?;
        if self.name.trim().is_empty() {
            return Err(ProtocolError::bad_message("name", "name must not be empty"));
        }
        if !matches!(self.zone.as_str(), "mac" | "win") {
            return Err(ProtocolError::bad_message(
                "zone",
                "zone must be mac or win in v1",
            ));
        }
        if !is_valid_uuid(&self.boot_id) {
            return Err(ProtocolError::bad_message(
                "boot_id",
                "boot_id must be a UUID",
            ));
        }
        if let Some(lang) = &self.language
            && !client_language_allowed(lang)
        {
            return Err(ProtocolError::bad_message(
                "language",
                format!("unsupported language {lang}"),
            ));
        }
        if let Some(prefs) = &self.preferences {
            prefs.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PreferencesSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_commands: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl Validate for PreferencesSet {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.voice_commands.is_none() && self.language.is_none() {
            return Err(ProtocolError::bad_message(
                "payload",
                "preferences.set requires voice_commands or language",
            ));
        }
        if let Some(lang) = &self.language
            && !client_language_allowed(lang)
        {
            return Err(ProtocolError::bad_message(
                "language",
                format!("unsupported language {lang}"),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ActivityPayload {
    pub idle_ms: u32,
    #[serde(default)]
    pub last_input: Option<String>,
    #[serde(default)]
    pub screen_locked: Option<bool>,
    #[serde(default)]
    pub on_ac_power: Option<bool>,
}

impl Validate for ActivityPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(kind) = &self.last_input
            && !matches!(
                kind.as_str(),
                "keyboard" | "mouse" | "trackpad" | "touch" | "other" | "none"
            )
        {
            return Err(ProtocolError::bad_message(
                "last_input",
                "invalid last_input",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectTargetPayload {
    #[serde(with = "select_mode_wire")]
    pub mode: SelectMode,
    #[serde(default)]
    pub target_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl Validate for SelectTargetPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if matches!(self.mode, SelectMode::Explicit) {
            let id = self.target_client_id.as_deref().ok_or_else(|| {
                ProtocolError::bad_message("target_client_id", "required for explicit mode")
            })?;
            validate_uuid(id)
                .map_err(|e| ProtocolError::bad_message("target_client_id", e.message))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetLanguagePayload {
    pub language: String,
}

impl Validate for SetLanguagePayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if !client_language_allowed(&self.language) {
            return Err(ProtocolError::new(
                crate::ErrorCode::LanguageUnsupported,
                format!("unsupported language {}", self.language),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CancelPayload {
    #[serde(default)]
    pub prompt_id: Option<String>,
}

impl Validate for CancelPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(id) = &self.prompt_id {
            validate_uuid(id).map_err(|e| ProtocolError::bad_message("prompt_id", e.message))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioBeginPayload {
    pub stream_id: String,
    pub activation: Activation,
    #[serde(default)]
    pub started_reason: Option<StartedReason>,
    pub channels: u8,
    pub sample_rate: u32,
    pub frame_ms: u16,
    #[serde(default)]
    pub pre_roll_ms: Option<u32>,
    #[serde(default)]
    pub resume_of_stream_id: Option<String>,
    #[serde(default)]
    pub language_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_device: Option<InputDevice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

impl Validate for AudioBeginPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.stream_id)
            .map_err(|e| ProtocolError::bad_message("stream_id", e.message))?;
        if !matches!(self.channels, 1 | 2) {
            return Err(ProtocolError::bad_message(
                "channels",
                "channels must be 1 or 2",
            ));
        }
        crate::audio::validate_stream_params(self.sample_rate, self.frame_ms)?;
        if let Some(ms) = self.pre_roll_ms
            && ms > 2000
        {
            return Err(ProtocolError::bad_message(
                "pre_roll_ms",
                "pre_roll_ms must be <= 2000",
            ));
        }
        if let Some(resume) = &self.resume_of_stream_id {
            validate_uuid(resume)
                .map_err(|e| ProtocolError::bad_message("resume_of_stream_id", e.message))?;
        }
        if let Some(dev) = &self.input_device
            && dev.id.trim().is_empty()
        {
            return Err(ProtocolError::bad_message(
                "input_device.id",
                "id must not be empty",
            ));
        }
        if let Some(sid) = &self.session_id
            && !is_valid_uuid(sid)
        {
            return Err(ProtocolError::bad_message(
                "session_id",
                "session_id must be a UUID",
            ));
        }
        if let Some(hint) = &self.language_hint
            && !client_language_allowed(hint)
        {
            return Err(ProtocolError::bad_message(
                "language_hint",
                "unsupported language hint",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioEndPayload {
    pub stream_id: String,
    pub reason: AudioEndReason,
}

impl Validate for AudioEndPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.stream_id)
            .map_err(|e| ProtocolError::bad_message("stream_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ButtonPayload {
    pub action: ButtonAction,
    #[serde(default)]
    pub press_id: Option<u32>,
    #[serde(default)]
    pub hold_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gesture: Option<ButtonGesture>,
}

impl Validate for ButtonPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if matches!(self.action, ButtonAction::Up) {
            if self.press_id.is_none() {
                return Err(ProtocolError::bad_message(
                    "press_id",
                    "press_id required for up",
                ));
            }
            if self.hold_ms.is_none() {
                return Err(ProtocolError::bad_message(
                    "hold_ms",
                    "hold_ms required for up",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextAckPayload {
    pub prompt_id: String,
    pub ok: bool,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub duplicate: Option<bool>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Validate for TextAckPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.prompt_id)
            .map_err(|e| ProtocolError::bad_message("prompt_id", e.message))?;
        if let Some(m) = &self.method
            && !matches!(
                m.as_str(),
                "clipboard_paste" | "unicode_typing" | "clipboard_fallback" | "preview_submitted"
            )
        {
            return Err(ProtocolError::bad_message(
                "method",
                "invalid insertion method",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PingPayload {
    #[serde(default)]
    pub nonce: i64,
}

impl Validate for PingPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }
}

// ---------- puck -> server ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PuckHello {
    pub device_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub hardware: Option<HardwareKind>,
    pub fw_version: String,
    pub boot_id: String,
    #[serde(default)]
    pub awake_reason: Option<AwakeReason>,
    pub zone: String,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub power_state: Option<String>,
    pub power_source: PowerSource,
    #[serde(default)]
    pub preferences: Option<Preferences>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<BatteryState>,
    #[serde(default)]
    pub capabilities: Option<PuckCapabilities>,
    #[serde(default)]
    pub activation_caps: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_changed_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_storage: Option<ArchiveStorageInfo>,
}

impl Validate for PuckHello {
    fn validate(&self) -> Result<(), ProtocolError> {
        if !is_valid_device_id(&self.device_id) {
            return Err(ProtocolError::bad_message("device_id", "invalid device_id"));
        }
        if self.fw_version.trim().is_empty() {
            return Err(ProtocolError::bad_message(
                "fw_version",
                "fw_version must not be empty",
            ));
        }
        if !is_valid_uuid(&self.boot_id) {
            return Err(ProtocolError::bad_message(
                "boot_id",
                "boot_id must be a UUID",
            ));
        }
        if !matches!(self.zone.as_str(), "mac" | "win") {
            return Err(ProtocolError::bad_message(
                "zone",
                "zone must be mac or win in v1",
            ));
        }
        if let Some(lang) = &self.language
            && !client_language_allowed(lang)
        {
            return Err(ProtocolError::bad_message(
                "language",
                format!("unsupported language {lang}"),
            ));
        }
        if let Some(battery) = &self.battery {
            battery.validate()?;
        }
        if let Some(prefs) = &self.preferences {
            prefs.validate()?;
        }
        if let Some(id) = &self.selected_client_id {
            validate_uuid(id)
                .map_err(|e| ProtocolError::bad_message("selected_client_id", e.message))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneSetPayload {
    pub zone: String,
    #[serde(default)]
    pub source: Option<String>,
}

impl Validate for ZoneSetPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if !matches!(self.zone.as_str(), "mac" | "win") {
            return Err(ProtocolError::bad_message(
                "zone",
                "zone must be mac or win in v1",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MuteSetPayload {
    pub muted: bool,
}

impl Validate for MuteSetPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        Ok(())
    }
}

// ---------- receiver list / selection (HUB-13/14) ----------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceEntry {
    pub client_id: String,
    pub name: String,
    pub os: OsKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    pub online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct DevicesListPayload {
    #[serde(default)]
    pub devices: Vec<DeviceEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_client_id: Option<String>,
    #[serde(default)]
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

impl Validate for DevicesListPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if let Some(id) = &self.selected_client_id {
            validate_uuid(id)
                .map_err(|e| ProtocolError::bad_message("selected_client_id", e.message))?;
        }
        Ok(())
    }
}

impl Validate for DeviceEntry {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.client_id)
            .map_err(|e| ProtocolError::bad_message("client_id", e.message))?;
        if self.name.trim().is_empty() {
            return Err(ProtocolError::bad_message("name", "name must not be empty"));
        }
        Ok(())
    }
}

// ---------- input device / prompt segment ----------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDevice {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptSegmentPayload {
    pub prompt_id: String,
    #[serde(default)]
    pub revision: Option<u64>,
}

impl Validate for PromptSegmentPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.prompt_id)
            .map_err(|e| ProtocolError::bad_message("prompt_id", e.message))?;
        Ok(())
    }
}

// ---------- archive storage / push-back (B4, VL-73..75) ----------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ArchiveStorageInfo {
    #[serde(default)]
    pub supported: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_slot: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveStorageStatusPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    pub archive_storage: ArchiveStorageInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveStorageSetPayload {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveStorageChangedPayload {
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_storage: Option<ArchiveStorageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchivePendingPayload {
    pub delivery_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Validate for ArchivePendingPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.delivery_id.trim().is_empty() {
            return Err(ProtocolError::bad_message(
                "delivery_id",
                "delivery_id must not be empty",
            ));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ProtocolError::bad_message(
                "sha256",
                "sha256 must be 64 hex chars",
            ));
        }
        if let Some(id) = &self.prompt_id {
            validate_uuid(id).map_err(|e| ProtocolError::bad_message("prompt_id", e.message))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveAckPayload {
    pub delivery_id: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
}

impl Validate for ArchiveAckPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.delivery_id.trim().is_empty() {
            return Err(ProtocolError::bad_message(
                "delivery_id",
                "delivery_id must not be empty",
            ));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ProtocolError::bad_message(
                "sha256",
                "sha256 must be 64 hex chars",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveClearedPayload {
    pub epoch: u64,
    pub cleared_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

// ---------- Voice Lock / enrollment (B1, VL-21..40) ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoiceprintEnvelope {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub payload: String,
    pub checksum_sha256: String,
}

impl Validate for VoiceprintEnvelope {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.schema.trim().is_empty() {
            return Err(ProtocolError::bad_message(
                "schema",
                "schema must not be empty",
            ));
        }
        if self.payload.trim().is_empty() {
            return Err(ProtocolError::bad_message(
                "payload",
                "payload must not be empty",
            ));
        }
        if self.checksum_sha256.len() != 64
            || !self.checksum_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(ProtocolError::bad_message(
                "checksum_sha256",
                "checksum must be 64 hex chars",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricKeyPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint: Option<VoiceprintEnvelope>,
    #[serde(default)]
    pub present: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

impl Validate for BiometricKeyPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        if self.present && self.voiceprint.is_none() {
            return Err(ProtocolError::bad_message(
                "voiceprint",
                "voiceprint required when present",
            ));
        }
        if let Some(v) = &self.voiceprint {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct BiometricReadPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricKeyDeletePayload {
    pub voiceprint_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricKeyDeletedPayload {
    pub voiceprint_id: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricDisabledPayload {
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricDisabledSetPayload {
    pub disabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricLockPayload {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricStatePayload {
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricResultPayload {
    pub prompt_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreign_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_score: Option<f64>,
}

impl Validate for BiometricResultPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.prompt_id)
            .map_err(|e| ProtocolError::bad_message("prompt_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollBeginPayload {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

impl Validate for EnrollBeginPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        if let Some(sid) = &self.stream_id {
            validate_uuid(sid).map_err(|e| ProtocolError::bad_message("stream_id", e.message))?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollTextPayload {
    pub session_id: String,
    pub text: String,
    #[serde(default)]
    pub words: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

impl Validate for EnrollTextPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollProgressPayload {
    pub session_id: String,
    #[serde(default)]
    pub read_words: u32,
    #[serde(default)]
    pub current_word: u32,
    #[serde(default)]
    pub speech_ms: u64,
    #[serde(default)]
    pub marked_words: Vec<u32>,
    #[serde(default)]
    pub can_finish: bool,
}

impl Validate for EnrollProgressPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollFinishPayload {
    pub session_id: String,
}

impl Validate for EnrollFinishPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollCancelPayload {
    pub session_id: String,
}

impl Validate for EnrollCancelPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollDonePayload {
    pub session_id: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint: Option<VoiceprintEnvelope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorDetail>,
}

impl Validate for EnrollDonePayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        if let Some(v) = &self.voiceprint {
            v.validate()?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollApproveRequiredPayload {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_ms: Option<u64>,
}

impl Validate for EnrollApproveRequiredPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollApprovePayload {
    pub session_id: String,
    pub approved: bool,
}

impl Validate for EnrollApprovePayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnrollApprovedPayload {
    pub session_id: String,
    pub approved: bool,
}

impl Validate for EnrollApprovedPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricTestBeginPayload {
    pub session_id: String,
    pub purpose: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
}

impl Validate for BiometricTestBeginPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricTestReadyPayload {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_speech_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_finish: Option<bool>,
}

impl Validate for BiometricTestReadyPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BiometricTestResultPayload {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase_match: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voiceprint_id: Option<String>,
}

impl Validate for BiometricTestResultPayload {
    fn validate(&self) -> Result<(), ProtocolError> {
        validate_uuid(&self.session_id)
            .map_err(|e| ProtocolError::bad_message("session_id", e.message))?;
        Ok(())
    }
}

macro_rules! impl_validate_ok {
    ($($t:ty),+ $(,)?) => {
        $( impl Validate for $t { fn validate(&self) -> Result<(), ProtocolError> { Ok(()) } } )+
    };
}

impl_validate_ok!(
    SourceInfo,
    ClientCapabilities,
    ServerCaps,
    PuckCapabilities,
    ActivationConfig,
    Usage,
    ErrorDetail,
    HelloOkPayload,
    TargetPayload,
    StatePayload,
    RecordingStartedPayload,
    RecordingFinalizedPayload,
    TextPayload,
    PreviewPayload,
    CaptureStartPayload,
    CaptureStopPayload,
    LanguagePayload,
    ZoneUpdatedPayload,
    ConfigPayload,
    PongPayload,
    ErrorPayload,
    ArchiveStorageInfo,
    ArchiveStorageStatusPayload,
    ArchiveStorageSetPayload,
    ArchiveStorageChangedPayload,
    ArchiveClearedPayload,
    BiometricReadPayload,
    BiometricKeyDeletePayload,
    BiometricKeyDeletedPayload,
    BiometricDisabledPayload,
    BiometricDisabledSetPayload,
    BiometricLockPayload,
    BiometricStatePayload,
    InputDevice,
);

// ---------- client -> server ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloOkPayload {
    pub session_id: String,
    pub server_time_ms: u64,
    pub heartbeat_interval_ms: u32,
    pub idle_timeout_ms: u32,
    pub max_frame_bytes: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<u16>,
    pub state: HubState,
    pub language: String,
    pub allowed_languages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default)]
    pub target: Option<TargetRef>,
    #[serde(default)]
    pub source: Option<SourceInfo>,
    #[serde(default)]
    pub active_prompt_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation_config: Option<ActivationConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_caps: Option<ServerCaps>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<DeviceEntry>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_storage: Option<ArchiveStorageInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetPayload {
    pub target: TargetRef,
    pub changed_reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatePayload {
    pub state: HubState,
    #[serde(default)]
    pub prompt_id: Option<String>,
    #[serde(default)]
    pub target_client_id: Option<String>,
    #[serde(default)]
    pub source_kind: Option<SourceKind>,
    #[serde(default)]
    pub source_id: Option<String>,
    #[serde(default)]
    pub zone: Option<String>,
    pub language: String,
    #[serde(default)]
    pub activation: Option<Activation>,
    #[serde(default)]
    pub source_lost: Option<bool>,
    #[serde(default)]
    pub finalizing: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingStartedPayload {
    pub prompt_id: String,
    pub stream_id: String,
    #[serde(default)]
    pub target_client_id: Option<String>,
    #[serde(default)]
    pub target_zone: Option<String>,
    pub source_kind: SourceKind,
    pub source_id: String,
    pub language: String,
    pub activation: Activation,
    pub target_reason: String,
    pub started_at_ms: u64,
    pub max_duration_ms: u64,
    pub archive_upload_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingFinalizedPayload {
    pub prompt_id: String,
    pub status: PromptStatus,
    #[serde(default)]
    pub truncated: bool,
    pub delivery_status: DeliveryStatus,
    #[serde(default)]
    pub transcript_id: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    pub language: String,
    pub duration_ms: u64,
    pub stream_id: String,
    #[serde(default)]
    pub record_start_sample: Option<u64>,
    #[serde(default)]
    pub record_end_sample: Option<u64>,
    #[serde(default)]
    pub usage: Option<Usage>,
    pub archived: bool,
    pub archive_upload_expected: bool,
    #[serde(default)]
    pub error: Option<ErrorDetail>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextPayload {
    pub prompt_id: String,
    #[serde(default)]
    pub transcript_id: Option<String>,
    pub text: String,
    pub language: String,
    #[serde(rename = "final")]
    pub final_: bool,
    pub inject: bool,
    pub mode: String,
    pub created_at_ms: u64,
    /// Голосовая команда «конец промпта и ввод»: после вставки текста нажать Enter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub auto_enter: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewPayload {
    pub prompt_id: String,
    pub text: String,
    pub language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_chars: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stable_words: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureStartPayload {
    pub stream_id: String,
    pub activation: Activation,
    pub channels: u8,
    pub sample_rate: u32,
    pub frame_ms: u16,
    pub language: String,
    pub pre_roll_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureStopPayload {
    pub stream_id: String,
    pub reason: StopReason,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LanguagePayload {
    pub language: String,
    pub allowed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZoneUpdatedPayload {
    pub zone: String,
    #[serde(default)]
    pub target_client_id: Option<String>,
    pub target_online: bool,
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_timeout_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PongPayload {
    pub nonce: i64,
    pub server_time_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub details: Value,
}

impl ErrorPayload {
    pub fn from_error(err: &ProtocolError) -> Self {
        let d = ErrorDetail::from_error(err);
        Self {
            code: d.code,
            message: d.message,
            details: d.details,
        }
    }
}

// ---------- message enums ----------

macro_rules! impl_msg_enum {
    ($name:ident { $( $variant:ident($typ:literal, $payload:ty) ),+ $(,)? }) => {
        #[derive(Debug, Clone, PartialEq)]
        pub enum $name {
            $( $variant($payload), )+
        }

        impl $name {
            pub const ALL_TYPES: &[&'static str] = &[$( $typ ),+];

            pub fn type_name(&self) -> &'static str {
                match self {
                    $( Self::$variant(_) => $typ, )+
                }
            }

            pub fn decode(env: &WsEnvelope) -> Result<Self, ProtocolError> {
                env.validate()?;
                match env.typ.as_str() {
                    $( $typ => Ok(Self::$variant(decode_payload::<$payload>(env, $typ)?)), )+
                    other => Err(ProtocolError::new(
                        crate::ErrorCode::UnknownType,
                        format!("unknown message type: {other}"),
                    )),
                }
            }

            pub fn encode(&self, request_id: Option<String>, ts_ms: Option<u64>) -> Result<WsEnvelope, ProtocolError> {
                match self {
                    $( Self::$variant(p) => make_envelope($typ, request_id, ts_ms, p), )+
                }
            }
        }
    };
}

// Note: serde wire variant for select_target "self" is handled by wire payload conversion helpers below.
impl_msg_enum!(ClientToServer {
    Hello("hello", ClientHello),
    PreferencesSet("preferences.set", PreferencesSet),
    Activity("activity", ActivityPayload),
    SelectTarget("select_target", SelectTargetPayload),
    SetLanguage("set_language", SetLanguagePayload),
    Cancel("cancel", CancelPayload),
    AudioBegin("audio.begin", AudioBeginPayload),
    AudioEnd("audio.end", AudioEndPayload),
    Button("button", ButtonPayload),
    TextAck("text.ack", TextAckPayload),
    Error("error", ErrorPayload),
    Ping("ping", PingPayload),
    EnrollBegin("enroll.begin", EnrollBeginPayload),
    EnrollFinish("enroll.finish", EnrollFinishPayload),
    EnrollCancel("enroll.cancel", EnrollCancelPayload),
    EnrollApprove("enroll.approve", EnrollApprovePayload),
    BiometricTestBegin("biometric.test.begin", BiometricTestBeginPayload),
});

impl_msg_enum!(ServerToClient {
    HelloOk("hello_ok", HelloOkPayload),
    Target("target", TargetPayload),
    State("state", StatePayload),
    RecordingStarted("recording.started", RecordingStartedPayload),
    RecordingFinalized("recording.finalized", RecordingFinalizedPayload),
    Text("text", TextPayload),
    Preview("preview", PreviewPayload),
    CaptureStart("capture.start", CaptureStartPayload),
    CaptureStop("capture.stop", CaptureStopPayload),
    Language("language", LanguagePayload),
    Error("error", ErrorPayload),
    Pong("pong", PongPayload),
    DevicesList("devices.list", DevicesListPayload),
    PromptSegment("prompt.segment", PromptSegmentPayload),
    EnrollText("enroll.text", EnrollTextPayload),
    EnrollProgress("enroll.progress", EnrollProgressPayload),
    EnrollDone("enroll.done", EnrollDonePayload),
    EnrollApproveRequired("enroll.approve_required", EnrollApproveRequiredPayload),
    EnrollApproved("enroll.approved", EnrollApprovedPayload),
    BiometricLock("biometric.lock", BiometricLockPayload),
    BiometricState("biometric.state", BiometricStatePayload),
    BiometricResult("biometric.result", BiometricResultPayload),
    BiometricDisabledSet("biometric.disabled.set", BiometricDisabledSetPayload),
    BiometricTestReady("biometric.test.ready", BiometricTestReadyPayload),
    BiometricTestResult("biometric.test.result", BiometricTestResultPayload),
    ArchiveStorageSet("archive.storage.set", ArchiveStorageSetPayload),
    ArchiveStorageChanged("archive.storage.changed", ArchiveStorageChangedPayload),
    ArchivePending("archive.pending", ArchivePendingPayload),
    ArchiveCleared("archive.cleared", ArchiveClearedPayload),
});

impl_msg_enum!(PuckToServer {
    Hello("hello", PuckHello),
    PreferencesSet("preferences.set", PreferencesSet),
    ZoneSet("zone.set", ZoneSetPayload),
    Button("button", ButtonPayload),
    MuteSet("mute.set", MuteSetPayload),
    Battery("battery", BatteryState),
    AudioBegin("audio.begin", AudioBeginPayload),
    AudioEnd("audio.end", AudioEndPayload),
    SetLanguage("set_language", SetLanguagePayload),
    Cancel("cancel", CancelPayload),
    Error("error", ErrorPayload),
    Ping("ping", PingPayload),
    SelectTarget("select_target", SelectTargetPayload),
    EnrollBegin("enroll.begin", EnrollBeginPayload),
    EnrollFinish("enroll.finish", EnrollFinishPayload),
    EnrollCancel("enroll.cancel", EnrollCancelPayload),
    BiometricKey("biometric.key", BiometricKeyPayload),
    BiometricRead("biometric.read", BiometricReadPayload),
    BiometricKeyDeleted("biometric.key.deleted", BiometricKeyDeletedPayload),
    BiometricDisabled("biometric.disabled", BiometricDisabledPayload),
    ArchiveStorageStatus("archive.storage.status", ArchiveStorageStatusPayload),
    ArchiveAck("archive.ack", ArchiveAckPayload),
    BiometricTestBegin("biometric.test.begin", BiometricTestBeginPayload),
});

impl_msg_enum!(ServerToPuck {
    HelloOk("hello_ok", HelloOkPayload),
    Target("target", TargetPayload),
    State("state", StatePayload),
    RecordingStarted("recording.started", RecordingStartedPayload),
    RecordingFinalized("recording.finalized", RecordingFinalizedPayload),
    Text("text", TextPayload),
    Preview("preview", PreviewPayload),
    CaptureStart("capture.start", CaptureStartPayload),
    CaptureStop("capture.stop", CaptureStopPayload),
    ZoneUpdated("zone.updated", ZoneUpdatedPayload),
    Language("language", LanguagePayload),
    Config("config", ConfigPayload),
    Error("error", ErrorPayload),
    Pong("pong", PongPayload),
    DevicesList("devices.list", DevicesListPayload),
    PromptSegment("prompt.segment", PromptSegmentPayload),
    EnrollText("enroll.text", EnrollTextPayload),
    EnrollProgress("enroll.progress", EnrollProgressPayload),
    EnrollDone("enroll.done", EnrollDonePayload),
    EnrollApproveRequired("enroll.approve_required", EnrollApproveRequiredPayload),
    EnrollApproved("enroll.approved", EnrollApprovedPayload),
    BiometricLock("biometric.lock", BiometricLockPayload),
    BiometricState("biometric.state", BiometricStatePayload),
    BiometricResult("biometric.result", BiometricResultPayload),
    BiometricKeyDelete("biometric.key.delete", BiometricKeyDeletePayload),
    BiometricDisabledSet("biometric.disabled.set", BiometricDisabledSetPayload),
    BiometricTestReady("biometric.test.ready", BiometricTestReadyPayload),
    BiometricTestResult("biometric.test.result", BiometricTestResultPayload),
    ArchiveStorageSet("archive.storage.set", ArchiveStorageSetPayload),
    ArchiveStorageChanged("archive.storage.changed", ArchiveStorageChangedPayload),
    ArchivePending("archive.pending", ArchivePendingPayload),
    ArchiveCleared("archive.cleared", ArchiveClearedPayload),
});

/// Manual serde helper: SelectMode wire uses `"self"`, not `"self_target"`.
pub fn select_mode_from_wire(s: &str) -> Result<SelectMode, ProtocolError> {
    match s {
        "self" => Ok(SelectMode::SelfTarget),
        "auto" => Ok(SelectMode::Auto),
        "explicit" => Ok(SelectMode::Explicit),
        _ => Err(ProtocolError::bad_message(
            "mode",
            format!("invalid select mode: {s}"),
        )),
    }
}

/// Wire-level `select_target` payload with `mode` serialized as self/auto/explicit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectTargetWire {
    #[serde(with = "select_mode_wire")]
    pub mode: SelectMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_client_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

mod select_mode_wire {
    use super::SelectMode;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(mode: &SelectMode, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match mode {
            SelectMode::SelfTarget => "self",
            SelectMode::Auto => "auto",
            SelectMode::Explicit => "explicit",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SelectMode, D::Error> {
        let s = String::deserialize(d)?;
        match s.as_str() {
            "self" => Ok(SelectMode::SelfTarget),
            "auto" => Ok(SelectMode::Auto),
            "explicit" => Ok(SelectMode::Explicit),
            _ => Err(serde::de::Error::custom(format!("invalid select mode {s}"))),
        }
    }
}

// Override serde representation of SelectTargetPayload mode by using wire module on the struct field:
// We redefine SelectTargetPayload serialization through a shim usage in server. To keep this crate simple,
// make SelectTargetPayload's field use the wire module directly.
impl Validate for SelectTargetWire {
    fn validate(&self) -> Result<(), ProtocolError> {
        SelectTargetPayload {
            mode: self.mode,
            target_client_id: self.target_client_id.clone(),
            source: None,
        }
        .validate()
    }
}

/// Decode `select_target` using wire mode spelling.
pub fn decode_select_target(env: &WsEnvelope) -> Result<SelectTargetPayload, ProtocolError> {
    env.validate()?;
    if env.typ != "select_target" {
        return Err(ProtocolError::bad_message("type", "expected select_target"));
    }
    let wire: SelectTargetWire = serde_json::from_value(env.payload.clone()).map_err(|e| {
        ProtocolError::bad_message("payload", format!("invalid select_target payload: {e}"))
    })?;
    wire.validate()?;
    Ok(SelectTargetPayload {
        mode: wire.mode,
        target_client_id: wire.target_client_id,
        source: wire.source.clone(),
    })
}

/// Decode a client->server envelope; handles wire spelling of select_target.
pub fn decode_client_to_server(env: &WsEnvelope) -> Result<ClientToServer, ProtocolError> {
    env.validate()?;
    if env.typ == "select_target" {
        return Ok(ClientToServer::SelectTarget(decode_select_target(env)?));
    }
    ClientToServer::decode(env)
}

/// Encode a client->server message with correct wire spelling for select_target.
pub fn encode_client_to_server(
    msg: &ClientToServer,
    request_id: Option<String>,
    ts_ms: Option<u64>,
) -> Result<WsEnvelope, ProtocolError> {
    if let ClientToServer::SelectTarget(p) = msg {
        let wire = SelectTargetWire {
            mode: p.mode,
            target_client_id: p.target_client_id.clone(),
            source: p.source.clone(),
        };
        return make_envelope("select_target", request_id, ts_ms, &wire);
    }
    msg.encode(request_id, ts_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_client_hello() -> Value {
        json!({
            "v":1,"type":"hello","ts_ms":1767225600000u64,
            "payload":{
                "client_id":"7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10",
                "name":"MacBook Pro Alex","os":"macos","zone":"mac","app_version":"0.1.0",
                "boot_id":"0b6f0c34-1111-4222-8333-444455556666",
                "language":"ru","preferences":{"voice_commands":false},
                "capabilities":{"audio_capture":true,"archive_upload":true,"injection":true,"hotkey_ptt":true}
            }
        })
    }

    #[test]
    fn envelope_hello_roundtrip() {
        let env = parse_envelope_str(&sample_client_hello().to_string()).unwrap();
        let msg = decode_client_to_server(&env).unwrap();
        match &msg {
            ClientToServer::Hello(h) => {
                assert_eq!(h.os, OsKind::Macos);
                assert_eq!(h.zone, "mac");
                assert_eq!(h.preferences.as_ref().unwrap().voice_commands, Some(false));
            }
            _ => panic!("wrong variant"),
        }
        let env2 = encode_client_to_server(&msg, Some("req-1".into()), Some(1)).unwrap();
        assert_eq!(env2.v, 1);
        assert!(env2.payload.is_object());
    }

    #[test]
    fn bad_version_and_unknown_type() {
        let mut v = sample_client_hello();
        v["v"] = json!(2);
        let env = parse_envelope_str(&v.to_string()).unwrap_err();
        assert_eq!(env.code, crate::ErrorCode::ProtocolVersionUnsupported);
        let mut v = sample_client_hello();
        v["type"] = json!("brand_new");
        let env = parse_envelope_str(&v.to_string()).unwrap();
        let err = decode_client_to_server(&env).unwrap_err();
        assert_eq!(err.code, crate::ErrorCode::UnknownType);
    }

    #[test]
    fn invalid_hello_fields() {
        let mut v = sample_client_hello();
        v["payload"]["client_id"] = json!("not-a-uuid");
        let env = parse_envelope_str(&v.to_string()).unwrap();
        let err = decode_client_to_server(&env).unwrap_err();
        assert_eq!(err.code, crate::ErrorCode::BadMessage);
        let mut v = sample_client_hello();
        v["payload"]["zone"] = json!("room");
        let env = parse_envelope_str(&v.to_string()).unwrap();
        assert!(decode_client_to_server(&env).is_err());
        // unknown fields ignored (forward compatibility)
        let mut v = sample_client_hello();
        v["payload"]["future_field"] = json!({"x":1});
        let env = parse_envelope_str(&v.to_string()).unwrap();
        assert!(decode_client_to_server(&env).is_ok());
    }

    #[test]
    fn select_target_wire_spelling() {
        let raw = json!({"v":1,"type":"select_target","request_id":"r","payload":{"mode":"self"}});
        let env = parse_envelope_str(&raw.to_string()).unwrap();
        let msg = decode_client_to_server(&env).unwrap();
        assert!(
            matches!(&msg, ClientToServer::SelectTarget(p) if p.mode == SelectMode::SelfTarget)
        );
        let enc = encode_client_to_server(&msg, None, None).unwrap();
        assert_eq!(enc.payload["mode"], json!("self"));
        let explicit = json!({"v":1,"type":"select_target","payload":{"mode":"explicit"}});
        let env = parse_envelope_str(&explicit.to_string()).unwrap();
        assert!(decode_client_to_server(&env).is_err());
    }

    #[test]
    fn audio_begin_audio_end_validation() {
        let raw = json!({"v":1,"type":"audio.begin","payload":{
            "stream_id":"a1b2c3d4-1111-4222-8333-444455556666","activation":"button",
            "started_reason":"button","channels":2,"sample_rate":16000,"frame_ms":20,"pre_roll_ms":1000}});
        let env = parse_envelope_str(&raw.to_string()).unwrap();
        let msg = ClientToServer::decode(&env).unwrap();
        assert!(matches!(msg, ClientToServer::AudioBegin(_)));
        let mut bad = raw.clone();
        bad["payload"]["sample_rate"] = json!(48000);
        let env = parse_envelope_str(&bad.to_string()).unwrap();
        assert!(ClientToServer::decode(&env).is_err());
        let mut bad = raw.clone();
        bad["payload"]["pre_roll_ms"] = json!(2001);
        let env = parse_envelope_str(&bad.to_string()).unwrap();
        assert!(ClientToServer::decode(&env).is_err());
        let mut end = json!({"v":1,"type":"audio.end","payload":{"stream_id":"a1b2c3d4-1111-4222-8333-444455556666","reason":"button_released"}});
        let env = parse_envelope_str(&end.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_ok());
        end["payload"]["reason"] = json!("bogus");
        let env = parse_envelope_str(&end.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_err());
    }

    #[test]
    fn button_validation() {
        let ok =
            json!({"v":1,"type":"button","payload":{"action":"up","press_id":4,"hold_ms":900}});
        let env = parse_envelope_str(&ok.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_ok());
        let bad = json!({"v":1,"type":"button","payload":{"action":"up","press_id":4}});
        let env = parse_envelope_str(&bad.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_err());
        let tap =
            json!({"v":1,"type":"button","payload":{"action":"tap","press_id":3,"hold_ms":120}});
        let env = parse_envelope_str(&tap.to_string()).unwrap();
        assert!(ClientToServer::decode(&env).is_ok());
    }

    #[test]
    fn puck_hello_validation() {
        let raw = json!({"v":1,"type":"hello","payload":{
            "device_id":"puck-01","name":"Puck Desk","fw_version":"0.1.0",
            "boot_id":"77aa1111-2222-4333-8444-555566667777","zone":"mac",
            "power_source":"usb","battery":{"percent":87,"charging":true,"voltage_mv":4020},
            "preferences":{"voice_commands":true}}});
        let env = parse_envelope_str(&raw.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_ok());
        let mut bad = raw.clone();
        bad["payload"]["device_id"] = json!("Bad_ID");
        let env = parse_envelope_str(&bad.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_err());
        let mut bad = raw.clone();
        bad["payload"]["battery"]["percent"] = json!(150);
        let env = parse_envelope_str(&bad.to_string()).unwrap();
        assert!(PuckToServer::decode(&env).is_err());
    }

    #[test]
    fn server_messages_encode() {
        let msg = ServerToClient::State(StatePayload {
            state: HubState::Recording,
            prompt_id: Some(crate::NewId::generate().to_string()),
            target_client_id: None,
            source_kind: Some(SourceKind::Puck),
            source_id: Some("puck-01".into()),
            zone: Some("mac".into()),
            language: "ru".into(),
            activation: Some(Activation::Button),
            source_lost: Some(false),
            finalizing: Some(0),
        });
        let env = msg.encode(None, Some(123)).unwrap();
        let parsed = ServerToClient::decode(&env).unwrap();
        assert_eq!(parsed, msg);
        let text = ServerToClient::Text(TextPayload {
            prompt_id: "0195c1a0-1111-7222-8333-444455556666".into(),
            transcript_id: None,
            text: "привет".into(),
            language: "ru".into(),
            final_: true,
            inject: true,
            mode: "paste".into(),
            created_at_ms: 1,
            auto_enter: false,
        });
        let env = text.encode(None, None).unwrap();
        assert!(env.payload.get("final").is_some());
        assert!(env.payload.get("auto_enter").is_none());
        let auto = ServerToClient::Text(TextPayload {
            prompt_id: "0195c1a0-1111-7222-8333-444455556666".into(),
            transcript_id: None,
            text: "привет".into(),
            language: "ru".into(),
            final_: true,
            inject: true,
            mode: "paste".into(),
            created_at_ms: 1,
            auto_enter: true,
        });
        let auto_env = auto.encode(None, None).unwrap();
        assert_eq!(auto_env.payload["auto_enter"], json!(true));
        assert_eq!(ServerToClient::decode(&auto_env).unwrap(), auto);
    }
    #[test]
    fn client_error_message_roundtrip() {
        let raw = json!({"v":1,"type":"error","payload":{
            "code":"mic_unavailable","message":"microphone permission denied",
            "details":{"stream_id":"a1b2c3d4-1111-4222-8333-444455556666"}}});
        let env = parse_envelope_str(&raw.to_string()).unwrap();
        let msg = ClientToServer::decode(&env).unwrap();
        assert!(matches!(&msg, ClientToServer::Error(p) if p.code == "mic_unavailable"));
        let enc = encode_client_to_server(&msg, None, Some(1)).unwrap();
        assert_eq!(enc.typ, "error");
        assert_eq!(enc.payload["code"], json!("mic_unavailable"));
    }

    #[test]
    fn puck_error_message_roundtrip() {
        let raw = json!({"v":1,"type":"error","payload":{
            "code":"audio_unavailable","message":"voice listen disabled on battery",
            "details":{"reason":"battery_policy"}}});
        let env = parse_envelope_str(&raw.to_string()).unwrap();
        let msg = PuckToServer::decode(&env).unwrap();
        assert!(
            matches!(&msg, PuckToServer::Error(p) if p.code == "audio_unavailable"
                && p.details["reason"] == json!("battery_policy"))
        );
        let enc = msg.encode(None, Some(1)).unwrap();
        assert_eq!(enc.typ, "error");
        assert_eq!(enc.payload["code"], json!("audio_unavailable"));
    }

    #[test]
    fn recording_messages_decode_for_puck() {
        let started = ServerToPuck::RecordingStarted(RecordingStartedPayload {
            prompt_id: "0195c1a0-1111-7222-8333-444455556666".into(),
            stream_id: "a1b2c3d4-1111-4222-8333-444455556666".into(),
            target_client_id: Some("7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10".into()),
            target_zone: Some("mac".into()),
            source_kind: SourceKind::Puck,
            source_id: "puck-01".into(),
            language: "ru".into(),
            activation: Activation::Button,
            target_reason: "trigger".into(),
            started_at_ms: 1_767_225_601_098,
            max_duration_ms: 300_000,
            archive_upload_requested: false,
        });
        let env = started.encode(None, Some(1_767_225_601_100)).unwrap();
        let parsed = ServerToPuck::decode(&env).unwrap();
        assert_eq!(parsed, started);

        let finalized = ServerToPuck::RecordingFinalized(RecordingFinalizedPayload {
            prompt_id: "0195c1a0-1111-7222-8333-444455556666".into(),
            status: PromptStatus::Ready,
            truncated: false,
            delivery_status: DeliveryStatus::Pending,
            transcript_id: Some("0195c1b1-1111-7222-8333-444455556666".into()),
            text: Some("Открой файл".into()),
            language: "ru".into(),
            duration_ms: 4120,
            stream_id: "a1b2c3d4-1111-4222-8333-444455556666".into(),
            record_start_sample: Some(800),
            record_end_sample: Some(66_720),
            usage: Some(Usage {
                recording_ms: 4120,
                asr_audio_ms: 4120,
            }),
            archived: true,
            archive_upload_expected: false,
            error: None,
        });
        let env = finalized.encode(None, Some(1_767_225_605_200)).unwrap();
        let parsed = ServerToPuck::decode(&env).unwrap();
        assert!(matches!(&parsed, ServerToPuck::RecordingFinalized(p)
            if p.status == PromptStatus::Ready && p.text.as_deref() == Some("Открой файл")));
        assert_eq!(parsed, finalized);
    }
}
