use crate::auth::extract_ws_token;
use crate::state::AppState;
use crate::util::{ct_eq, now_ms};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use voiceinput_protocol::audio::decode_frame;
use voiceinput_protocol::http::ErrorBody;
use voiceinput_protocol::msg::{
    AudioEndPayload, AudioEndReason, ClientToServer, ErrorPayload, PongPayload, PuckToServer,
    SourceKind, WsEnvelope, decode_client_to_server, make_envelope, parse_envelope_str,
};
use voiceinput_protocol::{ErrorCode, ProtocolError};

static NEXT_CONN_ID: AtomicU64 = AtomicU64::new(1);

/// Shared connection helper state.
struct ConnCtx {
    app: AppState,
    out_tx: tokio::sync::mpsc::Sender<crate::engine::ConnOut>,
    source: crate::engine::SourceKey,
    current_stream: Option<StreamMeta>,
    consecutive_bad: u32,
    violations: u32,
}

#[derive(Clone)]
struct StreamMeta {
    stream_id: String,
    channels: u8,
}

async fn writer_task(
    mut sender: futures_util::stream::SplitSink<WebSocket, Message>,
    mut rx: tokio::sync::mpsc::Receiver<crate::engine::ConnOut>,
    ping_interval_ms: u64,
) {
    let mut ping_timer =
        tokio::time::interval(Duration::from_millis(ping_interval_ms.clamp(1000, 60_000)));
    ping_timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping_timer.tick().await;
    loop {
        tokio::select! {
            _ = ping_timer.tick() => {
                if sender.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
            msg = rx.recv() => {
                match msg {
                    Some(crate::engine::ConnOut::Json(env)) => {
                        let text = serde_json::to_string(&env).unwrap_or_else(|_| "{}".to_string());
                        if sender.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Some(crate::engine::ConnOut::Close { code, reason }) => {
                        let _ = sender
                            .send(Message::Close(Some(CloseFrame {
                                code,
                                reason: reason.into(),
                            })))
                            .await;
                        break;
                    }
                    Some(crate::engine::ConnOut::Pong(payload)) => {
                        let _ = sender.send(Message::Pong(payload.into())).await;
                    }
                    None => {
                        let _ = sender.send(Message::Close(None)).await;
                        break;
                    }
                }
            }
        }
    }
}

fn unauthorized() -> Response {
    let body = ErrorBody::from_code(ErrorCode::AuthFailed, "invalid or missing bearer token");
    (StatusCode::UNAUTHORIZED, axum::Json(body)).into_response()
}

pub async fn ws_client_handler(
    State(app): State<AppState>,
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    let token = match extract_ws_token(&headers, &query) {
        Some(t) => t,
        None => return unauthorized(),
    };
    if !ct_eq(token.as_bytes(), app.cfg.auth.client_token.as_bytes()) {
        return unauthorized();
    }
    let max_msg = app
        .cfg
        .protocol
        .max_json_message_bytes
        .max(app.cfg.audio.max_frame_bytes);
    let peer_ip = Some(peer.ip().to_string());
    ws.max_message_size(max_msg)
        .max_frame_size(max_msg)
        .on_upgrade(move |socket| client_loop(app, socket, peer_ip))
        .into_response()
}

pub async fn ws_puck_handler(
    State(app): State<AppState>,
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    let token = match extract_ws_token(&headers, &query) {
        Some(t) => t,
        None => return unauthorized(),
    };
    if !ct_eq(token.as_bytes(), app.cfg.auth.puck_token.as_bytes()) {
        return unauthorized();
    }
    let max_msg = app
        .cfg
        .protocol
        .max_json_message_bytes
        .max(app.cfg.audio.max_frame_bytes);
    let peer_ip = Some(peer.ip().to_string());
    ws.max_message_size(max_msg)
        .max_frame_size(max_msg)
        .on_upgrade(move |socket| puck_loop(app, socket, peer_ip))
        .into_response()
}

fn send_out(ctx: &ConnCtx, env: &WsEnvelope) {
    let _ = ctx
        .out_tx
        .try_send(crate::engine::ConnOut::Json(env.clone()));
}

fn send_error_env(ctx: &ConnCtx, err: &ProtocolError, request_id: Option<String>) {
    let payload = ErrorPayload::from_error(err);
    let env = make_envelope("error", request_id, Some(now_ms()), &payload)
        .unwrap_or_else(|_| WsEnvelope::new("error", None, Some(now_ms()), serde_json::json!({})));
    send_out(ctx, &env);
}

fn close_conn(ctx: &ConnCtx, code: u16, reason: &str) {
    let _ = ctx.out_tx.try_send(crate::engine::ConnOut::Close {
        code,
        reason: reason.to_string(),
    });
}

async fn client_loop(app: AppState, socket: WebSocket, peer_ip: Option<String>) {
    let (sender, mut receiver) = socket.split();
    let (out_tx, out_rx) = tokio::sync::mpsc::channel::<crate::engine::ConnOut>(256);
    let conn_id = NEXT_CONN_ID.fetch_add(1, Ordering::SeqCst);
    tokio::spawn(writer_task(
        sender,
        out_rx,
        app.cfg.protocol.ping_interval_ms,
    ));

    // ---- hello phase ----
    let hello_deadline =
        tokio::time::Instant::now() + Duration::from_millis(app.cfg.protocol.hello_timeout_ms);
    let (hello, hello_request_id) = loop {
        let remaining = hello_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            let err = ProtocolError::new(ErrorCode::HelloTimeout, "hello timeout");
            let e = make_envelope(
                "error",
                None,
                Some(now_ms()),
                &ErrorPayload::from_error(&err),
            )
            .ok();
            if let Some(e) = e {
                let _ = out_tx.try_send(crate::engine::ConnOut::Json(e));
            }
            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                code: 4408,
                reason: "hello_timeout".into(),
            });
            return;
        }
        match tokio::time::timeout(remaining, receiver.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let raw = text.as_str();
                let env = match parse_envelope_str(raw) {
                    Ok(env) => env,
                    Err(err) => {
                        let e = make_envelope(
                            "error",
                            None,
                            Some(now_ms()),
                            &ErrorPayload::from_error(&err),
                        )
                        .ok();
                        if let Some(e) = e {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Json(e));
                        }
                        if err.code == ErrorCode::ProtocolVersionUnsupported {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                                code: 4402,
                                reason: "protocol_version_unsupported".into(),
                            });
                            return;
                        }
                        continue;
                    }
                };
                if env.typ != "hello" {
                    let err = ProtocolError::bad_message("type", "expected hello as first message");
                    let e = make_envelope(
                        "error",
                        env.request_id.clone(),
                        Some(now_ms()),
                        &ErrorPayload::from_error(&err),
                    )
                    .ok();
                    if let Some(e) = e {
                        let _ = out_tx.try_send(crate::engine::ConnOut::Json(e));
                    }
                    continue;
                }
                match decode_client_to_server(&env) {
                    Ok(ClientToServer::Hello(h)) => {
                        break (Some(h), env.request_id.clone());
                    }
                    Ok(_) => {}
                    Err(err) => {
                        let e = make_envelope(
                            "error",
                            env.request_id.clone(),
                            Some(now_ms()),
                            &ErrorPayload::from_error(&err),
                        )
                        .ok();
                        if let Some(e) = e {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Json(e));
                        }
                        if err.code == ErrorCode::ProtocolVersionUnsupported {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                                code: 4402,
                                reason: "protocol_version_unsupported".into(),
                            });
                            return;
                        }
                        if err.code == ErrorCode::BadMessage {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                                code: 1008,
                                reason: "bad_message".into(),
                            });
                            return;
                        }
                    }
                }
            }
            Ok(Some(Ok(Message::Ping(payload)))) => {
                let _ = out_tx.try_send(crate::engine::ConnOut::Pong(payload.to_vec()));
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return,
            Ok(Some(Ok(_))) => {}
            Err(_) => {
                let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                    code: 4408,
                    reason: "hello_timeout".into(),
                });
                return;
            }
        }
    };
    let (Some(hello), hello_request_id) = (hello, hello_request_id) else {
        return;
    };
    let client_id = hello.client_id.clone();
    let session_id = voiceinput_protocol::NewId::generate().to_string();
    let hello_ok = match app
        .engine
        .register_client(
            conn_id,
            hello,
            session_id,
            hello_request_id.clone(),
            peer_ip,
            out_tx.clone(),
        )
        .await
    {
        Ok(h) => h,
        Err(err) => {
            let payload = ErrorPayload::from_error(&err);
            let env = make_envelope("error", hello_request_id.clone(), Some(now_ms()), &payload)
                .unwrap_or_else(|_| {
                    WsEnvelope::new("error", None, Some(now_ms()), serde_json::json!({}))
                });
            let _ = out_tx.try_send(crate::engine::ConnOut::Json(env));
            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                code: 1008,
                reason: "hello_failed".into(),
            });
            return;
        }
    };
    let _hello_ok = hello_ok; // already sent by engine before broadcasts/hello_ok ordering

    let mut ctx = ConnCtx {
        app: app.clone(),
        out_tx: out_tx.clone(),
        source: crate::engine::SourceKey {
            kind: SourceKind::MacMic,
            id: client_id.clone(),
        },
        current_stream: None,
        consecutive_bad: 0,
        violations: 0,
    };
    // source kind depends on client OS; fetch from engine snapshot? hello.os known earlier; we moved hello but keep os string
    // We stored source kind when registering; use client's os from hello pre-move via snapshot later.
    // Recovering via engine query would be async; store os before move would be cleaner: read via ctx from app not needed for engine key kind?
    // Engine uses SourceKey kind to match streams; client OS is macos or windows; determine from first registration reply? We need it.
    // Look up directly: keep os in closure unavailable; fixed below by storing before call? Instead query snapshot clients:
    // Simpler: derive kind after registration from engine snapshot.
    if let Some(cl) = app
        .engine
        .query()
        .await
        .clients
        .into_iter()
        .find(|c| c.client_id == client_id)
    {
        ctx.source.kind = if cl.os == "windows" {
            SourceKind::WinMic
        } else {
            SourceKind::MacMic
        };
    }
    let _idle_timeout_ms = app.cfg.protocol.client_idle_timeout_ms;
    client_session_loop(&mut ctx, receiver).await;
    app.engine.client_disconnected(client_id, conn_id).await;
    // keep out_tx alive until disconnect command queued; writer closes on drop
    drop(out_tx);
}

