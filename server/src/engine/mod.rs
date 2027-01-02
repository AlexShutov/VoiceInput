pub mod feed;
pub mod finalize;

use crate::archive::ArchiveManager;
use crate::asr::{AsrEvent, AsrService, BiasContext, StreamOptions};
use crate::audio::beamform::Beamformer;
use crate::audio::command_fsm::{CommandEffect, CommandEvent, CommandFsm};
use crate::audio::commands::{
    CommandsMatcher, PhraseKind, PhraseMatch, TimedWord, auto_enter_suffixes,
    detect_auto_enter_suffix,
};
use crate::audio::recording::{BufferSlice, RecordingBuffer};
use crate::audio::ring::PcmRing;
use crate::audio::timeline::Timeline;
use crate::config::{Config, ResolvedPaths};
use crate::db::{ClientRow, Db, NewPrompt, PuckRow};
use crate::routing::{
    RecTrigger, RecordingRoute, RouteClient, RouteOutcome, RoutePuck, RoutingManager,
    client_commands_enabled, puck_commands_enabled, reason_to_wire,
};
use crate::util::now_ms;
use feed::{AsrFeed, spawn_asr_worker};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{mpsc, oneshot};
use voiceinput_protocol::audio::AudioFrameHeader;
use voiceinput_protocol::http::{ActiveSourceDto, ClientStatus, PuckStatus};
use voiceinput_protocol::msg::{
    DeviceEntry, DevicesListPayload, Activation, ActivationConfig, ActivityPayload, AudioBeginPayload, AudioEndPayload,
    AudioEndReason, BatteryState, ButtonAction, ButtonPayload, CancelPayload, CaptureStartPayload,
    CaptureStopPayload, ClientHello, DeliveryStatus, ErrorDetail, ErrorPayload, HelloOkPayload,
    HubState, LanguagePayload, MuteSetPayload, OsKind, PowerSource, PreferencesSet, PreviewPayload,
    PromptStatus, ProtocolError, PuckHello, RecordingFinalizedPayload, RecordingStartedPayload,
    SelectTargetPayload, ServerCaps, SetLanguagePayload, SourceInfo, SourceKind, StatePayload,
    StopReason, TargetPayload, TargetRef, TextAckPayload, TextPayload, Usage, ZoneSetPayload,
    make_envelope,
};
use voiceinput_protocol::{NewId, PROTOCOL_VERSION};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceKey {
    pub kind: SourceKind,
    pub id: String,
}

#[derive(Debug, Clone)]
pub enum ConnOut {
    Json(voiceinput_protocol::msg::WsEnvelope),
    Close { code: u16, reason: String },
    Pong(Vec<u8>),
}

/// Extended message commands (Voice Lock, receiver selection, archive).
pub enum ExtCmd {
    SelectTargetPuck { source: SourceKey, payload: SelectTargetPayload },
    EnrollBegin { source: SourceKey, payload: voiceinput_protocol::msg::EnrollBeginPayload },
    EnrollFinish { source: SourceKey, payload: voiceinput_protocol::msg::EnrollFinishPayload },
    EnrollCancel { source: SourceKey, payload: voiceinput_protocol::msg::EnrollCancelPayload },
    EnrollApprove { source: SourceKey, payload: voiceinput_protocol::msg::EnrollApprovePayload },
    BiometricTestBegin { source: SourceKey, payload: voiceinput_protocol::msg::BiometricTestBeginPayload },
    BiometricKey { source: SourceKey, payload: voiceinput_protocol::msg::BiometricKeyPayload },
    BiometricRead { source: SourceKey, payload: voiceinput_protocol::msg::BiometricReadPayload },
    BiometricKeyDeleted { source: SourceKey, payload: voiceinput_protocol::msg::BiometricKeyDeletedPayload },
    BiometricDisabled { source: SourceKey, payload: voiceinput_protocol::msg::BiometricDisabledPayload },
    ArchiveStorageStatus { source: SourceKey, payload: voiceinput_protocol::msg::ArchiveStorageStatusPayload },
    ArchiveAck { source: SourceKey, payload: voiceinput_protocol::msg::ArchiveAckPayload },
}

/// Commands processed by the single hub engine actor.
pub enum EngineCmd {
    RegisterClient {
        conn_id: u64,
        hello: ClientHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
        reply: oneshot::Sender<Result<HelloOkPayload, ProtocolError>>,
    },
    RegisterPuck {
        conn_id: u64,
        hello: PuckHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
        reply: oneshot::Sender<Result<HelloOkPayload, ProtocolError>>,
    },
    ClientActivity {
        client_id: String,
        payload: ActivityPayload,
    },
    ClientPreferences {
        client_id: String,
        payload: PreferencesSet,
    },
    ClientError {
        source: SourceKey,
        payload: ErrorPayload,
    },
    SelectTarget {
        client_id: String,
        payload: SelectTargetPayload,
        reply: Option<oneshot::Sender<Result<TargetRef, ProtocolError>>>,
    },
    SetLanguage {
        source: Option<SourceKey>,
        payload: SetLanguagePayload,
        reply: Option<oneshot::Sender<Result<(), ProtocolError>>>,
    },
    Cancel {
        source: SourceKey,
        payload: CancelPayload,
    },
    AudioBegin {
        source: SourceKey,
        payload: AudioBeginPayload,
    },
    FrameRaw {
        source: SourceKey,
        stream_id: String,
        header: AudioFrameHeader,
        pcm: Vec<i16>,
    },
    AudioEnd {
        source: SourceKey,
        payload: AudioEndPayload,
    },
    Button {
        source: SourceKey,
        payload: ButtonPayload,
    },
    TextAck {
        client_id: String,
        payload: TextAckPayload,
    },
    ZoneSet {
        device_id: String,
        payload: ZoneSetPayload,
    },
    MuteSet {
        device_id: String,
        payload: MuteSetPayload,
    },
    Battery {
        device_id: String,
        battery: BatteryState,
    },
    BadFrameLimit {
        source: SourceKey,
        stream_id: String,
    },
    ClientDisconnected {
        client_id: String,
        conn_id: u64,
    },
    PuckDisconnected {
        device_id: String,
        conn_id: u64,
    },
    AsrEvents {
        canonical_stream_id: String,
        generation: u64,
        session_base: u64,
        events: Vec<AsrEvent>,
    },
    FinalizeDone(Box<FinalizeDone>),
    DeliveryTimeout {
        prompt_id: String,
    },
    Ext(ExtCmd),
    DeleteClient { client_id: String, reply: tokio::sync::oneshot::Sender<bool> },
    Tick,
    Query {
        reply: oneshot::Sender<EngineSnapshot>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

#[derive(Debug, Clone)]
pub struct FinalizingMeta {
    pub prompt_id: String,
    pub stream_canonical: String,
    pub stream_id_display: String,
    pub target_client_id: Option<String>,
    pub target_zone: Option<String>,
    pub target_reason: String,
    pub source_kind: SourceKind,
    pub source_id: String,
    pub activation: Activation,
    pub language: String,
    pub record_start_sample: u64,
    pub record_end_sample: u64,
    pub started_at_ms: u64,
    pub duration_ms: u64,
    pub truncated: bool,
    pub pre_error: Option<(String, String)>,
    pub warnings: Vec<String>,
    pub trim_warnings: Vec<String>,
    pub live_fallback: Option<(String, Vec<crate::db::WordRecord>)>,
    pub archive_upload_expected: bool,
    pub started_by_name: String,
    pub start_phrase_span: Option<(u64, u64)>,
    pub stop_phrase_span: Option<(u64, u64)>,
    pub auto_enter: bool,
}

#[derive(Debug, Clone)]
pub struct FinalizeOutcome {
    pub status: PromptStatus,
    pub transcript_id: Option<String>,
    pub text: Option<String>,
    pub language: String,
    pub duration_ms: u64,
    pub archived: bool,
    pub archive_upload_expected: bool,
    pub error: Option<ErrorDetail>,
    pub warnings: Vec<String>,
    pub delivery_provisional: DeliveryStatus,
    pub ended_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct FinalizeDone {
    pub meta: FinalizingMeta,
    pub outcome: FinalizeOutcome,
}

#[derive(Debug, Clone, Default)]
pub struct EngineSnapshot {
    pub state: HubState,
    pub language: String,
    pub allowed_languages: Vec<String>,
    pub target: TargetRef,
    pub pinned: bool,
    pub clients: Vec<ClientStatus>,
    pub pucks: Vec<PuckStatus>,
    pub active_source: Option<ActiveSourceDto>,
    pub active_prompt_id: Option<String>,
    pub finalizing: u32,
    pub warnings: Vec<String>,
    pub state_payload: Option<StatePayload>,
    pub target_payload_reason: Option<String>,
    pub asr_info: Option<crate::asr::ModelInfo>,
    pub asr_ready: bool,
    pub active_sessions: u32,
    pub jobs_queued: u32,
    pub supervisor: Option<crate::asr::supervisor::SupervisorSnapshot>,
    pub devices: Vec<DeviceEntry>,
}

#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<EngineCmd>,
    clock_start: Instant,
}

impl EngineHandle {
    pub fn clock_ms(&self) -> u64 {
        self.clock_start.elapsed().as_millis() as u64
    }

    pub async fn register_client(
        &self,
        conn_id: u64,
        hello: ClientHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
    ) -> Result<HelloOkPayload, ProtocolError> {
        let (rtx, rrx) = oneshot::channel();
        self.tx
            .send(EngineCmd::RegisterClient {
                conn_id,
                hello,
                session_id,
                request_id,
                peer_ip,
                tx,
                reply: rtx,
            })
            .await
            .map_err(|_| ProtocolError::internal("engine stopped"))?;
        rrx.await
            .map_err(|_| ProtocolError::internal("engine dropped reply"))?
    }

    pub async fn register_puck(
        &self,
        conn_id: u64,
        hello: PuckHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
    ) -> Result<HelloOkPayload, ProtocolError> {
        let (rtx, rrx) = oneshot::channel();
        self.tx
            .send(EngineCmd::RegisterPuck {
                conn_id,
                hello,
                session_id,
                request_id,
                peer_ip,
                tx,
                reply: rtx,
            })
            .await
            .map_err(|_| ProtocolError::internal("engine stopped"))?;
        rrx.await
            .map_err(|_| ProtocolError::internal("engine dropped reply"))?
    }

    pub async fn send(&self, cmd: EngineCmd) {
        let _ = self.tx.send(cmd).await;
    }

    pub async fn activity(&self, client_id: String, payload: ActivityPayload) {
        self.send(EngineCmd::ClientActivity { client_id, payload })
            .await;
    }

    pub async fn preferences(&self, source: SourceKey, payload: PreferencesSet) {
        // channel field used by caller wrappers
        if source.kind == SourceKind::Puck {
            self.send(EngineCmd::ClientPreferences {
                client_id: format!("puck:{}", source.id),
                payload,
            })
            .await;
        } else {
            self.send(EngineCmd::ClientPreferences {
                client_id: source.id,
                payload,
            })
            .await;
        }
    }

    pub async fn select_target_http(
        &self,
        client_id: String,
        payload: SelectTargetPayload,
    ) -> Result<TargetRef, ProtocolError> {
        let (rtx, rrx) = oneshot::channel();
        self.send(EngineCmd::SelectTarget {
            client_id,
            payload,
            reply: Some(rtx),
        })
        .await;
        rrx.await
            .map_err(|_| ProtocolError::internal("engine dropped reply"))?
    }

    pub async fn select_target_ws(&self, client_id: String, payload: SelectTargetPayload) {
        self.send(EngineCmd::SelectTarget {
            client_id,
            payload,
            reply: None,
        })
        .await;
    }

    pub async fn set_language_http(
        &self,
        payload: SetLanguagePayload,
    ) -> Result<(), ProtocolError> {
        let (rtx, rrx) = oneshot::channel();
        self.send(EngineCmd::SetLanguage {
            source: None,
            payload,
            reply: Some(rtx),
        })
        .await;
        rrx.await
            .map_err(|_| ProtocolError::internal("engine dropped reply"))?
    }

    pub async fn set_language_ws(&self, source: SourceKey, payload: SetLanguagePayload) {
        self.send(EngineCmd::SetLanguage {
            source: Some(source),
            payload,
            reply: None,
        })
        .await;
    }

    pub async fn cancel(&self, source: SourceKey, payload: CancelPayload) {
        self.send(EngineCmd::Cancel { source, payload }).await;
    }
    pub async fn client_error(&self, source: SourceKey, payload: ErrorPayload) {
        self.send(EngineCmd::ClientError { source, payload }).await;
    }

    pub async fn audio_begin(&self, source: SourceKey, payload: AudioBeginPayload) {
        self.send(EngineCmd::AudioBegin { source, payload }).await;
    }

    pub async fn frame(
        &self,
        source: SourceKey,
        stream_id: String,
        header: AudioFrameHeader,
        pcm: Vec<i16>,
    ) {
        self.send(EngineCmd::FrameRaw {
            source,
            stream_id,
            header,
            pcm,
        })
        .await;
    }

    pub async fn audio_end(&self, source: SourceKey, payload: AudioEndPayload) {
        self.send(EngineCmd::AudioEnd { source, payload }).await;
    }

    pub async fn button(&self, source: SourceKey, payload: ButtonPayload) {
        self.send(EngineCmd::Button { source, payload }).await;
    }

    pub async fn text_ack(&self, client_id: String, payload: TextAckPayload) {
        self.send(EngineCmd::TextAck { client_id, payload }).await;
    }

    pub async fn zone_set(&self, device_id: String, payload: ZoneSetPayload) {
        self.send(EngineCmd::ZoneSet { device_id, payload }).await;
    }

    pub async fn mute_set(&self, device_id: String, payload: MuteSetPayload) {
        self.send(EngineCmd::MuteSet { device_id, payload }).await;
    }

    pub async fn battery(&self, device_id: String, battery: BatteryState) {
        self.send(EngineCmd::Battery { device_id, battery }).await;
    }

    pub async fn ext(&self, cmd: ExtCmd) {
        self.send(EngineCmd::Ext(cmd)).await;
    }

    pub async fn select_target_puck(&self, source: SourceKey, payload: SelectTargetPayload) {
        self.ext(ExtCmd::SelectTargetPuck { source, payload }).await;
    }
    pub async fn enroll_begin(&self, source: SourceKey, payload: voiceinput_protocol::msg::EnrollBeginPayload) {
        self.ext(ExtCmd::EnrollBegin { source, payload }).await;
    }
    pub async fn enroll_finish(&self, source: SourceKey, payload: voiceinput_protocol::msg::EnrollFinishPayload) {
        self.ext(ExtCmd::EnrollFinish { source, payload }).await;
    }
    pub async fn enroll_cancel(&self, source: SourceKey, payload: voiceinput_protocol::msg::EnrollCancelPayload) {
        self.ext(ExtCmd::EnrollCancel { source, payload }).await;
    }
    pub async fn enroll_approve(&self, source: SourceKey, payload: voiceinput_protocol::msg::EnrollApprovePayload) {
        self.ext(ExtCmd::EnrollApprove { source, payload }).await;
    }
    pub async fn biometric_test_begin(&self, source: SourceKey, payload: voiceinput_protocol::msg::BiometricTestBeginPayload) {
        self.ext(ExtCmd::BiometricTestBegin { source, payload }).await;
    }
    pub async fn biometric_key(&self, source: SourceKey, payload: voiceinput_protocol::msg::BiometricKeyPayload) {
        self.ext(ExtCmd::BiometricKey { source, payload }).await;
    }
    pub async fn biometric_read(&self, source: SourceKey, payload: voiceinput_protocol::msg::BiometricReadPayload) {
        self.ext(ExtCmd::BiometricRead { source, payload }).await;
    }
    pub async fn biometric_key_deleted(&self, source: SourceKey, payload: voiceinput_protocol::msg::BiometricKeyDeletedPayload) {
        self.ext(ExtCmd::BiometricKeyDeleted { source, payload }).await;
    }
    pub async fn biometric_disabled(&self, source: SourceKey, payload: voiceinput_protocol::msg::BiometricDisabledPayload) {
        self.ext(ExtCmd::BiometricDisabled { source, payload }).await;
    }
    pub async fn archive_storage_status(&self, source: SourceKey, payload: voiceinput_protocol::msg::ArchiveStorageStatusPayload) {
        self.ext(ExtCmd::ArchiveStorageStatus { source, payload }).await;
    }
    pub async fn archive_ack(&self, source: SourceKey, payload: voiceinput_protocol::msg::ArchiveAckPayload) {
        self.ext(ExtCmd::ArchiveAck { source, payload }).await;
    }

    pub async fn delete_client(&self, client_id: String) -> bool {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.send(EngineCmd::DeleteClient { client_id, reply: tx }).await;
        rx.await.unwrap_or(false)
    }

    pub async fn bad_frame_limit(&self, source: SourceKey, stream_id: String) {
        self.send(EngineCmd::BadFrameLimit { source, stream_id })
            .await;
    }

    pub async fn client_disconnected(&self, client_id: String, conn_id: u64) {
        self.send(EngineCmd::ClientDisconnected { client_id, conn_id })
            .await;
    }

    pub async fn puck_disconnected(&self, device_id: String, conn_id: u64) {
        self.send(EngineCmd::PuckDisconnected { device_id, conn_id })
            .await;
    }

    pub async fn query(&self) -> EngineSnapshot {
        let (rtx, rrx) = oneshot::channel();
        let _ = self.tx.send(EngineCmd::Query { reply: rtx }).await;
        rrx.await.unwrap_or_default()
    }

    pub async fn shutdown(&self) {
        let (rtx, rrx) = oneshot::channel();
        if self
            .tx
            .send(EngineCmd::Shutdown { reply: rtx })
            .await
            .is_err()
        {
            return;
        }
        let _ = rrx.await;
    }
}

// ---------- internal state ----------

struct ClientEntry {
    client_id: String,
    name: String,
    os: String,
    zone: String,
    app_version: Option<String>,
    boot_id: Option<String>,
    language_pref: Option<String>,
    voice_commands_pref: Option<bool>,
    audio_capture: bool,
    archive_upload: bool,
    injection: bool,
    hotkey_ptt: bool,
    online: bool,
    conn_id: Option<u64>,
    tx: Option<mpsc::Sender<ConnOut>>,
    session_id: Option<String>,
    last_seen_ms: u64,
    activity_received_ms: Option<u64>,
    last_active_ms: Option<u64>,
    idle_ms: Option<u32>,
    last_ip: Option<String>,
    capturing: bool,
}

impl ClientEntry {
    fn source_kind(&self) -> SourceKind {
        if self.os == "windows" {
            SourceKind::WinMic
        } else {
            SourceKind::MacMic
        }
    }
    fn source_key(&self) -> SourceKey {
        SourceKey {
            kind: self.source_kind(),
            id: self.client_id.clone(),
        }
    }
    fn route_client(&self) -> RouteClient {
        RouteClient {
            id: self.client_id.clone(),
            name: self.name.clone(),
            os: self.os.clone(),
            zone: self.zone.clone(),
            online: self.online,
            last_active_ms: self.last_active_ms,
            activity_received_ms: self.activity_received_ms,
            voice_commands_pref: self.voice_commands_pref,
            audio_capture: self.audio_capture,
            last_seen_ms: self.last_seen_ms,
        }
    }
}

struct PuckEntry {
    device_id: String,
    name: String,
    hardware: Option<String>,
    fw_version: Option<String>,
    boot_id: Option<String>,
    zone: String,
    power_source: PowerSource,
    power_state: Option<String>,
    battery_percent: Option<u8>,
    charging: Option<bool>,
    voltage_mv: Option<u32>,
    voice_commands_pref: Option<bool>,
    muted: bool,
    online: bool,
    conn_id: Option<u64>,
    tx: Option<mpsc::Sender<ConnOut>>,
    session_id: Option<String>,
    last_seen_ms: u64,
    last_ip: Option<String>,
    capturing: bool,
    selected_client_id: Option<String>,
}

impl PuckEntry {
    fn route_puck(&self) -> RoutePuck {
        RoutePuck {
            id: self.device_id.clone(),
            zone: self.zone.clone(),
            online: self.online,
            muted: self.muted,
            power_source: self.power_source,
            voice_commands_pref: self.voice_commands_pref,
        }
    }
}

struct LiveState {
    generation: u64,
    feed: Arc<AsrFeed>,
    matcher: CommandsMatcher,
    live_words: Vec<TimedWord>,
    partial_words: Vec<TimedWord>,
    start_floor_idx: usize,
    cmd_cursor_sample: u64,
    last_preview_clock_ms: u64,
    last_session_base: Option<u64>,
    session_started_clock_ms: u64,
}

struct StreamState {
    canonical_id: String,
    current_id: String,
    source: SourceKey,
    activation: Activation,
    channels: u8,
    connected: bool,
    suspended: bool,
    passive_button: bool,
    timeline: Timeline,
    ring: PcmRing,
    beamformer: Beamformer,
    stereo_channels: u8,
    live: Option<LiveState>,
    deferred_stop_reason: Option<StopReason>,
    close_deadline_clock: Option<u64>,
    pre_roll_ms: u32,
    created_clock_ms: u64,
    last_frame_clock_ms: u64,
    last_speech_clock_ms: u64,
}

#[derive(Debug, Clone)]
struct CaptureRequest {
    stream_id: String,
    issued_clock_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartedBy {
    Commands,
    ButtonOverride,
    Fresh,
}

impl StartedBy {
    fn name(&self) -> &'static str {
        match self {
            StartedBy::Commands => "commands",
            StartedBy::ButtonOverride => "button_override",
            StartedBy::Fresh => "fresh",
        }
    }
}

struct ActiveRecording {
    prompt_id: String,
    stream_canonical: String,
    stream_id_display: String,
    target_client_id: Option<String>,
    target_zone: Option<String>,
    target_reason: String,
    source_kind: SourceKind,
    source_id: String,
    activation: Activation,
    language: String,
    started_by: StartedBy,
    record_start_sample: u64,
    buffer: RecordingBuffer,
    started_at_ms: u64,
    last_speech_clock_ms: u64,
    last_speech_sample: Option<u64>,
    pending_end_sample: Option<u64>,
    pending_finalize_at_clock: Option<u64>,
    press_id: Option<u32>,
    start_phrase_span: Option<(u64, u64)>,
    stop_phrase_span: Option<(u64, u64)>,
    auto_enter: bool,
    stop_search_from_idx: usize,
    source_lost: bool,
    source_lost_deadline_clock: Option<u64>,
    truncated: bool,
    warnings: Vec<String>,
    trim_warnings: Vec<String>,
}

struct PendingDelivery;

struct Engine {
    cfg: Arc<Config>,
    paths: Arc<ResolvedPaths>,
    db: Arc<Db>,
    archive: Arc<ArchiveManager>,
    asr: Arc<AsrService>,
    cmd_tx: mpsc::Sender<EngineCmd>,
    clock_start: Instant,
    language: String,
    clients: HashMap<String, ClientEntry>,
    pucks: HashMap<String, PuckEntry>,
    routing: RoutingManager,
    current_target: TargetRef,
    current_source: Option<(SourceKind, String)>,
    last_target_broadcast: Option<TargetRef>,
    last_state_broadcast: Option<StatePayload>,
    devices_revision: u64,
    streams: HashMap<String, StreamState>,
    stream_aliases: HashMap<String, String>,
    capture_requests: HashMap<SourceKey, CaptureRequest>,
    cancelled_captures: HashMap<String, u64>,
    source_unavailable_until: HashMap<SourceKey, u64>,
    capture_cooldown_until: HashMap<SourceKey, u64>,
    active_recording: Option<ActiveRecording>,
    finalizing: HashMap<String, FinalizingMeta>,
    live_generation: u64,
    pending_deliveries: HashMap<String, PendingDelivery>,
    last_retention_clock: u64,
    command_fsm: CommandFsm,
    command_stop_deadline_clock: Option<u64>,
    command_stop_deadline_prompt: Option<String>,
    auto_enter_suffixes: Vec<Vec<String>>,
}

fn env<T: Serialize>(typ: &str, payload: &T) -> voiceinput_protocol::msg::WsEnvelope {
    make_envelope(typ, None, Some(now_ms()), payload).unwrap_or_else(|e| {
        voiceinput_protocol::msg::WsEnvelope::new(
            typ,
            None,
            Some(now_ms()),
            serde_json::json!({"error": e.message}),
        )
    })
}

pub fn start_engine(
    cfg: Arc<Config>,
    paths: Arc<ResolvedPaths>,
    db: Arc<Db>,
    archive: Arc<ArchiveManager>,
    asr: Arc<AsrService>,
) -> (EngineHandle, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel::<EngineCmd>(20_000);
    let handle = EngineHandle {
        tx: tx.clone(),
        clock_start: Instant::now(),
    };
    let handle_for_task = handle.clone();
    let join = tokio::spawn(async move {
        let engine = Engine::new(
            cfg,
            paths,
            db,
            archive,
            asr,
            tx,
            handle_for_task.clock_start,
        );
        engine.run(rx).await;
    });
    (handle, join)
}

impl Engine {
    fn new(
        cfg: Arc<Config>,
        paths: Arc<ResolvedPaths>,
        db: Arc<Db>,
        archive: Arc<ArchiveManager>,
        asr: Arc<AsrService>,
        cmd_tx: mpsc::Sender<EngineCmd>,
        clock_start: Instant,
    ) -> Self {
        let mut clients = HashMap::new();
        if let Ok(rows) = db.list_known_clients() {
            for r in rows {
                clients.insert(
                    r.client_id.clone(),
                    ClientEntry {
                        client_id: r.client_id,
                        name: r.name,
                        os: r.os,
                        zone: r.zone,
                        app_version: r.app_version,
                        boot_id: None,
                        language_pref: None,
                        voice_commands_pref: None,
                        audio_capture: true,
                        archive_upload: false,
                        injection: false,
                        hotkey_ptt: false,
                        online: false,
                        conn_id: None,
                        tx: None,
                        session_id: None,
                        last_seen_ms: r.last_seen_ms,
                        activity_received_ms: None,
                        last_active_ms: None,
                        idle_ms: None,
                        last_ip: r.last_ip,
                        capturing: false,
                    },
                );
            }
        }
        let mut pucks = HashMap::new();
        if let Ok(rows) = db.list_known_pucks() {
            for r in rows {
                pucks.insert(
                    r.device_id.clone(),
                    PuckEntry {
                        device_id: r.device_id,
                        name: r.name,
                        hardware: r.hardware,
                        fw_version: r.fw_version,
                        boot_id: None,
                        zone: r.zone,
                        power_source: PowerSource::Battery,
                        power_state: None,
                        battery_percent: r.last_battery_percent,
                        charging: r.last_battery_charging,
                        voltage_mv: None,
                        voice_commands_pref: None,
                        muted: r.muted,
                        online: false,
                        conn_id: None,
                        tx: None,
                        session_id: None,
                        last_seen_ms: r.last_seen_ms,
                        last_ip: r.last_ip,
                        capturing: false,
                        selected_client_id: None,
                    },
                );
            }
        }
        for (id, p) in pucks.iter_mut() {
            if let Ok(Some(sel)) = db.puck_selected_client(id) {
                p.selected_client_id = Some(sel);
            }
        }
        let routing = RoutingManager::new(&cfg.routing);
        let language = cfg.asr.default_language.clone();
        let auto_enter_suffixes = auto_enter_suffixes(
            &cfg.dictation.stop_commands,
            &cfg.dictation.auto_enter_commands,
        );
        let mut engine = Self {
            cfg,
            paths,
            db,
            archive,
            asr,
            cmd_tx,
            clock_start,
            language,
            clients,
            pucks,
            routing,
            current_target: TargetRef::default(),
            current_source: None,
            last_target_broadcast: None,
            last_state_broadcast: None,
            devices_revision: 1,
            streams: HashMap::new(),
            stream_aliases: HashMap::new(),
            capture_requests: HashMap::new(),
            cancelled_captures: HashMap::new(),
            source_unavailable_until: HashMap::new(),
            capture_cooldown_until: HashMap::new(),
            active_recording: None,
            finalizing: HashMap::new(),
            live_generation: 0,
            pending_deliveries: HashMap::new(),
            last_retention_clock: 0,
            command_fsm: CommandFsm::new(),
            command_stop_deadline_clock: None,
            command_stop_deadline_prompt: None,
            auto_enter_suffixes,
        };
        engine.last_retention_clock = engine.clock_ms();
        let now_c = engine.clock_ms();
        let clients_v: Vec<RouteClient> =
            engine.clients.values().map(|c| c.route_client()).collect();
        let pucks_v: Vec<RoutePuck> = engine.pucks.values().map(|p| p.route_puck()).collect();
        let outcome = engine.routing.recompute(
            &engine.cfg.routing,
            &engine.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        engine.current_target = outcome.target;
        engine.current_source = outcome.source;
        engine
    }

    fn clock_ms(&self) -> u64 {
        self.clock_start.elapsed().as_millis() as u64
    }

    fn route_clients(&self) -> Vec<RouteClient> {
        self.clients.values().map(|c| c.route_client()).collect()
    }

    fn route_pucks(&self) -> Vec<RoutePuck> {
        self.pucks.values().map(|p| p.route_puck()).collect()
    }

    fn try_send_tx(tx: &mpsc::Sender<ConnOut>, env: voiceinput_protocol::msg::WsEnvelope) -> bool {
        tx.try_send(ConnOut::Json(env)).is_ok()
    }

    fn send_env_to_source(
        &self,
        key: &SourceKey,
        env: &voiceinput_protocol::msg::WsEnvelope,
    ) -> bool {
        let tx = match key.kind {
            SourceKind::Puck => self
                .pucks
                .get(&key.id)
                .filter(|p| p.online)
                .and_then(|p| p.tx.as_ref()),
            _ => self
                .clients
                .get(&key.id)
                .filter(|c| c.online)
                .and_then(|c| c.tx.as_ref()),
        };
        match tx {
            Some(tx) => Self::try_send_tx(tx, env.clone()),
            None => false,
        }
    }

    fn send_env_to_client(
        &self,
        client_id: &str,
        env: &voiceinput_protocol::msg::WsEnvelope,
    ) -> bool {
        match self
            .clients
            .get(client_id)
            .filter(|c| c.online)
            .and_then(|c| c.tx.as_ref())
        {
            Some(tx) => Self::try_send_tx(tx, env.clone()),
            None => false,
        }
    }

    fn client_tx_open(&self, client_id: &str) -> bool {
        self.clients
            .get(client_id)
            .filter(|c| c.online)
            .and_then(|c| c.tx.as_ref())
            .map(|tx| !tx.is_closed())
            .unwrap_or(false)
    }

    fn broadcast_clients(&self, env: &voiceinput_protocol::msg::WsEnvelope) -> usize {
        let mut n = 0;
        for c in self.clients.values() {
            if c.online
                && let Some(tx) = &c.tx
                && Self::try_send_tx(tx, env.clone())
            {
                n += 1;
            }
        }
        n
    }

    fn broadcast_pucks(&self, env: &voiceinput_protocol::msg::WsEnvelope) -> usize {
        let mut n = 0;
        for p in self.pucks.values() {
            if p.online
                && let Some(tx) = &p.tx
                && Self::try_send_tx(tx, env.clone())
            {
                n += 1;
            }
        }
        n
    }

    fn broadcast_both(&self, env: &voiceinput_protocol::msg::WsEnvelope) {
        let _ = self.broadcast_clients(env);
        let _ = self.broadcast_pucks(env);
    }

    fn send_error_to_source(&self, source: &SourceKey, err: &ProtocolError) {
        let payload = ErrorPayload::from_error(err);
        let e = env("error", &payload);
        let _ = self.send_env_to_source(source, &e);
    }

    fn source_online(&self, key: &SourceKey) -> bool {
        match key.kind {
            SourceKind::Puck => self.pucks.get(&key.id).map(|p| p.online).unwrap_or(false),
            _ => self.clients.get(&key.id).map(|c| c.online).unwrap_or(false),
        }
    }

    fn resolve_stream_id(&self, stream_id: &str) -> Option<String> {
        if self.streams.contains_key(stream_id) {
            return Some(stream_id.to_string());
        }
        self.stream_aliases.get(stream_id).cloned()
    }

    async fn run(mut self, mut rx: mpsc::Receiver<EngineCmd>) {
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(50));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = tick.tick() => {
                    self.handle_tick().await;
                }
                cmd = rx.recv() => {
                    match cmd {
                        Some(EngineCmd::Shutdown { reply }) => {
                            self.handle_shutdown(&mut rx).await;
                            let _ = reply.send(());
                            break;
                        }
                        Some(cmd) => self.dispatch(cmd).await,
                        None => break,
                    }
                }
            }
        }
    }

