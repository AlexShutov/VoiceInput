#![allow(dead_code, unused_imports)]
use futures_util::{SinkExt, StreamExt};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};
use voice_input_server::app::{RunningApp, build_app_with};
use voice_input_server::asr::mock::{MockAsrEngine, MockScript};
use voice_input_server::asr::{AsrService, ModelInfo};
use voice_input_server::config::{Config, ResolvedPaths};
use voice_input_server::engine::EngineHandle;
use voice_input_server::state::AppState;
use voiceinput_protocol::Validate;
use voiceinput_protocol::audio::{AudioFrameHeader, FLAG_DISCONTINUITY, FLAG_FIRST, encode_frame};
use voiceinput_protocol::msg::{
    Activation, AudioBeginPayload, AudioEndPayload, AudioEndReason, BatteryState,
    ClientCapabilities, ClientHello, OsKind, PowerSource, Preferences, PuckHello, SelectMode,
    SelectTargetPayload, StartedReason, TextAckPayload, WsEnvelope, make_envelope,
    parse_envelope_str,
};

pub const CLIENT_TOKEN: &str = "test-client-token-0123456789abcdef";
pub const PUCK_TOKEN: &str = "test-puck-token-0123456789abcdef";
pub const HERMES_TOKEN: &str = "test-hermes-token-0123456789abcdef";

pub struct TestServer {
    pub tmp: TempDir,
    pub cfg: Arc<Config>,
    pub paths: Arc<ResolvedPaths>,
    pub app: AppState,
    pub engine: EngineHandle,
    pub addr: SocketAddr,
    pub base: String,
    pub serve_handle: tokio::task::JoinHandle<()>,
}

impl TestServer {
    pub async fn stop(self) {
        let _ = self.engine.shutdown().await;
        self.serve_handle.abort();
    }
}

pub async fn spawn_mock<F: FnOnce(&mut Config)>(modifier: F, script: MockScript) -> TestServer {
    let engine = Arc::new(MockAsrEngine::new(script));
    spawn_with_engine(modifier, engine).await
}

pub async fn spawn_with_engine<F: FnOnce(&mut Config)>(
    modifier: F,
    asr_engine: Arc<dyn voice_input_server::asr::AsrEngine>,
) -> TestServer {
    let tmp = TempDir::new().unwrap();
    let mut cfg = Config::default();
    cfg.paths.data_dir = tmp.path().to_string_lossy().to_string();
    cfg.storage.prompts_dir = tmp
        .path()
        .join("Documents/voice/input")
        .to_string_lossy()
        .to_string();
    cfg.server.bind = "127.0.0.1".into();
    cfg.server.port = 8720;
    cfg.auth.client_token = CLIENT_TOKEN.into();
    cfg.auth.puck_token = PUCK_TOKEN.into();
    cfg.auth.hermes_token = HERMES_TOKEN.into();
    cfg.asr.engine = "mock".into();
    cfg.logging.file_enabled = false;
    cfg.logging.level = "warn".into();
    cfg.audio.max_queued_audio_ms = 15_000;
    // Tests exercise the legacy Russian command vocabulary explicitly; hub defaults are English.
    cfg.asr.default_language = "ru".into();
    cfg.asr.allowed_languages = vec!["ru".into()];
    cfg.dictation.commands = vec![
        "начало промпта".into(),
        "начала промпта".into(),
        "начало промта".into(),
        "начала промта".into(),
    ];
    cfg.dictation.stop_commands = vec![
        "конец промпта".into(),
        "конец промта".into(),
        "конец промт".into(),
        "конец промпт".into(),
    ];
    cfg.dictation.auto_enter_commands = vec![
        "конец промпта и ввод".into(),
        "конец промта и ввод".into(),
        "конец промпта ввод".into(),
        "конец промта ввод".into(),
    ];
    cfg.dictation.min_prompt_ms = 150;
    cfg.dictation.pre_roll_ms_clients = 250;
    cfg.dictation.pre_roll_ms_puck = 1000;
    modifier(&mut cfg);
    cfg.validate().unwrap();
    let config_path = tmp.path().join("config.toml");
    let cfg = Arc::new(cfg);
    let paths = Arc::new(cfg.resolve_paths(&config_path));
    let asr = Arc::new(AsrService::new(asr_engine, None));
    let running: RunningApp = build_app_with(cfg.clone(), paths.clone(), asr, None)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = running.router;
    let serve_handle = tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    TestServer {
        tmp,
        cfg,
        paths,
        app: running.state,
        engine: running.engine,
        addr,
        base: format!("http://{addr}"),
        serve_handle,
    }
}