async fn client_session_loop(
    ctx: &mut ConnCtx,
    mut receiver: futures_util::stream::SplitStream<WebSocket>,
) {
    let idle_timeout_ms = ctx.app.cfg.protocol.client_idle_timeout_ms;
    loop {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(idle_timeout_ms);
        let msg = tokio::select! {
            m = receiver.next() => m,
            _ = tokio::time::sleep_until(deadline) => {
                let err = ProtocolError::new(ErrorCode::IdleTimeout, "idle timeout");
                send_error_env(ctx, &err, None);
                close_conn(ctx, 4408, "idle_timeout");
                return;
            }
        };
        match msg {
            None => return,
            Some(Err(_)) => return,
            Some(Ok(Message::Close(_))) => return,
            Some(Ok(Message::Ping(payload))) => {
                let _ = ctx
                    .out_tx
                    .try_send(crate::engine::ConnOut::Pong(payload.to_vec()));
            }
            Some(Ok(Message::Pong(_))) => {}
            Some(Ok(Message::Text(text))) => {
                if !handle_client_text(ctx, text.as_str()).await {
                    return;
                }
            }
            Some(Ok(Message::Binary(bytes))) => {
                if !handle_binary(ctx, bytes.as_ref()).await {
                    return;
                }
            }
        }
    }
}

