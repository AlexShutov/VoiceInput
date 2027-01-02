use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use voiceinput_protocol::msg::{
    make_envelope, parse_envelope_str, ArchiveAckPayload, ArchiveClearedPayload,
    ArchivePendingPayload, ArchiveStorageInfo, ArchiveStorageSetPayload,
    ArchiveStorageStatusPayload, DevicesListPayload, HardwareKind, OsKind, PowerSource, 
    PuckCapabilities, PuckHello, PuckToServer, ServerToPuck, WsEnvelope,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardState {
    Present,
    Absent,
    Full,
    Unavailable,
}

impl CardState {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "present" => Some(Self::Present),
            "absent" => Some(Self::Absent),
            "full" => Some(Self::Full),
            "unavailable" => Some(Self::Unavailable),
            _ => None,
        }
    }

    fn reason(self) -> Option<&'static str> {
        match self {
            Self::Present => None,
            Self::Absent => Some("no_card"),
            Self::Full => Some("low_space"),
            Self::Unavailable => Some("io_error"),
        }
    }

    fn supported(self) -> bool {
        matches!(self, Self::Present)
    }
}

struct Args {
    hub: String,
    token: String,
    device_id: String,
    zone: String,
    card_dir: PathBuf,
    card_state: CardState,
    ledger: PathBuf,
    script: Option<PathBuf>,
    no_archive: bool,
}

fn parse_args() -> Args {
    let mut args = std::env::args().skip(1);
    let mut hub = "ws://127.0.0.1:8720".to_string();
    let mut token = std::env::var("VOICEINPUT_PUCK_TOKEN").unwrap_or_default();
    let mut device_id = "puck-mock-01".to_string();
    let mut zone = "mac".to_string();
    let mut card_dir = PathBuf::from("./mock-puck-card");
    let mut card_state = CardState::Present;
    let mut ledger = PathBuf::from("./mock-puck-ledger.jsonl");
    let mut script = None;
    let mut no_archive = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--hub" => hub = args.next().unwrap_or_default(),
            "--token" => token = args.next().unwrap_or_default(),
            "--device-id" => device_id = args.next().unwrap_or_default(),
            "--zone" => zone = args.next().unwrap_or_default(),
            "--card-dir" => card_dir = PathBuf::from(args.next().unwrap_or_default()),
            "--card-state" => {
                card_state = CardState::parse(&args.next().unwrap_or_default())
                    .unwrap_or(CardState::Present)
            }
            "--ledger" => ledger = PathBuf::from(args.next().unwrap_or_default()),
            "--script" => script = Some(PathBuf::from(args.next().unwrap_or_default())),
            "--no-archive" => no_archive = true,
            other => eprintln!("unknown argument: {other}"),
        }
    }
    Args {
        hub,
        token,
        device_id,
        zone,
        card_dir,
        card_state,
        ledger,
        script,
        no_archive,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

pub fn sha256_file(path: &Path) -> std::io::Result<(String, u64)> {
    use std::io::Read;
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex::encode(h.finalize()), size))
}

/// Persist bytes via temp -> fsync -> rename -> read-back hash verification (VL-74).
pub fn write_atomic_verified(dir: &Path, name: &str, bytes: &[u8], expected_sha: &str) -> std::io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".tmp-{name}.{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    let dst = dir.join(name);
    fs::rename(&tmp, &dst)?;
    if let Ok(dirf) = fs::File::open(dir) {
        let _ = dirf.sync_all();
    }
    let (back_sha, back_size) = sha256_file(&dst)?;
    if back_sha != expected_sha || back_size != bytes.len() as u64 {
        let _ = fs::remove_file(&dst);
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("read-back mismatch: {back_sha} vs {expected_sha}"),
        ));
    }
    Ok(dst)
}

fn ledger_appended(path: &Path, entry: &serde_json::Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        if let Ok(line) = serde_json::to_string(entry) {
            let _ = writeln!(f, "{line}");
            let _ = f.sync_all();
        }
    }
}

