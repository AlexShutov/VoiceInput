use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

use voiceinput_protocol::msg::{
    encode_client_to_server, parse_envelope_str, ActivityPayload, ClientCapabilities, ClientHello,
    ClientToServer, ErrorPayload, OsKind, Preferences, ServerToClient, SetLanguagePayload,
};
use voiceinput_protocol::ErrorCode;

use crate::activity::ActivityMonitor;
use crate::app::{handle_server_message, AppState};
use crate::logger;
use crate::state::{ClientUiState, ConnectionState};

pub enum WsCommand {
    Message {
        msg: ClientToServer,
        request_id: Option<String>,
    },
    Error {
        code: String,
        message: String,
        details: Value,
    },
    Binary(Vec<u8>),
    Reconnect,
    Shutdown,
}

#[derive(Clone)]
pub struct WsClientHandle {
    tx: tokio::sync::mpsc::UnboundedSender<WsCommand>,
}

impl WsClientHandle {
    pub fn new(tx: tokio::sync::mpsc::UnboundedSender<WsCommand>) -> Self {
        Self { tx }
    }

    pub fn send(&self, msg: ClientToServer) -> bool {
        let request_id = match &msg {
            ClientToServer::SelectTarget(_)
            | ClientToServer::SetLanguage(_)
            | ClientToServer::PreferencesSet(_)
            | ClientToServer::Cancel(_) => Some(uuid::Uuid::new_v4().to_string()),
            _ => None,
        };
        self.tx.send(WsCommand::Message { msg, request_id }).is_ok()
    }

    pub fn send_binary(&self, bytes: Vec<u8>) -> bool {
        self.tx.send(WsCommand::Binary(bytes)).is_ok()
    }

    pub fn send_error(&self, code: &str, message: String, details: Value) -> bool {
        self.tx
            .send(WsCommand::Error {
                code: code.to_string(),
                message,
                details,
            })
            .is_ok()
    }

    pub fn reconnect(&self) {
        let _ = self.tx.send(WsCommand::Reconnect);
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(WsCommand::Shutdown);
    }
}

enum BackoffOutcome {
    Elapsed,
    Reconnect,
    Shutdown,
}

async fn wait_backoff(
    cmd_rx: &mut UnboundedReceiver<WsCommand>,
    delay: Duration,
) -> BackoffOutcome {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return BackoffOutcome::Elapsed,
            cmd = cmd_rx.recv() => match cmd {
                None | Some(WsCommand::Shutdown) => return BackoffOutcome::Shutdown,
                Some(WsCommand::Reconnect) => return BackoffOutcome::Reconnect,
                Some(_) => {}
            }
        }
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn jitter_ms(base_ms: u64) -> u64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let spread = (base_ms / 4).max(1);
    u64::from(nanos) % spread
}

fn backoff_ms(attempt: u32) -> u64 {
    let shift = attempt.min(6);
    let base = 250u64.saturating_mul(1u64 << shift).min(10_000);
    (base + jitter_ms(base)).min(10_000)
}