async fn handle_client_text(ctx: &mut ConnCtx, raw: &str) -> bool {
    let env = match parse_envelope_str(raw) {
        Ok(e) => e,
        Err(err) => {
            send_error_env(ctx, &err, None);
            if err.code == ErrorCode::ProtocolVersionUnsupported {
                close_conn(ctx, 4402, "protocol_version_unsupported");
                return false;
            }
            ctx.violations += 1;
            if ctx.violations > 10 {
                close_conn(ctx, 1008, "too_many_bad_messages");
                return false;
            }
            return true;
        }
    };
    let parsed = match decode_client_to_server(&env) {
        Ok(m) => m,
        Err(err) => {
            if err.code == ErrorCode::UnknownType {
                return true; // unknown types ignored
            }
            send_error_env(ctx, &err, env.request_id.clone());
            if err.code == ErrorCode::ProtocolVersionUnsupported {
                close_conn(ctx, 4402, "protocol_version_unsupported");
                return false;
            }
            ctx.violations += 1;
            if ctx.violations > 10 {
                close_conn(ctx, 1008, "too_many_bad_messages");
                return false;
            }
            return true;
        }
    };
    ctx.violations = 0;
    let app = &ctx.app;
    let source = ctx.source.clone();
    let client_id = source.id.clone();
    match parsed {
        ClientToServer::Hello(_) => {
            let err = ProtocolError::unexpected_message("duplicate hello");
            send_error_env(ctx, &err, env.request_id.clone());
        }
        ClientToServer::Ping(p) => {
            let payload = PongPayload {
                nonce: p.nonce,
                server_time_ms: now_ms(),
            };
            if let Ok(e) = make_envelope("pong", env.request_id.clone(), Some(now_ms()), &payload) {
                send_out(ctx, &e);
            }
        }
        ClientToServer::PreferencesSet(p) => app.engine.preferences(source, p).await,
        ClientToServer::Activity(p) => app.engine.activity(client_id, p).await,
        ClientToServer::SelectTarget(p) => app.engine.select_target_ws(client_id, p).await,
        ClientToServer::SetLanguage(p) => app.engine.set_language_ws(source, p).await,
        ClientToServer::Cancel(p) => app.engine.cancel(source, p).await,
        ClientToServer::Button(p) => app.engine.button(source, p).await,
        ClientToServer::TextAck(p) => app.engine.text_ack(client_id, p).await,
        ClientToServer::Error(p) => app.engine.client_error(source.clone(), p).await,
        ClientToServer::AudioBegin(p) => {
            if p.channels != app.cfg.audio.channels_clients {
                let err = ProtocolError::bad_message("channels", "client audio must be mono");
                send_error_env(ctx, &err, env.request_id.clone());
                return true;
            }
            ctx.current_stream = Some(StreamMeta {
                stream_id: p.stream_id.clone(),
                channels: p.channels,
            });
            ctx.consecutive_bad = 0;
            app.engine.audio_begin(source, p).await;
        }
        ClientToServer::EnrollBegin(p) => app.engine.enroll_begin(source.clone(), p).await,
        ClientToServer::EnrollFinish(p) => app.engine.enroll_finish(source.clone(), p).await,
        ClientToServer::EnrollCancel(p) => app.engine.enroll_cancel(source.clone(), p).await,
        ClientToServer::EnrollApprove(p) => app.engine.enroll_approve(source.clone(), p).await,
        ClientToServer::BiometricTestBegin(p) => app.engine.biometric_test_begin(source.clone(), p).await,
        ClientToServer::AudioEnd(p) => {
            if ctx
                .current_stream
                .as_ref()
                .map(|m| m.stream_id == p.stream_id)
                .unwrap_or(false)
            {
                ctx.current_stream = None;
            }
            app.engine.audio_end(source, p).await;
        }
    }
    true
}