fn read_ledger(path: &Path) -> Vec<serde_json::Value> {
    let Ok(s) = fs::read_to_string(path) else {
        return Vec::new();
    };
    s.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .collect()
}

fn storage_info(state: CardState, enabled: bool, card_dir: &Path, epoch: u64) -> ArchiveStorageInfo {
    let free = if state == CardState::Present {
        let files = fs::read_dir(card_dir).map(|it| it.count()).unwrap_or(0);
        Some(512 * 1024 * 1024u64 - (files as u64).min(500) * 1024)
    } else {
        None
    };
    ArchiveStorageInfo {
        supported: state.supported(),
        enabled: enabled && state.supported(),
        has_slot: Some(true),
        reason: state.reason().map(|s| s.to_string()),
        free_bytes: free,
        total_bytes: Some(512 * 1024 * 1024),
        card_id: Some("mock-card-1".into()),
        epoch: Some(epoch),
        mode: Some(if enabled { "puck_card".into() } else { "mac_local".into() }),
    }
}

fn http_base(hub: &str) -> String {
    hub.replacen("ws://", "http://", 1)
}

#[derive(Debug, Deserialize)]
struct ScriptAction {
    action: String,
    #[serde(default)]
    card_state: Option<String>,
    #[serde(default)]
    at_ms: Option<u64>,
}

enum Action {
    CardState(CardState),
    Clear,
    Quit,
}

fn parse_action(a: &ScriptAction) -> Option<Action> {
    match a.action.as_str() {
        "card_state" => CardState::parse(a.card_state.as_deref().unwrap_or("")).map(Action::CardState),
        "clear" => Some(Action::Clear),
        "quit" => Some(Action::Quit),
        _ => None,
    }
}

fn spawn_action_sources(script: Option<PathBuf>, tx: mpsc::UnboundedSender<Action>) {
    if let Some(path) = script {
        let tx_script = tx.clone();
        tokio::spawn(async move {
            let Ok(s) = fs::read_to_string(&path) else { return };
            let start = tokio::time::Instant::now();
            for line in s.lines() {
                let Ok(a) = serde_json::from_str::<ScriptAction>(line) else { continue };
                let at = a.at_ms.unwrap_or(0);
                let due = start + Duration::from_millis(at);
                tokio::time::sleep_until(due).await;
                if let Some(act) = parse_action(&a) {
                    let _ = tx_script.send(act);
                }
            }
        });
    }
    tokio::spawn(async move {
        use tokio::io::{AsyncBufReadExt, BufReader};
        let mut lines = BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let parts: Vec<&str> = line.split_whitespace().collect();
            match parts.as_slice() {
                ["card", state] => {
                    if let Some(s) = CardState::parse(state) {
                        let _ = tx.send(Action::CardState(s));
                    }
                }
                ["clear"] => {
                    let _ = tx.send(Action::Clear);
                }
                ["quit"] | ["exit"] => {
                    let _ = tx.send(Action::Quit);
                    break;
                }
                _ => {}
            }
        }
    });
}

async fn send_puck(ws: &mut (impl futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin), msg: &PuckToServer) {
    if let Ok(env) = msg.encode(None, None) {
        if let Ok(text) = serde_json::to_string(&env) {
            let _ = ws.send(Message::Text(text.into())).await;
        }
    }
}