pub fn client_hello(id: &str, name: &str, zone: &str, voice_commands: bool) -> ClientHello {
    ClientHello {
        client_id: id.to_string(),
        name: name.to_string(),
        os: OsKind::Macos,
        zone: zone.to_string(),
        app_version: Some("0.1.0-test".into()),
        boot_id: voiceinput_protocol::NewId::generate().to_string(),
        language: Some("ru".into()),
        preferences: Some(Preferences {
            voice_commands: Some(voice_commands),
            language: Some("ru".into()),
        }),
        capabilities: Some(ClientCapabilities {
            audio_capture: true,
            archive_upload: true,
            injection: true,
            hotkey_ptt: true,
        }),
    }
}

pub fn puck_hello(
    id: &str,
    zone: &str,
    power_source: PowerSource,
    voice_commands: Option<bool>,
) -> PuckHello {
    PuckHello {
        device_id: id.to_string(),
        name: Some(format!("Puck {id}")),
        hardware: Some(voiceinput_protocol::msg::HardwareKind::Lcd185b),
        fw_version: "0.1.0-test".into(),
        boot_id: voiceinput_protocol::NewId::generate().to_string(),
        awake_reason: None,
        zone: zone.to_string(),
        language: Some("ru".into()),
        power_state: Some("awake".into()),
        power_source,
        preferences: voice_commands.map(|v| Preferences {
            voice_commands: Some(v),
            language: Some("ru".into()),
        }),
        battery: Some(BatteryState {
            percent: 88,
            charging: Some(power_source == PowerSource::Usb),
            voltage_mv: Some(4100),
            power_source: None,
        }),
        capabilities: None,
        activation_caps: None,
        selected_client_id: None,
        muted: None,
        muted_changed_at_ms: None,
        muted_revision: None,
        lock_enabled: None,
        lock_revision: None,
        archive_enabled: None,
        archive_revision: None,
        archive_storage: None,
    }
}