async fn handle_binary(ctx: &mut ConnCtx, bytes: &[u8]) -> bool {
    let app = &ctx.app;
    if bytes.len() > app.cfg.audio.max_frame_bytes {
        close_conn(ctx, 1009, "frame_too_large");
        return false;
    }
    let Some(meta) = ctx.current_stream.clone() else {
        let err = ProtocolError::unexpected_message("binary frame before audio.begin");
        send_error_env(ctx, &err, None);
        return true;
    };
    match decode_frame(bytes) {
        Ok((header, pcm)) => {
            if header.channels != meta.channels {
                ctx.consecutive_bad += 1;
                if ctx.consecutive_bad >= 3 {
                    let err = ProtocolError::bad_frame("channels mismatch with audio.begin");
                    send_error_env(ctx, &err, None);
                    ctx.current_stream = None;
                    ctx.consecutive_bad = 0;
                    app.engine
                        .bad_frame_limit(ctx.source.clone(), meta.stream_id.clone())
                        .await;
                }
                return true;
            }
            ctx.consecutive_bad = 0;
            let last = header.flags & voiceinput_protocol::audio::FLAG_LAST != 0;
            app.engine
                .frame(ctx.source.clone(), meta.stream_id.clone(), header, pcm)
                .await;
            if last {
                ctx.current_stream = None;
                app.engine
                    .audio_end(
                        ctx.source.clone(),
                        AudioEndPayload {
                            stream_id: meta.stream_id,
                            reason: AudioEndReason::ServerRequest,
                        },
                    )
                    .await;
            }
            true
        }
        Err(err) => {
            ctx.consecutive_bad += 1;
            if ctx.consecutive_bad >= 3 {
                send_error_env(ctx, &err, None);
                ctx.current_stream = None;
                ctx.consecutive_bad = 0;
                app.engine
                    .bad_frame_limit(ctx.source.clone(), meta.stream_id.clone())
                    .await;
            }
            true
        }
    }
}