    async fn dispatch(&mut self, cmd: EngineCmd) {
        match cmd {
            EngineCmd::RegisterClient {
                conn_id,
                hello,
                session_id,
                request_id,
                peer_ip,
                tx,
                reply,
            } => {
                let res = self
                    .handle_register_client(conn_id, hello, session_id, request_id, peer_ip, tx)
                    .await;
                let _ = reply.send(res);
            }
            EngineCmd::RegisterPuck {
                conn_id,
                hello,
                session_id,
                request_id,
                peer_ip,
                tx,
                reply,
            } => {
                let res = self
                    .handle_register_puck(conn_id, hello, session_id, request_id, peer_ip, tx)
                    .await;
                let _ = reply.send(res);
            }
            EngineCmd::ClientActivity { client_id, payload } => {
                self.handle_activity(&client_id, payload).await
            }
            EngineCmd::ClientPreferences { client_id, payload } => {
                self.handle_preferences(&client_id, payload).await
            }
            EngineCmd::ClientError { source, payload } => self.handle_client_error(source, payload),
            EngineCmd::SelectTarget {
                client_id,
                payload,
                reply,
            } => {
                let res = self.handle_select_target(&client_id, payload).await;
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
            EngineCmd::SetLanguage {
                source,
                payload,
                reply,
            } => {
                let res = self.handle_set_language(source, payload).await;
                if let Some(r) = reply {
                    let _ = r.send(res);
                }
            }
            EngineCmd::Cancel { source, payload } => self.handle_cancel(source, payload).await,
            EngineCmd::AudioBegin { source, payload } => {
                self.handle_audio_begin(source, payload).await
            }
            EngineCmd::FrameRaw {
                source,
                stream_id,
                header,
                pcm,
            } => self.handle_frame(source, stream_id, header, pcm),
            EngineCmd::AudioEnd { source, payload } => self.handle_audio_end(source, payload).await,
            EngineCmd::Button { source, payload } => self.handle_button(source, payload).await,
            EngineCmd::DeleteClient { client_id, reply } => {
                let removed = self.delete_client_cmd(&client_id).await;
                let _ = reply.send(removed);
            }
            EngineCmd::Ext(cmd) => match cmd {
                ExtCmd::SelectTargetPuck { source, payload } => self.select_target_puck(source, payload).await,
                ExtCmd::EnrollBegin { source, payload } => self.enroll_begin(source, payload).await,
                ExtCmd::EnrollFinish { source, payload } => self.enroll_finish(source, payload).await,
                ExtCmd::EnrollCancel { source, payload } => self.enroll_cancel(source, payload).await,
                ExtCmd::EnrollApprove { source, payload } => self.enroll_approve(source, payload).await,
                ExtCmd::BiometricTestBegin { source, payload } => self.biometric_test_begin(source, payload).await,
                ExtCmd::BiometricKey { source, payload } => self.biometric_key(source, payload).await,
                ExtCmd::BiometricRead { source, payload } => self.biometric_read(source, payload).await,
                ExtCmd::BiometricKeyDeleted { source, payload } => self.biometric_key_deleted(source, payload).await,
                ExtCmd::BiometricDisabled { source, payload } => self.biometric_disabled(source, payload).await,
                ExtCmd::ArchiveStorageStatus { source, payload } => self.archive_storage_status(source, payload).await,
                ExtCmd::ArchiveAck { source, payload } => self.archive_ack(source, payload).await,
            },
            EngineCmd::TextAck { client_id, payload } => {
                self.handle_text_ack(client_id, payload).await
            }
            EngineCmd::ZoneSet { device_id, payload } => {
                self.handle_zone_set(device_id, payload).await
            }
            EngineCmd::MuteSet { device_id, payload } => {
                self.handle_mute_set(device_id, payload).await
            }
            EngineCmd::Battery { device_id, battery } => {
                self.handle_battery(device_id, battery).await
            }
            EngineCmd::BadFrameLimit { source, stream_id } => {
                self.handle_bad_frame_limit(source, stream_id).await
            }
            EngineCmd::ClientDisconnected { client_id, conn_id } => {
                self.handle_client_disconnected(client_id, conn_id).await
            }
            EngineCmd::PuckDisconnected { device_id, conn_id } => {
                self.handle_puck_disconnected(device_id, conn_id).await
            }
            EngineCmd::AsrEvents {
                canonical_stream_id,
                generation,
                session_base,
                events,
            } => {
                self.handle_asr_events(&canonical_stream_id, generation, session_base, events)
                    .await
            }
            EngineCmd::FinalizeDone(done) => self.handle_finalize_done(*done).await,
            EngineCmd::DeliveryTimeout { prompt_id } => {
                self.handle_delivery_timeout(&prompt_id).await
            }
            EngineCmd::Query { reply } => {
                let snap = self.build_snapshot();
                let _ = reply.send(snap);
            }
            EngineCmd::Tick => self.handle_tick().await,
            EngineCmd::Shutdown { .. } => {}
        }
    }

    fn send_hello_ok(
        &self,
        id: &str,
        is_client: bool,
        hello_ok: &HelloOkPayload,
        request_id: Option<String>,
    ) {
        let tx = if is_client {
            self.clients.get(id).and_then(|c| c.tx.as_ref())
        } else {
            self.pucks.get(id).and_then(|p| p.tx.as_ref())
        };
        if let Some(tx) = tx
            && let Ok(env) = make_envelope("hello_ok", request_id, Some(now_ms()), hello_ok)
        {
            let _ = tx.try_send(ConnOut::Json(env));
        }
    }

    fn build_hello_ok_client(&self, entry: &ClientEntry, session_id: String) -> HelloOkPayload {
        let source_info = self.source_info_for_target(&self.current_target);
        HelloOkPayload {
            session_id,
            server_time_ms: now_ms(),
            heartbeat_interval_ms: self.cfg.protocol.ping_interval_ms as u32,
            idle_timeout_ms: self.cfg.protocol.client_idle_timeout_ms as u32,
            max_frame_bytes: self.cfg.audio.max_frame_bytes as u32,
            client_id: Some(entry.client_id.clone()),
            device_id: None,
            protocol_version: Some(PROTOCOL_VERSION),
            state: self.current_state_payload().state,
            language: self.language.clone(),
            allowed_languages: self.cfg.asr.allowed_languages.clone(),
            zone: Some(entry.zone.clone()),
            target: Some(self.current_target.clone()),
            source: source_info,
            active_prompt_id: self.active_recording.as_ref().map(|r| r.prompt_id.clone()),
            muted: None,
            activation_config: None,
            server_caps: Some(ServerCaps {
                stereo_mics: true,
                archive_flac: Some(true),
                fts_search: Some(true),
                receiver_select: Some(true),
                biometric: Some(true),
            }),
            devices: Some(self.device_entries()),
            selected_client_id: None,
            revision: Some(self.devices_revision),
            archive_storage: None,
        }
    }

    fn build_hello_ok_puck(&self, entry: &PuckEntry, session_id: String) -> HelloOkPayload {
        let source_info = self.source_info_for_target(&self.current_target);
        let rc = RoutePuck {
            id: entry.device_id.clone(),
            zone: entry.zone.clone(),
            online: true,
            muted: entry.muted,
            power_source: entry.power_source,
            voice_commands_pref: entry.voice_commands_pref,
        };
        let commands_enabled = puck_commands_enabled(&rc, &self.cfg.dictation);
        HelloOkPayload {
            session_id,
            server_time_ms: now_ms(),
            heartbeat_interval_ms: self.cfg.protocol.ping_interval_ms as u32,
            idle_timeout_ms: self.cfg.protocol.puck_idle_timeout_ms as u32,
            max_frame_bytes: self.cfg.audio.max_frame_bytes as u32,
            client_id: None,
            device_id: Some(entry.device_id.clone()),
            protocol_version: Some(PROTOCOL_VERSION),
            state: self.current_state_payload().state,
            language: self.language.clone(),
            allowed_languages: self.cfg.asr.allowed_languages.clone(),
            zone: Some(entry.zone.clone()),
            target: Some(self.current_target.clone()),
            source: source_info,
            active_prompt_id: self.active_recording.as_ref().map(|r| r.prompt_id.clone()),
            muted: Some(entry.muted),
            activation_config: Some(ActivationConfig {
                commands_enabled,
                button_enabled: true,
                screen_timeout_s: 15,
                voice_listen_requires_usb: false,
            }),
            server_caps: Some(ServerCaps {
                stereo_mics: true,
                archive_flac: Some(true),
                fts_search: Some(true),
                receiver_select: Some(true),
                biometric: Some(true),
            }),
            devices: Some(self.device_entries()),
            selected_client_id: entry.selected_client_id.clone(),
            revision: Some(self.devices_revision),
            archive_storage: None,
        }
    }

    fn source_info_for_target(&self, target: &TargetRef) -> Option<SourceInfo> {
        let kind = target.source_kind?;
        let id = target.source_id.clone()?;
        let zone = match kind {
            SourceKind::Puck => self.pucks.get(&id).map(|p| p.zone.clone()),
            _ => self.clients.get(&id).map(|c| c.zone.clone()),
        };
        let online = match kind {
            SourceKind::Puck => self.pucks.get(&id).map(|p| p.online).unwrap_or(false),
            _ => self.clients.get(&id).map(|c| c.online).unwrap_or(false),
        };
        Some(SourceInfo {
            kind,
            id,
            online,
            zone,
        })
    }

    async fn handle_register_client(
        &mut self,
        conn_id: u64,
        hello: ClientHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
    ) -> Result<HelloOkPayload, ProtocolError> {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let os = match hello.os {
            OsKind::Macos => "macos",
            OsKind::Windows => "windows",
        }
        .to_string();
        let client_id = hello.client_id.clone();
        // duplicate connection: close old, detach its streams (suspend active recording)
        if let Some(old) = self.clients.get(&client_id)
            && old.online
            && old.conn_id != Some(conn_id)
        {
            if let Some(old_tx) = &old.tx {
                let _ = old_tx.try_send(ConnOut::Close {
                    code: 4403,
                    reason: "duplicate_connection".into(),
                });
            }
            let key = SourceKey {
                kind: old.source_kind(),
                id: client_id.clone(),
            };
            self.detach_source_streams(&key, now_c);
        }
        let first_seen = self
            .clients
            .get(&client_id)
            .map(|c| c.last_seen_ms)
            .unwrap_or(now_w);
        {
            let entry = self
                .clients
                .entry(client_id.clone())
                .or_insert_with(|| ClientEntry {
                    client_id: client_id.clone(),
                    name: hello.name.clone(),
                    os: os.clone(),
                    zone: hello.zone.clone(),
                    app_version: None,
                    boot_id: None,
                    language_pref: None,
                    voice_commands_pref: None,
                    audio_capture: false,
                    archive_upload: false,
                    injection: false,
                    hotkey_ptt: false,
                    online: false,
                    conn_id: None,
                    tx: None,
                    session_id: None,
                    last_seen_ms: first_seen,
                    activity_received_ms: None,
                    last_active_ms: None,
                    idle_ms: None,
                    last_ip: None,
                    capturing: false,
                });
            entry.name = hello.name.clone();
            entry.os = os.clone();
            entry.zone = hello.zone.clone();
            entry.app_version = hello.app_version.clone();
            entry.boot_id = Some(hello.boot_id.clone());
            if let Some(lang) = &hello.language {
                entry.language_pref = Some(lang.clone());
            }
            if let Some(prefs) = &hello.preferences {
                if let Some(v) = prefs.voice_commands {
                    entry.voice_commands_pref = Some(v);
                }
                if let Some(l) = &prefs.language {
                    entry.language_pref = Some(l.clone());
                }
            }
            if let Some(caps) = &hello.capabilities {
                entry.audio_capture = caps.audio_capture;
                entry.archive_upload = caps.archive_upload;
                entry.injection = caps.injection;
                entry.hotkey_ptt = caps.hotkey_ptt;
            }
            entry.online = true;
            entry.conn_id = Some(conn_id);
            entry.tx = Some(tx);
            entry.session_id = Some(session_id.clone());
            entry.last_seen_ms = now_w;
            entry.last_ip = peer_ip.clone();
            entry.capturing = false;
        }
        let entry_snapshot = self.clients.get(&client_id).unwrap().route_client();
        let first_seen_ms = self
            .clients
            .get(&client_id)
            .map(|c| c.last_seen_ms)
            .unwrap_or(now_w);
        let _ = self.db.upsert_client(&ClientRow {
            client_id: client_id.clone(),
            name: hello.name.clone(),
            os: os.clone(),
            zone: hello.zone.clone(),
            app_version: hello.app_version.clone(),
            first_seen_ms,
            last_seen_ms: now_w,
            last_ip: peer_ip,
        });
        let key = SourceKey {
            kind: if os == "windows" {
                SourceKind::WinMic
            } else {
                SourceKind::MacMic
            },
            id: client_id.clone(),
        };
        let _ = entry_snapshot;
        self.source_unavailable_until.remove(&key);
        self.capture_cooldown_until.remove(&key);
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.on_client_hello(
            &client_id,
            &hello.zone,
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        self.current_target = outcome.target.clone();
        self.current_source = outcome.source.clone();
        let hello_ok =
            self.build_hello_ok_client(self.clients.get(&client_id).unwrap(), session_id);
        self.send_hello_ok(&client_id, true, &hello_ok, request_id);
        self.apply_route_outcome(&outcome);
        self.reconcile_capture(now_c);
        self.broadcast_state();
        Ok(hello_ok)
    }

    async fn handle_register_puck(
        &mut self,
        conn_id: u64,
        hello: PuckHello,
        session_id: String,
        request_id: Option<String>,
        peer_ip: Option<String>,
        tx: mpsc::Sender<ConnOut>,
    ) -> Result<HelloOkPayload, ProtocolError> {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let device_id = hello.device_id.clone();
        if let Some(old) = self.pucks.get(&device_id)
            && old.online
            && old.conn_id != Some(conn_id)
        {
            if let Some(old_tx) = &old.tx {
                let _ = old_tx.try_send(ConnOut::Close {
                    code: 4403,
                    reason: "duplicate_connection".into(),
                });
            }
            let key = SourceKey {
                kind: SourceKind::Puck,
                id: device_id.clone(),
            };
            self.detach_source_streams(&key, now_c);
        }
        let existing_muted = self.pucks.get(&device_id).map(|p| p.muted).unwrap_or(false);
        let first_seen = self
            .pucks
            .get(&device_id)
            .map(|p| p.last_seen_ms)
            .unwrap_or(now_w);
        {
            let entry = self
                .pucks
                .entry(device_id.clone())
                .or_insert_with(|| PuckEntry {
                    device_id: device_id.clone(),
                    name: hello.name.clone().unwrap_or_else(|| device_id.clone()),
                    hardware: None,
                    fw_version: None,
                    boot_id: None,
                    zone: hello.zone.clone(),
                    power_source: hello.power_source,
                    power_state: None,
                    battery_percent: None,
                    charging: None,
                    voltage_mv: None,
                    voice_commands_pref: None,
                    muted: existing_muted,
                    online: false,
                    conn_id: None,
                    tx: None,
                    session_id: None,
                    last_seen_ms: first_seen,
                    last_ip: None,
                    capturing: false,
                    selected_client_id: None,
                });
            if let Some(n) = &hello.name {
                entry.name = n.clone();
            }
            entry.hardware = hello.hardware.map(|h| hardware_wire(h).to_string());
            entry.fw_version = Some(hello.fw_version.clone());
            entry.boot_id = Some(hello.boot_id.clone());
            entry.zone = hello.zone.clone();
            entry.power_source = hello.power_source;
            entry.power_state = hello.power_state.clone();
            if let Some(battery) = &hello.battery {
                entry.battery_percent = Some(battery.percent);
                entry.charging = battery.charging;
                entry.voltage_mv = battery.voltage_mv;
            }
            if let Some(prefs) = &hello.preferences
                && let Some(v) = prefs.voice_commands
            {
                entry.voice_commands_pref = Some(v);
            }
            if let Some(sel) = &hello.selected_client_id {
                if voiceinput_protocol::ids::is_valid_uuid(sel) {
                    if entry.selected_client_id.as_deref() != Some(sel.as_str()) {
                        entry.selected_client_id = Some(sel.clone());
                        self.devices_revision = self.devices_revision.wrapping_add(1).max(1);
                        let _ = self.db.set_puck_selected(&device_id, Some(sel), now_w);
                    }
                }
            }
            entry.online = true;
            entry.conn_id = Some(conn_id);
            entry.tx = Some(tx);
            entry.session_id = Some(session_id.clone());
            entry.last_seen_ms = now_w;
            entry.last_ip = peer_ip.clone();
            entry.capturing = false;
        }
        let name = self
            .pucks
            .get(&device_id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| device_id.clone());
        let muted_now = self.pucks.get(&device_id).map(|p| p.muted).unwrap_or(false);
        let _ = self.db.upsert_puck(&PuckRow {
            device_id: device_id.clone(),
            name,
            hardware: hello.hardware.map(|h| hardware_wire(h).to_string()),
            fw_version: Some(hello.fw_version.clone()),
            zone: hello.zone.clone(),
            muted: muted_now,
            first_seen_ms: first_seen,
            last_seen_ms: now_w,
            last_battery_percent: hello.battery.as_ref().map(|b| b.percent).or_else(|| self.pucks.get(&device_id).and_then(|p| p.battery_percent)),
            last_battery_charging: hello.battery.as_ref().and_then(|b| b.charging).or_else(|| self.pucks.get(&device_id).and_then(|p| p.charging)),
            last_ip: peer_ip,
        });
        let key = SourceKey {
            kind: SourceKind::Puck,
            id: device_id.clone(),
        };
        self.source_unavailable_until.remove(&key);
        self.capture_cooldown_until.remove(&key);
        let now_c2 = self.clock_ms();
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.recompute(
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c2,
        );
        self.current_target = outcome.target.clone();
        self.current_source = outcome.source.clone();
        let hello_ok = self.build_hello_ok_puck(self.pucks.get(&device_id).unwrap(), session_id);
        self.send_hello_ok(&device_id, false, &hello_ok, request_id);
        self.apply_route_outcome(&outcome);
        self.reconcile_capture(now_c2);
        self.broadcast_state();
        self.broadcast_devices_to_pucks();
        Ok(hello_ok)
    }

    fn apply_route_outcome(&mut self, outcome: &RouteOutcome) {
        self.current_target = outcome.target.clone();
        self.current_source = outcome.source.clone();
        if outcome.changed || self.last_target_broadcast.as_ref() != Some(&outcome.target) {
            let payload = TargetPayload {
                target: outcome.target.clone(),
                changed_reason: outcome
                    .changed_reason
                    .clone()
                    .unwrap_or_else(|| "target_changed".into()),
            };
            self.broadcast_both(&env("target", &payload));
            self.last_target_broadcast = Some(outcome.target.clone());
        }
    }

    fn recompute_routing(&mut self, now_c: u64) {
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.recompute(
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        self.apply_route_outcome(&outcome);
    }

    async fn handle_activity(&mut self, client_id: &str, payload: ActivityPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        if let Some(entry) = self.clients.get_mut(client_id) {
            if !entry.online {
                return;
            }
            entry.last_seen_ms = now_w;
            entry.idle_ms = Some(payload.idle_ms);
            entry.activity_received_ms = Some(now_c);
            entry.last_active_ms = Some(now_c.saturating_sub(payload.idle_ms as u64));
        } else {
            return;
        }
        self.recompute_routing(now_c);
        self.reconcile_capture(now_c);
        self.rotate_live_sessions(now_c);
        self.broadcast_state();
    }

    async fn handle_preferences(&mut self, client_key: &str, payload: PreferencesSet) {
        let now_c = self.clock_ms();
        if let Some(id) = client_key.strip_prefix("puck:") {
            if let Some(p) = self.pucks.get_mut(id)
                && let Some(v) = payload.voice_commands
            {
                p.voice_commands_pref = Some(v);
            }
        } else if let Some(c) = self.clients.get_mut(client_key) {
            if let Some(v) = payload.voice_commands {
                c.voice_commands_pref = Some(v);
            }
            if let Some(l) = payload.language {
                c.language_pref = Some(l);
            }
        }
        self.recompute_routing(now_c);
        self.reconcile_capture(now_c);
        self.rotate_live_sessions(now_c);
        self.broadcast_state();
    }

    async fn handle_select_target(
        &mut self,
        client_id: &str,
        payload: SelectTargetPayload,
    ) -> Result<TargetRef, ProtocolError> {
        if payload.mode == voiceinput_protocol::msg::SelectMode::SelfTarget
            && !self.clients.contains_key(client_id)
        {
            return Err(ProtocolError::validation("client_id", "unknown client"));
        }
        if payload.mode == voiceinput_protocol::msg::SelectMode::Explicit
            && let Some(tid) = &payload.target_client_id
            && !self.clients.contains_key(tid)
        {
            return Err(ProtocolError::validation(
                "target_client_id",
                "unknown target client",
            ));
        }
        let now_c = self.clock_ms();
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.select(
            payload.mode,
            client_id,
            payload.target_client_id.as_deref(),
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        self.apply_route_outcome(&outcome);
        self.reconcile_capture(now_c);
        self.broadcast_state();
        Ok(self.current_target.clone())
    }

    async fn handle_set_language(
        &mut self,
        source: Option<SourceKey>,
        payload: SetLanguagePayload,
    ) -> Result<(), ProtocolError> {
        if !self.cfg.asr.allowed_languages.contains(&payload.language) {
            let err = ProtocolError::new(
                voiceinput_protocol::ErrorCode::LanguageUnsupported,
                format!("unsupported language {}", payload.language),
            );
            if let Some(s) = &source {
                self.send_error_to_source(s, &err);
            }
            return Err(err);
        }
        self.language = payload.language.clone();
        let lp = LanguagePayload {
            language: self.language.clone(),
            allowed: self.cfg.asr.allowed_languages.clone(),
        };
        let e = env("language", &lp);
        self.broadcast_both(&e);
        Ok(())
    }

    fn stop_reason_for(&self, key: &SourceKey) -> StopReason {
        match key.kind {
            SourceKind::Puck => {
                if self.pucks.get(&key.id).map(|p| p.muted).unwrap_or(false) {
                    StopReason::Muted
                } else {
                    StopReason::TargetChanged
                }
            }
            _ => {
                if let Some(c) = self.clients.get(&key.id) {
                    if c.online && !client_commands_enabled(&c.route_client(), &self.cfg.dictation)
                    {
                        StopReason::CommandsDisabled
                    } else {
                        StopReason::TargetChanged
                    }
                } else {
                    StopReason::TargetChanged
                }
            }
        }
    }

    /// Effective desired source after unavailable fallback to target client mic.
    fn effective_desired_source(&self, now_c: u64) -> Option<SourceKey> {
        let (kind, id) = self.current_source.clone()?;
        let key = SourceKey { kind, id };
        if self
            .source_unavailable_until
            .get(&key)
            .map(|until| *until > now_c)
            .unwrap_or(false)
        {
            let target_id = self.current_target.client_id.clone()?;
            let c = self.clients.get(&target_id)?;
            if c.online && client_commands_enabled(&c.route_client(), &self.cfg.dictation) {
                return Some(c.source_key());
            }
            return None;
        }
        Some(key)
    }

    fn has_commands_stream(&self, key: &SourceKey) -> bool {
        self.streams
            .values()
            .any(|s| &s.source == key && s.activation == Activation::Commands && !s.passive_button)
    }

    fn active_recording_stream(&self, canonical: &str) -> bool {
        self.active_recording
            .as_ref()
            .map(|r| r.stream_canonical == canonical)
            .unwrap_or(false)
    }

    fn reconcile_capture(&mut self, now_c: u64) {
        let desired = self.effective_desired_source(now_c);
        // cancel pending requests that no longer match desired
        let pending_keys: Vec<SourceKey> = self.capture_requests.keys().cloned().collect();
        for key in pending_keys {
            if Some(&key) != desired.as_ref()
                && let Some(req) = self.capture_requests.remove(&key)
            {
                self.cancelled_captures.insert(req.stream_id, now_c + 2000);
            }
        }
        // stop commands streams for non-desired sources
        let stream_ids: Vec<String> = self
            .streams
            .iter()
            .filter(|(_, s)| s.activation == Activation::Commands && !s.passive_button)
            .map(|(id, _)| id.clone())
            .collect();
        for cid in stream_ids {
            let source_key = match self.streams.get(&cid) {
                Some(s) => s.source.clone(),
                None => continue,
            };
            let is_desired = desired.as_ref() == Some(&source_key);
            if !is_desired {
                if self.active_recording_stream(&cid) {
                    let reason = self.stop_reason_for(&source_key);
                    if let Some(s) = self.streams.get_mut(&cid)
                        && s.deferred_stop_reason.is_none()
                    {
                        s.deferred_stop_reason = Some(reason);
                    }
                } else {
                    let should_stop = self
                        .streams
                        .get(&cid)
                        .map(|s| s.connected && s.close_deadline_clock.is_none())
                        .unwrap_or(false);
                    if should_stop {
                        let (stream_id, reason) = {
                            let key = &source_key;
                            let reason = self.stop_reason_for(key);
                            let s = self.streams.get(&cid).unwrap();
                            (s.current_id.clone(), reason)
                        };
                        let payload = CaptureStopPayload { stream_id, reason };
                        let e = env("capture.stop", &payload);
                        let _ = self.send_env_to_source(&source_key, &e);
                        if let Some(s) = self.streams.get_mut(&cid) {
                            s.close_deadline_clock = Some(now_c + 500);
                        }
                        self.capture_cooldown_until.insert(source_key, now_c + 2000);
                    }
                }
            }
        }
        // start desired capture if missing
        if let Some(key) = desired {
            let cooldown_ok = self
                .capture_cooldown_until
                .get(&key)
                .map(|t| *t <= now_c)
                .unwrap_or(true);
            let unavailable_ok = self
                .source_unavailable_until
                .get(&key)
                .map(|t| *t <= now_c)
                .unwrap_or(true);
            let has_stream = self.has_commands_stream(&key);
            let has_pending = self.capture_requests.contains_key(&key);
            if !has_stream && !has_pending && cooldown_ok && unavailable_ok {
                let online = self.source_online(&key);
                if online {
                    let stream_id = NewId::generate().to_string();
                    let channels = match key.kind {
                        SourceKind::Puck => self.cfg.audio.channels_puck,
                        _ => self.cfg.audio.channels_clients,
                    };
                    let pre_roll_ms = match key.kind {
                        SourceKind::Puck => self.cfg.dictation.pre_roll_ms_puck,
                        _ => self.cfg.dictation.pre_roll_ms_clients,
                    };
                    let payload = CaptureStartPayload {
                        stream_id: stream_id.clone(),
                        activation: Activation::Commands,
                        channels,
                        sample_rate: self.cfg.audio.sample_rate,
                        frame_ms: self.cfg.audio.frame_ms,
                        language: self.language.clone(),
                        pre_roll_ms,
                    };
                    let e = env("capture.start", &payload);
                    if self.send_env_to_source(&key, &e) {
                        self.capture_requests.insert(
                            key.clone(),
                            CaptureRequest {
                                stream_id,
                                issued_clock_ms: now_c,
                            },
                        );
                    } else {
                        self.source_unavailable_until.insert(key, now_c + 5000);
                    }
                }
            }
        }
    }

    fn current_state_payload(&self) -> StatePayload {
        let finalizing = self.finalizing.len() as u32;
        if let Some(rec) = &self.active_recording {
            return StatePayload {
                state: HubState::Recording,
                prompt_id: Some(rec.prompt_id.clone()),
                target_client_id: rec.target_client_id.clone(),
                source_kind: Some(rec.source_kind),
                source_id: Some(rec.source_id.clone()),
                zone: rec.target_zone.clone(),
                language: self.language.clone(),
                activation: Some(rec.activation),
                source_lost: Some(rec.source_lost),
                finalizing: Some(finalizing),
            };
        }
        let now_c = self.clock_ms();
        let effective = self.capture_requests.keys().next().cloned().or_else(|| {
            self.streams
                .values()
                .find(|s| s.activation == Activation::Commands && s.connected && !s.passive_button)
                .map(|s| s.source.clone())
        });
        let listening_source = self.effective_desired_source(now_c).filter(|key| {
            if let Some(e) = effective {
                &e == key
                    || self.has_commands_stream(key)
                    || self.capture_requests.contains_key(key)
            } else {
                false
            }
        });
        if finalizing > 0 {
            return StatePayload {
                state: HubState::Processing,
                prompt_id: None,
                target_client_id: self.current_target.client_id.clone(),
                source_kind: listening_source.as_ref().map(|k| k.kind),
                source_id: listening_source.as_ref().map(|k| k.id.clone()),
                zone: self.current_target.zone.clone(),
                language: self.language.clone(),
                activation: Some(Activation::Commands),
                source_lost: Some(false),
                finalizing: Some(finalizing),
            };
        }
        if let Some(key) = listening_source {
            StatePayload {
                state: HubState::Listening,
                prompt_id: None,
                target_client_id: self.current_target.client_id.clone(),
                source_kind: Some(key.kind),
                source_id: Some(key.id),
                zone: self.current_target.zone.clone(),
                language: self.language.clone(),
                activation: Some(Activation::Commands),
                source_lost: Some(false),
                finalizing: Some(0),
            }
        } else {
            StatePayload {
                state: HubState::Idle,
                prompt_id: None,
                target_client_id: self.current_target.client_id.clone(),
                source_kind: None,
                source_id: None,
                zone: self.current_target.zone.clone(),
                language: self.language.clone(),
                activation: None,
                source_lost: None,
                finalizing: Some(finalizing),
            }
        }
    }

    fn broadcast_state(&mut self) {
        let payload = self.current_state_payload();
        if self.last_state_broadcast.as_ref() != Some(&payload) {
            let e = env("state", &payload);
            self.broadcast_both(&e);
            self.last_state_broadcast = Some(payload);
        }
    }

    fn build_snapshot(&self) -> EngineSnapshot {
        let state_payload = self.current_state_payload();
        let clients = self
            .clients
            .values()
            .map(|c| ClientStatus {
                client_id: c.client_id.clone(),
                name: c.name.clone(),
                os: c.os.clone(),
                zone: c.zone.clone(),
                online: c.online,
                idle_ms: c.idle_ms,
                last_seen_at_ms: c.last_seen_ms,
                capturing: c.capturing,
                app_version: c.app_version.clone(),
            })
            .collect();
        let pucks = self
            .pucks
            .values()
            .map(|p| PuckStatus {
                device_id: p.device_id.clone(),
                name: Some(p.name.clone()),
                zone: p.zone.clone(),
                online: p.online,
                battery_percent: p.battery_percent,
                charging: p.charging,
                power_state: p.power_state.clone(),
                fw_version: p.fw_version.clone(),
                last_seen_at_ms: p.last_seen_ms,
                muted: p.muted,
            })
            .collect();
        let active_source = if let Some(rec) = &self.active_recording {
            Some(ActiveSourceDto {
                kind: rec.source_kind.wire().to_string(),
                id: rec.source_id.clone(),
            })
        } else {
            self.effective_desired_source(self.clock_ms())
                .map(|k| ActiveSourceDto {
                    kind: k.kind.wire().to_string(),
                    id: k.id,
                })
        };
        EngineSnapshot {
            state: state_payload.state,
            language: self.language.clone(),
            allowed_languages: self.cfg.asr.allowed_languages.clone(),
            target: self.current_target.clone(),
            pinned: self.routing.is_pinned(),
            clients,
            pucks,
            active_source,
            active_prompt_id: self.active_recording.as_ref().map(|r| r.prompt_id.clone()),
            finalizing: self.finalizing.len() as u32,
            warnings: Vec::new(),
            state_payload: Some(state_payload),
            target_payload_reason: self
                .current_target
                .reason
                .map(reason_to_wire)
                .map(|s| s.to_string()),
            asr_info: Some(self.asr.info()),
            asr_ready: false,
            active_sessions: self.asr.active_sessions(),
            jobs_queued: self.asr.jobs_queued(),
            supervisor: self.asr.supervisor_status(),
            devices: self.device_entries(),
        }
    }

    /// Stable receiver list (HUB-06): ordered by first registration (last_seen fallback), then client_id.
    fn device_entries(&self) -> Vec<DeviceEntry> {
        let mut entries: Vec<DeviceEntry> = self
            .clients
            .values()
            .map(|c| DeviceEntry {
                client_id: c.client_id.clone(),
                name: c.name.clone(),
                os: if c.os == "windows" { OsKind::Windows } else { OsKind::Macos },
                zone: Some(c.zone.clone()),
                online: c.online,
                last_seen_ms: Some(c.last_seen_ms),
            })
            .collect();
        entries.sort_by(|a, b| {
            a.last_seen_ms
                .unwrap_or(0)
                .cmp(&b.last_seen_ms.unwrap_or(0))
                .then_with(|| a.client_id.cmp(&b.client_id))
        });
        entries
    }

    fn devices_list_for_puck(&self, device_id: &str) -> DevicesListPayload {
        let selected = self
            .pucks
            .get(device_id)
            .and_then(|p| p.selected_client_id.clone());
        DevicesListPayload {
            devices: self.device_entries(),
            selected_client_id: selected,
            revision: self.devices_revision,
            session_id: self.pucks.get(device_id).and_then(|p| p.session_id.clone()),
        }
    }

    fn broadcast_devices_to_pucks(&mut self) {
        let ids: Vec<String> = self
            .pucks
            .iter()
            .filter(|(_, p)| p.online)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            let payload = self.devices_list_for_puck(&id);
            let e = env("devices.list", &payload);
            let _ = self.send_env_to_source(
                &SourceKey { kind: SourceKind::Puck, id },
                &e,
            );
        }
    }

    pub async fn delete_client_cmd(&mut self, client_id: &str) -> bool {
        let existed = self.clients.remove(client_id).is_some() || self.db.delete_client(client_id).unwrap_or(false);
        let _ = self.db.delete_client(client_id);
        for p in self.pucks.values_mut() {
            if p.selected_client_id.as_deref() == Some(client_id) {
                p.selected_client_id = None;
            }
        }
        if existed {
            self.devices_revision = self.devices_revision.wrapping_add(1).max(1);
            self.recompute_routing(self.clock_ms());
            self.reconcile_capture(self.clock_ms());
            self.broadcast_devices_to_pucks();
            self.broadcast_state();
        }
        existed
    }
}

impl Engine {
    fn refresh_capturing(&mut self, key: &SourceKey) {
        let any_connected = self
            .streams
            .values()
            .any(|s| &s.source == key && s.connected && !s.passive_button);
        match key.kind {
            SourceKind::Puck => {
                if let Some(p) = self.pucks.get_mut(&key.id) {
                    p.capturing = any_connected;
                }
            }
            _ => {
                if let Some(c) = self.clients.get_mut(&key.id) {
                    c.capturing = any_connected;
                }
            }
        }
    }

    fn remove_stream(&mut self, canonical: &str) -> Option<StreamState> {
        let s = self.streams.remove(canonical)?;
        if let Some(live) = &s.live {
            live.feed.close();
        }
        self.stream_aliases.retain(|_, v| v != canonical);
        self.refresh_capturing(&s.source);
        Some(s)
    }

    fn detach_source_streams(&mut self, key: &SourceKey, now_c: u64) {
        let ids: Vec<String> = self
            .streams
            .iter()
            .filter(|(_, s)| &s.source == key && s.connected)
            .map(|(id, _)| id.clone())
            .collect();
        for cid in ids {
            let has_recording = self.active_recording_stream(&cid);
            if has_recording {
                let grace_ms = if key.kind == SourceKind::Puck {
                    self.cfg.dictation.source_lost_grace_ms_puck
                } else {
                    self.cfg.dictation.source_lost_grace_ms_client
                };
                if let Some(s) = self.streams.get_mut(&cid) {
                    s.connected = false;
                    s.suspended = true;
                }
                if let Some(rec) = self.active_recording.as_mut()
                    && rec.stream_canonical == cid
                {
                    rec.source_lost = true;
                    rec.source_lost_deadline_clock = Some(now_c + grace_ms);
                }
            } else {
                self.remove_stream(&cid);
            }
        }
        if let Some(req) = self.capture_requests.remove(key) {
            self.cancelled_captures.insert(req.stream_id, now_c + 2000);
        }
        self.refresh_capturing(key);
    }

    fn stereo_channels_for(channels: u8) -> u8 {
        if channels == 2 { 2 } else { 0 }
    }

    async fn handle_audio_begin(&mut self, source: SourceKey, payload: AudioBeginPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        if !self.source_online(&source) {
            self.send_error_to_source(
                &source,
                &ProtocolError::new(
                    voiceinput_protocol::ErrorCode::TargetOffline,
                    "source not registered",
                ),
            );
            return;
        }
        if source.kind == SourceKind::Puck
            && self.pucks.get(&source.id).map(|p| p.muted).unwrap_or(false)
        {
            self.send_error_to_source(
                &source,
                &ProtocolError::new(voiceinput_protocol::ErrorCode::Muted, "puck is muted"),
            );
            return;
        }
        let expected_channels = match source.kind {
            SourceKind::Puck => self.cfg.audio.channels_puck,
            _ => self.cfg.audio.channels_clients,
        };
        if payload.channels != expected_channels {
            self.send_error_to_source(
                &source,
                &ProtocolError::bad_message(
                    "channels",
                    format!("expected {expected_channels} channels for source"),
                ),
            );
            return;
        }
        // Resume path
        if let Some(resume_of) = &payload.resume_of_stream_id {
            let Some(cid) = self.resolve_stream_id(resume_of) else {
                self.send_error_to_source(
                    &source,
                    &ProtocolError::unexpected_message("resume_of_stream_id not found"),
                );
                return;
            };
            let ok = self
                .streams
                .get(&cid)
                .map(|s| s.source == source && (!s.connected || s.suspended))
                .unwrap_or(false);
            if !ok {
                self.send_error_to_source(
                    &source,
                    &ProtocolError::unexpected_message("stream is not suspended/resumable"),
                );
                return;
            }
            if self.streams.contains_key(&payload.stream_id)
                || self.stream_aliases.contains_key(&payload.stream_id)
            {
                self.send_error_to_source(
                    &source,
                    &ProtocolError::unexpected_message("stream_id already exists"),
                );
                return;
            }
            self.stream_aliases
                .insert(payload.stream_id.clone(), cid.clone());
            if let Some(s) = self.streams.get_mut(&cid) {
                s.current_id = payload.stream_id.clone();
                s.connected = true;
                s.suspended = false;
                s.close_deadline_clock = None;
                if let Some(live) = s.live.as_mut() {
                    live.feed.mark_restart();
                    live.session_started_clock_ms = now_c;
                }
            }
            if let Some(rec) = self.active_recording.as_mut()
                && rec.stream_canonical == cid
            {
                rec.source_lost = false;
                rec.source_lost_deadline_clock = None;
                rec.stream_id_display = payload.stream_id.clone();
            }
            self.cancelled_captures.remove(&payload.stream_id);
            self.capture_requests.remove(&source);
            self.source_unavailable_until.remove(&source);
            self.capture_cooldown_until.remove(&source);
            self.refresh_capturing(&source);
            self.broadcast_state();
            return;
        }
        // New stream
        if self.streams.contains_key(&payload.stream_id)
            || self.stream_aliases.contains_key(&payload.stream_id)
        {
            self.send_error_to_source(
                &source,
                &ProtocolError::unexpected_message("stream_id already exists"),
            );
            return;
        }
        let passive_button = false;
        if payload.activation == Activation::Commands {
            let matched_pending = self
                .capture_requests
                .get(&source)
                .map(|r| r.stream_id == payload.stream_id)
                .unwrap_or(false);
            let matched_cancelled = self.cancelled_captures.remove(&payload.stream_id).is_some();
            if !matched_pending && !matched_cancelled {
                self.send_error_to_source(
                    &source,
                    &ProtocolError::unexpected_message(
                        "audio.begin commands without capture.start",
                    ),
                );
                return;
            }
            if matched_pending {
                self.capture_requests.remove(&source);
            }
        } else if !passive_button
            && (self.active_recording.is_some()
                || self.finalizing.len() >= self.cfg.dictation.max_background_finalizations)
        {
            self.send_error_to_source(
                &source,
                &ProtocolError::new(
                    voiceinput_protocol::ErrorCode::Conflict,
                    "another prompt is in progress",
                ),
            );
            return;
        }
        let stereo_channels = Self::stereo_channels_for(payload.channels);
        let beamformer = Beamformer::from_config(&self.cfg.beamform);
        let pre_roll_ms = payload.pre_roll_ms.unwrap_or(match source.kind {
            SourceKind::Puck => self.cfg.dictation.pre_roll_ms_puck,
            _ => self.cfg.dictation.pre_roll_ms_clients,
        });
        let mut live = None;
        if payload.activation == Activation::Commands
            || (!passive_button && self.cfg.dictation.preview_enabled)
        {
            self.live_generation += 1;
            let generation = self.live_generation;
            let cap_frames = ((self.cfg.audio.max_queued_audio_ms as usize) / 20).max(1);
            let feed = AsrFeed::new(cap_frames);
            let opts = StreamOptions {
                language: self.language.clone(),
                beam: self.cfg.asr.stream_beam,
                low_cpu: self.cfg.asr.low_cpu_streaming,
                context: BiasContext {
                    keywords: self.cfg.asr.bias.keywords.clone(),
                    score: self.cfg.asr.bias.score,
                },
            };
            spawn_asr_worker(
                self.asr.clone(),
                feed.clone(),
                payload.stream_id.clone(),
                generation,
                opts,
                self.cmd_tx.clone(),
            );
            live = Some(LiveState {
                generation,
                feed,
                matcher: CommandsMatcher::from_dictation(&self.cfg.dictation),
                live_words: Vec::new(),
                partial_words: Vec::new(),
                start_floor_idx: 0,
                cmd_cursor_sample: 0,
                last_preview_clock_ms: 0,
                last_session_base: None,
                session_started_clock_ms: now_c,
            });
        }
        let stream = StreamState {
            canonical_id: payload.stream_id.clone(),
            current_id: payload.stream_id.clone(),
            source: source.clone(),
            activation: payload.activation,
            channels: payload.channels,
            connected: true,
            suspended: false,
            passive_button,
            timeline: Timeline::new(),
            ring: PcmRing::new(30 * 16_000, stereo_channels),
            beamformer,
            stereo_channels,
            live,
            deferred_stop_reason: None,
            close_deadline_clock: None,
            pre_roll_ms,
            created_clock_ms: now_c,
            last_frame_clock_ms: now_c,
            last_speech_clock_ms: now_c,
        };
        self.streams.insert(payload.stream_id.clone(), stream);
        self.source_unavailable_until.remove(&source);
        self.capture_cooldown_until.remove(&source);
        self.refresh_capturing(&source);
        if payload.activation == Activation::Commands {
            self.broadcast_state();
            return;
        }
        if passive_button {
            self.broadcast_state();
            return;
        }
        // Fresh button/hotkey stream: create prompt immediately.
        let route = if source.kind == SourceKind::Puck {
            let clients_v = self.route_clients();
            let pucks_v = self.route_pucks();
            self.routing.recording_route(
                RecTrigger::Button {
                    puck_id: &source.id,
                },
                &clients_v,
                &pucks_v,
            )
        } else {
            let clients_v = self.route_clients();
            let pucks_v = self.route_pucks();
            self.routing.recording_route(
                RecTrigger::Hotkey {
                    client_id: &source.id,
                },
                &clients_v,
                &pucks_v,
            )
        };
        self.start_recording_fresh(&payload.stream_id, payload.activation, route, now_c, now_w);
        self.broadcast_state();
    }

    fn max_prompt_samples(&self) -> u64 {
        self.cfg.dictation.max_prompt_ms * 16
    }

    fn recording_capacity_samples(&self) -> usize {
        ((self.cfg.dictation.max_prompt_ms + 2000) * 16) as usize
    }

    fn start_recording_fresh(
        &mut self,
        canonical: &str,
        activation: Activation,
        route: RecordingRoute,
        now_c: u64,
        now_w: u64,
    ) {
        let (source_kind, source_id, stereo_channels, stream_display, stream_last_pos) =
            match self.streams.get(canonical) {
                Some(s) => (
                    s.source.kind,
                    s.source.id.clone(),
                    s.stereo_channels,
                    s.current_id.clone(),
                    s.timeline.last_pos_end(),
                ),
                None => return,
            };
        let prompt_id = NewId::generate().to_string();
        let capacity = self.recording_capacity_samples();
        let buffer = RecordingBuffer::new(0, capacity, stereo_channels);
        let db_new = NewPrompt {
            id: prompt_id.clone(),
            kind: "dictation".into(),
            created_at_ms: now_w,
            started_at_ms: now_w,
            language: self.language.clone(),
            source_kind: source_kind.wire().to_string(),
            source_id: source_id.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            activation: activation_str(activation).to_string(),
        };
        if let Err(e) = self.db.insert_prompt_recording(&db_new) {
            tracing::error!(error = %e, "db insert prompt failed");
        }
        let _ = stream_last_pos;
        let archive_upload_requested =
            matches!(source_kind, SourceKind::MacMic | SourceKind::WinMic);
        let rec = ActiveRecording {
            prompt_id: prompt_id.clone(),
            stream_canonical: canonical.to_string(),
            stream_id_display: stream_display.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            target_reason: route.target_reason.to_string(),
            source_kind,
            source_id: source_id.clone(),
            activation,
            language: self.language.clone(),
            started_by: StartedBy::Fresh,
            record_start_sample: 0,
            buffer,
            started_at_ms: now_w,
            last_speech_clock_ms: now_c,
            last_speech_sample: Some(0),
            pending_end_sample: None,
            pending_finalize_at_clock: None,
            press_id: None,
            start_phrase_span: None,
            stop_phrase_span: None,
            auto_enter: false,
            stop_search_from_idx: 0,
            source_lost: false,
            source_lost_deadline_clock: None,
            truncated: false,
            warnings: Vec::new(),
            trim_warnings: Vec::new(),
        };
        self.active_recording = Some(rec);
        let started = RecordingStartedPayload {
            prompt_id,
            stream_id: stream_display,
            target_client_id: route.client_id,
            target_zone: route.zone,
            source_kind,
            source_id,
            language: self.language.clone(),
            activation,
            target_reason: route.target_reason.to_string(),
            started_at_ms: now_w,
            max_duration_ms: self.cfg.dictation.max_prompt_ms,
            archive_upload_requested,
        };
        self.broadcast_both(&env("recording.started", &started));
    }

    fn start_recording_commands(
        &mut self,
        canonical: &str,
        phrase: &PhraseMatch,
        now_c: u64,
        now_w: u64,
    ) -> bool {
        if self.active_recording.is_some()
            || self.finalizing.len() >= self.cfg.dictation.max_background_finalizations
        {
            return false;
        }
        let now_c = now_c.max(self.clock_ms());
        let start_guard = self.cfg.dictation.start_guard_ms as u64 * 16;
        let raw_start = phrase.end_sample.saturating_add(start_guard);
        let source_hint = self
            .streams
            .get(canonical)
            .map(|s| s.source.clone());
        let route = match source_hint {
            Some(ref src) => self.recording_route_for_source(src, RecTrigger::Current),
            None => {
                let clients_v = self.route_clients();
                let pucks_v = self.route_pucks();
                self.routing.recording_route(RecTrigger::Current, &clients_v, &pucks_v)
            }
        };
        let capacity = self.recording_capacity_samples();
        let (
            buffer,
            actual_start,
            truncated_start,
            source_kind,
            source_id,
            stream_display,
            stereo_channels,
            stop_from,
        ) = {
            let Some(s) = self.streams.get_mut(canonical) else {
                return false;
            };
            let (buf, actual, trunc) =
                RecordingBuffer::from_ring(&s.ring, raw_start, capacity, s.stereo_channels);
            let stop_from = s
                .live
                .as_ref()
                .map(|l| {
                    l.live_words
                        .len()
                        .saturating_sub(phrase.normalized_words.len())
                })
                .unwrap_or(0);
            if let Some(live) = s.live.as_mut() {
                live.cmd_cursor_sample = live.cmd_cursor_sample.max(phrase.end_sample);
                live.start_floor_idx = live.live_words.len();
                live.partial_words.clear();
                live.matcher.reset();
            }
            (
                buf,
                actual,
                trunc,
                s.source.kind,
                s.source.id.clone(),
                s.current_id.clone(),
                s.stereo_channels,
                stop_from,
            )
        };
        let _ = stereo_channels;
        let prompt_id = NewId::generate().to_string();
        let db_new = NewPrompt {
            id: prompt_id.clone(),
            kind: "dictation".into(),
            created_at_ms: now_w,
            started_at_ms: now_w,
            language: self.language.clone(),
            source_kind: source_kind.wire().to_string(),
            source_id: source_id.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            activation: "commands".into(),
        };
        if let Err(e) = self.db.insert_prompt_recording(&db_new) {
            tracing::error!(error = %e, "db insert prompt failed");
        }
        let mut trim_warnings = Vec::new();
        if truncated_start {
            trim_warnings.push("trim_truncated_start".into());
        }
        let rec = ActiveRecording {
            prompt_id: prompt_id.clone(),
            stream_canonical: canonical.to_string(),
            stream_id_display: stream_display.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            target_reason: route.target_reason.to_string(),
            source_kind,
            source_id: source_id.clone(),
            activation: Activation::Commands,
            language: self.language.clone(),
            started_by: StartedBy::Commands,
            record_start_sample: actual_start,
            buffer,
            started_at_ms: now_w,
            last_speech_clock_ms: now_c,
            last_speech_sample: Some(phrase.end_sample),
            pending_end_sample: None,
            pending_finalize_at_clock: None,
            press_id: None,
            start_phrase_span: Some((phrase.start_sample, phrase.end_sample)),
            stop_phrase_span: None,
            auto_enter: false,
            stop_search_from_idx: stop_from,
            source_lost: false,
            source_lost_deadline_clock: None,
            truncated: false,
            warnings: Vec::new(),
            trim_warnings,
        };
        self.active_recording = Some(rec);
        let archive_upload_requested =
            matches!(source_kind, SourceKind::MacMic | SourceKind::WinMic);
        let started = RecordingStartedPayload {
            prompt_id,
            stream_id: stream_display,
            target_client_id: route.client_id,
            target_zone: route.zone,
            source_kind,
            source_id,
            language: self.language.clone(),
            activation: Activation::Commands,
            target_reason: route.target_reason.to_string(),
            started_at_ms: now_w,
            max_duration_ms: self.cfg.dictation.max_prompt_ms,
            archive_upload_requested,
        };
        self.broadcast_both(&env("recording.started", &started));
        true
    }

    fn start_override(
        &mut self,
        canonical: &str,
        press_id: Option<u32>,
        now_c: u64,
        now_w: u64,
    ) -> Result<(), ProtocolError> {
        if self.active_recording.is_some()
            || self.finalizing.len() >= self.cfg.dictation.max_background_finalizations
        {
            return Err(ProtocolError::new(
                voiceinput_protocol::ErrorCode::Conflict,
                "another prompt is in progress",
            ));
        }
        let source_hint = self
            .streams
            .get(canonical)
            .map(|s| s.source.clone());
        let route = match source_hint {
            Some(ref src) => self.recording_route_for_source(src, RecTrigger::Current),
            None => {
                let clients_v = self.route_clients();
                let pucks_v = self.route_pucks();
                self.routing.recording_route(RecTrigger::Current, &clients_v, &pucks_v)
            }
        };
        let capacity = self.recording_capacity_samples();
        let (
            buffer,
            actual_start,
            truncated_start,
            source_kind,
            source_id,
            stream_display,
            trigger_sample,
        ) = {
            let Some(s) = self.streams.get_mut(canonical) else {
                return Err(ProtocolError::unexpected_message(
                    "no active commands stream",
                ));
            };
            let trigger = s.timeline.last_pos_end();
            let pre_roll = s.pre_roll_ms as u64 * 16;
            let raw_start = trigger.saturating_sub(pre_roll);
            let (buf, actual, trunc) =
                RecordingBuffer::from_ring(&s.ring, raw_start, capacity, s.stereo_channels);
            if let Some(live) = s.live.as_mut() {
                Self::advance_live_cursor_past_words(live);
                live.matcher.reset();
                live.partial_words.clear();
            }
            (
                buf,
                actual,
                trunc,
                s.source.kind,
                s.source.id.clone(),
                s.current_id.clone(),
                trigger,
            )
        };
        let prompt_id = NewId::generate().to_string();
        let db_new = NewPrompt {
            id: prompt_id.clone(),
            kind: "dictation".into(),
            created_at_ms: now_w,
            started_at_ms: now_w,
            language: self.language.clone(),
            source_kind: source_kind.wire().to_string(),
            source_id: source_id.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            activation: "button".into(),
        };
        if let Err(e) = self.db.insert_prompt_recording(&db_new) {
            tracing::error!(error = %e, "db insert prompt failed");
        }
        let mut trim_warnings = Vec::new();
        if truncated_start {
            trim_warnings.push("trim_truncated_start".into());
        }
        let rec = ActiveRecording {
            prompt_id: prompt_id.clone(),
            stream_canonical: canonical.to_string(),
            stream_id_display: stream_display.clone(),
            target_client_id: route.client_id.clone(),
            target_zone: route.zone.clone(),
            target_reason: route.target_reason.to_string(),
            source_kind,
            source_id: source_id.clone(),
            activation: Activation::Button,
            language: self.language.clone(),
            started_by: StartedBy::ButtonOverride,
            record_start_sample: actual_start,
            buffer,
            started_at_ms: now_w,
            last_speech_clock_ms: now_c,
            last_speech_sample: Some(trigger_sample),
            pending_end_sample: None,
            pending_finalize_at_clock: None,
            press_id,
            start_phrase_span: None,
            stop_phrase_span: None,
            auto_enter: false,
            stop_search_from_idx: 0,
            source_lost: false,
            source_lost_deadline_clock: None,
            truncated: false,
            warnings: Vec::new(),
            trim_warnings,
        };
        self.active_recording = Some(rec);
        let archive_upload_requested =
            matches!(source_kind, SourceKind::MacMic | SourceKind::WinMic);
        let started = RecordingStartedPayload {
            prompt_id,
            stream_id: stream_display,
            target_client_id: route.client_id,
            target_zone: route.zone,
            source_kind,
            source_id,
            language: self.language.clone(),
            activation: Activation::Button,
            target_reason: route.target_reason.to_string(),
            started_at_ms: now_w,
            max_duration_ms: self.cfg.dictation.max_prompt_ms,
            archive_upload_requested,
        };
        self.broadcast_both(&env("recording.started", &started));
        Ok(())
    }

    fn prepare_finalize(
        &mut self,
        mut pre_error: Option<(String, String)>,
        mut truncated: bool,
        record_end_raw: u64,
        mut extra_warnings: Vec<String>,
    ) -> Option<PreparedFinalize> {
        let rec = self.active_recording.take()?;
        let buf_end = rec.buffer.end_pos();
        let max_end = rec
            .record_start_sample
            .saturating_add(self.max_prompt_samples());
        let end_clamped = record_end_raw
            .max(rec.record_start_sample)
            .min(buf_end)
            .min(max_end);
        let slice: BufferSlice = rec.buffer.slice_range(rec.record_start_sample, end_clamped);
        let actual_end = slice.actual_end;
        let mut warnings: Vec<String> = rec.warnings.clone();
        warnings.append(&mut extra_warnings);
        let mut trim_warnings = rec.trim_warnings.clone();
        if slice.truncated_start {
            trim_warnings.push("trim_truncated_start".into());
        }
        if rec.buffer.truncated_tail() {
            truncated = true;
            warnings.push("buffer_truncated".into());
        }
        let live_fallback = self
            .streams
            .get(&rec.stream_canonical)
            .and_then(|s| s.live.as_ref())
            .map(|live| {
                let mut merged: Vec<&crate::audio::commands::TimedWord> = live
                    .live_words
                    .iter()
                    .chain(live.partial_words.iter())
                    .filter(|w| {
                        w.start_sample >= rec.record_start_sample
                            && w.end_sample <= actual_end
                            && w.end_sample > w.start_sample
                    })
                    .collect();
                merged.sort_by_key(|w| (w.start_sample, w.end_sample));
                merged.dedup_by(|a, b| a.start_sample == b.start_sample && a.text == b.text);
                let words: Vec<crate::db::WordRecord> = merged
                    .into_iter()
                    .map(|w| crate::db::WordRecord {
                        text: w.text.clone(),
                        start_ms: (w.start_sample - rec.record_start_sample) / 16,
                        end_ms: (w.end_sample - rec.record_start_sample) / 16,
                    })
                    .collect();
                let text = words
                    .iter()
                    .map(|w| w.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                (text, words)
            })
            .filter(|(t, _)| !t.trim().is_empty());
        let duration_ms = slice.mono.len() as u64 * 1000 / 16_000;
        if pre_error.is_none() && truncated {
            pre_error = Some(("recording_too_long".into(), "recording truncated".into()));
        }
        let meta = FinalizingMeta {
            prompt_id: rec.prompt_id.clone(),
            stream_canonical: rec.stream_canonical.clone(),
            stream_id_display: rec.stream_id_display.clone(),
            target_client_id: rec.target_client_id.clone(),
            target_zone: rec.target_zone.clone(),
            target_reason: rec.target_reason.clone(),
            source_kind: rec.source_kind,
            source_id: rec.source_id.clone(),
            activation: rec.activation,
            language: rec.language.clone(),
            record_start_sample: rec.record_start_sample,
            record_end_sample: actual_end,
            started_at_ms: rec.started_at_ms,
            duration_ms,
            truncated,
            pre_error: pre_error.clone(),
            warnings: Vec::new(),
            trim_warnings,
            live_fallback,
            archive_upload_expected: matches!(
                rec.source_kind,
                SourceKind::MacMic | SourceKind::WinMic
            ),
            started_by_name: rec.started_by.name().to_string(),
            start_phrase_span: rec.start_phrase_span,
            stop_phrase_span: rec.stop_phrase_span,
            auto_enter: rec.auto_enter,
        };
        Some((meta, slice, pre_error, warnings))
    }

    fn begin_finalize(
        &mut self,
        pre_error: Option<(String, String)>,
        truncated: bool,
        record_end_raw: u64,
        extra_warnings: Vec<String>,
        now_c: u64,
        _now_w: u64,
    ) {
        let Some((meta, slice, pre_error, warnings)) =
            self.prepare_finalize(pre_error, truncated, record_end_raw, extra_warnings)
        else {
            return;
        };
        if self.command_stop_deadline_prompt.as_deref() == Some(meta.prompt_id.as_str()) {
            self.command_stop_deadline_clock = None;
            self.command_stop_deadline_prompt = None;
        }
        let _ = self.command_fsm.handle(&CommandEvent::FinalizeStarted);
        if let Some(sm) = self.streams.get_mut(&meta.stream_canonical)
            && let Some(live) = sm.live.as_mut()
        {
            live.cmd_cursor_sample = live.cmd_cursor_sample.max(meta.record_end_sample);
            live.matcher.reset();
            live.start_floor_idx = live.live_words.len();
        }
        let stream_canonical = meta.stream_canonical.clone();
        self.finalizing.insert(meta.prompt_id.clone(), meta.clone());
        let cfg = self.cfg.clone();
        let db = self.db.clone();
        let archive = self.archive.clone();
        let asr = self.asr.clone();
        let cmd_tx = self.cmd_tx.clone();
        tokio::spawn(async move {
            let done = finalize::finalize_task(
                cfg, db, archive, asr, meta, slice, pre_error, warnings, false,
            )
            .await;
            let _ = cmd_tx.send(EngineCmd::FinalizeDone(Box::new(done))).await;
        });
        // remove fresh/suspended stream, or defer capture.stop on commands stream
        let action = self.streams.get(&stream_canonical).map(|s| {
            (
                s.activation != Activation::Commands || (s.suspended && !s.connected),
                s.deferred_stop_reason,
                s.connected,
                s.close_deadline_clock.is_none(),
                s.current_id.clone(),
                s.source.clone(),
            )
        });
        if let Some((remove_now, deferred, connected, deadline_none, current_id, src)) = action {
            if remove_now {
                self.remove_stream(&stream_canonical);
            } else if let Some(reason) = deferred
                && connected
                && deadline_none
            {
                let payload = CaptureStopPayload {
                    stream_id: current_id,
                    reason,
                };
                let _ = self.send_env_to_source(&src, &env("capture.stop", &payload));
                if let Some(sm) = self.streams.get_mut(&stream_canonical) {
                    sm.deferred_stop_reason = None;
                    sm.close_deadline_clock = Some(now_c + 500);
                }
                self.capture_cooldown_until.insert(src, now_c + 2000);
            }
        }
        self.broadcast_state();
        let _ = _now_w;
    }

    async fn cancel_active(&mut self, error_code: &str, now_w: u64) {
        self.command_stop_deadline_clock = None;
        self.command_stop_deadline_prompt = None;
        let _ = self.command_fsm.handle(&CommandEvent::Cancel);
        let Some(rec) = self.active_recording.take() else {
            return;
        };
        let now_c = self.clock_ms();
        let end_sample = rec.buffer.end_pos();
        let duration_ms = rec.buffer.len() as u64 * 1000 / 16_000;
        let _ = self
            .db
            .mark_prompt_cancelled(&rec.prompt_id, error_code, now_w);
        let cancel_action = self.streams.get(&rec.stream_canonical).map(|s| {
            (
                s.deferred_stop_reason,
                s.connected,
                s.close_deadline_clock.is_none(),
                s.current_id.clone(),
                s.source.clone(),
                s.suspended,
            )
        });
        if let Some((deferred, connected, deadline_none, current_id, src, suspended)) =
            cancel_action
        {
            if let Some(s) = self.streams.get_mut(&rec.stream_canonical)
                && let Some(live) = s.live.as_mut()
            {
                Self::advance_live_cursor_past_words(live);
                live.start_floor_idx = live.live_words.len();
                live.matcher.reset();
                live.partial_words.clear();
            }
            if let Some(reason) = deferred
                && connected
                && deadline_none
            {
                let payload = CaptureStopPayload {
                    stream_id: current_id,
                    reason,
                };
                let _ = self.send_env_to_source(&src, &env("capture.stop", &payload));
                if let Some(s) = self.streams.get_mut(&rec.stream_canonical) {
                    s.deferred_stop_reason = None;
                    s.close_deadline_clock = Some(now_c + 500);
                }
                self.capture_cooldown_until.insert(src, now_c + 2000);
            }
            if suspended {
                self.remove_stream(&rec.stream_canonical);
            }
        }
        let payload = RecordingFinalizedPayload {
            prompt_id: rec.prompt_id.clone(),
            status: PromptStatus::Cancelled,
            truncated: rec.truncated,
            delivery_status: DeliveryStatus::NotRequired,
            transcript_id: None,
            text: None,
            language: rec.language.clone(),
            duration_ms,
            stream_id: rec.stream_id_display.clone(),
            record_start_sample: Some(rec.record_start_sample),
            record_end_sample: Some(end_sample),
            usage: Some(Usage {
                recording_ms: duration_ms,
                asr_audio_ms: rec.buffer.len() as u64 * 1000 / 16_000,
            }),
            archived: false,
            archive_upload_expected: false,
            error: Some(ErrorDetail::new(error_code, error_code)),
        };
        self.broadcast_both(&env("recording.finalized", &payload));
        self.broadcast_state();
    }

    fn handle_client_error(&mut self, source: SourceKey, payload: ErrorPayload) {
        tracing::warn!(
            kind = ?source.kind,
            id = %source.id,
            code = %payload.code,
            "source reported error"
        );
        let source_unavailable = match source.kind {
            SourceKind::Puck => payload.code == "audio_unavailable" || payload.code == "muted",
            _ => payload.code == "mic_unavailable",
        };
        if source_unavailable {
            let now_c = self.clock_ms();
            if let Some(req) = self.capture_requests.remove(&source) {
                self.cancelled_captures.insert(req.stream_id, now_c + 2000);
            }
            self.source_unavailable_until.insert(source, now_c + 5000);
            self.reconcile_capture(now_c);
            self.broadcast_state();
        }
    }

    async fn handle_cancel(&mut self, _source: SourceKey, payload: CancelPayload) {
        let now_w = now_ms();
        match &payload.prompt_id {
            Some(pid) => {
                if self
                    .active_recording
                    .as_ref()
                    .map(|r| &r.prompt_id == pid)
                    .unwrap_or(false)
                {
                    self.cancel_active("recording_cancelled", now_w).await;
                }
            }
            None => {
                if self.active_recording.is_some() {
                    self.cancel_active("recording_cancelled", now_w).await;
                }
            }
        }
    }

    fn handle_frame(
        &mut self,
        source: SourceKey,
        stream_id: String,
        header: AudioFrameHeader,
        pcm: Vec<i16>,
    ) {
        let now_c = self.clock_ms();
        let Some(cid) = self.resolve_stream_id(&stream_id) else {
            return;
        };
        let mut finalize_action: Option<FinalizeAction> = None;
        let max_prompt_samples = self.cfg.dictation.max_prompt_ms * 16;
        {
            let Some(stream) = self.streams.get_mut(&cid) else {
                return;
            };
            if stream.source != source || !stream.connected {
                return;
            }
            let channels = stream.channels;
            if header.channels != channels {
                return;
            }
            if !pcm.len().is_multiple_of(channels as usize) {
                return;
            }
            let samples_per_ch = pcm.len() / channels as usize;
            let max_gap = self.cfg.audio.max_stream_gap_ms * 16;
            let fp = stream.timeline.process(
                header.first_sample,
                header.seq,
                header.flags,
                samples_per_ch,
                max_gap,
            );
            if fp.skip {
                return;
            }
            let gap = fp.silence_before;
            if gap > 0 {
                stream.ring.insert_silence(gap);
                if let Some(live) = stream.live.as_mut() {
                    live.feed.mark_restart();
                    live.session_started_clock_ms = now_c;
                }
            }
            let lead = fp.trimmed_lead as usize;
            let trimmed_pcm: &[i16] = if lead > 0 && lead * channels as usize <= pcm.len() {
                &pcm[lead * channels as usize..]
            } else {
                &pcm
            };
            let (mono, raw_stereo): (Vec<f32>, Option<Vec<i16>>) = if channels == 2 {
                let stereo_trimmed = trimmed_pcm;
                let m = stream.beamformer.process_stereo_i16(stereo_trimmed);
                (m, Some(stereo_trimmed.to_vec()))
            } else {
                let m = stream.beamformer.process_mono_i16(trimmed_pcm);
                (m, None)
            };
            let sample_len = mono.len() as u64;
            stream.ring.push(&mono, raw_stereo.as_deref(), fp.pos);
            if let Some(live) = &stream.live {
                live.feed.push(fp.pos, mono.clone());
            }
            stream.last_frame_clock_ms = now_c;
            let rms = if mono.is_empty() {
                0.0
            } else {
                (mono.iter().map(|x| x * x).sum::<f32>() / mono.len() as f32).sqrt()
            };
            if rms > 0.004 {
                stream.last_speech_clock_ms = now_c;
            }
            if fp.discontinuity
                && let Some(rec) = self.active_recording.as_mut()
                && rec.stream_canonical == cid
            {
                rec.buffer.mark_discontinuity(fp.pos);
            }
            // append to active recording buffer if this stream owns it
            let mut active_post_check: Option<(bool, u64, Vec<String>)> = None;
            if let Some(rec) = self.active_recording.as_mut()
                && rec.stream_canonical == cid
            {
                if rms > 0.004 {
                    rec.last_speech_sample = Some(fp.pos + sample_len);
                }
                if gap > 0 {
                    rec.buffer.append_silence(gap);
                }
                rec.buffer.append(&mono, raw_stereo.as_deref(), fp.pos);
                if rec.buffer.is_full()
                    || rec.record_start_sample + max_prompt_samples <= fp.pos + sample_len
                {
                    let limit_end = rec
                        .record_start_sample
                        .saturating_add(max_prompt_samples)
                        .min(rec.buffer.end_pos());
                    finalize_action = Some((
                        Some((
                            "recording_too_long".into(),
                            "recording reached max_prompt_ms".into(),
                        )),
                        true,
                        limit_end,
                        vec!["recording_too_long".into()],
                    ));
                    rec.truncated = true;
                } else if let Some(end_target) = rec.pending_end_sample
                    && fp.pos + sample_len >= end_target
                {
                    active_post_check = Some((false, end_target, Vec::new()));
                }
                let _ = active_post_check;
            }
            if finalize_action.is_none()
                && let Some((_, end_target, _)) = active_post_check
            {
                finalize_action = Some((None, false, end_target, Vec::new()));
            }
            let _ = samples_per_ch;
        }
        if let Some((pre_err, truncated, end, warnings)) = finalize_action {
            let now_w = now_ms();
            self.begin_finalize(pre_err, truncated, end, warnings, now_c, now_w);
        }
    }

    fn handle_button_inner(&mut self, source: SourceKey, payload: ButtonPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        if source.kind == SourceKind::Puck {
            let (muted, power) = self
                .pucks
                .get(&source.id)
                .map(|p| (p.muted, p.power_source))
                .unwrap_or((false, PowerSource::Battery));
            if muted {
                return;
            }
            let _ = power;
        }
        let canonical = self
            .streams
            .values()
            .filter(|s| {
                s.source == source
                    && s.activation == Activation::Commands
                    && s.connected
                    && !s.passive_button
            })
            .max_by_key(|s| s.created_clock_ms)
            .map(|s| s.canonical_id.clone());
        let Some(cid) = canonical else {
            return;
        };
        match payload.action {
            ButtonAction::Tap => {
                let is_override_here = self
                    .active_recording
                    .as_ref()
                    .map(|r| r.stream_canonical == cid && r.started_by == StartedBy::ButtonOverride)
                    .unwrap_or(false);
                if is_override_here {
                    let trigger_up = self
                        .streams
                        .get(&cid)
                        .map(|s| s.timeline.last_pos_end())
                        .unwrap_or(0);
                    let end = trigger_up + self.cfg.dictation.tail_grace_ms * 16;
                    if let Some(rec) = self.active_recording.as_mut() {
                        rec.pending_end_sample = Some(end);
                    }
                } else if self.active_recording.is_none() {
                    if let Err(err) = self.start_override(&cid, payload.press_id, now_c, now_w) {
                        self.send_error_to_source(&source, &err);
                    } else {
                        self.broadcast_state();
                    }
                }
            }
            ButtonAction::Down => {
                let is_override_here = self
                    .active_recording
                    .as_ref()
                    .map(|r| r.stream_canonical == cid && r.started_by == StartedBy::ButtonOverride)
                    .unwrap_or(false);
                if is_override_here {
                    let trigger_up = self
                        .streams
                        .get(&cid)
                        .map(|s| s.timeline.last_pos_end())
                        .unwrap_or(0);
                    let end = trigger_up + self.cfg.dictation.tail_grace_ms * 16;
                    if let Some(rec) = self.active_recording.as_mut() {
                        rec.pending_end_sample = Some(end);
                    }
                } else if self.active_recording.is_none() {
                    if let Err(err) = self.start_override(&cid, payload.press_id, now_c, now_w) {
                        self.send_error_to_source(&source, &err);
                    } else {
                        self.broadcast_state();
                    }
                }
            }
            ButtonAction::Up => {
                if payload.gesture == Some(voiceinput_protocol::msg::ButtonGesture::Toggle) {
                    return;
                }
                let matches = self
                    .active_recording
                    .as_ref()
                    .map(|r| {
                        r.stream_canonical == cid
                            && r.started_by == StartedBy::ButtonOverride
                            && (r.press_id.is_none() || r.press_id == payload.press_id)
                    })
                    .unwrap_or(false);
                if matches {
                    let trigger_up = self
                        .streams
                        .get(&cid)
                        .map(|s| s.timeline.last_pos_end())
                        .unwrap_or(0);
                    let end = trigger_up + self.cfg.dictation.tail_grace_ms * 16;
                    if let Some(rec) = self.active_recording.as_mut() {
                        rec.pending_end_sample = Some(end);
                    }
                }
            }
        }
    }

    async fn handle_button(&mut self, source: SourceKey, payload: ButtonPayload) {
        self.handle_button_inner(source, payload);
    }

    async fn handle_audio_end(&mut self, source: SourceKey, payload: AudioEndPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let Some(cid) = self.resolve_stream_id(&payload.stream_id) else {
            return;
        };
        let Some(s) = self.streams.get(&cid) else {
            return;
        };
        if s.source != source {
            return;
        }
        let is_rec_stream = self
            .active_recording
            .as_ref()
            .map(|r| r.stream_canonical == cid)
            .unwrap_or(false);
        let activation = s.activation;
        let passive = s.passive_button;
        if is_rec_stream {
            let (started_by, is_suspended) = self
                .active_recording
                .as_ref()
                .map(|r| (r.started_by, r.source_lost))
                .unwrap_or((StartedBy::Commands, false));
            let _ = (started_by, is_suspended);
            let end = self
                .streams
                .get(&cid)
                .map(|s| s.timeline.last_pos_end())
                .unwrap_or(0);
            let buffer_end = self
                .active_recording
                .as_ref()
                .map(|r| r.buffer.end_pos())
                .unwrap_or(0);
            match payload.reason {
                AudioEndReason::Cancelled => {
                    self.cancel_active("recording_cancelled", now_w).await;
                    return;
                }
                AudioEndReason::ButtonReleased | AudioEndReason::HotkeyReleased => {
                    if let Some(rec) = self.active_recording.as_mut()
                        && rec.started_by == StartedBy::Fresh
                    {
                        rec.pending_finalize_at_clock =
                            Some(now_c + self.cfg.dictation.tail_grace_ms);
                        rec.truncated = false;
                    }
                    if let Some(sm) = self.streams.get_mut(&cid) {
                        sm.connected = false;
                        sm.suspended = false;
                    }
                    self.refresh_capturing(&source);
                    return;
                }
                AudioEndReason::Error
                | AudioEndReason::Sleep
                | AudioEndReason::Muted
                | AudioEndReason::TargetChanged => {
                    let pre = Some((
                        "source_lost".to_string(),
                        format!("stream ended: {:?}", payload.reason),
                    ));
                    let end_use = buffer_end.max(end);
                    self.begin_finalize(
                        pre,
                        true,
                        end_use,
                        vec!["source_lost".into()],
                        now_c,
                        now_w,
                    );
                    let _ = self.remove_stream(&cid);
                    self.capture_cooldown_until
                        .insert(source.clone(), now_c + 3000);
                    self.broadcast_state();
                    return;
                }
                AudioEndReason::ServerRequest => {
                    if activation == Activation::Commands {
                        // finalize available audio normally, then close stream
                        self.begin_finalize(None, false, buffer_end.max(end), vec![], now_c, now_w);
                        let _ = self.remove_stream(&cid);
                        self.capture_cooldown_until
                            .insert(source.clone(), now_c + 2000);
                        self.broadcast_state();
                        return;
                    } else {
                        if let Some(rec) = self.active_recording.as_mut()
                            && rec.started_by == StartedBy::Fresh
                        {
                            rec.pending_finalize_at_clock =
                                Some(now_c + self.cfg.dictation.tail_grace_ms);
                        }
                        if let Some(sm) = self.streams.get_mut(&cid) {
                            sm.connected = false;
                        }
                        self.refresh_capturing(&source);
                        return;
                    }
                }
            }
        }
        // no active recording on this stream (or passive)
        let was_commands = activation == Activation::Commands && !passive;
        let _ = self.remove_stream(&cid);
        if was_commands {
            self.capture_cooldown_until
                .insert(source.clone(), now_c + 2000);
        }
        self.cancelled_captures.remove(&payload.stream_id);
        self.reconcile_capture(now_c);
        self.broadcast_state();
    }

    async fn handle_battery(&mut self, device_id: String, battery: BatteryState) {
        let now_w = now_ms();
        let now_c = self.clock_ms();
        let mut power_changed = false;
        if let Some(p) = self.pucks.get_mut(&device_id) {
            p.battery_percent = Some(battery.percent);
            p.charging = battery.charging;
            p.voltage_mv = battery.voltage_mv;
            p.last_seen_ms = now_w;
            if let Some(ps) = battery.power_source
                && p.power_source != ps
            {
                p.power_source = ps;
                power_changed = true;
            }
        }
        let key = SourceKey {
            kind: SourceKind::Puck,
            id: device_id,
        };
        self.source_unavailable_until.remove(&key);
        self.capture_cooldown_until.remove(&key);
        if power_changed {
            self.recompute_routing(now_c);
            self.reconcile_capture(now_c);
            self.broadcast_state();
        }
    }

    async fn handle_zone_set(&mut self, device_id: String, payload: ZoneSetPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        if let Some(p) = self.pucks.get_mut(&device_id) {
            p.zone = payload.zone.clone();
            p.last_seen_ms = now_w;
        } else {
            return;
        }
        let _ = self.db.update_puck_zone(&device_id, &payload.zone, now_w);
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.on_puck_zone(
            &device_id,
            &payload.zone,
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        self.apply_route_outcome(&outcome);
        self.reconcile_capture(now_c);
        let target_online = self
            .current_target
            .client_id
            .as_ref()
            .map(|id| self.clients.get(id).map(|c| c.online).unwrap_or(false))
            .unwrap_or(false);
        let zu = voiceinput_protocol::msg::ZoneUpdatedPayload {
            zone: payload.zone.clone(),
            target_client_id: self.current_target.client_id.clone(),
            target_online,
            pinned: self.routing.is_pinned(),
        };
        let src = SourceKey {
            kind: SourceKind::Puck,
            id: device_id,
        };
        let _ = self.send_env_to_source(&src, &env("zone.updated", &zu));
        self.broadcast_state();
    }

    async fn handle_mute_set(&mut self, device_id: String, payload: MuteSetPayload) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        if let Some(p) = self.pucks.get_mut(&device_id) {
            p.muted = payload.muted;
            p.last_seen_ms = now_w;
        } else {
            return;
        }
        let _ = self.db.set_puck_muted(&device_id, payload.muted, now_w);
        self.recompute_routing(now_c);
        self.reconcile_capture(now_c);
        self.rotate_live_sessions(now_c);
        self.broadcast_state();
    }

    async fn handle_bad_frame_limit(&mut self, source: SourceKey, stream_id: String) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let Some(cid) = self.resolve_stream_id(&stream_id) else {
            return;
        };
        let is_rec = self
            .active_recording
            .as_ref()
            .map(|r| r.stream_canonical == cid)
            .unwrap_or(false);
        if is_rec {
            let end = self
                .active_recording
                .as_ref()
                .map(|r| r.buffer.end_pos())
                .unwrap_or(0);
            self.begin_finalize(
                Some(("bad_frame".into(), "stream closed after bad frames".into())),
                true,
                end,
                vec!["bad_frame".into()],
                now_c,
                now_w,
            );
        }
        let _ = self.remove_stream(&cid);
        self.capture_cooldown_until.insert(source, now_c + 2000);
        self.reconcile_capture(now_c);
        self.broadcast_state();
    }

    async fn handle_client_disconnected(&mut self, client_id: String, conn_id: u64) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let current_conn = self.clients.get(&client_id).and_then(|c| c.conn_id);
        if current_conn != Some(conn_id) {
            return;
        }
        let source_kind = match self.clients.get(&client_id) {
            Some(c) => c.source_kind(),
            None => return,
        };
        let key = SourceKey {
            kind: source_kind,
            id: client_id.clone(),
        };
        if let Some(c) = self.clients.get_mut(&client_id) {
            c.online = false;
            c.conn_id = None;
            c.tx = None;
            c.capturing = false;
            c.idle_ms = None;
            c.last_seen_ms = now_w;
        }
        self.detach_source_streams(&key, now_c);
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let outcome = self.routing.on_client_offline(
            &client_id,
            &self.cfg.routing,
            &self.cfg.dictation,
            &clients_v,
            &pucks_v,
            now_c,
        );
        self.apply_route_outcome(&outcome);
        self.reconcile_capture(now_c);
        self.broadcast_state();
    }

    async fn handle_puck_disconnected(&mut self, device_id: String, conn_id: u64) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        let current_conn = self.pucks.get(&device_id).and_then(|p| p.conn_id);
        if current_conn != Some(conn_id) {
            return;
        }
        let key = SourceKey {
            kind: SourceKind::Puck,
            id: device_id.clone(),
        };
        if let Some(p) = self.pucks.get_mut(&device_id) {
            p.online = false;
            p.conn_id = None;
            p.tx = None;
            p.capturing = false;
            p.last_seen_ms = now_w;
        }
        self.detach_source_streams(&key, now_c);
        self.recompute_routing(now_c);
        self.reconcile_capture(now_c);
        self.rotate_live_sessions(now_c);
        self.broadcast_state();
    }

    async fn handle_text_ack(&mut self, client_id: String, payload: TextAckPayload) {
        let _ = client_id;
        let now_w = now_ms();
        self.pending_deliveries.remove(&payload.prompt_id);
        let (status, error) = if payload.ok {
            (DeliveryStatus::Delivered, None)
        } else {
            (
                DeliveryStatus::Failed,
                Some(
                    payload
                        .error
                        .clone()
                        .unwrap_or_else(|| "client_error".into()),
                ),
            )
        };
        let _ = self.db.update_delivery(
            &payload.prompt_id,
            status,
            error.as_deref(),
            payload.method.as_deref(),
            if payload.ok { Some(now_w) } else { None },
            now_w,
        );
    }

    async fn handle_delivery_timeout(&mut self, prompt_id: &str) {
        if self.pending_deliveries.remove(prompt_id).is_some() {
            let now_w = now_ms();
            tracing::warn!(prompt_id, "text.ack timeout; marking delivery unknown");
            let _ = self.db.update_delivery(
                prompt_id,
                DeliveryStatus::Unknown,
                Some("delivery_ack_timeout"),
                None,
                None,
                now_w,
            );
        }
    }

    async fn handle_finalize_done(&mut self, done: FinalizeDone) {
        let FinalizeDone { meta, outcome } = done;
        let _ = self.command_fsm.handle(&CommandEvent::FinalizeDone);
        if self.command_stop_deadline_prompt.as_deref() == Some(meta.prompt_id.as_str()) {
            self.command_stop_deadline_clock = None;
            self.command_stop_deadline_prompt = None;
        }
        let now_w = now_ms();
        let now_c = self.clock_ms();
        self.finalizing.remove(&meta.prompt_id);
        let mut delivery = DeliveryStatus::NotRequired;
        let mut delivery_error: Option<String> = None;
        let mut send_text_now = false;
        if outcome.status == PromptStatus::Ready
            && outcome
                .text
                .as_deref()
                .map(|t| !t.trim().is_empty())
                .unwrap_or(false)
        {
            if let Some(tid) = &meta.target_client_id {
                if self.client_tx_open(tid) {
                    delivery = DeliveryStatus::Pending;
                    send_text_now = true;
                } else {
                    delivery = DeliveryStatus::Failed;
                    delivery_error = Some("target_offline".into());
                }
            } else {
                delivery = DeliveryStatus::NoTarget;
                delivery_error = Some("no_target".into());
            }
        }
        if delivery != outcome.delivery_provisional || delivery_error.is_some() {
            let _ = self.db.update_delivery(
                &meta.prompt_id,
                delivery,
                delivery_error.as_deref(),
                None,
                None,
                now_w,
            );
        }
        let payload = RecordingFinalizedPayload {
            prompt_id: meta.prompt_id.clone(),
            status: outcome.status,
            truncated: meta.truncated,
            delivery_status: delivery,
            transcript_id: outcome.transcript_id.clone(),
            text: outcome.text.clone(),
            language: outcome.language.clone(),
            duration_ms: outcome.duration_ms,
            stream_id: meta.stream_id_display.clone(),
            record_start_sample: Some(meta.record_start_sample),
            record_end_sample: Some(meta.record_end_sample),
            usage: Some(Usage {
                recording_ms: outcome.duration_ms,
                asr_audio_ms: outcome.duration_ms,
            }),
            archived: outcome.archived,
            archive_upload_expected: outcome.archive_upload_expected,
            error: outcome.error.clone(),
        };
        self.broadcast_both(&env("recording.finalized", &payload));
        if send_text_now && let (Some(tid), Some(text)) = (&meta.target_client_id, &outcome.text) {
            let text_payload = TextPayload {
                prompt_id: meta.prompt_id.clone(),
                transcript_id: outcome.transcript_id.clone(),
                text: text.clone(),
                language: outcome.language.clone(),
                final_: true,
                inject: true,
                mode: "paste".into(),
                created_at_ms: outcome.ended_at_ms,
                auto_enter: meta.auto_enter,
            };
            let sent = self.send_env_to_client(tid, &env("text", &text_payload));
            if sent {
                self.pending_deliveries
                    .insert(meta.prompt_id.clone(), PendingDelivery);
                let prompt_id = meta.prompt_id.clone();
                let cmd_tx = self.cmd_tx.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                    let _ = cmd_tx.send(EngineCmd::DeliveryTimeout { prompt_id }).await;
                });
            } else {
                let _ = self.db.update_delivery(
                    &meta.prompt_id,
                    DeliveryStatus::Failed,
                    Some("target_offline"),
                    None,
                    None,
                    now_ms(),
                );
            }
        }
        // finish stream cleanup: remove fresh/suspended streams, send deferred stop for commands
        let still_recording_here = self
            .active_recording
            .as_ref()
            .map(|r| r.stream_canonical == meta.stream_canonical)
            .unwrap_or(false);
        if !still_recording_here {
            let info = self.streams.get(&meta.stream_canonical).map(|s| {
                (
                    s.activation,
                    s.suspended,
                    s.connected,
                    s.deferred_stop_reason,
                    s.close_deadline_clock.is_none(),
                    s.current_id.clone(),
                    s.source.clone(),
                )
            });
            if let Some((
                activation,
                suspended,
                connected,
                deferred,
                deadline_none,
                current_id,
                src,
            )) = info
            {
                if activation != Activation::Commands || (suspended && !connected) {
                    self.remove_stream(&meta.stream_canonical);
                } else if let Some(reason) = deferred
                    && connected
                    && deadline_none
                {
                    let stop = CaptureStopPayload {
                        stream_id: current_id,
                        reason,
                    };
                    let _ = self.send_env_to_source(&src, &env("capture.stop", &stop));
                    if let Some(s) = self.streams.get_mut(&meta.stream_canonical) {
                        s.deferred_stop_reason = None;
                        s.close_deadline_clock = Some(now_c + 500);
                    }
                    self.capture_cooldown_until.insert(src, now_c + 2000);
                }
            }
        }
        self.broadcast_state();
    }

    fn live_session_rotation_due(
        now_c: u64,
        session_started_clock_ms: u64,
        last_speech_clock_ms: u64,
        session_rotate_ms: u64,
        silence_rotate_ms: u64,
    ) -> bool {
        let age = now_c.saturating_sub(session_started_clock_ms);
        if session_rotate_ms > 0 && age >= session_rotate_ms {
            return true;
        }
        silence_rotate_ms > 0
            && age >= silence_rotate_ms
            && now_c.saturating_sub(last_speech_clock_ms) >= silence_rotate_ms
    }

    /// Rotate long-lived live ASR sessions (plan server/02-asr-engine §3.2): persistent
    /// StreamingSession accumulates a cumulative transcript and remapping cost grows
    /// unboundedly, slowing/blocking live preview and commands. Rotate by age or silence
    /// while the stream is idle so no active dictation words are split.
    fn rotate_live_sessions(&mut self, now_c: u64) {
        let session_rotate_ms = self.cfg.asr.session_rotate_ms;
        let silence_rotate_ms = self.cfg.asr.silence_rotate_ms;
        if session_rotate_ms == 0 && silence_rotate_ms == 0 {
            return;
        }
        let mut due: Vec<String> = Vec::new();
        for (cid, stream) in &self.streams {
            let Some(live) = &stream.live else {
                continue;
            };
            if !Self::live_session_rotation_due(
                now_c,
                live.session_started_clock_ms,
                stream.last_speech_clock_ms,
                session_rotate_ms,
                silence_rotate_ms,
            ) {
                continue;
            }
            let recording_on_stream = self
                .active_recording
                .as_ref()
                .map(|r| r.stream_canonical == *cid)
                .unwrap_or(false);
            let commands_busy =
                stream.activation == Activation::Commands && !self.command_fsm.in_idle();
            if recording_on_stream || commands_busy {
                continue;
            }
            due.push(cid.clone());
        }
        for cid in due {
            if let Some(stream) = self.streams.get_mut(&cid)
                && let Some(live) = stream.live.as_mut()
            {
                live.feed.mark_restart();
                live.session_started_clock_ms = now_c;
                tracing::debug!(stream = %cid, "rotating live asr session");
            }
        }
    }

    fn handle_tick_sync(&mut self, now_c: u64, now_w: u64) {
        // auto-enter suffix grace window for "конец промпта (и ввод)"
        if self.command_fsm.in_stopping()
            && self
                .command_stop_deadline_clock
                .map(|d| now_c >= d)
                .unwrap_or(false)
        {
            self.command_stop_deadline_clock = None;
            self.command_stop_deadline_prompt = None;
            tracing::info!("commands auto-enter grace elapsed; finalize without enter");
            let effect = self.command_fsm.handle(&CommandEvent::StopGraceElapsed);
            if let Some(CommandEffect::Finalize { phrase, auto_enter }) = effect {
                self.finalize_commands_stop(&phrase, auto_enter, now_c, now_w);
            }
        }
        // pending capture request timeout (800 ms)
        let expired: Vec<SourceKey> = self
            .capture_requests
            .iter()
            .filter(|(_, r)| now_c.saturating_sub(r.issued_clock_ms) > 800)
            .map(|(k, _)| k.clone())
            .collect();
        let mut any_expired = false;
        for key in expired {
            if let Some(req) = self.capture_requests.remove(&key) {
                self.cancelled_captures.insert(req.stream_id, now_c + 2000);
                self.source_unavailable_until
                    .insert(key.clone(), now_c + 5000);
                tracing::warn!(kind = ?key.kind, id = %key.id, "capture.start timeout; fallback");
                any_expired = true;
            }
        }
        self.cancelled_captures.retain(|_, exp| *exp > now_c);
        // close deadlines
        let to_close: Vec<String> = self
            .streams
            .iter()
            .filter(|(cid, s)| {
                s.close_deadline_clock.map(|d| d <= now_c).unwrap_or(false)
                    && !self.active_recording_stream(cid)
            })
            .map(|(cid, _)| cid.clone())
            .collect();
        for cid in to_close {
            if let Some(s) = self.remove_stream(&cid) {
                self.capture_cooldown_until.insert(s.source, now_c + 2000);
            }
        }
        let watchdog_ms = self.cfg.audio.max_stream_gap_ms.max(1500);
        let stale_streams: Vec<String> = self
            .streams
            .iter()
            .filter(|(cid, s)| {
                s.connected
                    && self
                        .active_recording
                        .as_ref()
                        .map(|r| &r.stream_canonical == *cid)
                        .unwrap_or(false)
                    && now_c.saturating_sub(s.last_frame_clock_ms) > watchdog_ms
            })
            .map(|(cid, _)| cid.clone())
            .collect();
        for cid in stale_streams {
            let end = self
                .active_recording
                .as_ref()
                .map(|r| r.buffer.end_pos())
                .unwrap_or(0);
            let _ = cid;
            self.begin_finalize(
                Some(("source_lost".into(), "audio frame watchdog expired".into())),
                true,
                end,
                vec!["source_lost".into(), "frame_watchdog".into()],
                now_c,
                now_w,
            );
        }
        // active recording deadlines
        let mut finalize_now: Option<FinalizeAction> = None;
        let max_prompt_samples = self.cfg.dictation.max_prompt_ms * 16;
        if let Some(rec) = self.active_recording.as_ref() {
            if rec.source_lost
                && rec
                    .source_lost_deadline_clock
                    .map(|d| d <= now_c)
                    .unwrap_or(false)
            {
                finalize_now = Some((
                    Some(("source_lost".into(), "source lost grace expired".into())),
                    true,
                    rec.buffer.end_pos(),
                    vec!["source_lost".into()],
                ));
            } else if rec
                .pending_finalize_at_clock
                .map(|d| d <= now_c)
                .unwrap_or(false)
            {
                finalize_now = Some((None, false, rec.buffer.end_pos(), Vec::new()));
            } else if let Some(end) = rec.pending_end_sample {
                let last_pos = self
                    .streams
                    .get(&rec.stream_canonical)
                    .map(|s| s.timeline.last_pos_end())
                    .unwrap_or(rec.buffer.end_pos());
                if last_pos >= end {
                    finalize_now = Some((None, false, end, Vec::new()));
                }
            } else if !rec.source_lost
                && rec.started_by == StartedBy::Commands
                && now_c.saturating_sub(rec.last_speech_clock_ms)
                    >= self.cfg.dictation.auto_stop_on_silence_ms
            {
                let last_pos = self
                    .streams
                    .get(&rec.stream_canonical)
                    .map(|s| s.timeline.last_pos_end())
                    .unwrap_or(rec.buffer.end_pos());
                let speech_end = rec.last_speech_sample.unwrap_or(rec.record_start_sample);
                let end = speech_end
                    .saturating_add(500 * 16)
                    .min(last_pos)
                    .max(rec.record_start_sample + 1600)
                    .min(rec.buffer.end_pos());
                finalize_now = Some((None, false, end, vec!["auto_stop_silence".into()]));
            } else if !rec.source_lost
                && rec.buffer.end_pos().saturating_sub(rec.record_start_sample)
                >= max_prompt_samples
            {
                let end = rec
                    .record_start_sample
                    .saturating_add(max_prompt_samples)
                    .min(rec.buffer.end_pos());
                finalize_now = Some((
                    Some((
                        "recording_too_long".into(),
                        "recording reached max_prompt_ms".into(),
                    )),
                    true,
                    end,
                    vec!["recording_too_long".into()],
                ));
            }
        }
        if let Some((pre, trunc, end, warns)) = finalize_now {
            self.begin_finalize(pre, trunc, end, warns, now_c, now_w);
        }
        if any_expired {
            self.reconcile_capture(now_c);
        }
        self.recompute_routing(now_c);
        self.reconcile_capture(now_c);
        self.rotate_live_sessions(now_c);
        self.broadcast_state();
        if now_c.saturating_sub(self.last_retention_clock) >= 3_600_000 {
            self.last_retention_clock = now_c;
            let cfg = self.cfg.clone();
            let paths = self.paths.clone();
            let db = self.db.clone();
            tokio::task::spawn_blocking(move || {
                let report = crate::archive::retention::run_retention(&cfg, &paths, &db);
                tracing::info!(?report, "retention pass completed");
            });
        }
    }

    async fn handle_tick(&mut self) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        self.handle_tick_sync(now_c, now_w);
    }

    async fn handle_asr_events(
        &mut self,
        canonical: &str,
        generation: u64,
        session_base: u64,
        events: Vec<AsrEvent>,
    ) {
        let now_c = self.clock_ms();
        let now_w = now_ms();
        for ev in events {
            if !self.streams.contains_key(canonical) {
                break;
            }
            let actions =
                self.process_asr_event(canonical, generation, session_base, ev, now_c, now_w);
            for act in actions {
                self.apply_asr_action(act, now_c, now_w).await;
                if !self.streams.contains_key(canonical) {
                    break;
                }
            }
        }
    }

    fn live_command_slice(live: &LiveState) -> Vec<TimedWord> {
        let cursor = live.cmd_cursor_sample;
        let mut out: Vec<TimedWord> = live
            .live_words
            .iter()
            .filter(|w| w.end_sample > cursor)
            .cloned()
            .collect();
        out.extend(
            live.partial_words
                .iter()
                .filter(|w| w.end_sample > cursor)
                .cloned(),
        );
        out
    }

    fn advance_live_cursor_past_words(live: &mut LiveState) {
        let max_end = live
            .live_words
            .iter()
            .chain(live.partial_words.iter())
            .map(|w| w.end_sample)
            .max()
            .unwrap_or(0);
        live.cmd_cursor_sample = live.cmd_cursor_sample.max(max_end);
    }

    fn process_asr_event(
        &mut self,
        canonical: &str,
        generation: u64,
        session_base: u64,
        ev: AsrEvent,
        now_c: u64,
        _now_w: u64,
    ) -> Vec<AsrAction> {
        let mut actions = Vec::new();
        let max_sample = self
            .streams
            .get(canonical)
            .map(|s| s.timeline.last_pos_end())
            .unwrap_or(0);
        let map_vec = |words: Vec<crate::asr::Word>| -> Vec<TimedWord> {
            words
                .into_iter()
                .map(|w| map_word(session_base, &w, max_sample))
                .collect()
        };
        let active_info = self.active_recording.as_ref().map(|r| {
            (
                r.stream_canonical.clone(),
                r.started_by,
                r.stop_search_from_idx,
                r.record_start_sample,
                r.prompt_id.clone(),
                r.target_client_id.clone(),
                r.language.clone(),
                r.start_phrase_span,
                r.stop_phrase_span,
            )
        });
        let puck_muted = self
            .streams
            .get(canonical)
            .map(|s| {
                s.source.kind == SourceKind::Puck
                    && self
                        .pucks
                        .get(&s.source.id)
                        .map(|p| p.muted)
                        .unwrap_or(false)
            })
            .unwrap_or(false);

        let detect_stop = self.command_fsm.in_recording();
        let detect_start = self.command_fsm.in_idle();
        let in_stopping = self.command_fsm.in_stopping();
        let pending_stop = self.command_fsm.pending_stop();
        let mut preview_text: Option<String> = None;
        let mut start_match: Option<PhraseMatch> = None;
        let mut stop_match: Option<PhraseMatch> = None;
        let mut auto_match: Option<PhraseMatch> = None;
        let mut last_word_end: Option<u64> = None;

        {
            let Some(stream) = self.streams.get_mut(canonical) else {
                return actions;
            };
            let Some(live) = stream.live.as_mut() else {
                return actions;
            };
            if live.generation != generation {
                return actions;
            }
            let is_commands = stream.activation == Activation::Commands && !stream.passive_button;
            if live.last_session_base != Some(session_base) {
                if live.last_session_base.is_some() && !live.partial_words.is_empty() {
                    let mut moved = std::mem::take(&mut live.partial_words);
                    live.live_words.append(&mut moved);
                }
                live.last_session_base = Some(session_base);
            }
            match ev {
                AsrEvent::Partial {
                    open,
                    tail,
                    preview_only,
                } => {
                    let mut words = map_vec(open);
                    words.extend(map_vec(tail));
                    if let Some(last) = words.last() {
                        last_word_end = Some(last.end_sample);
                    }
                    let nonempty = !words.is_empty();
                    live.partial_words = words;
                    if is_commands && !puck_muted && nonempty {
                        let slice = Self::live_command_slice(live);
                        // Авторитетные снимки (preview_only=false) двигают команды старт/стоп;
                        // дельты (preview_only=true) тоже проверяем на суффикс «и ввод»,
                        // иначе суффикс может прийти позже окна grace из-за каденса 260 мс.
                        if !preview_only {
                            if detect_stop {
                                if let Some(m) =
                                    live.matcher.detect(PhraseKind::Stop, &slice, false)
                                {
                                    stop_match = Some(m);
                                }
                            } else if detect_start
                                && let Some(m) =
                                    live.matcher.detect(PhraseKind::Start, &slice, false)
                            {
                                start_match = Some(m);
                            }
                        }
                        if in_stopping
                            && let Some(pending) = &pending_stop
                            && let Some((_, end)) = detect_auto_enter_suffix(
                                &slice,
                                pending.end_sample,
                                &self.auto_enter_suffixes,
                                self.cfg.dictation.command_fuzzy_max_distance,
                            )
                        {
                            let mut phrase = pending.clone();
                            phrase.auto_enter = true;
                            phrase.end_sample = end;
                            auto_match = Some(phrase);
                        }
                        if let Some(m) = stop_match.as_mut()
                            && !m.auto_enter
                            && let Some((_, end)) = detect_auto_enter_suffix(
                                &slice,
                                m.end_sample,
                                &self.auto_enter_suffixes,
                                self.cfg.dictation.command_fuzzy_max_distance,
                            )
                        {
                            m.auto_enter = true;
                            m.end_sample = end;
                        }
                    }
                    if self.cfg.dictation.preview_enabled
                        && nonempty
                        && let Some((act_canon, _, _, _, _, _, _, _, _)) = &active_info
                        && act_canon == canonical
                        && now_c.saturating_sub(live.last_preview_clock_ms) >= 200
                    {
                        live.last_preview_clock_ms = now_c;
                        let mut pwords: Vec<TimedWord> = Vec::new();
                        let mut commands_mode = false;
                        let mut start_span_v: Option<(u64, u64)> = None;
                        let mut stop_span_v: Option<(u64, u64)> = None;
                        if let Some((act_canon, started_by, _, rec_start, _, _, _, start_span, stop_span)) = &active_info
                            && act_canon == canonical
                        {
                            commands_mode = *started_by == StartedBy::Commands;
                            start_span_v = *start_span;
                            stop_span_v = *stop_span;
                            // Use words after the recording start sample (not array indices):
                            // cumulative live snapshots keep old command words and previous
                            // dictations, which must not leak into the current preview.
                            pwords.extend(
                                live.live_words
                                    .iter()
                                    .filter(|w| w.end_sample > *rec_start)
                                    .cloned(),
                            );
                            pwords.extend(
                                live.partial_words
                                    .iter()
                                    .filter(|w| w.end_sample > *rec_start)
                                    .cloned(),
                            );
                        }
                        if !pwords.is_empty() {
                            let asr_words: Vec<crate::asr::Word> = pwords
                                .iter()
                                .map(|w| crate::asr::Word {
                                    text: w.text.clone(),
                                    start_s: w.start_sample as f32 / 16_000.0,
                                    end_s: w.end_sample as f32 / 16_000.0,
                                })
                                .collect();
                            let raw = asr_words
                                .iter()
                                .map(|w| w.text.as_str())
                                .collect::<Vec<_>>()
                                .join(" ");
                            let span_ms = |sp: Option<(u64, u64)>| {
                                sp.map(|(a, b)| (a / 16, b / 16))
                            };
                            let s_span = if commands_mode { span_ms(start_span_v) } else { None };
                            let e_span = if commands_mode { span_ms(stop_span_v) } else { None };
                            let (clean, _) = crate::engine::finalize::clean_final_words(
                                &raw,
                                &asr_words,
                                &s_span,
                                &e_span,
                                &self.cfg.dictation.commands,
                                &self.cfg.dictation.all_stop_phrases(),
                                self.cfg.dictation.command_fuzzy_max_distance,
                            );
                            if !clean.trim().is_empty() {
                                preview_text = Some(clean);
                            }
                        }
                    }
                }
                AsrEvent::Commit { words } => {
                    let mapped = map_vec(words);
                    if let Some(last) = mapped.last() {
                        last_word_end = Some(last.end_sample);
                    }
                    let nonempty = !mapped.is_empty();
                    if nonempty {
                        stream.last_speech_clock_ms = now_c;
                    }
                    live.partial_words.clear();
                    live.live_words.extend(mapped);
                    if live.live_words.len() > 2000 {
                        let drain = 1000;
                        live.live_words.drain(..drain);
                        live.start_floor_idx = live.start_floor_idx.saturating_sub(drain);
                        if let Some(rec) = self.active_recording.as_mut()
                            && rec.stream_canonical == canonical
                        {
                            rec.stop_search_from_idx =
                                rec.stop_search_from_idx.saturating_sub(drain);
                        }
                    }
                    if is_commands && !puck_muted && nonempty {
                        let slice = Self::live_command_slice(live);
                        if detect_stop {
                            if let Some(m) = live.matcher.detect(PhraseKind::Stop, &slice, true) {
                                stop_match = Some(m);
                            }
                        } else if detect_start
                            && let Some(m) = live.matcher.detect(PhraseKind::Start, &slice, true)
                        {
                            start_match = Some(m);
                        }
                        if in_stopping
                            && let Some(pending) = &pending_stop
                            && let Some((_, end)) = detect_auto_enter_suffix(
                                &slice,
                                pending.end_sample,
                                &self.auto_enter_suffixes,
                                self.cfg.dictation.command_fuzzy_max_distance,
                            )
                        {
                            let mut phrase = pending.clone();
                            phrase.auto_enter = true;
                            phrase.end_sample = end;
                            auto_match = Some(phrase);
                        }
                        if let Some(m) = stop_match.as_mut()
                            && !m.auto_enter
                            && let Some((_, end)) = detect_auto_enter_suffix(
                                &slice,
                                m.end_sample,
                                &self.auto_enter_suffixes,
                                self.cfg.dictation.command_fuzzy_max_distance,
                            )
                        {
                            m.auto_enter = true;
                            m.end_sample = end;
                        }
                    }
                }
                AsrEvent::Replace { words } => {
                    let mapped = map_vec(words);
                    if let Some(last) = mapped.last() {
                        last_word_end = Some(last.end_sample);
                    }
                    live.partial_words = mapped;
                }
                AsrEvent::Eou { .. } => {
                    stream.last_speech_clock_ms = now_c;
                }
            }
        }
        if let Some(end_sample) = last_word_end
            && let Some(rec) = self.active_recording.as_mut()
            && rec.stream_canonical == canonical
        {
            let advanced = rec.last_speech_sample.map_or(true, |cur| end_sample > cur);
            rec.last_speech_sample = Some(
                rec.last_speech_sample
                    .map_or(end_sample, |current| current.max(end_sample)),
            );
            if advanced {
                rec.last_speech_clock_ms = now_c;
            }
        }
        let source_key = self.streams.get(canonical).map(|s| s.source.clone());
        if let Some(text) = preview_text
            && let Some((act_canon, _, _, _, pid, target, lang, _, _)) = &active_info
            && act_canon == canonical
        {
            actions.push(AsrAction::Preview {
                prompt_id: pid.clone(),
                text,
                language: lang.clone(),
                target_client_id: target.clone(),
                source: source_key,
            });
        }
        if let Some(m) = start_match {
            actions.push(AsrAction::StartCommands {
                canonical: canonical.to_string(),
                phrase: m,
            });
        }
        if let Some(m) = stop_match {
            actions.push(AsrAction::StopCommands {
                canonical: canonical.to_string(),
                phrase: m,
            });
        }
        if let Some(m) = auto_match {
            actions.push(AsrAction::AutoEnterConfirmed {
                canonical: canonical.to_string(),
                phrase: m,
            });
        }
        actions
    }

    fn finalize_commands_stop(
        &mut self,
        phrase: &PhraseMatch,
        auto_enter: bool,
        now_c: u64,
        now_w: u64,
    ) {
        tracing::info!(
            auto_enter,
            start_sample = phrase.start_sample,
            end_sample = phrase.end_sample,
            "commands stop finalized"
        );
        if self.command_stop_deadline_prompt.as_deref()
            == self.active_recording.as_ref().map(|r| r.prompt_id.as_str())
        {
            self.command_stop_deadline_clock = None;
            self.command_stop_deadline_prompt = None;
        }
        let end_guard = self.cfg.dictation.end_guard_ms as u64 * 16;
        let raw_end = phrase.start_sample.saturating_sub(end_guard);
        let mut end_opt = None;
        if let Some(rec) = self.active_recording.as_mut() {
            rec.stop_phrase_span = Some((phrase.start_sample, phrase.end_sample));
            rec.auto_enter = auto_enter;
            let min_end = rec.record_start_sample + 1600;
            let end = raw_end.max(min_end).min(rec.buffer.end_pos());
            end_opt = Some(end);
        }
        if let Some(end) = end_opt {
            self.begin_finalize(None, false, end, Vec::new(), now_c, now_w);
            self.broadcast_state();
        }
    }

    async fn apply_asr_action(&mut self, action: AsrAction, now_c: u64, now_w: u64) {
        match action {
            AsrAction::Preview {
                prompt_id,
                text,
                language,
                target_client_id,
                source,
            } => {
                let payload = PreviewPayload {
                    prompt_id,
                    text,
                    language,
                    revision: None,
                    stable_chars: None,
                    stable_words: None,
                };
                let e = env("preview", &payload);
                if let Some(tid) = target_client_id {
                    let _ = self.send_env_to_client(&tid, &e);
                }
                if let Some(src) = source
                    && src.kind == SourceKind::Puck
                {
                    let _ = self.send_env_to_source(&src, &e);
                }
            }
            AsrAction::StartCommands { canonical, phrase } => {
                let now_c = now_c.max(self.clock_ms());
                if let Some(s) = self.streams.get_mut(&canonical)
                    && let Some(live) = s.live.as_mut()
                {
                    live.cmd_cursor_sample = live.cmd_cursor_sample.max(phrase.end_sample);
                }
                let effect = self
                    .command_fsm
                    .handle(&CommandEvent::StartDetected(phrase.clone()));
                if let Some(CommandEffect::Start { phrase }) = effect {
                    let ok = self.start_recording_commands(&canonical, &phrase, now_c, now_w);
                    if !ok {
                        let _ = self.command_fsm.handle(&CommandEvent::StartRejected);
                        let source = self.streams.get(&canonical).map(|s| s.source.clone());
                        if let Some(src) = source {
                            self.send_error_to_source(
                                &src,
                                &ProtocolError::new(
                                    voiceinput_protocol::ErrorCode::Conflict,
                                    "finalization limit reached",
                                ),
                            );
                        }
                        if let Some(s) = self.streams.get_mut(&canonical)
                            && let Some(live) = s.live.as_mut()
                        {
                            live.start_floor_idx = live.live_words.len();
                            live.matcher.reset();
                        }
                    } else {
                        self.broadcast_state();
                    }
                }
            }
            AsrAction::StopCommands { canonical, phrase } => {
                let now_c = now_c.max(self.clock_ms());
                let matches = self
                    .active_recording
                    .as_ref()
                    .map(|r| r.stream_canonical == canonical && r.started_by == StartedBy::Commands)
                    .unwrap_or(false);
                if !matches {
                    return;
                }
                if let Some(rec) = self.active_recording.as_mut() {
                    rec.stop_phrase_span = Some((phrase.start_sample, phrase.end_sample));
                    rec.auto_enter = phrase.auto_enter;
                }
                if let Some(s) = self.streams.get_mut(&canonical)
                    && let Some(live) = s.live.as_mut()
                {
                    live.cmd_cursor_sample = live.cmd_cursor_sample.max(phrase.end_sample);
                    live.start_floor_idx = live.live_words.len();
                    live.matcher.reset();
                    live.partial_words.clear();
                }
                let phrase_start = phrase.start_sample;
                let phrase_end = phrase.end_sample;
                let effect = self.command_fsm.handle(&CommandEvent::StopDetected(phrase));
                match effect {
                    Some(CommandEffect::StartGraceStop { .. }) => {
                        let deadline = now_c + self.cfg.dictation.auto_enter_grace_ms.max(50);
                        tracing::info!(
                            grace_ms = self.cfg.dictation.auto_enter_grace_ms,
                            phrase_start,
                            phrase_end,
                            "commands short stop; waiting auto-enter suffix"
                        );
                        self.command_stop_deadline_clock = Some(deadline);
                        self.command_stop_deadline_prompt = self
                            .active_recording
                            .as_ref()
                            .map(|r| r.prompt_id.clone());
                    }
                    Some(CommandEffect::Finalize { phrase, auto_enter }) => {
                        self.finalize_commands_stop(&phrase, auto_enter, now_c, now_w);
                    }
                    _ => {}
                }
            }
            AsrAction::AutoEnterConfirmed { canonical, phrase } => {
                let now_c = now_c.max(self.clock_ms());
                let matches = self
                    .active_recording
                    .as_ref()
                    .map(|r| r.stream_canonical == canonical && r.started_by == StartedBy::Commands)
                    .unwrap_or(false);
                if !matches {
                    return;
                }
                let effect = self
                    .command_fsm
                    .handle(&CommandEvent::AutoEnterConfirmed(phrase));
                if let Some(CommandEffect::Finalize { phrase, auto_enter }) = effect {
                    tracing::info!(
                        suffix_end = phrase.end_sample,
                        "commands auto-enter suffix confirmed"
                    );
                    self.finalize_commands_stop(&phrase, auto_enter, now_c, now_w);
                }
            }
        }
    }

    async fn finalize_active_for_shutdown(&mut self) {
        let now_w = now_ms();
        let end_raw = self
            .active_recording
            .as_ref()
            .map(|r| r.buffer.end_pos())
            .unwrap_or(0);
        let Some((meta, slice, pre_error, warnings)) = self.prepare_finalize(
            Some(("server_shutdown".into(), "server shutting down".into())),
            true,
            end_raw,
            vec!["server_shutdown".into()],
        ) else {
            return;
        };
        let meta_fallback = meta.clone();
        let duration_ms = slice.mono.len() as u64 * 1000 / 16_000;
        let res = tokio::time::timeout(
            std::time::Duration::from_millis(2000),
            finalize::finalize_task(
                self.cfg.clone(),
                self.db.clone(),
                self.archive.clone(),
                self.asr.clone(),
                meta,
                slice,
                pre_error,
                warnings,
                true,
            ),
        )
        .await;
        let done = match res {
            Ok(done) => done,
            Err(_) => {
                tracing::warn!(
                    prompt_id = %meta_fallback.prompt_id,
                    "shutdown finalize timeout; writing live fallback"
                );
                self.shutdown_fallback_done(meta_fallback, duration_ms, now_w)
            }
        };
        self.handle_finalize_done(done).await;
    }

    fn shutdown_fallback_done(
        &self,
        meta: FinalizingMeta,
        duration_ms: u64,
        now_w: u64,
    ) -> FinalizeDone {
        let (text, words) = meta.live_fallback.clone().unwrap_or_default();
        let text = text.trim().to_string();
        let transcript_id = if text.is_empty() {
            None
        } else {
            Some(NewId::generate().to_string())
        };
        let transcript = transcript_id
            .as_ref()
            .map(|tid| crate::db::TranscriptWrite {
                id: tid.clone(),
                prompt_id: meta.prompt_id.clone(),
                model: self.asr.info().model_name,
                language: meta.language.clone(),
                text: text.clone(),
                words,
                source: "shutdown_fallback".into(),
                created_at_ms: now_w,
                updated_at_ms: now_w,
            });
        let delivery = if !text.is_empty() {
            if meta.target_client_id.is_some() {
                DeliveryStatus::Pending
            } else {
                DeliveryStatus::NoTarget
            }
        } else {
            DeliveryStatus::NotRequired
        };
        let error = ErrorDetail::new("server_shutdown", "server shutting down");
        let _ = self.db.finalize_prompt(&crate::db::FinalizeWrite {
            id: meta.prompt_id.clone(),
            status: PromptStatus::Ready,
            truncated: meta.truncated,
            ended_at_ms: now_w,
            duration_ms,
            delivery_status: delivery,
            delivery_error: (delivery == DeliveryStatus::NoTarget).then(|| "no_target".to_string()),
            archive: None,
            archive_mismatch: false,
            asr_audio_path: None,
            asr_model: Some(self.asr.info().model_name),
            asr_transcript_source: Some("shutdown_fallback".into()),
            error_code: Some("server_shutdown".into()),
            warnings_json: Some(r#"["shutdown_finalize_timeout"]"#.into()),
            metadata_json: None,
            transcript,
            updated_at_ms: now_w,
        });
        let outcome = FinalizeOutcome {
            status: PromptStatus::Ready,
            transcript_id,
            text: Some(text),
            language: meta.language.clone(),
            duration_ms,
            archived: false,
            archive_upload_expected: false,
            error: Some(error),
            warnings: vec!["shutdown_finalize_timeout".into()],
            delivery_provisional: delivery,
            ended_at_ms: now_w,
        };
        FinalizeDone { meta, outcome }
    }

    async fn handle_shutdown(&mut self, rx: &mut mpsc::Receiver<EngineCmd>) {
        self.finalize_active_for_shutdown().await;
        // HUB-5: drain background finalizations for up to 2 s before closing sockets.
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
        while !self.finalizing.is_empty() && tokio::time::Instant::now() < deadline {
            match rx.try_recv() {
                Ok(EngineCmd::FinalizeDone(done)) => self.handle_finalize_done(*done).await,
                Ok(EngineCmd::Tick) => self.handle_tick().await,
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
                Err(_) => break,
            }
        }
        // ENG-04: remaining finalizations are completed synchronously with live fallback.
        let remaining: Vec<FinalizingMeta> = self.finalizing.drain().map(|(_, m)| m).collect();
        for meta in remaining {
            let done = finalize::finalize_task(
                self.cfg.clone(),
                self.db.clone(),
                self.archive.clone(),
                self.asr.clone(),
                meta,
                BufferSlice { mono: Vec::new(), stereo: None, actual_start: 0, actual_end: 0, truncated_start: false },
                None,
                vec!["shutdown_deferred".into()],
                true,
            )
            .await;
            self.handle_finalize_done(done).await;
        }
        let mut to_stop: Vec<(SourceKey, String)> = Vec::new();
        for s in self.streams.values() {
            if s.activation == Activation::Commands && s.connected {
                to_stop.push((s.source.clone(), s.current_id.clone()));
            }
        }
        for (src, stream_id) in to_stop {
            let payload = CaptureStopPayload {
                stream_id,
                reason: StopReason::ServerShutdown,
            };
            let _ = self.send_env_to_source(&src, &env("capture.stop", &payload));
        }
        let close = ConnOut::Close {
            code: 4413,
            reason: "server_shutdown".into(),
        };
        for c in self.clients.values() {
            if c.online
                && let Some(tx) = &c.tx
            {
                let _ = tx.try_send(close.clone());
            }
        }
        for p in self.pucks.values() {
            if p.online
                && let Some(tx) = &p.tx
            {
                let _ = tx.try_send(close.clone());
            }
        }
        let ids: Vec<String> = self.streams.keys().cloned().collect();
        for cid in ids {
            let _ = self.remove_stream(&cid);
        }
    }
}