/// Основная задача WS-клиента: подключение с backoff, hello/hello_ok, приём/отправка,
/// активность раз в секунду, ping/pong.
pub async fn ws_task(state: Arc<AppState>, mut cmd_rx: UnboundedReceiver<WsCommand>) {
    let boot_id = uuid::Uuid::new_v4().to_string();
    let mut attempt: u32 = 0;
    let mut activity_interval = tokio::time::interval(Duration::from_millis(1000));
    activity_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping_interval = tokio::time::interval(Duration::from_millis(15_000));
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping_nonce: i64 = 1;
    let mut pong_check = tokio::time::interval(Duration::from_millis(500));
    pong_check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        let cfg = state.config_snapshot();
        let connecting_state = if attempt == 0 {
            ConnectionState::Connecting
        } else {
            ConnectionState::Reconnecting { attempt }
        };
        state.mutate_ui(|ui| ui.set_connection(connecting_state));

        let url = cfg.server.ws_url.clone();
        let url_for_log = url.clone();
        let token = cfg.server.client_token.clone();
        let timeout_ms = cfg.server.connect_timeout_ms;

        let request = match url.into_client_request() {
            Ok(mut req) => {
                match HeaderValue::from_str(&format!("Bearer {token}")) {
                    Ok(value) => {
                        req.headers_mut().insert("Authorization", value);
                    }
                    Err(err) => {
                        logger::warn("ws.auth_header", format!("token header invalid: {err}"));
                    }
                }
                req
            }
            Err(err) => {
                logger::error("ws.bad_url", format!("url={url_for_log} error={err}"));
                state.mutate_ui(|ui| {
                    ui.set_connection(ConnectionState::Disconnected {
                        error: Some(format!("некорректный URL: {err}")),
                    });
                });
                match wait_backoff(&mut cmd_rx, Duration::from_secs(2)).await {
                    BackoffOutcome::Shutdown => return,
                    BackoffOutcome::Reconnect => attempt = 0,
                    BackoffOutcome::Elapsed => attempt = attempt.saturating_add(1),
                }
                continue;
            }
        };

        let connect_result = timeout(
            Duration::from_millis(timeout_ms),
            tokio_tungstenite::connect_async(request),
        )
        .await;
        let (mut write, mut read) = match connect_result {
            Ok(Ok((ws_stream, _resp))) => ws_stream.split(),
            Ok(Err(err)) => {
                logger::warn(
                    "ws.connect_failed",
                    format!("attempt={attempt} error={err}"),
                );
                state.mutate_ui(|ui| {
                    ui.set_connection(ConnectionState::Disconnected {
                        error: Some(err.to_string()),
                    });
                });
                let delay = backoff_ms(attempt);
                attempt = attempt.saturating_add(1);
                state.mutate_ui(|ui| ui.set_connection(ConnectionState::Reconnecting { attempt }));
                match wait_backoff(&mut cmd_rx, Duration::from_millis(delay)).await {
                    BackoffOutcome::Shutdown => return,
                    BackoffOutcome::Reconnect => attempt = 0,
                    BackoffOutcome::Elapsed => {}
                }
                continue;
            }
            Err(_) => {
                logger::warn(
                    "ws.connect_timeout",
                    format!("attempt={attempt} timeout_ms={timeout_ms}"),
                );
                state.mutate_ui(|ui| {
                    ui.set_connection(ConnectionState::Disconnected {
                        error: Some("таймаут подключения".to_string()),
                    });
                });
                let delay = backoff_ms(attempt);
                attempt = attempt.saturating_add(1);
                match wait_backoff(&mut cmd_rx, Duration::from_millis(delay)).await {
                    BackoffOutcome::Shutdown => return,
                    BackoffOutcome::Reconnect => attempt = 0,
                    BackoffOutcome::Elapsed => {}
                }
                continue;
            }
        };

        // hello первым сообщением (≤2 c)
        let hello = ClientHello {
            client_id: cfg.client_id.clone(),
            name: cfg.name.clone(),
            os: OsKind::Macos,
            zone: cfg.zone.clone(),
            app_version: Some("0.1.0".to_string()),
            boot_id: boot_id.clone(),
            language: Some(cfg.language.preferred.clone()),
            preferences: Some(Preferences {
                voice_commands: Some(cfg.language.voice_commands_on_builtin_mic),
                language: None,
            }),
            capabilities: Some(ClientCapabilities {
                audio_capture: true,
                archive_upload: true,
                injection: true,
                hotkey_ptt: true,
            }),
        };
        let hello_env =
            match encode_client_to_server(&ClientToServer::Hello(hello), None, Some(now_ms())) {
                Ok(env) => env,
                Err(err) => {
                    logger::error("ws.hello_encode", err.to_string());
                    break;
                }
            };
        let hello_json = match serde_json::to_string(&hello_env) {
            Ok(s) => s,
            Err(err) => {
                logger::error("ws.hello_serialize", err.to_string());
                break;
            }
        };
        if let Err(err) = write.send(Message::Text(hello_json)).await {
            logger::warn("ws.hello_send", format!("error={err}"));
            state.on_ws_disconnected();
            state.mutate_ui(|ui| {
                ui.set_connection(ConnectionState::Disconnected {
                    error: Some(err.to_string()),
                });
            });
            let delay = backoff_ms(attempt);
            attempt = attempt.saturating_add(1);
            match wait_backoff(&mut cmd_rx, Duration::from_millis(delay)).await {
                BackoffOutcome::Shutdown => return,
                BackoffOutcome::Reconnect => attempt = 0,
                BackoffOutcome::Elapsed => {}
            }
            continue;
        }
        let mut pong_deadline: Option<Instant> = None;
        let mut hello_ok = false;
        let mut reconnect_now = false;

        'conn: loop {
            tokio::select! {
                incoming = read.next() => {
                    match incoming {
                        Some(Ok(Message::Text(text))) => {
                            match parse_envelope_str(&text) {
                                Ok(env) => {
                                    match ServerToClient::decode(&env) {
                                        Ok(msg) => {
                                            if matches!(msg, ServerToClient::HelloOk(_)) {
                                                hello_ok = true;
                                                attempt = 0;
                                                let heartbeat = match &msg {
                                                    ServerToClient::HelloOk(p) => p.heartbeat_interval_ms.max(1000),
                                                    _ => 15_000,
                                                };
                                                ping_interval = tokio::time::interval(Duration::from_millis(u64::from(heartbeat)));
                                                ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                                            }
                                            let is_pong = matches!(msg, ServerToClient::Pong(_));
                                            let send_activity_now = matches!(msg, ServerToClient::HelloOk(_));
                                            if is_pong {
                                                pong_deadline = None;
                                            }
                                            handle_server_message(state.clone(), msg).await;
                                            if send_activity_now {
                                                send_activity(&state, &mut write).await;
                                            }
                                        }
                                        Err(err) => {
                                            if err.code == ErrorCode::UnknownType {
                                                logger::debug("ws.unknown_type", format!("type={}", env.typ));
                                            } else {
                                                logger::warn("ws.decode_error", format!("type={} error={err}", env.typ));
                                            }
                                        }
                                    }
                                }
                                Err(err) => {
                                    logger::warn("ws.envelope_error", err.to_string());
                                }
                            }
                        }
                        Some(Ok(Message::Binary(_))) => {
                            // Клиент не ожидает бинарных кадров от сервера.
                        }
                        Some(Ok(Message::Close(frame))) => {
                            let reason = frame.map(|f| format!("code={} reason={}", u16::from(f.code), f.reason)).unwrap_or_default();
                            logger::warn("ws.closed", format!("attempt={attempt} {reason}"));
                            break 'conn;
                        }
                        Some(Ok(Message::Ping(data))) => {
                            let _ = write.send(Message::Pong(data)).await;
                        }
                        Some(Ok(_)) => {}
                        Some(Err(err)) => {
                            logger::warn("ws.read_error", format!("error={err}"));
                            break 'conn;
                        }
                        None => {
                            logger::warn("ws.eof", format!("attempt={attempt}"));
                            break 'conn;
                        }
                    }
                }
                cmd = cmd_rx.recv() => {
                    match cmd {
                        None => break 'conn,
                        Some(WsCommand::Shutdown) => {
                            let _ = write.send(Message::Close(None)).await;
                            state.mutate_ui(|ui| ui.set_connection(ConnectionState::Disconnected { error: None }));
                            return;
                        }
                        Some(WsCommand::Reconnect) => {
                            logger::info("ws.reconnect", "принудительное переподключение");
                            reconnect_now = true;
                            break 'conn;
                        }
                        Some(WsCommand::Message { msg, request_id }) => {
                            match encode_client_to_server(&msg, request_id, Some(now_ms())) {
                                Ok(env) => match serde_json::to_string(&env) {
                                    Ok(text) => {
                                        if let Err(err) = write.send(Message::Text(text)).await {
                                            logger::warn("ws.send_error", format!("error={err}"));
                                            break 'conn;
                                        }
                                    }
                                    Err(err) => logger::error("ws.serialize", err.to_string()),
                                },
                                Err(err) => logger::error("ws.encode", err.to_string()),
                            }
                        }
                        Some(WsCommand::Error { code, message, details }) => {
                            let msg = ClientToServer::Error(ErrorPayload {
                                code,
                                message,
                                details,
                            });
                            match encode_client_to_server(&msg, None, Some(now_ms())) {
                                Ok(env) => match serde_json::to_string(&env) {
                                    Ok(text) => {
                                        if let Err(err) = write.send(Message::Text(text)).await {
                                            logger::warn("ws.send_error_frame", format!("error={err}"));
                                            break 'conn;
                                        }
                                    }
                                    Err(err) => logger::error("ws.serialize", err.to_string()),
                                },
                                Err(err) => logger::error("ws.encode", err.to_string()),
                            }
                        }
                        Some(WsCommand::Binary(bytes)) => {
                            if let Err(err) = write.send(Message::Binary(bytes)).await {
                                logger::warn("ws.send_binary", format!("error={err}"));
                                break 'conn;
                            }
                        }
                    }
                }
                _ = activity_interval.tick() => {
                    if hello_ok {
                        send_activity(&state, &mut write).await;
                    }
                }
                _ = ping_interval.tick() => {
                    if hello_ok {
                        ping_nonce = ping_nonce.wrapping_add(1);
                        let msg = ClientToServer::Ping(voiceinput_protocol::msg::PingPayload { nonce: ping_nonce });
                        match encode_client_to_server(&msg, None, Some(now_ms())) {
                            Ok(env) => match serde_json::to_string(&env) {
                                Ok(text) => {
                                    if let Err(err) = write.send(Message::Text(text)).await {
                                        logger::warn("ws.ping_send", format!("error={err}"));
                                        break 'conn;
                                    }
                                    pong_deadline = Some(Instant::now() + Duration::from_secs(10));
                                }
                                Err(err) => logger::warn("ws.ping_serialize", err.to_string()),
                            },
                            Err(err) => logger::warn("ws.ping_encode", err.to_string()),
                        }
                    }
                }
                _ = pong_check.tick() => {
                    if let Some(deadline) = pong_deadline {
                        if Instant::now() >= deadline {
                            logger::warn("ws.pong_timeout", "нет pong, переподключение");
                            break 'conn;
                        }
                    }
                }
            }
        }

        state.on_ws_disconnected();
        if reconnect_now {
            attempt = 0;
            continue;
        }
        let delay = backoff_ms(attempt);
        attempt = attempt.saturating_add(1);
        state.mutate_ui(|ui| ui.set_connection(ConnectionState::Reconnecting { attempt }));
        match wait_backoff(&mut cmd_rx, Duration::from_millis(delay)).await {
            BackoffOutcome::Shutdown => return,
            BackoffOutcome::Reconnect => attempt = 0,
            BackoffOutcome::Elapsed => {}
        }
    }
}