async fn puck_loop(app: AppState, socket: WebSocket, peer_ip: Option<String>) {
    let (sender, mut receiver) = socket.split();
    let (out_tx, out_rx) = tokio::sync::mpsc::channel::<crate::engine::ConnOut>(256);
    let conn_id = NEXT_CONN_ID.fetch_add(1, Ordering::SeqCst);
    tokio::spawn(writer_task(
        sender,
        out_rx,
        app.cfg.protocol.ping_interval_ms,
    ));

    let hello_deadline =
        tokio::time::Instant::now() + Duration::from_millis(app.cfg.protocol.hello_timeout_ms);
    let (hello, hello_request_id) = loop {
        let remaining = hello_deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                code: 4408,
                reason: "hello_timeout".into(),
            });
            return;
        }
        match tokio::time::timeout(remaining, receiver.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let env = match parse_envelope_str(text.as_str()) {
                    Ok(e) => e,
                    Err(err) => {
                        send_error_raw(&out_tx, &err, None);
                        if err.code == ErrorCode::ProtocolVersionUnsupported {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                                code: 4402,
                                reason: "protocol_version_unsupported".into(),
                            });
                            return;
                        }
                        continue;
                    }
                };
                if env.typ != "hello" {
                    let err = ProtocolError::bad_message("type", "expected hello as first message");
                    send_error_raw(&out_tx, &err, env.request_id.clone());
                    continue;
                }
                match PuckToServer::decode(&env) {
                    Ok(PuckToServer::Hello(h)) => {
                        break (Some(h), env.request_id.clone());
                    }
                    Ok(_) => {}
                    Err(err) => {
                        send_error_raw(&out_tx, &err, env.request_id.clone());
                        if err.code == ErrorCode::BadMessage {
                            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                                code: 1008,
                                reason: "bad_message".into(),
                            });
                            return;
                        }
                    }
                }
            }
            Ok(Some(Ok(Message::Ping(payload)))) => {
                let _ = out_tx.try_send(crate::engine::ConnOut::Pong(payload.to_vec()));
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return,
            Ok(Some(Ok(_))) => {}
            Err(_) => {
                let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                    code: 4408,
                    reason: "hello_timeout".into(),
                });
                return;
            }
        }
    };
    let (Some(hello), hello_request_id) = (hello, hello_request_id) else {
        return;
    };
    let device_id = hello.device_id.clone();
    let session_id = voiceinput_protocol::NewId::generate().to_string();
    let hello_ok = match app
        .engine
        .register_puck(
            conn_id,
            hello,
            session_id,
            hello_request_id.clone(),
            peer_ip,
            out_tx.clone(),
        )
        .await
    {
        Ok(h) => h,
        Err(err) => {
            send_error_raw(&out_tx, &err, hello_request_id.clone());
            let _ = out_tx.try_send(crate::engine::ConnOut::Close {
                code: 1008,
                reason: "hello_failed".into(),
            });
            return;
        }
    };
    let _hello_ok = hello_ok; // already sent by engine before broadcasts
    let mut ctx = ConnCtx {
        app: app.clone(),
        out_tx: out_tx.clone(),
        source: crate::engine::SourceKey {
            kind: SourceKind::Puck,
            id: device_id.clone(),
        },
        current_stream: None,
        consecutive_bad: 0,
        violations: 0,
    };
    puck_session_loop(&mut ctx, receiver).await;
    app.engine.puck_disconnected(device_id, conn_id).await;
    drop(out_tx);
}

