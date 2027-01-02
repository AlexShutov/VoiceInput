use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use voiceinput_protocol::msg::{
    ClientToServer, PuckToServer, ServerToClient, ServerToPuck, decode_client_to_server,
    encode_client_to_server, parse_envelope_str,
};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/v1")
}

fn roundtrip(prefix: &str) -> BTreeSet<String> {
    let dir = fixtures_dir();
    let mut seen = BTreeSet::new();
    let mut count = 0usize;
    for entry in fs::read_dir(&dir).expect("read fixtures dir") {
        let path = entry.expect("entry").path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if !name.starts_with(prefix) || !name.ends_with(".json") {
            continue;
        }
        let raw = fs::read_to_string(&path).expect("read fixture");
        let env = parse_envelope_str(&raw).unwrap_or_else(|e| panic!("{name}: {e}"));
        let original = serde_json::to_value(&env).unwrap();
        let typ;
        let encoded = match prefix {
            "server_to_puck_" => {
                let msg = ServerToPuck::decode(&env)
                    .unwrap_or_else(|e| panic!("{name}: decode s->p failed: {e}"));
                typ = msg.type_name().to_string();
                msg.encode(env.request_id.clone(), env.ts_ms)
                    .expect("encode")
            }
            "server_to_client_" => {
                let msg = ServerToClient::decode(&env)
                    .unwrap_or_else(|e| panic!("{name}: decode s->c failed: {e}"));
                typ = msg.type_name().to_string();
                msg.encode(env.request_id.clone(), env.ts_ms)
                    .expect("encode")
            }
            "puck_to_server_" => {
                let msg = PuckToServer::decode(&env)
                    .unwrap_or_else(|e| panic!("{name}: decode p->s failed: {e}"));
                typ = msg.type_name().to_string();
                msg.encode(env.request_id.clone(), env.ts_ms)
                    .expect("encode")
            }
            "client_to_server_" => {
                let msg = decode_client_to_server(&env)
                    .unwrap_or_else(|e| panic!("{name}: decode c->s failed: {e}"));
                typ = msg.type_name().to_string();
                encode_client_to_server(&msg, env.request_id.clone(), env.ts_ms).expect("encode")
            }
            _ => unreachable!(),
        };
        assert_eq!(
            serde_json::to_value(&encoded).unwrap(),
            original,
            "fixture {name} drifted from codec"
        );
        seen.insert(typ);
        count += 1;
    }
    assert!(count > 0, "no fixtures for prefix {prefix}");
    seen
}

fn assert_full_coverage(prefix: &str, seen: &BTreeSet<String>, all: &[&str]) {
    let missing: Vec<&str> = all.iter().copied().filter(|t| !seen.contains(*t)).collect();
    assert!(
        missing.is_empty(),
        "{prefix}: variants without fixture: {missing:?}"
    );
}

#[test]
fn all_server_to_puck_variants_have_fixtures() {
    let seen = roundtrip("server_to_puck_");
    assert_full_coverage("server_to_puck_", &seen, ServerToPuck::ALL_TYPES);
}

#[test]
fn all_server_to_client_variants_have_fixtures() {
    let seen = roundtrip("server_to_client_");
    assert_full_coverage("server_to_client_", &seen, ServerToClient::ALL_TYPES);
}

#[test]
fn all_puck_to_server_variants_have_fixtures() {
    let seen = roundtrip("puck_to_server_");
    assert_full_coverage("puck_to_server_", &seen, PuckToServer::ALL_TYPES);
}

#[test]
fn all_client_to_server_variants_have_fixtures() {
    let seen = roundtrip("client_to_server_");
    assert_full_coverage("client_to_server_", &seen, ClientToServer::ALL_TYPES);
}

#[test]
fn fixtures_are_english_with_one_utf8_sample() {
    let dir = fixtures_dir();
    let mut non_ascii = 0;
    for entry in fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path).unwrap();
        if raw.chars().any(|c| !c.is_ascii()) {
            non_ascii += 1;
        }
    }
    assert_eq!(non_ascii, 1, "exactly one UTF-8 sample fixture expected");
}

#[test]
fn unknown_enum_and_error_code_fallbacks_decode() {
    let raw = r#"{"v":1,"type":"hello_ok","payload":{
        "session_id":"s","server_time_ms":1,"heartbeat_interval_ms":15000,"idle_timeout_ms":60000,
        "max_frame_bytes":4096,"state":"listening","language":"en","allowed_languages":["en"],
        "target":{"mode":"auto","client_id":"7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10",
                  "reason":"future_reason_value"}}}"#;
    let env = parse_envelope_str(raw).unwrap();
    let msg = ServerToPuck::decode(&env).expect("unknown target reason must not break hello_ok");
    assert!(matches!(msg, ServerToPuck::HelloOk(_)));

    let raw = r#"{"v":1,"type":"error","payload":{"code":"brand_new","message":"x"}}"#;
    let env = parse_envelope_str(raw).unwrap();
    let msg = ServerToClient::decode(&env).unwrap();
    match msg {
        ServerToClient::Error(e) => assert_eq!(e.message, "x"),
        _ => panic!("expected error"),
    }
    let err: voiceinput_protocol::ProtocolError =
        serde_json::from_value(serde_json::json!({"code":"brand_new","message":"x"})).unwrap();
    assert_eq!(err.code.as_str(), "unknown");
}