async fn send_activity(
    state: &AppState,
    write: &mut futures_util::stream::SplitSink<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        Message,
    >,
) {
    match state.activity.sample() {
        Ok(sample) => {
            state.set_activity_unavailable(false);
            let payload = ActivityPayload {
                idle_ms: sample.idle_ms,
                last_input: Some(sample.last_input.as_str().to_string()),
                screen_locked: Some(sample.screen_locked),
                on_ac_power: sample.on_ac_power,
            };
            let msg = ClientToServer::Activity(payload);
            if let Ok(env) = encode_client_to_server(&msg, None, Some(now_ms())) {
                if let Ok(text) = serde_json::to_string(&env) {
                    if let Err(err) = write.send(Message::Text(text)).await {
                        logger::debug("ws.activity_send", format!("error={err}"));
                    }
                }
            }
        }
        Err(err) => {
            state.set_activity_unavailable(true);
            logger::debug("ws.activity_unavailable", err.to_string());
        }
    }
}

/// Отправить select_target {mode:"self"} (ручной pin на этот Mac).
pub fn select_self_message() -> ClientToServer {
    ClientToServer::SelectTarget(voiceinput_protocol::msg::SelectTargetPayload {
        mode: voiceinput_protocol::msg::SelectMode::SelfTarget,
        target_client_id: None,
        source: Some("client_ui".into()),
    })
}