fn send_error_raw(
    out_tx: &tokio::sync::mpsc::Sender<crate::engine::ConnOut>,
    err: &ProtocolError,
    request_id: Option<String>,
) {
    if let Ok(env) = make_envelope(
        "error",
        request_id,
        Some(now_ms()),
        &ErrorPayload::from_error(err),
    ) {
        let _ = out_tx.try_send(crate::engine::ConnOut::Json(env));
    }
}

async fn puck_session_loop(
    ctx: &mut ConnCtx,
    mut receiver: futures_util::stream::SplitStream<WebSocket>,
) {
    let idle_timeout_ms = ctx.app.cfg.protocol.puck_idle_timeout_ms;
    loop {
        let deadline = tokio::time::Instant::now() + Duration::from_millis(idle_timeout_ms);
        let msg = tokio::select! {
            m = receiver.next() => m,
            _ = tokio::time::sleep_until(deadline) => {
                let err = ProtocolError::new(ErrorCode::IdleTimeout, "idle timeout");
                send_error_env(ctx, &err, None);
                close_conn(ctx, 4408, "idle_timeout");
                return;
            }
        };
        match msg {
            None => return,
            Some(Err(_)) => return,
            Some(Ok(Message::Close(_))) => return,
            Some(Ok(Message::Ping(payload))) => {
                let _ = ctx
                    .out_tx
                    .try_send(crate::engine::ConnOut::Pong(payload.to_vec()));
            }
            Some(Ok(Message::Pong(_))) => {}
            Some(Ok(Message::Text(text))) => {
                if !handle_puck_text(ctx, text.as_str()).await {
                    return;
                }
            }
            Some(Ok(Message::Binary(bytes))) => {
                if !handle_binary(ctx, bytes.as_ref()).await {
                    return;
                }
            }
        }
    }
}

