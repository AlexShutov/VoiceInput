use std::fs;
use std::path::{Path, PathBuf};
use voiceinput_protocol::msg::*;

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
    let device_id = "puck-01";
    let session_id = "0195c1c2-1111-7222-8333-444455556666";
    let prompt_id = "0195c1a0-1111-7222-8333-444455556666";
    let transcript_id = "0195c1b1-1111-7222-8333-444455556666";
    let stream_id = "a1b2c3d4-1111-4222-8333-444455556666";
    let boot_id = "0b6f0c34-1111-4222-8333-444455556666";
    let cp_session_id = "srv-ws-puck-0001";
    let ts = 1_767_225_600_100u64;

    let target = TargetRef {
        mode: Some(TargetMode::Auto),
        client_id: Some(client_id.into()),
        name: Some("MacBook Pro Alex".into()),
        zone: Some("mac".into()),
        source_kind: Some(SourceKind::Puck),
        source_id: Some(device_id.into()),
        reason: Some(TargetReason::AutoActivity),
    };
    let devices = vec![
        DeviceEntry {
            client_id: client_id.into(),
            name: "MacBook Pro Alex".into(),
            os: OsKind::Macos,
            zone: Some("mac".into()),
            online: true,
            last_seen_ms: Some(ts),
        },
        DeviceEntry {
            client_id: "8d1b2f63-9f1d-4b62-ae77-1a5d2dac2b21".into(),
            name: "Office PC".into(),
            os: OsKind::Windows,
            zone: Some("win".into()),
            online: false,
            last_seen_ms: Some(ts - 60_000),
        },
    ];
    let preview_text = "Open the file";

    let hello_ok_puck = HelloOkPayload {
        session_id: cp_session_id.into(),
        server_time_ms: ts,
        heartbeat_interval_ms: 15_000,
        idle_timeout_ms: 60_000,
        max_frame_bytes: 4096,
        client_id: None,
        device_id: Some(device_id.into()),
        protocol_version: Some(1),
        state: HubState::Listening,
        language: "en".into(),
        allowed_languages: vec!["en".into()],
        zone: Some("mac".into()),
        target: Some(target.clone()),
        source: Some(SourceInfo {
            kind: SourceKind::Puck,
            id: device_id.into(),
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
            receiver_select: Some(true),
            biometric: Some(true),
        }),
        devices: Some(devices.clone()),
        selected_client_id: Some(client_id.into()),
        revision: Some(7),
        archive_storage: Some(ArchiveStorageInfo {
            supported: true,
            enabled: false,
            has_slot: Some(true),
            reason: None,
            free_bytes: Some(14_000_000_000),
            total_bytes: Some(16_000_000_000),
            card_id: Some("card-1".into()),
            epoch: Some(1),
            mode: Some("mac_local".into()),
        }),
    };
    let hello_ok_client = HelloOkPayload {
        client_id: Some(client_id.into()),
        device_id: None,
        ..hello_ok_puck.clone()
    };

    // ---- server -> puck ----
    let s2p: Vec<(&str, ServerToPuck)> = vec![
        ("hello_ok", ServerToPuck::HelloOk(hello_ok_puck)),
        (
            "target",
            ServerToPuck::Target(TargetPayload {
                target: target.clone(),
                changed_reason: "auto_activity".into(),
            }),
        ),
        (
            "state",
            ServerToPuck::State(StatePayload {
                state: HubState::Recording,
                prompt_id: Some(prompt_id.into()),
                target_client_id: Some(client_id.into()),
                source_kind: Some(SourceKind::Puck),
                source_id: Some(device_id.into()),
                zone: Some("mac".into()),
                language: "en".into(),
                activation: Some(Activation::Button),
                source_lost: Some(false),
                finalizing: Some(0),
            }),
        ),
        (
            "recording_started",
            ServerToPuck::RecordingStarted(RecordingStartedPayload {
                prompt_id: prompt_id.into(),
                stream_id: stream_id.into(),
                target_client_id: Some(client_id.into()),
                target_zone: Some("mac".into()),
                source_kind: SourceKind::Puck,
                source_id: device_id.into(),
                language: "en".into(),
                activation: Activation::Button,
                target_reason: "trigger".into(),
                started_at_ms: ts + 1000,
                max_duration_ms: 300_000,
                archive_upload_requested: false,
            }),
        ),
        (
            "recording_finalized",
            ServerToPuck::RecordingFinalized(RecordingFinalizedPayload {
                prompt_id: prompt_id.into(),
                status: PromptStatus::Ready,
                truncated: false,
                delivery_status: DeliveryStatus::Pending,
                transcript_id: Some(transcript_id.into()),
                text: Some("Open the file".into()),
                language: "en".into(),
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
            }),
        ),
        (
            "text",
            ServerToPuck::Text(TextPayload {
                prompt_id: prompt_id.into(),
                transcript_id: Some(transcript_id.into()),
                text: preview_text.into(),
                language: "en".into(),
                final_: true,
                inject: true,
                mode: "paste".into(),
                created_at_ms: ts + 5000,
                auto_enter: false,
            }),
        ),
        (
            "preview",
            ServerToPuck::Preview(PreviewPayload {
                prompt_id: prompt_id.into(),
                text: preview_text.into(),
                language: "en".into(),
                revision: Some(3),
                stable_chars: Some(8),
                stable_words: Some(2),
            }),
        ),
        (
            "capture_start",
            ServerToPuck::CaptureStart(CaptureStartPayload {
                stream_id: stream_id.into(),
                activation: Activation::Commands,
                channels: 2,
                sample_rate: 16_000,
                frame_ms: 20,
                language: "en".into(),
                pre_roll_ms: 1000,
            }),
        ),
        (
            "capture_stop",
            ServerToPuck::CaptureStop(CaptureStopPayload {
                stream_id: stream_id.into(),
                reason: StopReason::ServerShutdown,
            }),
        ),
        (
            "zone_updated",
            ServerToPuck::ZoneUpdated(ZoneUpdatedPayload {
                zone: "mac".into(),
                target_client_id: Some(client_id.into()),
                target_online: true,
                pinned: true,
            }),
        ),
        (
            "language",
            ServerToPuck::Language(LanguagePayload {
                language: "en".into(),
                allowed: vec!["en".into()],
            }),
        ),
        (
            "config",
            ServerToPuck::Config(ConfigPayload {
                screen_timeout_s: Some(15),
                brightness: Some(80),
            }),
        ),
        (
            "error",
            ServerToPuck::Error(ErrorPayload {
                code: "conflict".into(),
                message: "another prompt is in progress".into(),
                details: serde_json::json!({}),
            }),
        ),
        (
            "pong",
            ServerToPuck::Pong(PongPayload {
                nonce: 12345,
                server_time_ms: ts,
            }),
        ),
        (
            "devices_list",
            ServerToPuck::DevicesList(DevicesListPayload {
                devices: devices.clone(),
                selected_client_id: Some(client_id.into()),
                revision: 7,
                session_id: Some(cp_session_id.into()),
            }),
        ),
        (
            "prompt_segment",
            ServerToPuck::PromptSegment(PromptSegmentPayload {
                prompt_id: prompt_id.into(),
                revision: Some(2),
            }),
        ),
        (
            "enroll_text",
            ServerToPuck::EnrollText(EnrollTextPayload {
                session_id: session_id.into(),
                text: "One two three".into(),
                words: vec!["One".into(), "two".into(), "three".into()],
                revision: Some(1),
            }),
        ),
        (
            "enroll_progress",
            ServerToPuck::EnrollProgress(EnrollProgressPayload {
                session_id: session_id.into(),
                read_words: 2,
                current_word: 2,
                speech_ms: 1200,
                marked_words: vec![0, 1],
                can_finish: false,
            }),
        ),
        (
            "enroll_done",
            ServerToPuck::EnrollDone(EnrollDonePayload {
                session_id: session_id.into(),
                status: "completed".into(),
                reason: None,
                voiceprint: None,
                error: None,
            }),
        ),
        (
            "enroll_approve_required",
            ServerToPuck::EnrollApproveRequired(EnrollApproveRequiredPayload {
                session_id: session_id.into(),
                voiceprint_id: None,
                reason: Some("check_failed".into()),
                deadline_ms: Some(60_000),
            }),
        ),
        (
            "enroll_approved",
            ServerToPuck::EnrollApproved(EnrollApprovedPayload {
                session_id: session_id.into(),
                approved: true,
            }),
        ),
        (
            "biometric_lock",
            ServerToPuck::BiometricLock(BiometricLockPayload {
                state: "active".into(),
                reason: None,
                voiceprint_id: Some("vp-1".into()),
                checksum: None,
                mode: Some("enforcing".into()),
            }),
        ),
        (
            "biometric_state",
            ServerToPuck::BiometricState(BiometricStatePayload {
                state: "owner".into(),
                score: Some(0.82),
                prompt_id: Some(prompt_id.into()),
            }),
        ),
        (
            "biometric_result",
            ServerToPuck::BiometricResult(BiometricResultPayload {
                prompt_id: prompt_id.into(),
                status: "verified".into(),
                coverage: Some(1.0),
                foreign_ms: Some(0),
                mean_score: Some(0.82),
            }),
        ),
        (
            "biometric_key_delete",
            ServerToPuck::BiometricKeyDelete(BiometricKeyDeletePayload {
                voiceprint_id: "vp-1".into(),
                checksum_sha256: None,
            }),
        ),
        (
            "biometric_disabled_set",
            ServerToPuck::BiometricDisabledSet(BiometricDisabledSetPayload {
                disabled: true,
                revision: Some(4),
            }),
        ),
        (
            "biometric_test_ready",
            ServerToPuck::BiometricTestReady(BiometricTestReadyPayload {
                session_id: session_id.into(),
                purpose: Some("disable_lock".into()),
                hint: Some("Read the phrase".into()),
                phrase: Some("I confirm disabling biometric lock".into()),
                min_speech_ms: Some(2000),
                can_finish: Some(false),
            }),
        ),
        (
            "biometric_test_result",
            ServerToPuck::BiometricTestResult(BiometricTestResultPayload {
                session_id: session_id.into(),
                purpose: Some("check".into()),
                status: "ok".into(),
                score: Some(0.81),
                threshold: Some(0.65),
                phrase_match: None,
                voiceprint_id: Some("vp-1".into()),
            }),
        ),
        (
            "archive_storage_set",
            ServerToPuck::ArchiveStorageSet(ArchiveStorageSetPayload {
                enabled: true,
                revision: Some(5),
            }),
        ),
        (
            "archive_storage_changed",
            ServerToPuck::ArchiveStorageChanged(ArchiveStorageChangedPayload {
                mode: "puck_card".into(),
                device_id: Some(device_id.into()),
                archive_storage: None,
            }),
        ),
        (
            "archive_pending",
            ServerToPuck::ArchivePending(ArchivePendingPayload {
                delivery_id: "dlv-1".into(),
                prompt_id: Some(prompt_id.into()),
                sha256: "a".repeat(64),
                size: 57_834,
                path: Some("2026-01-01/120000_test.flac".into()),
            }),
        ),
        (
            "archive_cleared",
            ServerToPuck::ArchiveCleared(ArchiveClearedPayload {
                epoch: 2,
                cleared_at_ms: ts,
                device_id: Some(device_id.into()),
            }),
        ),
    ];
    for (name, msg) in &s2p {
        write_json(
            &dir,
            &format!("server_to_puck_{name}.json"),
            &msg.encode(None, Some(ts)).expect("encode"),
        );
    }

    // ---- server -> client ----
    let s2c: Vec<(&str, ServerToClient)> = vec![
        ("hello_ok", ServerToClient::HelloOk(hello_ok_client)),
        (
            "target",
            ServerToClient::Target(TargetPayload {
                target: target.clone(),
                changed_reason: "auto_activity".into(),
            }),
        ),
        (
            "state",
            ServerToClient::State(StatePayload {
                state: HubState::Listening,
                prompt_id: None,
                target_client_id: Some(client_id.into()),
                source_kind: Some(SourceKind::Puck),
                source_id: Some(device_id.into()),
                zone: Some("mac".into()),
                language: "en".into(),
                activation: None,
                source_lost: None,
                finalizing: Some(0),
            }),
        ),
        (
            "recording_started",
            ServerToClient::RecordingStarted(RecordingStartedPayload {
                prompt_id: prompt_id.into(),
                stream_id: stream_id.into(),
                target_client_id: Some(client_id.into()),
                target_zone: Some("mac".into()),
                source_kind: SourceKind::Puck,
                source_id: device_id.into(),
                language: "en".into(),
                activation: Activation::Button,
                target_reason: "trigger".into(),
                started_at_ms: ts,
                max_duration_ms: 300_000,
                archive_upload_requested: true,
            }),
        ),
        (
            "recording_finalized",
            ServerToClient::RecordingFinalized(RecordingFinalizedPayload {
                prompt_id: prompt_id.into(),
                status: PromptStatus::Ready,
                truncated: false,
                delivery_status: DeliveryStatus::Pending,
                transcript_id: Some(transcript_id.into()),
                text: Some(preview_text.into()),
                language: "en".into(),
                duration_ms: 4120,
                stream_id: stream_id.into(),
                record_start_sample: Some(800),
                record_end_sample: Some(66_720),
                usage: None,
                archived: true,
                archive_upload_expected: false,
                error: None,
            }),
        ),
        (
            "text",
            ServerToClient::Text(TextPayload {
                prompt_id: prompt_id.into(),
                transcript_id: Some(transcript_id.into()),
                text: preview_text.into(),
                language: "en".into(),
                final_: true,
                inject: true,
                mode: "paste".into(),
                created_at_ms: ts,
                auto_enter: false,
            }),
        ),
        (
            "text_auto_enter",
            ServerToClient::Text(TextPayload {
                prompt_id: prompt_id.into(),
                transcript_id: Some(transcript_id.into()),
                text: preview_text.into(),
                language: "en".into(),
                final_: true,
                inject: true,
                mode: "paste".into(),
                created_at_ms: ts,
                auto_enter: true,
            }),
        ),
        (
            "preview",
            ServerToClient::Preview(PreviewPayload {
                prompt_id: prompt_id.into(),
                text: preview_text.into(),
                language: "en".into(),
                revision: Some(4),
                stable_chars: Some(8),
                stable_words: Some(2),
            }),
        ),
        (
            "capture_start",
            ServerToClient::CaptureStart(CaptureStartPayload {
                stream_id: stream_id.into(),
                activation: Activation::Commands,
                channels: 1,
                sample_rate: 16_000,
                frame_ms: 20,
                language: "en".into(),
                pre_roll_ms: 1000,
            }),
        ),
        (
            "capture_stop",
            ServerToClient::CaptureStop(CaptureStopPayload {
                stream_id: stream_id.into(),
                reason: StopReason::Muted,
            }),
        ),
        (
            "language",
            ServerToClient::Language(LanguagePayload {
                language: "en".into(),
                allowed: vec!["en".into()],
            }),
        ),
        (
            "error",
            ServerToClient::Error(ErrorPayload {
                code: "unknown_client".into(),
                message: "unknown client".into(),
                details: serde_json::json!({}),
            }),
        ),
        (
            "pong",
            ServerToClient::Pong(PongPayload {
                nonce: 7,
                server_time_ms: ts,
            }),
        ),
        (
            "devices_list",
            ServerToClient::DevicesList(DevicesListPayload {
                devices: devices.clone(),
                selected_client_id: None,
                revision: 7,
                session_id: Some(cp_session_id.into()),
            }),
        ),
        (
            "prompt_segment",
            ServerToClient::PromptSegment(PromptSegmentPayload {
                prompt_id: prompt_id.into(),
                revision: Some(1),
            }),
        ),
        (
            "enroll_text",
            ServerToClient::EnrollText(EnrollTextPayload {
                session_id: session_id.into(),
                text: "One two three".into(),
                words: vec!["One".into(), "two".into(), "three".into()],
                revision: Some(1),
            }),
        ),
        (
            "enroll_progress",
            ServerToClient::EnrollProgress(EnrollProgressPayload {
                session_id: session_id.into(),
                read_words: 3,
                current_word: 3,
                speech_ms: 15000,
                marked_words: vec![0, 1, 2],
                can_finish: true,
            }),
        ),
        (
            "enroll_done",
            ServerToClient::EnrollDone(EnrollDonePayload {
                session_id: session_id.into(),
                status: "completed".into(),
                reason: None,
                voiceprint: None,
                error: None,
            }),
        ),
        (
            "enroll_approve_required",
            ServerToClient::EnrollApproveRequired(EnrollApproveRequiredPayload {
                session_id: session_id.into(),
                voiceprint_id: None,
                reason: Some("check_failed".into()),
                deadline_ms: Some(60_000),
            }),
        ),
        (
            "enroll_approved",
            ServerToClient::EnrollApproved(EnrollApprovedPayload {
                session_id: session_id.into(),
                approved: false,
            }),
        ),
        (
            "biometric_lock",
            ServerToClient::BiometricLock(BiometricLockPayload {
                state: "active".into(),
                reason: None,
                voiceprint_id: Some("vp-1".into()),
                checksum: Some("b".repeat(64)),
                mode: Some("enforcing".into()),
            }),
        ),
        (
            "biometric_state",
            ServerToClient::BiometricState(BiometricStatePayload {
                state: "silent".into(),
                score: Some(0.0),
                prompt_id: Some(prompt_id.into()),
            }),
        ),
        (
            "biometric_result",
            ServerToClient::BiometricResult(BiometricResultPayload {
                prompt_id: prompt_id.into(),
                status: "none".into(),
                coverage: Some(0.0),
                foreign_ms: Some(1200),
                mean_score: Some(0.2),
            }),
        ),
        (
            "biometric_disabled_set",
            ServerToClient::BiometricDisabledSet(BiometricDisabledSetPayload {
                disabled: false,
                revision: Some(6),
            }),
        ),
        (
            "biometric_test_ready",
            ServerToClient::BiometricTestReady(BiometricTestReadyPayload {
                session_id: session_id.into(),
                purpose: Some("check".into()),
                hint: Some("Read the phrase".into()),
                phrase: None,
                min_speech_ms: Some(5000),
                can_finish: Some(false),
            }),
        ),
        (
            "biometric_test_result",
            ServerToClient::BiometricTestResult(BiometricTestResultPayload {
                session_id: session_id.into(),
                purpose: Some("check".into()),
                status: "score_low".into(),
                score: Some(0.41),
                threshold: Some(0.65),
                phrase_match: None,
                voiceprint_id: Some("vp-1".into()),
            }),
        ),
        (
            "archive_storage_set",
            ServerToClient::ArchiveStorageSet(ArchiveStorageSetPayload {
                enabled: false,
                revision: Some(8),
            }),
        ),
        (
            "archive_storage_changed",
            ServerToClient::ArchiveStorageChanged(ArchiveStorageChangedPayload {
                mode: "mac_local".into(),
                device_id: None,
                archive_storage: None,
            }),
        ),
        (
            "archive_pending",
            ServerToClient::ArchivePending(ArchivePendingPayload {
                delivery_id: "dlv-2".into(),
                prompt_id: Some(prompt_id.into()),
                sha256: "c".repeat(64),
                size: 1234,
                path: None,
            }),
        ),
        (
            "archive_cleared",
            ServerToClient::ArchiveCleared(ArchiveClearedPayload {
                epoch: 3,
                cleared_at_ms: ts,
                device_id: None,
            }),
        ),
        (
            "text_utf8",
            ServerToClient::Text(TextPayload {
                prompt_id: prompt_id.into(),
                transcript_id: None,
                text: "Привет, мир".into(),
                language: "en".into(),
                final_: true,
                inject: true,
                mode: "paste".into(),
                created_at_ms: ts,
                auto_enter: false,
            }),
        ),
    ];
    for (name, msg) in &s2c {
        write_json(
            &dir,
            &format!("server_to_client_{name}.json"),
            &msg.encode(None, Some(ts)).expect("encode"),
        );
    }

    // ---- client -> server ----
    let c2s: Vec<(&str, ClientToServer)> = vec![
        (
            "hello",
            ClientToServer::Hello(ClientHello {
                client_id: client_id.into(),
                name: "MacBook Pro Alex".into(),
                os: OsKind::Macos,
                zone: "mac".into(),
                app_version: Some("0.1.0".into()),
                boot_id: boot_id.into(),
                language: Some("en".into()),
                preferences: Some(Preferences {
                    voice_commands: Some(true),
                    language: Some("en".into()),
                }),
                capabilities: Some(ClientCapabilities {
                    audio_capture: true,
                    archive_upload: true,
                    injection: true,
                    hotkey_ptt: true,
                }),
            }),
        ),
        (
            "preferences_set",
            ClientToServer::PreferencesSet(PreferencesSet {
                voice_commands: Some(false),
                language: Some("en".into()),
            }),
        ),
        (
            "activity",
            ClientToServer::Activity(ActivityPayload {
                idle_ms: 120,
                last_input: Some("keyboard".into()),
                screen_locked: Some(false),
                on_ac_power: Some(true),
            }),
        ),
        (
            "select_target",
            ClientToServer::SelectTarget(SelectTargetPayload {
                mode: SelectMode::Explicit,
                target_client_id: Some(client_id.into()),
                source: Some("client_ui".into()),
            }),
        ),
        (
            "set_language",
            ClientToServer::SetLanguage(SetLanguagePayload {
                language: "en".into(),
            }),
        ),
        (
            "cancel",
            ClientToServer::Cancel(CancelPayload {
                prompt_id: Some(prompt_id.into()),
            }),
        ),
        (
            "audio_begin",
            ClientToServer::AudioBegin(AudioBeginPayload {
                stream_id: stream_id.into(),
                activation: Activation::Hotkey,
                started_reason: Some(StartedReason::Hotkey),
                channels: 1,
                sample_rate: 16_000,
                frame_ms: 20,
                pre_roll_ms: Some(0),
                resume_of_stream_id: None,
                language_hint: Some("en".into()),
                input_device: Some(InputDevice {
                    id: "coreaudio:builtin-mic".into(),
                    name: Some("MacBook Pro Microphone".into()),
                    transport: Some("built_in".into()),
                }),
                session_id: None,
            }),
        ),
        (
            "audio_end",
            ClientToServer::AudioEnd(AudioEndPayload {
                stream_id: stream_id.into(),
                reason: AudioEndReason::HotkeyReleased,
            }),
        ),
        (
            "button",
            ClientToServer::Button(ButtonPayload {
                action: ButtonAction::Up,
                press_id: Some(4),
                hold_ms: Some(900),
                gesture: Some(ButtonGesture::PushToTalk),
            }),
        ),
        (
            "text_ack",
            ClientToServer::TextAck(TextAckPayload {
                prompt_id: prompt_id.into(),
                ok: true,
                method: Some("clipboard_paste".into()),
                duplicate: Some(false),
                error: None,
            }),
        ),
        (
            "error",
            ClientToServer::Error(ErrorPayload {
                code: "mic_unavailable".into(),
                message: "microphone permission denied".into(),
                details: serde_json::json!({"stream_id": stream_id}),
            }),
        ),
        ("ping", ClientToServer::Ping(PingPayload { nonce: 3 })),
        (
            "enroll_begin",
            ClientToServer::EnrollBegin(EnrollBeginPayload {
                session_id: session_id.into(),
                source: Some(SourceKind::MacMic),
                device_id: Some(client_id.into()),
                replace: false,
                stream_id: None,
                mode: Some("in_stream".into()),
            }),
        ),
        (
            "enroll_finish",
            ClientToServer::EnrollFinish(EnrollFinishPayload {
                session_id: session_id.into(),
            }),
        ),
        (
            "enroll_cancel",
            ClientToServer::EnrollCancel(EnrollCancelPayload {
                session_id: session_id.into(),
            }),
        ),
        (
            "enroll_approve",
            ClientToServer::EnrollApprove(EnrollApprovePayload {
                session_id: session_id.into(),
                approved: false,
            }),
        ),
        (
            "biometric_test_begin",
            ClientToServer::BiometricTestBegin(BiometricTestBeginPayload {
                session_id: session_id.into(),
                purpose: "check".into(),
                source: Some(SourceKind::MacMic),
                device_id: Some(client_id.into()),
                voiceprint_id: None,
                stream_id: None,
            }),
        ),
    ];
    for (name, msg) in &c2s {
        write_json(
            &dir,
            &format!("client_to_server_{name}.json"),
            &voiceinput_protocol::msg::encode_client_to_server(msg, None, Some(ts))
                .expect("encode"),
        );
    }

    // ---- puck -> server ----
    let p2s: Vec<(&str, PuckToServer)> = vec![
        (
            "hello",
            PuckToServer::Hello(PuckHello {
                device_id: device_id.into(),
                name: Some("Puck Desk".into()),
                hardware: Some(HardwareKind::Lcd185b),
                fw_version: "0.1.0".into(),
                boot_id: boot_id.into(),
                awake_reason: Some(AwakeReason::Button),
                zone: "mac".into(),
                language: Some("en".into()),
                power_state: Some("active".into()),
                power_source: PowerSource::Usb,
                preferences: Some(Preferences {
                    voice_commands: Some(false),
                    language: None,
                }),
                battery: Some(BatteryState {
                    percent: 87,
                    charging: Some(true),
                    voltage_mv: Some(4020),
                    power_source: Some(PowerSource::Usb),
                }),
                capabilities: Some(PuckCapabilities {
                    stereo: Some(true),
                    mic_channels: Some(2),
                    screen: Some(true),
                    touch: Some(true),
                    imu_wake: Some(true),
                    ble: Some(true),
                    has_slot: Some(true),
                    biometric: Some(true),
                }),
                activation_caps: Some(vec!["button".into(), "commands".into()]),
                selected_client_id: Some(client_id.into()),
                muted: Some(false),
                muted_changed_at_ms: Some(ts - 5000),
                muted_revision: Some(2),
                lock_enabled: Some(true),
                lock_revision: Some(1),
                archive_enabled: Some(false),
                archive_revision: Some(1),
                archive_storage: Some(ArchiveStorageInfo {
                    supported: true,
                    enabled: false,
                    has_slot: Some(true),
                    reason: None,
                    free_bytes: None,
                    total_bytes: None,
                    card_id: None,
                    epoch: Some(1),
                    mode: Some("mac_local".into()),
                }),
            }),
        ),
        (
            "preferences_set",
            PuckToServer::PreferencesSet(PreferencesSet {
                voice_commands: Some(true),
                language: None,
            }),
        ),
        (
            "zone_set",
            PuckToServer::ZoneSet(ZoneSetPayload {
                zone: "mac".into(),
                source: Some("legacy".into()),
            }),
        ),
        (
            "button",
            PuckToServer::Button(ButtonPayload {
                action: ButtonAction::Down,
                press_id: Some(1),
                hold_ms: None,
                gesture: None,
            }),
        ),
        (
            "button_up_toggle",
            PuckToServer::Button(ButtonPayload {
                action: ButtonAction::Up,
                press_id: Some(1),
                hold_ms: Some(120),
                gesture: Some(ButtonGesture::Toggle),
            }),
        ),
        (
            "mute_set",
            PuckToServer::MuteSet(MuteSetPayload { muted: true }),
        ),
        (
            "battery",
            PuckToServer::Battery(BatteryState {
                percent: 86,
                charging: Some(false),
                voltage_mv: Some(3980),
                power_source: Some(PowerSource::Battery),
            }),
        ),
        (
            "audio_begin",
            PuckToServer::AudioBegin(AudioBeginPayload {
                stream_id: stream_id.into(),
                activation: Activation::Button,
                started_reason: Some(StartedReason::Button),
                channels: 2,
                sample_rate: 16_000,
                frame_ms: 20,
                pre_roll_ms: Some(1000),
                resume_of_stream_id: None,
                language_hint: None,
                input_device: None,
                session_id: None,
            }),
        ),
        (
            "audio_end",
            PuckToServer::AudioEnd(AudioEndPayload {
                stream_id: stream_id.into(),
                reason: AudioEndReason::ButtonReleased,
            }),
        ),
        (
            "set_language",
            PuckToServer::SetLanguage(SetLanguagePayload {
                language: "en".into(),
            }),
        ),
        (
            "cancel",
            PuckToServer::Cancel(CancelPayload { prompt_id: None }),
        ),
        (
            "error",
            PuckToServer::Error(ErrorPayload {
                code: "audio_unavailable".into(),
                message: "voice listen disabled on battery".into(),
                details: serde_json::json!({"reason": "battery_policy"}),
            }),
        ),
        ("ping", PuckToServer::Ping(PingPayload { nonce: 9 })),
        (
            "select_target",
            PuckToServer::SelectTarget(SelectTargetPayload {
                mode: SelectMode::Explicit,
                target_client_id: Some(client_id.into()),
                source: Some("puck_touch".into()),
            }),
        ),
        (
            "enroll_begin",
            PuckToServer::EnrollBegin(EnrollBeginPayload {
                session_id: session_id.into(),
                source: Some(SourceKind::Puck),
                device_id: Some(device_id.into()),
                replace: true,
                stream_id: None,
                mode: None,
            }),
        ),
        (
            "enroll_finish",
            PuckToServer::EnrollFinish(EnrollFinishPayload {
                session_id: session_id.into(),
            }),
        ),
        (
            "enroll_cancel",
            PuckToServer::EnrollCancel(EnrollCancelPayload {
                session_id: session_id.into(),
            }),
        ),
        (
            "biometric_key",
            PuckToServer::BiometricKey(BiometricKeyPayload {
                voiceprint: Some(VoiceprintEnvelope {
                    schema: "voiceinput.voiceprint.v1".into(),
                    purpose: Some("enrollment".into()),
                    payload: "{\"voiceprint_id\":\"vp-1\"}".into(),
                    checksum_sha256: "d".repeat(64),
                }),
                present: true,
                device_id: Some(device_id.into()),
            }),
        ),
        (
            "biometric_read",
            PuckToServer::BiometricRead(BiometricReadPayload {
                device_id: Some(device_id.into()),
            }),
        ),
        (
            "biometric_key_deleted",
            PuckToServer::BiometricKeyDeleted(BiometricKeyDeletedPayload {
                voiceprint_id: "vp-1".into(),
                ok: true,
                error: None,
            }),
        ),
        (
            "biometric_disabled",
            PuckToServer::BiometricDisabled(BiometricDisabledPayload {
                disabled: true,
                revision: Some(3),
            }),
        ),
        (
            "archive_storage_status",
            PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
                device_id: Some(device_id.into()),
                archive_storage: ArchiveStorageInfo {
                    supported: true,
                    enabled: true,
                    has_slot: Some(true),
                    reason: None,
                    free_bytes: Some(1_000_000),
                    total_bytes: Some(16_000_000_000),
                    card_id: Some("card-1".into()),
                    epoch: Some(2),
                    mode: Some("puck_card".into()),
                },
            }),
        ),
        (
            "archive_ack",
            PuckToServer::ArchiveAck(ArchiveAckPayload {
                delivery_id: "dlv-1".into(),
                sha256: "e".repeat(64),
                size: 57_834,
                ok: Some(true),
            }),
        ),
        (
            "archive_cleared",
            PuckToServer::ArchiveCleared(ArchiveClearedPayload {
                epoch: 2,
                cleared_at_ms: ts,
                device_id: Some(device_id.into()),
            }),
        ),
        (
            "biometric_test_begin",
            PuckToServer::BiometricTestBegin(BiometricTestBeginPayload {
                session_id: session_id.into(),
                purpose: "disable_lock".into(),
                source: Some(SourceKind::Puck),
                device_id: Some(device_id.into()),
                voiceprint_id: Some("vp-1".into()),
                stream_id: None,
            }),
        ),
    ];
    for (name, msg) in &p2s {
        write_json(
            &dir,
            &format!("puck_to_server_{name}.json"),
            &msg.encode(None, Some(ts)).expect("encode"),
        );
    }
}