async fn run() {
    let args = parse_args();
    let ws_url = format!(
        "{}/ws/puck?token={}",
        args.hub.trim_end_matches('/'),
        args.token
    );
    let (mut ws, _) = match tokio_tungstenite::connect_async(&ws_url).await {
        Ok(x) => x,
        Err(e) => {
            eprintln!("mock-puck: connect failed: {e}");
            std::process::exit(2);
        }
    };
    let (act_tx, mut act_rx) = mpsc::unbounded_channel::<Action>();
    spawn_action_sources(args.script.clone(), act_tx);
    let mut state = args.card_state;
    let mut enabled = !args.no_archive;
    let mut epoch = 1u64;
    let mut session_id = String::new();

    let hello = PuckHello {
        device_id: args.device_id.clone(),
        name: Some(format!("Mock puck {}", args.device_id)),
        hardware: Some(HardwareKind::Lcd185b),
        fw_version: "mock-0.1.0".into(),
        boot_id: uuid::Uuid::new_v4().to_string(),
        awake_reason: None,
        zone: args.zone.clone(),
        language: Some("en".into()),
        power_state: Some("active".into()),
        power_source: PowerSource::Usb,
        preferences: None,
        battery: None,
        capabilities: Some(PuckCapabilities {
            stereo: Some(true),
            mic_channels: Some(2),
            screen: Some(true),
            touch: Some(true),
            imu_wake: Some(true),
            ble: Some(true),
            has_slot: Some(true),
            biometric: None,
        }),
        activation_caps: None,
        selected_client_id: None,
        muted: Some(false),
        muted_changed_at_ms: None,
        muted_revision: None,
        lock_enabled: None,
        lock_revision: None,
        archive_enabled: Some(enabled),
        archive_revision: Some(epoch),
        archive_storage: Some(storage_info(state, enabled, &args.card_dir, epoch)),
    };
    send_puck(&mut ws, &PuckToServer::Hello(hello)).await;
    send_puck(
        &mut ws,
        &PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
            device_id: Some(args.device_id.clone()),
            archive_storage: storage_info(state, enabled, &args.card_dir, epoch),
        }),
    )
    .await;

    let http = reqwest::Client::new();
    let mut delivered: HashMap<String, bool> = HashMap::new();
    loop {
        tokio::select! {
            msg = ws.next() => {
                let Some(Ok(Message::Text(text))) = msg else {
                    if msg.is_none() || matches!(msg, Some(Ok(Message::Close(_)))) { break; }
                    continue;
                };
                let Ok(env) = parse_envelope_str(text.as_str()) else { continue };
                let Ok(s2p) = ServerToPuck::decode(&env) else { continue };
                match s2p {
                    ServerToPuck::HelloOk(p) => {
                        session_id = p.session_id;
                        if let Some(info) = p.archive_storage {
                            if info.enabled != enabled || info.supported != state.supported() {
                                enabled = info.enabled;
                                send_puck(&mut ws, &PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
                                    device_id: Some(args.device_id.clone()),
                                    archive_storage: storage_info(state, enabled, &args.card_dir, epoch),
                                })).await;
                            }
                        }
                    }
                    ServerToPuck::ArchiveStorageSet(p) => {
                        enabled = p.enabled && state.supported();
                        send_puck(&mut ws, &PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
                            device_id: Some(args.device_id.clone()),
                            archive_storage: storage_info(state, enabled, &args.card_dir, epoch),
                        })).await;
                    }
                    ServerToPuck::ArchivePending(p) => {
                        if !enabled || !state.supported() { continue; }
                        handle_pending(&mut ws, &http, &args, &p, &mut delivered).await;
                    }
                    ServerToPuck::ArchiveCleared(p) => {
                        if p.epoch > epoch { epoch = p.epoch; }
                    }
                    ServerToPuck::DevicesList(_p) => {
                        let _ = session_id.len();
                    }
                    _ => {}
                }
            }
            Some(act) = act_rx.recv() => {
                match act {
                    Action::CardState(s) => {
                        state = s;
                        if !state.supported() { enabled = false; }
                        send_puck(&mut ws, &PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
                            device_id: Some(args.device_id.clone()),
                            archive_storage: storage_info(state, enabled, &args.card_dir, epoch),
                        })).await;
                    }
                    Action::Clear => {
                        for entry in read_ledger(&args.ledger) {
                            if let Some(path) = entry.get("path").and_then(|v| v.as_str()) {
                                let _ = fs::remove_file(path);
                            }
                        }
                        epoch += 1;
                        ledger_appended(&args.ledger, &serde_json::json!({"event":"clear","epoch":epoch,"at_ms":now_ms()}));
                        send_puck(&mut ws, &PuckToServer::ArchiveCleared(ArchiveClearedPayload {
                            epoch,
                            cleared_at_ms: now_ms(),
                            device_id: Some(args.device_id.clone()),
                        })).await;
                        send_puck(&mut ws, &PuckToServer::ArchiveStorageStatus(ArchiveStorageStatusPayload {
                            device_id: Some(args.device_id.clone()),
                            archive_storage: storage_info(state, enabled, &args.card_dir, epoch),
                        })).await;
                    }
                    Action::Quit => break,
                }
            }
        }
    }
    let _ = ws.close(None).await;
}