async fn handle_puck_text(ctx: &mut ConnCtx, raw: &str) -> bool {
    let env = match parse_envelope_str(raw) {
        Ok(e) => e,
        Err(err) => {
            send_error_env(ctx, &err, None);
            if err.code == ErrorCode::ProtocolVersionUnsupported {
                close_conn(ctx, 4402, "protocol_version_unsupported");
                return false;
            }
            return true;
        }
    };
    let parsed = match PuckToServer::decode(&env) {
        Ok(m) => m,
        Err(err) => {
            if err.code == ErrorCode::UnknownType {
                return true;
            }
            send_error_env(ctx, &err, env.request_id.clone());
            if err.code == ErrorCode::ProtocolVersionUnsupported {
                close_conn(ctx, 4402, "protocol_version_unsupported");
                return false;
            }
            ctx.violations += 1;
            if ctx.violations > 10 {
                close_conn(ctx, 1008, "too_many_bad_messages");
                return false;
            }
            return true;
        }
    };
    ctx.violations = 0;
    let app = &ctx.app;
    let source = ctx.source.clone();
    let device_id = source.id.clone();
    match parsed {
        PuckToServer::Hello(_) => {
            let err = ProtocolError::unexpected_message("duplicate hello");
            send_error_env(ctx, &err, env.request_id.clone());
        }
        PuckToServer::Ping(p) => {
            let payload = PongPayload {
                nonce: p.nonce,
                server_time_ms: now_ms(),
            };
            if let Ok(e) = make_envelope("pong", env.request_id.clone(), Some(now_ms()), &payload) {
                send_out(ctx, &e);
            }
        }
        PuckToServer::PreferencesSet(p) => app.engine.preferences(source, p).await,
        PuckToServer::ZoneSet(p) => app.engine.zone_set(device_id, p).await,
        PuckToServer::MuteSet(p) => app.engine.mute_set(device_id, p).await,
        PuckToServer::Button(p) => app.engine.button(source, p).await,
        PuckToServer::Battery(b) => app.engine.battery(device_id, b).await,
        PuckToServer::SetLanguage(p) => app.engine.set_language_ws(source, p).await,
        PuckToServer::Cancel(p) => app.engine.cancel(source, p).await,
        PuckToServer::Error(p) => app.engine.client_error(source, p).await,
        PuckToServer::AudioBegin(p) => {
            if p.channels != app.cfg.audio.channels_puck {
                let err = ProtocolError::bad_message("channels", "puck audio must be stereo");
                send_error_env(ctx, &err, env.request_id.clone());
                return true;
            }
            ctx.current_stream = Some(StreamMeta {
                stream_id: p.stream_id.clone(),
                channels: p.channels,
            });
            ctx.consecutive_bad = 0;
            app.engine.audio_begin(source, p).await;
        }
        PuckToServer::SelectTarget(p) => app.engine.select_target_puck(source.clone(), p).await,
        PuckToServer::EnrollBegin(p) => app.engine.enroll_begin(source.clone(), p).await,
        PuckToServer::EnrollFinish(p) => app.engine.enroll_finish(source.clone(), p).await,
        PuckToServer::EnrollCancel(p) => app.engine.enroll_cancel(source.clone(), p).await,
        PuckToServer::BiometricTestBegin(p) => app.engine.biometric_test_begin(source.clone(), p).await,
        PuckToServer::BiometricKey(p) => app.engine.biometric_key(source.clone(), p).await,
        PuckToServer::BiometricRead(p) => app.engine.biometric_read(source.clone(), p).await,
        PuckToServer::BiometricKeyDeleted(p) => app.engine.biometric_key_deleted(source.clone(), p).await,
        PuckToServer::BiometricDisabled(p) => app.engine.biometric_disabled(source.clone(), p).await,
        PuckToServer::ArchiveStorageStatus(p) => app.engine.archive_storage_status(source.clone(), p).await,
        PuckToServer::ArchiveAck(p) => app.engine.archive_ack(source.clone(), p).await,
        PuckToServer::ArchiveCleared(_p) => {}
        PuckToServer::AudioEnd(p) => {
            if ctx
                .current_stream
                .as_ref()
                .map(|m| m.stream_id == p.stream_id)
                .unwrap_or(false)
            {
                ctx.current_stream = None;
            }
            app.engine.audio_end(source, p).await;
        }
    }
    true
}

// keep imports referenced