type PreparedFinalize = (
    FinalizingMeta,
    BufferSlice,
    Option<(String, String)>,
    Vec<String>,
);
type FinalizeAction = (Option<(String, String)>, bool, u64, Vec<String>);

enum AsrAction {
    Preview {
        prompt_id: String,
        text: String,
        language: String,
        target_client_id: Option<String>,
        source: Option<SourceKey>,
    },
    StartCommands {
        canonical: String,
        phrase: PhraseMatch,
    },
    StopCommands {
        canonical: String,
        phrase: PhraseMatch,
    },
    AutoEnterConfirmed {
        canonical: String,
        phrase: PhraseMatch,
    },
}

fn map_word(base: u64, w: &crate::asr::Word, max_sample: u64) -> TimedWord {
    let start_rel = (w.start_s.max(0.0) as f64 * 16_000.0).round() as u64;
    let end_rel = (w.end_s.max(0.0) as f64 * 16_000.0).round() as u64;
    let mut start = base.saturating_add(start_rel);
    let mut end = base.saturating_add(end_rel.max(start_rel));
    if end <= start {
        end = start + 320;
    }
    if max_sample > 0 {
        if start > max_sample {
            start = max_sample;
        }
        end = end.min(max_sample).max(start);
    }
    TimedWord {
        text: w.text.clone(),
        start_sample: start,
        end_sample: end,
    }
}

