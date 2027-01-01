use std::fs;
use std::path::{Path, PathBuf};
use voiceinput_protocol::msg::{
    Activation, ActivationConfig, AudioBeginPayload, CaptureStartPayload, CaptureStopPayload,
    ConfigPayload, DeliveryStatus, ErrorPayload, HelloOkPayload, LanguagePayload, PongPayload,
    PreviewPayload, PromptStatus, PuckToServer, RecordingFinalizedPayload, RecordingStartedPayload,
    ServerCaps, ServerToClient, ServerToPuck, SourceInfo, SourceKind, StartedReason, StatePayload,
    StopReason, TargetMode, TargetPayload, TargetReason, TargetRef, TextPayload, Usage,
    ZoneUpdatedPayload,
};
fn write_json(dir: &Path, name: &str, value: &impl serde::Serialize) {
    let text = serde_json::to_string_pretty(value).expect("serialize fixture");
    fs::write(dir.join(name), format!("{text}\n")).expect("write fixture");
}

fn main() {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("../../fixtures/v1"));
    fs::create_dir_all(&dir).expect("create fixture dir");

    let client_id = "7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10";
    let prompt_id = "0195c1a0-1111-7222-8333-444455556666";
    let transcript_id = "0195c1b1-1111-7222-8333-444455556666";
    let stream_id = "a1b2c3d4-1111-4222-8333-444455556666";

    let ts = 1_767_225_600_100u64;
    let target = TargetRef {
        mode: Some(TargetMode::Auto),
        client_id: Some(client_id.into()),
        name: Some("MacBook Pro Alex".into()),
        zone: Some("mac".into()),
        source_kind: Some(SourceKind::Puck),
        source_id: Some("puck-01".into()),
        reason: Some(TargetReason::AutoActivity),
    };

    let hello_ok = ServerToPuck::HelloOk(HelloOkPayload {
        session_id: "srv-ws-puck-0001".into(),
        server_time_ms: ts,
        heartbeat_interval_ms: 15_000,
        idle_timeout_ms: 60_000,
        max_frame_bytes: 4096,
        client_id: None,
        device_id: Some("puck-01".into()),
        protocol_version: Some(1),
        state: voiceinput_protocol::msg::HubState::Listening,
        language: "ru".into(),
        allowed_languages: vec!["ru".into()],
        zone: Some("mac".into()),
        target: Some(target.clone()),
        source: Some(SourceInfo {
            kind: SourceKind::Puck,
            id: "puck-01".into(),
            online: true,
            zone: Some("mac".into()),
        }),
        active_prompt_id: None,
        muted: Some(false),
        activation_config: Some(ActivationConfig {
            commands_enabled: true,
            button_enabled: true,
            screen_timeout_s: 15,
            voice_listen_requires_usb: false,
        }),
        server_caps: Some(ServerCaps {
            stereo_mics: true,
            archive_flac: Some(true),
            fts_search: Some(true),
        }),
    });
    write_json(
        &dir,
        "server_to_puck_hello_ok.json",
        &hello_ok.encode(None, Some(ts)).unwrap(),
    );

    let target_msg = ServerToPuck::Target(TargetPayload {
        target: target.clone(),
        changed_reason: "auto_activity".into(),
    });
    write_json(
        &dir,
        "server_to_puck_target.json",
        &target_msg.encode(None, Some(ts)).unwrap(),
    );

    let state_msg = ServerToPuck::State(StatePayload {
        state: voiceinput_protocol::msg::HubState::Recording,
        prompt_id: Some(prompt_id.into()),
        target_client_id: Some(client_id.into()),
        source_kind: Some(SourceKind::Puck),
        source_id: Some("puck-01".into()),
        zone: Some("mac".into()),
        language: "ru".into(),
        activation: Some(Activation::Button),
        source_lost: Some(false),
        finalizing: Some(0),
    });
    write_json(
        &dir,
        "server_to_puck_state.json",
        &state_msg.encode(None, Some(ts)).unwrap(),
    );

    let started = ServerToPuck::RecordingStarted(RecordingStartedPayload {
        prompt_id: prompt_id.into(),
        stream_id: stream_id.into(),
        target_client_id: Some(client_id.into()),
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
    write_json(
        &dir,
        "server_to_puck_recording_started.json",
        &started.encode(None, Some(1_767_225_601_100)).unwrap(),
    );

    let finalized = ServerToPuck::RecordingFinalized(RecordingFinalizedPayload {
        prompt_id: prompt_id.into(),
        status: PromptStatus::Ready,
        truncated: false,
        delivery_status: DeliveryStatus::Pending,
        transcript_id: Some(transcript_id.into()),
        text: Some("Открой файл".into()),
        language: "ru".into(),
        duration_ms: 4120,
        stream_id: stream_id.into(),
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
    write_json(
        &dir,
        "server_to_puck_recording_finalized.json",
        &finalized.encode(None, Some(1_767_225_605_200)).unwrap(),
    );

    let preview = ServerToPuck::Preview(PreviewPayload {
        prompt_id: prompt_id.into(),
        text: "Открой файл".into(),
        language: "ru".into(),
    });
    write_json(
        &dir,
        "server_to_puck_preview.json",
        &preview.encode(None, Some(1_767_225_602_100)).unwrap(),
    );

    let capture_start = ServerToPuck::CaptureStart(CaptureStartPayload {
        stream_id: stream_id.into(),
        activation: Activation::Commands,
        channels: 2,
        sample_rate: 16_000,
        frame_ms: 20,
        language: "ru".into(),
        pre_roll_ms: 1000,
    });
    write_json(
        &dir,
        "server_to_puck_capture_start.json",
        &capture_start.encode(None, Some(ts)).unwrap(),
    );

    let capture_stop = ServerToPuck::CaptureStop(CaptureStopPayload {
        stream_id: stream_id.into(),
        reason: StopReason::ServerShutdown,
    });
    write_json(
        &dir,
        "server_to_puck_capture_stop.json",
        &capture_stop.encode(None, Some(ts)).unwrap(),
    );

    let zone_updated = ServerToPuck::ZoneUpdated(ZoneUpdatedPayload {
        zone: "mac".into(),
        target_client_id: Some(client_id.into()),
        target_online: true,
        pinned: true,
    });
    write_json(
        &dir,
        "server_to_puck_zone_updated.json",
        &zone_updated.encode(None, Some(ts)).unwrap(),
    );

    let language = ServerToPuck::Language(LanguagePayload {
        language: "ru".into(),
        allowed: vec!["ru".into()],
    });
    write_json(
        &dir,
        "server_to_puck_language.json",
        &language.encode(None, Some(ts)).unwrap(),
    );

    let config = ServerToPuck::Config(ConfigPayload {
        screen_timeout_s: Some(15),
        brightness: Some(80),
    });
    write_json(
        &dir,
        "server_to_puck_config.json",
        &config.encode(None, Some(ts)).unwrap(),
    );

    let error = ServerToPuck::Error(ErrorPayload {
        code: "conflict".into(),
        message: "another prompt is in progress".into(),
        details: serde_json::json!({}),
    });
    write_json(
        &dir,
        "server_to_puck_error.json",
        &error.encode(None, Some(ts)).unwrap(),
    );

    let pong = ServerToPuck::Pong(PongPayload {
        nonce: 12345,
        server_time_ms: ts,
    });
    write_json(
        &dir,
        "server_to_puck_pong.json",
        &pong.encode(Some("req-1".into()), Some(ts)).unwrap(),
    );

    let text = ServerToClient::Text(TextPayload {
        prompt_id: prompt_id.into(),
        transcript_id: Some(transcript_id.into()),
        text: "Открой файл".into(),
        language: "ru".into(),
        final_: true,
        inject: true,
        mode: "paste".into(),
        created_at_ms: 1_767_225_605_200,
        auto_enter: false,
    });
    write_json(
        &dir,
        "server_to_client_text.json",
        &text.encode(None, Some(1_767_225_605_210)).unwrap(),
    );
    let text_auto = ServerToClient::Text(TextPayload {
        prompt_id: prompt_id.into(),
        transcript_id: Some(transcript_id.into()),
        text: "Открой файл".into(),
        language: "ru".into(),
        final_: true,
        inject: true,
        mode: "paste".into(),
        created_at_ms: 1_767_225_605_200,
        auto_enter: true,
    });
    write_json(
        &dir,
        "server_to_client_text_auto_enter.json",
        &text_auto.encode(None, Some(1_767_225_605_210)).unwrap(),
    );

    let puck_error = PuckToServer::Error(ErrorPayload {
        code: "audio_unavailable".into(),
        message: "voice listen disabled on battery".into(),
        details: serde_json::json!({"reason": "battery_policy"}),
    });
    write_json(
        &dir,
        "puck_to_server_error.json",
        &puck_error.encode(None, Some(ts)).unwrap(),
    );

    let puck_audio_begin = PuckToServer::AudioBegin(AudioBeginPayload {
        stream_id: stream_id.into(),
        activation: Activation::Button,
        started_reason: Some(StartedReason::Button),
        channels: 2,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(1000),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
    });
    write_json(
        &dir,
        "puck_to_server_audio_begin.json",
        &puck_audio_begin.encode(None, Some(ts)).unwrap(),
    );
}