pub struct WsClient {
    pub ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

impl WsClient {
    pub async fn connect_client(server: &TestServer) -> Self {
        let url = format!("ws://{}/ws/client?token={}", server.addr, CLIENT_TOKEN);
        let (ws, _) = connect_async(url).await.expect("ws connect client");
        Self { ws }
    }
    pub async fn connect_puck(server: &TestServer) -> Self {
        let url = format!("ws://{}/ws/puck?token={}", server.addr, PUCK_TOKEN);
        let (ws, _) = connect_async(url).await.expect("ws connect puck");
        Self { ws }
    }
    pub async fn connect_url(url: &str) -> Result<Self, String> {
        match connect_async(url).await {
            Ok((ws, _)) => Ok(Self { ws }),
            Err(e) => Err(e.to_string()),
        }
    }
    pub async fn send_env<T: serde::Serialize>(
        &mut self,
        typ: &str,
        request_id: Option<String>,
        payload: &T,
    ) {
        let env = make_envelope(typ, request_id, None, payload).expect("envelope");
        let text = serde_json::to_string(&env).unwrap();
        self.ws.send(Message::Text(text.into())).await.unwrap();
    }
    pub async fn send_value(&mut self, v: &serde_json::Value) {
        self.ws
            .send(Message::Text(v.to_string().into()))
            .await
            .unwrap();
    }
    pub async fn send_raw(&mut self, raw: &str) {
        self.ws
            .send(Message::Text(raw.to_string().into()))
            .await
            .unwrap();
    }
    pub async fn send_frame_bytes(&mut self, bytes: Vec<u8>) {
        self.ws.send(Message::Binary(bytes.into())).await.unwrap();
    }
    pub async fn send_frame(&mut self, header: &AudioFrameHeader, pcm: &[i16]) {
        let bytes = encode_frame(header, pcm);
        self.send_frame_bytes(bytes).await;
    }
    pub async fn recv_env(&mut self, timeout_ms: u64) -> Option<WsEnvelope> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match tokio::time::timeout(remaining, self.ws.next()).await {
                Ok(Some(Ok(Message::Text(t)))) => {
                    if let Ok(env) = parse_envelope_str(t.as_str()) {
                        return Some(env);
                    }
                }
                Ok(Some(Ok(Message::Ping(p)))) => {
                    let _ = self.ws.send(Message::Pong(p)).await;
                }
                Ok(Some(Ok(Message::Pong(_))))
                | Ok(Some(Ok(Message::Binary(_))))
                | Ok(Some(Ok(Message::Frame(_)))) => {}
                Ok(Some(Ok(Message::Close(_)))) => return None,
                Ok(Some(Err(_))) | Ok(None) => return None,
                Err(_) => return None,
            }
        }
    }
    /// Collect envelopes until predicate matches or timeout; returns all seen envelopes including the match.
    pub async fn collect_until<F: Fn(&WsEnvelope) -> bool>(
        &mut self,
        timeout_ms: u64,
        pred: F,
    ) -> Vec<WsEnvelope> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        let mut out = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.recv_env(remaining.as_millis() as u64).await {
                Some(env) => {
                    let matched = pred(&env);
                    out.push(env);
                    if matched {
                        break;
                    }
                }
                None => break,
            }
        }
        out
    }
    pub async fn wait_type(&mut self, typ: &str, timeout_ms: u64) -> Option<WsEnvelope> {
        let got = self.collect_until(timeout_ms, |e| e.typ == typ).await;
        got.into_iter().find(|e| e.typ == typ)
    }
    pub async fn drain(&mut self, ms: u64) -> Vec<WsEnvelope> {
        let mut out = Vec::new();
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(ms);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match self.recv_env(remaining.as_millis() as u64).await {
                Some(e) => out.push(e),
                None => break,
            }
        }
        out
    }
    pub async fn close(&mut self) {
        let _ = self.ws.close(None).await;
    }
    pub async fn recv_close(&mut self, timeout_ms: u64) -> Option<(u16, String)> {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return None;
            }
            match tokio::time::timeout(remaining, self.ws.next()).await {
                Ok(Some(Ok(Message::Close(Some(cf))))) => {
                    return Some((cf.code.into(), cf.reason.to_string()));
                }
                Ok(Some(Ok(Message::Close(None)))) => return Some((1005, String::new())),
                Ok(Some(Ok(Message::Ping(p)))) => {
                    let _ = self.ws.send(Message::Pong(p)).await;
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(_))) | Ok(None) => return None,
                Err(_) => return None,
            }
        }
    }
}

pub fn hello_envelope(hello: &ClientHello) -> WsEnvelope {
    make_envelope("hello", Some("hello-1".into()), None, hello).unwrap()
}

pub fn puck_hello_envelope(hello: &PuckHello) -> WsEnvelope {
    make_envelope("hello", Some("hello-p1".into()), None, hello).unwrap()
}

pub fn audio_begin_commands_client(stream_id: &str) -> AudioBeginPayload {
    AudioBeginPayload {
        stream_id: stream_id.to_string(),
        activation: Activation::Commands,
        started_reason: Some(StartedReason::ServerRequest),
        channels: 1,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(250),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
        input_device: None,
        session_id: None,
    }
}

pub fn audio_begin_commands_puck(stream_id: &str) -> AudioBeginPayload {
    AudioBeginPayload {
        stream_id: stream_id.to_string(),
        activation: Activation::Commands,
        started_reason: Some(StartedReason::ServerRequest),
        channels: 2,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(1000),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
        input_device: None,
        session_id: None,
    }
}

pub fn audio_end(stream_id: &str, reason: AudioEndReason) -> AudioEndPayload {
    AudioEndPayload {
        stream_id: stream_id.to_string(),
        reason,
    }
}

pub struct FrameGenerator {
    pub seq: u32,
    pub first_sample: u64,
    pub channels: u8,
    first_sent: bool,
    resume: bool,
}