fn activation_str(a: Activation) -> &'static str {
    match a {
        Activation::Commands => "commands",
        Activation::Button => "button",
        Activation::Hotkey => "hotkey",
        Activation::Enrollment => "enrollment",
        Activation::Unknown => "unknown",
    }
}

fn hardware_wire(h: voiceinput_protocol::msg::HardwareKind) -> &'static str {
    use voiceinput_protocol::msg::HardwareKind;
    match h {
        HardwareKind::Lcd185b => "lcd_1_85b",
        HardwareKind::Amoled175c => "amoled_1_75c",
        HardwareKind::Computer => "computer",
        HardwareKind::Unknown => "unknown",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_session_rotation_due_by_age_and_silence() {
        let session = 480_000;
        let silence = 120_000;
        assert!(!Engine::live_session_rotation_due(
            10_000, 0, 10_000, session, silence
        ));
        assert!(Engine::live_session_rotation_due(
            480_000, 0, 479_000, session, silence
        ));
        assert!(!Engine::live_session_rotation_due(
            130_000, 20_000, 125_000, session, silence
        ));
        assert!(Engine::live_session_rotation_due(
            140_000, 20_000, 10_000, session, silence
        ));
        assert!(!Engine::live_session_rotation_due(130_000, 0, 10_000, 0, 0));
    }

    #[test]
    fn env_builder_works() {
        let p = PreviewPayload {
            prompt_id: NewId::generate().to_string(),
            text: "привет".into(),
            language: "ru".into(),
            revision: None,
            stable_chars: None,
            stable_words: None,
        };
        let e = env("preview", &p);
        assert_eq!(e.typ, "preview");
        assert_eq!(e.v, PROTOCOL_VERSION);
    }
}