pub fn select_auto_message() -> ClientToServer {
    ClientToServer::SelectTarget(voiceinput_protocol::msg::SelectTargetPayload {
        mode: voiceinput_protocol::msg::SelectMode::Auto,
        target_client_id: None,
        source: Some("client_ui".into()),
    })
}

pub fn set_language_message(language: &str) -> ClientToServer {
    ClientToServer::SetLanguage(SetLanguagePayload {
        language: language.to_string(),
    })
}

pub fn preferences_set_message(voice_commands: bool) -> ClientToServer {
    ClientToServer::PreferencesSet(voiceinput_protocol::msg::PreferencesSet {
        voice_commands: Some(voice_commands),
        language: None,
    })
}

pub fn apply_hello_basic(ui: &mut ClientUiState, connected: bool) {
    if connected {
        ui.set_connection(ConnectionState::Connected);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_bounds() {
        for attempt in 0..10 {
            let delay = backoff_ms(attempt);
            assert!(delay >= 250);
            assert!(delay <= 10_000);
        }
    }

    #[test]
    fn select_messages_encode_to_wire_strings() {
        let env = encode_client_to_server(&select_self_message(), Some("r".into()), Some(1))
            .expect("encode");
        assert_eq!(env.typ, "select_target");
        assert_eq!(env.payload["mode"], "self");
        let env = encode_client_to_server(&select_auto_message(), None, Some(1)).expect("encode");
        assert_eq!(env.payload["mode"], "auto");
    }

    #[test]
    fn language_and_preferences_messages_encode() {
        let env =
            encode_client_to_server(&set_language_message("en"), None, Some(1)).expect("encode");
        assert_eq!(env.typ, "set_language");
        assert_eq!(env.payload["language"], "en");
        let env =
            encode_client_to_server(&preferences_set_message(true), None, Some(1)).expect("encode");
        assert_eq!(env.typ, "preferences.set");
        assert_eq!(env.payload["voice_commands"], true);
    }
}