impl FrameGenerator {
    pub fn new(channels: u8) -> Self {
        Self {
            seq: 0,
            first_sample: 0,
            channels,
            first_sent: false,
            resume: false,
        }
    }
    pub fn resume_from(channels: u8, seq: u32, first_sample: u64) -> Self {
        Self {
            seq,
            first_sample,
            channels,
            first_sent: false,
            resume: true,
        }
    }
    pub fn next_header(&mut self) -> AudioFrameHeader {
        let mut flags = 0u8;
        if !self.first_sent {
            flags |= FLAG_FIRST;
            if self.resume {
                flags |= FLAG_DISCONTINUITY;
            }
            self.first_sent = true;
        }
        let h = AudioFrameHeader::new(self.channels, flags, self.seq, self.first_sample);
        self.seq = self.seq.wrapping_add(1);
        self.first_sample += 320;
        h
    }
    pub fn silence_pcm(&self) -> Vec<i16> {
        vec![0i16; 320 * self.channels as usize]
    }
    pub async fn send_frames(&mut self, client: &mut WsClient, n: usize) {
        for _ in 0..n {
            let h = self.next_header();
            let pcm = self.silence_pcm();
            client.send_frame(&h, &pcm).await;
        }
    }
}

pub fn commands_script() -> MockScript {
    use voice_input_server::asr::mock::{MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    MockScript {
        stream_events: vec![
            MockStreamEvent {
                at_sample: 16_000, // 1 s
                event: "commit".into(),
                words: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 4, // 4 s
                event: "commit".into(),
                words: vec![mw("открой", 1.8, 2.4), mw("файл", 2.5, 3.2)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6, // 6 s
                event: "commit".into(),
                words: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                ..Default::default()
            },
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    }
}

pub fn commands_auto_enter_script() -> MockScript {
    use voice_input_server::asr::mock::{MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    MockScript {
        stream_events: vec![
            MockStreamEvent {
                at_sample: 16_000,
                event: "commit".into(),
                words: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 4,
                event: "commit".into(),
                words: vec![mw("открой", 1.8, 2.4), mw("файл", 2.5, 3.2)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6,
                event: "commit".into(),
                words: vec![
                    mw("конец", 4.6, 5.1),
                    mw("промпта", 5.2, 5.8),
                    mw("и", 5.85, 5.95),
                    mw("ввод", 5.96, 6.2),
                ],
                ..Default::default()
            },
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    }
}

pub fn commands_auto_enter_preview_only_script() -> MockScript {
    use voice_input_server::asr::mock::{MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    MockScript {
        stream_events: vec![
            MockStreamEvent {
                at_sample: 16_000,
                event: "commit".into(),
                words: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 4,
                event: "commit".into(),
                words: vec![mw("открой", 1.8, 2.4), mw("файл", 2.5, 3.2)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6,
                event: "commit".into(),
                words: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6 + 3200,
                event: "partial".into(),
                preview_only: true,
                open: vec![
                    mw("открой", 1.8, 2.4),
                    mw("файл", 2.5, 3.2),
                    mw("конец", 4.6, 5.1),
                    mw("промпта", 5.2, 5.8),
                    mw("и", 5.85, 5.95),
                    mw("ввод", 5.96, 6.2),
                ],
                ..Default::default()
            },
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    }
}

pub fn commands_auto_enter_grace_script() -> MockScript {
    use voice_input_server::asr::mock::{MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    MockScript {
        stream_events: vec![
            MockStreamEvent {
                at_sample: 16_000,
                event: "commit".into(),
                words: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 4,
                event: "commit".into(),
                words: vec![mw("открой", 1.8, 2.4), mw("файл", 2.5, 3.2)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6,
                event: "commit".into(),
                words: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6 + 3200,
                event: "partial".into(),
                open: vec![
                    mw("начало", 0.3, 0.7),
                    mw("промпта", 0.75, 0.8),
                    mw("открой", 1.8, 2.4),
                    mw("файл", 2.5, 3.2),
                    mw("конец", 4.6, 5.1),
                    mw("промпта", 5.2, 5.8),
                    mw("и", 5.85, 5.95),
                    mw("ввод", 5.96, 6.2),
                ],
                ..Default::default()
            },
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    }
}

pub fn text_only_script(final_text: &str) -> MockScript {
    use voice_input_server::asr::mock::MockWord;
    MockScript {
        stream_events: vec![],
        final_text: final_text.to_string(),
        final_words: vec![MockWord {
            text: final_text.to_string(),
            start_s: 0.2,
            end_s: 1.2,
        }],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    }
}

pub fn seed_ready_prompt(server: &TestServer, text: &str) -> String {
    use voice_input_server::db::{FinalizeWrite, NewPrompt, TranscriptWrite, WordRecord};
    use voiceinput_protocol::msg::{DeliveryStatus, PromptStatus};
    let id = valid_uuid();
    let now = voice_input_server::util::now_ms();
    server
        .app
        .db
        .insert_prompt_recording(&NewPrompt {
            id: id.clone(),
            kind: "dictation".into(),
            created_at_ms: now,
            started_at_ms: now,
            language: "ru".into(),
            source_kind: "puck".into(),
            source_id: "puck-test".into(),
            target_client_id: Some(valid_uuid()),
            target_zone: Some("mac".into()),
            activation: "commands".into(),
        })
        .unwrap();
    server
        .app
        .db
        .finalize_prompt(&FinalizeWrite {
            id: id.clone(),
            status: PromptStatus::Ready,
            truncated: false,
            ended_at_ms: now + 1000,
            duration_ms: 1000,
            delivery_status: DeliveryStatus::Delivered,
            delivery_error: None,
            archive: None,
            archive_mismatch: false,
            asr_audio_path: None,
            asr_model: Some("mock".into()),
            asr_transcript_source: Some("final_pass".into()),
            error_code: None,
            warnings_json: None,
            metadata_json: None,
            transcript: Some(TranscriptWrite {
                id: valid_uuid(),
                prompt_id: id.clone(),
                model: "mock".into(),
                language: "ru".into(),
                text: text.to_string(),
                words: vec![WordRecord {
                    text: text.to_string(),
                    start_ms: 100,
                    end_ms: 900,
                }],
                source: "final_pass".into(),
                created_at_ms: now,
                updated_at_ms: now,
            }),
            updated_at_ms: now + 1000,
        })
        .unwrap();
    id
}

pub async fn http_get(base: &str, path: &str, token: Option<&str>) -> (u16, serde_json::Value) {
    let client = reqwest::Client::new();
    let mut req = client.get(format!("{base}{path}"));
    if let Some(t) = token {
        req = req.header("Authorization", format!("Bearer {t}"));
    }
    let resp = req.send().await.unwrap();
    let status = resp.status().as_u16();
    let val = resp.json().await.unwrap_or(serde_json::Value::Null);
    (status, val)
}

pub async fn http_post_json(
    base: &str,
    path: &str,
    token: &str,
    body: &serde_json::Value,
) -> (u16, serde_json::Value) {
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{base}{path}"))
        .header("Authorization", format!("Bearer {token}"))
        .json(body)
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let val = resp.json().await.unwrap_or(serde_json::Value::Null);
    (status, val)
}

pub fn valid_uuid() -> String {
    voiceinput_protocol::NewId::generate().to_string()
}

pub fn _unused_model_info() -> ModelInfo {
    ModelInfo {
        engine: "mock".into(),
        model_name: "mock".into(),
        revision: "mock".into(),
        abi_version: 0,
        languages: vec!["ru".into()],
        chunk_ms: 20,
    }
}

pub fn _select_self_payload() -> SelectTargetPayload {
    SelectTargetPayload {
        mode: SelectMode::SelfTarget,
        target_client_id: None,
        source: None,
    }
}

pub fn _text_ack(prompt_id: &str) -> TextAckPayload {
    TextAckPayload {
        prompt_id: prompt_id.to_string(),
        ok: true,
        method: Some("clipboard_paste".into()),
        duplicate: Some(false),
        error: None,
    }
}

pub fn _audio_begin_validate(p: &AudioBeginPayload) {
    let _ = p.validate();
}