impl Engine {
    pub async fn enroll_begin(&mut self, source: SourceKey, _p: voiceinput_protocol::msg::EnrollBeginPayload) {
        self.send_error_to_source(&source, &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownType, "enroll not implemented yet"));
    }
    pub async fn enroll_finish(&mut self, source: SourceKey, _p: voiceinput_protocol::msg::EnrollFinishPayload) {
        self.send_error_to_source(&source, &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownType, "enroll not implemented yet"));
    }
    pub async fn enroll_cancel(&mut self, source: SourceKey, _p: voiceinput_protocol::msg::EnrollCancelPayload) {
        self.send_error_to_source(&source, &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownType, "enroll not implemented yet"));
    }
    pub async fn enroll_approve(&mut self, source: SourceKey, _p: voiceinput_protocol::msg::EnrollApprovePayload) {
        self.send_error_to_source(&source, &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownType, "enroll not implemented yet"));
    }
    pub async fn biometric_test_begin(&mut self, source: SourceKey, _p: voiceinput_protocol::msg::BiometricTestBeginPayload) {
        self.send_error_to_source(&source, &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownType, "biometric test not implemented yet"));
    }
    pub async fn select_target_puck(
        &mut self,
        source: SourceKey,
        p: voiceinput_protocol::msg::SelectTargetPayload,
    ) {
        use voiceinput_protocol::msg::{SelectMode, SelectTargetPayload};
        let payload = SelectTargetPayload { source: p.source.clone(), ..p };
        if source.kind != SourceKind::Puck {
            return;
        }
        if payload.mode != SelectMode::Explicit {
            self.send_error_to_source(
                &source,
                &ProtocolError::bad_message("mode", "puck select_target requires explicit mode"),
            );
            return;
        }
        let Some(target) = payload.target_client_id.clone() else {
            self.send_error_to_source(
                &source,
                &ProtocolError::bad_message("target_client_id", "target_client_id required"),
            );
            return;
        };
        if !self.clients.contains_key(&target) {
            self.send_error_to_source(
                &source,
                &ProtocolError::new(voiceinput_protocol::ErrorCode::UnknownClient, "unknown client"),
            );
            return;
        }
        let Some(puck) = self.pucks.get_mut(&source.id) else {
            return;
        };
        puck.selected_client_id = Some(target.clone());
        self.devices_revision = self.devices_revision.wrapping_add(1).max(1);
        let _ = self.db.set_puck_selected(&source.id, Some(&target), now_ms());
        self.broadcast_devices_to_pucks();
        // Q-04: explicit selection is a per-puck desire; it does not overwrite the global pin.
        let _ = self.pucks.get(&source.id).map(|puck| puck.session_id.is_some());
    }

    fn apply_puck_selection(&self, source: &SourceKey, route: &mut RecordingRoute) {
        if source.kind != SourceKind::Puck {
            return;
        }
        let Some(sel) = self.pucks.get(&source.id).and_then(|p| p.selected_client_id.clone()) else {
            return;
        };
        let Some(client) = self.clients.get(&sel) else {
            return;
        };
        route.client_id = Some(sel);
        route.zone = Some(client.zone.clone());
        route.target_reason = if client.online { "puck_selected" } else { "puck_selected_offline" };
    }

    /// HUB-18: button one-shot prefers the selected online client, then an online client
    /// in the puck zone, finally the selected offline client with an offline warning.
    fn recording_route_for_source(&self, source: &SourceKey, trigger: RecTrigger<'_>) -> RecordingRoute {
        let clients_v = self.route_clients();
        let pucks_v = self.route_pucks();
        let mut route = self.routing.recording_route(trigger, &clients_v, &pucks_v);
        if source.kind == SourceKind::Puck {
            if let Some(sel) = self.pucks.get(&source.id).and_then(|p| p.selected_client_id.clone()) {
                if let Some(c) = self.clients.get(&sel) {
                    if c.online {
                        route.client_id = Some(sel);
                        route.zone = Some(c.zone.clone());
                        route.target_reason = "puck_selected";
                        return route;
                    }
                }
                let zone = self.pucks.get(&source.id).map(|p| p.zone.clone());
                let online_in_zone = clients_v
                    .iter()
                    .find(|c| c.online && Some(c.zone.clone()) == zone);
                if let Some(c) = online_in_zone {
                    route.client_id = Some(c.id.clone());
                    route.zone = Some(c.zone.clone());
                    route.target_reason = "puck_zone_fallback";
                    return route;
                }
                if let Some(c) = self.clients.get(&sel) {
                    route.client_id = Some(sel);
                    route.zone = Some(c.zone.clone());
                    route.target_reason = "puck_selected_offline";
                    return route;
                }
            }
        }
        route
    }
    pub async fn biometric_key(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::BiometricKeyPayload) {}
    pub async fn biometric_read(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::BiometricReadPayload) {}
    pub async fn biometric_key_deleted(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::BiometricKeyDeletedPayload) {}
    pub async fn biometric_disabled(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::BiometricDisabledPayload) {}
    pub async fn archive_storage_status(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::ArchiveStorageStatusPayload) {}
    pub async fn archive_ack(&mut self, _source: SourceKey, _p: voiceinput_protocol::msg::ArchiveAckPayload) {}
}