async fn handle_pending<S>(
    ws: &mut S,
    http: &reqwest::Client,
    args: &Args,
    p: &ArchivePendingPayload,
    delivered: &mut HashMap<String, bool>,
) where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    if delivered.contains_key(&p.delivery_id) {
        return;
    }
    let prompt = p.prompt_id.clone().unwrap_or_else(|| p.delivery_id.clone());
    let url = format!("{}/api/v1/prompts/{}/archive-audio", http_base(&args.hub), prompt);
    let mut resp = match http
        .get(&url)
        .header("Authorization", format!("Bearer {}", args.token))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return,
    };
    let mut data: Vec<u8> = Vec::with_capacity(p.size.min(64 * 1024 * 1024) as usize);
    while let Ok(Some(chunk)) = resp.chunk().await {
        data.extend_from_slice(&chunk);
    }
    let name = format!("{}.flac", prompt);
    let dir = args.card_dir.clone();
    let sha = p.sha256.clone();
    let root = args.hub.clone();
    let _ = root;
    let res = tokio::task::spawn_blocking(move || write_atomic_verified(&dir, &name, &data, &sha)).await;
    let path = match res {
        Ok(Ok(path)) => path,
        _ => return,
    };
    let (actual_sha, actual_size) = sha256_file(&path).unwrap_or_default();
    if actual_sha != p.sha256 || actual_size != p.size {
        return;
    }
    delivered.insert(p.delivery_id.clone(), true);
    ledger_appended(
        &args.ledger,
        &serde_json::json!({
            "delivery_id": p.delivery_id,
            "prompt_id": p.prompt_id,
            "sha256": p.sha256,
            "size": p.size,
            "path": path,
            "epoch": 1,
            "acked_at_ms": now_ms(),
        }),
    );
    send_puck(
        ws,
        &PuckToServer::ArchiveAck(ArchiveAckPayload {
            delivery_id: p.delivery_id.clone(),
            sha256: p.sha256.clone(),
            size: p.size,
            ok: Some(true),
        }),
    )
    .await;
}

#[tokio::main]
async fn main() {
    run().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_write_verifies_and_rejects_bad_hash() {
        let dir = tempfile::tempdir().unwrap();
        let data = b"hello flac bytes";
        let sha = sha256_hex(data);
        let path = write_atomic_verified(dir.path(), "x.flac", data, &sha).unwrap();
        assert_eq!(fs::read(&path).unwrap(), data);
        let err = write_atomic_verified(dir.path(), "y.flac", data, &"0".repeat(64)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(!dir.path().join("y.flac").exists());
    }

    #[test]
    fn card_state_mapping() {
        assert!(CardState::Present.supported());
        assert_eq!(CardState::Absent.reason(), Some("no_card"));
        assert_eq!(CardState::Full.reason(), Some("low_space"));
        assert_eq!(CardState::Unavailable.reason(), Some("io_error"));
        let info = storage_info(CardState::Absent, true, Path::new("/tmp"), 2);
        assert!(!info.supported && !info.enabled && info.epoch == Some(2));
    }
}
