use serde_json::Value;
use voiceinput_protocol::msg::{PuckToServer, ServerToClient, ServerToPuck, parse_envelope_str};

fn roundtrip_server_to_puck(name: &str, raw: &str) {
    let env = parse_envelope_str(raw).expect("valid envelope");
    let msg = ServerToPuck::decode(&env).expect("decode server->puck");
    let re = msg
        .encode(env.request_id.clone(), env.ts_ms)
        .expect("encode");
    let original = serde_json::to_value(&env).unwrap();
    let encoded = serde_json::to_value(&re).unwrap();
    assert_eq!(encoded, original, "fixture {name} drifted from codec");
}

fn roundtrip_puck(name: &str, raw: &str) {
    let env = parse_envelope_str(raw).expect("valid envelope");
    let msg = PuckToServer::decode(&env).expect("decode puck->server");
    let re = msg
        .encode(env.request_id.clone(), env.ts_ms)
        .expect("encode");
    assert_eq!(
        serde_json::to_value(&re).unwrap(),
        serde_json::to_value(&env).unwrap(),
        "fixture {name} drifted from codec"
    );
}

#[test]
fn server_to_puck_fixtures_match_codec() {
    let fixtures = [
        (
            "hello_ok",
            include_str!("../../../fixtures/v1/server_to_puck_hello_ok.json"),
        ),
        (
            "target",
            include_str!("../../../fixtures/v1/server_to_puck_target.json"),
        ),
        (
            "state",
            include_str!("../../../fixtures/v1/server_to_puck_state.json"),
        ),
        (
            "recording_started",
            include_str!("../../../fixtures/v1/server_to_puck_recording_started.json"),
        ),
        (
            "recording_finalized",
            include_str!("../../../fixtures/v1/server_to_puck_recording_finalized.json"),
        ),
        (
            "preview",
            include_str!("../../../fixtures/v1/server_to_puck_preview.json"),
        ),
        (
            "capture_start",
            include_str!("../../../fixtures/v1/server_to_puck_capture_start.json"),
        ),
        (
            "capture_stop",
            include_str!("../../../fixtures/v1/server_to_puck_capture_stop.json"),
        ),
        (
            "zone_updated",
            include_str!("../../../fixtures/v1/server_to_puck_zone_updated.json"),
        ),
        (
            "language",
            include_str!("../../../fixtures/v1/server_to_puck_language.json"),
        ),
        (
            "config",
            include_str!("../../../fixtures/v1/server_to_puck_config.json"),
        ),
        (
            "error",
            include_str!("../../../fixtures/v1/server_to_puck_error.json"),
        ),
        (
            "pong",
            include_str!("../../../fixtures/v1/server_to_puck_pong.json"),
        ),
    ];
    for (name, raw) in fixtures {
        roundtrip_server_to_puck(name, raw);
    }
}

#[test]
fn puck_to_server_fixtures_match_codec() {
    roundtrip_puck(
        "error",
        include_str!("../../../fixtures/v1/puck_to_server_error.json"),
    );
    roundtrip_puck(
        "audio_begin",
        include_str!("../../../fixtures/v1/puck_to_server_audio_begin.json"),
    );
}

#[test]
fn server_to_client_text_fixture_decodes() {
    let raw = include_str!("../../../fixtures/v1/server_to_client_text.json");
    let env = parse_envelope_str(raw).unwrap();
    let msg = ServerToClient::decode(&env).unwrap();
    let re = msg.encode(env.request_id.clone(), env.ts_ms).unwrap();
    let original: Value = serde_json::to_value(&env).unwrap();
    assert_eq!(serde_json::to_value(&re).unwrap(), original);
    let auto = include_str!("../../../fixtures/v1/server_to_client_text_auto_enter.json");
    let auto_env = parse_envelope_str(auto).unwrap();
    match ServerToClient::decode(&auto_env).unwrap() {
        ServerToClient::Text(p) => {
            assert!(p.auto_enter);
            assert_eq!(p.text, "Открой файл");
        }
        _ => panic!("expected auto_enter text"),
    }
    let recorded = include_str!("../../../fixtures/v1/server_to_puck_recording_finalized.json");
    let rec_env = parse_envelope_str(recorded).unwrap();
    match ServerToPuck::decode(&rec_env).unwrap() {
        ServerToPuck::RecordingFinalized(p) => {
            assert_eq!(p.text.as_deref(), Some("Открой файл"));
        }
        _ => panic!("expected recording.finalized"),
    }
}
