mod common;

use common::*;
use futures_util::StreamExt;
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::sleep;
use voice_input_server::archive::wav::build_wav_pcm16;
use voice_input_server::asr::mock::{MockScript, MockStreamEvent, MockWord};
use voiceinput_protocol::msg::{
    AudioEndReason, ButtonAction, ButtonPayload, CancelPayload, PowerSource, TextAckPayload,
};

async fn extract_stream_id(ws: &mut WsClient) -> String {
    let env = ws
        .wait_type("capture.start", 2000)
        .await
        .expect("capture.start expected");
    env.payload["stream_id"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_client_full_flow_and_http() {
    let server = spawn_mock(
        |cfg| {
            cfg.protocol.client_idle_timeout_ms = 20_000;
        },
        commands_script(),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "MacBook Alex", "mac", true);
    ws.send_env("hello", Some("hello-1".into()), &hello).await;

    // First message must be hello_ok (ordering guarantee).
    let first = ws.recv_env(2000).await.expect("hello_ok");
    assert_eq!(first.typ, "hello_ok");
    assert_eq!(first.v, 1);
    assert_eq!(first.payload["client_id"], json!(client_id));
    assert_eq!(first.payload["language"], json!("ru"));

    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;

    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await; // 8 seconds of 20ms frames

    let collected = ws
        .collect_until(5000, |e| e.typ == "recording.finalized")
        .await;
    let started_env = collected
        .iter()
        .find(|e| e.typ == "recording.started")
        .expect("recording.started")
        .clone();
    assert_eq!(started_env.payload["source_kind"], json!("mac_mic"));
    assert_eq!(started_env.payload["activation"], json!("commands"));
    assert_eq!(started_env.payload["target_reason"], json!("current"));
    assert_eq!(started_env.payload["target_client_id"], json!(client_id));
    assert_eq!(started_env.payload["archive_upload_requested"], json!(true));
    let prompt_id = started_env.payload["prompt_id"]
        .as_str()
        .unwrap()
        .to_string();

    let finalized_env = collected
        .iter()
        .find(|e| e.typ == "recording.finalized")
        .expect("recording.finalized")
        .clone();
    assert_eq!(finalized_env.payload["prompt_id"], json!(prompt_id));
    assert_eq!(finalized_env.payload["status"], json!("ready"));
    assert_eq!(finalized_env.payload["truncated"], json!(false));
    assert_eq!(finalized_env.payload["delivery_status"], json!("pending"));
    assert_eq!(finalized_env.payload["text"], json!("Открой файл"));
    assert_eq!(finalized_env.payload["duration_ms"], json!(3720));
    assert_eq!(finalized_env.payload["record_start_sample"], json!(13600));
    assert_eq!(finalized_env.payload["record_end_sample"], json!(73120));
    assert_eq!(finalized_env.payload["archived"], json!(true));
    assert_eq!(
        finalized_env.payload["archive_upload_expected"],
        json!(true)
    );

    // Finalized is broadcast before text.
    let text_env = ws.wait_type("text", 2000).await.expect("text delivered");
    assert_eq!(text_env.payload["prompt_id"], json!(prompt_id));
    assert_eq!(text_env.payload["text"], json!("Открой файл"));
    assert_eq!(text_env.payload["final"], json!(true));
    assert_eq!(text_env.payload["inject"], json!(true));
    assert_eq!(text_env.payload["mode"], json!("paste"));

    ws.send_env(
        "text.ack",
        None,
        &TextAckPayload {
            prompt_id: prompt_id.clone(),
            ok: true,
            method: Some("clipboard_paste".into()),
            duplicate: Some(false),
            error: None,
        },
    )
    .await;
    sleep(Duration::from_millis(150)).await;

    // Updated-seq mode returns the prompt after delivery ack bump (status filter disabled by default).
    let (st, upd_page) = http_get(
        &server.base,
        "/api/v1/prompts?since_updated_seq=0&limit=50",
        Some(HERMES_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert!(
        upd_page["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == json!(prompt_id) && p["delivery_status"] == json!("delivered"))
    );
    assert!(upd_page["page"]["next_since_updated_seq"].as_u64().unwrap() > 0);
    let cursor2 = upd_page["page"]["next_since_updated_seq"]
        .as_u64()
        .unwrap()
        .to_string();
    let (st, empty_upd) = http_get(
        &server.base,
        &format!("/api/v1/prompts?since_updated_seq={cursor2}"),
        Some(HERMES_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(empty_upd["items"].as_array().unwrap().len(), 0);
    assert_eq!(
        empty_upd["page"]["next_since_updated_seq"].as_u64(),
        Some(cursor2.parse::<u64>().unwrap())
    );

    // HTTP API checks.
    let (st, health) = http_get(&server.base, "/health", None).await;
    assert_eq!(st, 200);
    assert_eq!(health["ok"], json!(true));

    let (st, err) = http_get(&server.base, "/api/v1/status", None).await;
    assert_eq!(st, 401);
    assert_eq!(err["error"]["code"], json!("auth_failed"));

    let (st, status_client) = http_get(&server.base, "/api/v1/status", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    assert_eq!(status_client["v"], json!(1));
    assert_eq!(status_client["language"], json!("ru"));
    assert_eq!(status_client["asr"]["ready"], json!(true));
    assert!(status_client["storage"]["db_path"].is_string());
    assert_eq!(status_client["target"]["client_id"], json!(client_id));

    let (st, status_hermes) = http_get(&server.base, "/api/v1/status", Some(HERMES_TOKEN)).await;
    assert_eq!(st, 200);
    assert!(status_hermes["storage"]["db_path"].is_null());

    let (st, forbidden) = http_get(&server.base, "/api/v1/prompts", Some(PUCK_TOKEN)).await;
    assert_eq!(st, 403);
    assert_eq!(forbidden["error"]["code"], json!("forbidden"));

    let (st, _cfg) = http_get(&server.base, "/api/v1/config/public", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    let (st, cfg_pub) = http_get(&server.base, "/api/v1/config/public", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    assert_eq!(cfg_pub["allowed_languages"], json!(["ru"]));

    // Prompt detail, transcript, archive.
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    let prompt = &detail["prompt"];
    assert_eq!(prompt["id"], json!(prompt_id));
    assert_eq!(prompt["status"], json!("ready"));
    assert_eq!(prompt["duration_ms"], json!(3720));
    assert_eq!(prompt["delivery_status"], json!("delivered"));
    assert_eq!(prompt["delivery_error"], json!(null));
    assert_eq!(prompt["source_kind"], json!("mac_mic"));
    assert_eq!(prompt["activation"], json!("commands"));
    assert_eq!(prompt["archive"]["available"], json!(true));
    assert_eq!(prompt["archive"]["codec"], json!("flac"));
    assert_eq!(prompt["archive"]["channels"], json!(1));
    assert_eq!(prompt["archive"]["duration_ms"], json!(3720));
    assert_eq!(prompt["transcript"]["text"], json!("Открой файл"));
    assert_eq!(prompt["transcript"]["words"].as_array().unwrap().len(), 2);
    assert_eq!(prompt["transcript"]["words"][0]["start_ms"], json!(500));
    assert_eq!(prompt["transcript"]["words"][1]["end_ms"], json!(2000));
    let assets = detail["assets"].as_array().unwrap();
    assert!(
        assets
            .iter()
            .any(|a| a["role"] == json!("archive") && a["codec"] == json!("flac"))
    );
    assert!(
        assets
            .iter()
            .any(|a| a["role"] == json!("asr_mono") && a["codec"] == json!("wav"))
    );

    // User-facing layout: Documents/voice/input/YYYY-MM-DD contains prompt audio and
    // a daily transcriptions.txt with a timestamped paragraph.
    let prompt_started = prompt["started_at_ms"].as_u64().unwrap();
    let day_flac = voice_input_server::archive::userdir::archive_path(
        &server.paths,
        prompt_started,
        &prompt_id,
        "flac",
    );
    let day_asr =
        voice_input_server::archive::userdir::asr_path(&server.paths, prompt_started, &prompt_id);
    assert!(day_flac.starts_with(&server.paths.prompts_dir));
    assert!(day_flac.exists(), "missing {}", day_flac.display());
    assert!(day_asr.exists(), "missing {}", day_asr.display());
    assert!(
        day_flac
            .to_string_lossy()
            .contains("Documents/voice/input/")
    );
    let daily = std::fs::read_to_string(voice_input_server::archive::userdir::daily_text_path(
        &server.paths,
        prompt_started,
    ))
    .unwrap();
    let (_, _, stamp) = voice_input_server::util::local_date_time_parts(prompt_started);
    assert!(
        daily.contains(&format!("[{stamp}] Открой файл\n\n")),
        "daily={daily}"
    );

    // Audio range request.
    let client = reqwest::Client::new();
    let audio_url = format!("{}/api/v1/prompts/{prompt_id}/audio", server.base);
    let resp = client
        .get(&audio_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Range", "bytes=0-99")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 206);
    assert_eq!(
        resp.headers()["content-type"].to_str().unwrap(),
        "audio/flac"
    );
    let cr = resp.headers()["content-range"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(cr.starts_with("bytes 0-99/"));
    let body = resp.bytes().await.unwrap();
    assert_eq!(body.len(), 100);
    assert!(body.starts_with(b"fLaC"));

    // Invalid range -> 416.
    let resp = client
        .get(&audio_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Range", "bytes=99999999-")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 416);

    // Full audio download for re-upload test.
    let resp = client
        .get(&audio_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let _etag = resp.headers()["etag"].to_str().unwrap().to_string();
    let flac_bytes = resp.bytes().await.unwrap();
    assert!(flac_bytes.starts_with(b"fLaC"));
    let sha_full = voice_input_server::util::sha256_bytes(&flac_bytes);

    // asr-audio wav.
    let resp = client
        .get(format!(
            "{}/api/v1/prompts/{prompt_id}/asr-audio",
            server.base
        ))
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    assert_eq!(
        resp.headers()["content-type"].to_str().unwrap(),
        "audio/wav"
    );
    let wav_bytes = resp.bytes().await.unwrap();
    assert!(wav_bytes.starts_with(b"RIFF"));

    // Hermes sees ready prompt, not missing IDs.
    let (st, _) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(HERMES_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    let (st, nf) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{}", valid_uuid()),
        Some(HERMES_TOKEN),
    )
    .await;
    assert_eq!(st, 404);
    assert_eq!(nf["error"]["code"], json!("not_found"));

    // Search (unicode61 prefix + snippet markup + bm25).
    let (st, srch) = http_get(
        &server.base,
        "/api/v1/search?q=%D0%BE%D1%82%D0%BA%D1%80%D0%BE%D0%B9",
        Some(HERMES_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(srch["total"], json!(1));
    assert_eq!(srch["items"][0]["prompt_id"], json!(prompt_id));
    let snippet = srch["items"][0]["snippet"].as_str().unwrap();
    assert!(snippet.contains("<mark>"), "snippet={snippet}");
    assert_eq!(
        srch["items"][0]["audio_url"],
        json!(format!("/api/v1/prompts/{prompt_id}/audio"))
    );

    // Search short query rejected.
    let (st, bad) = http_get(&server.base, "/api/v1/search?q=a", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 400);
    assert_eq!(bad["error"]["code"], json!("validation_failed"));

    // Export JSONL with cursor header.
    let resp = client
        .get(format!(
            "{}/api/v1/export.jsonl?since_seq=0&limit=10&include=transcript,words",
            server.base
        ))
        .header("Authorization", format!("Bearer {HERMES_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let next_seq = resp.headers()["x-next-since-seq"]
        .to_str()
        .unwrap()
        .to_string();
    let text = resp.text().await.unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1);
    let obj: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(obj["id"], json!(prompt_id));
    assert_eq!(obj["transcript"]["text"], json!("Открой файл"));
    assert_eq!(next_seq, obj["seq"].as_u64().unwrap().to_string());
    // Empty export keeps cursor.
    let resp = client
        .get(format!(
            "{}/api/v1/export.jsonl?since_seq={next_seq}",
            server.base
        ))
        .header("Authorization", format!("Bearer {HERMES_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        resp.headers()["x-next-since-seq"].to_str().unwrap(),
        next_seq
    );

    // Upload archive-audio (re-upload original FLAC, idempotent, errors).
    let put_url = format!("{}/api/v1/prompts/{prompt_id}/archive-audio", server.base);
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "audio/flac")
        .header("X-Audio-Sha256", &sha_full)
        .body(flac_bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let up: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(up["archive"]["source"], json!("client_upload"));
    assert_eq!(up["archive"]["codec"], json!("flac"));
    assert_eq!(up["archive"]["sha256"], json!(sha_full));
    assert_eq!(up["archive"]["duration_ms"], json!(3720));
    assert_eq!(up["archive_mismatch"], json!(false));
    // Read allowed only for client? Hermes archive-audio route is client-only.
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {HERMES_TOKEN}"))
        .header("Content-Type", "audio/flac")
        .body(flac_bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);

    // Idempotent repeat same sha.
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "audio/flac")
        .body(flac_bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let up2: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(up2["archive"]["sha256"], json!(sha_full));

    // Wrong sha header -> 400 bad_audio.
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "audio/flac")
        .header("X-Audio-Sha256", "deadbeef")
        .body(flac_bytes.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400);
    let err: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(err["error"]["code"], json!("bad_audio"));

    // Bad content type -> 415.
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "text/plain")
        .body("hello")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 415);

    // Bad audio bytes with audio/flac content type -> 400 bad_audio.
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "audio/flac")
        .body("not a flac")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 400);

    // WAV upload accepted (stored as WAV) and duration mismatch >20% flagged.
    let wav = build_wav_pcm16(48_000, 2, &vec![0i16; 48_000 * 2]); // 1s stereo 48k
    let resp = client
        .put(&put_url)
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .header("Content-Type", "audio/wav")
        .body(wav)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let upw: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(upw["archive"]["codec"], json!("wav"));
    assert_eq!(upw["archive"]["sample_rate"], json!(48000));
    assert_eq!(upw["archive"]["channels"], json!(2));
    assert_eq!(upw["archive_mismatch"], json!(true));
    let (st, detail2) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(
        detail2["prompt"]["archive"]["archive_mismatch"],
        json!(true)
    );
    assert_eq!(detail2["prompt"]["archive"]["codec"], json!("wav"));

    // Status/lists endpoints.
    let (st, clients) = http_get(&server.base, "/api/v1/clients", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    assert_eq!(clients["clients"][0]["client_id"], json!(client_id));
    assert_eq!(clients["clients"][0]["online"], json!(true));
    let (st, pucks) = http_get(&server.base, "/api/v1/pucks", Some(CLIENT_TOKEN)).await;
    assert_eq!(st, 200);
    assert_eq!(pucks["pucks"], json!([]));

    // Target and language HTTP.
    let (st, target) = http_post_json(
        &server.base,
        "/api/v1/target",
        CLIENT_TOKEN,
        &json!({"mode": "auto"}),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(target["mode"], json!("auto"));
    let (st, err) = http_post_json(
        &server.base,
        "/api/v1/language",
        CLIENT_TOKEN,
        &json!({"language": "en"}),
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(err["error"]["code"], json!("language_unsupported"));
    let (st, lang) = http_post_json(
        &server.base,
        "/api/v1/language",
        CLIENT_TOKEN,
        &json!({"language": "ru"}),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(lang["language"], json!("ru"));

    // Pagination: limit 1 cursor.
    let (st, page) = http_get(
        &server.base,
        "/api/v1/prompts?since_seq=0&limit=1",
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(page["page"]["count"], json!(1));
    assert_eq!(page["page"]["has_more"], json!(false));
    assert_eq!(page["items"][0]["id"], json!(prompt_id));

    // D20: reconnect does not redeliver old text.
    ws.close().await;
    sleep(Duration::from_millis(100)).await;
    let mut ws2 = WsClient::connect_client(&server).await;
    let hello2 = client_hello(&client_id, "MacBook Alex", "mac", false);
    ws2.send_env("hello", Some("hello-2".into()), &hello2).await;
    let msgs = ws2.drain(600).await;
    assert!(msgs.iter().any(|e| e.typ == "hello_ok"));
    assert!(
        !msgs.iter().any(|e| e.typ == "text"),
        "old text must not be redelivered"
    );
    ws2.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn puck_stereo_commands_and_usb_button() {
    let server = spawn_mock(|_cfg| {}, commands_script()).await;
    let mut client = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "Mac", "mac", false); // commands disabled on client mic
    client.send_env("hello", None, &hello).await;
    let _ = client.wait_type("hello_ok", 1000).await.expect("hello_ok");
    // No capture.start for client mic (voice_commands=false).
    let msgs = client.drain(200).await;
    assert!(!msgs.iter().any(|e| e.typ == "capture.start"));

    // Register USB puck in same zone -> becomes priority source.
    let mut puck = WsClient::connect_puck(&server).await;
    let ph = puck_hello("puck-01", "mac", PowerSource::Usb, Some(true));
    puck.send_env("hello", None, &ph).await;
    let hok = puck
        .wait_type("hello_ok", 1000)
        .await
        .expect("puck hello_ok");
    assert_eq!(hok.payload["device_id"], json!("puck-01"));
    assert_eq!(hok.payload["muted"], json!(false));
    assert_eq!(
        hok.payload["activation_config"]["commands_enabled"],
        json!(true)
    );
    let stream_id = extract_stream_id(&mut puck).await;

    puck.send_env("audio.begin", None, &audio_begin_commands_puck(&stream_id))
        .await;
    let mut frames = FrameGenerator::new(2);
    frames.send_frames(&mut puck, 400).await;

    let fin = puck
        .wait_type("recording.finalized", 5000)
        .await
        .expect("finalized");
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["text"], json!("Открой файл"));
    assert_eq!(fin.payload["duration_ms"], json!(3720));
    let prompt_id = fin.payload["prompt_id"].as_str().unwrap().to_string();
    let text_env = client
        .wait_type("text", 2000)
        .await
        .expect("text on client");
    assert_eq!(text_env.payload["prompt_id"], json!(prompt_id));
    assert_eq!(text_env.payload["text"], json!("Открой файл"));
    client
        .send_env(
            "text.ack",
            None,
            &TextAckPayload {
                prompt_id: prompt_id.clone(),
                ok: true,
                method: Some("clipboard_paste".into()),
                duplicate: None,
                error: None,
            },
        )
        .await;
    sleep(Duration::from_millis(100)).await;

    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    let p = &detail["prompt"];
    assert_eq!(p["source_kind"], json!("puck"));
    assert_eq!(p["source_id"], json!("puck-01"));
    assert_eq!(p["target_client_id"], json!(client_id));
    assert_eq!(p["target_zone"], json!("mac"));
    assert_eq!(p["activation"], json!("commands"));
    assert_eq!(p["delivery_status"], json!("delivered"));
    assert_eq!(p["archive"]["channels"], json!(2));
    assert_eq!(p["archive"]["codec"], json!("flac"));
    assert_eq!(p["archive"]["duration_ms"], json!(3720));
    let assets = detail["assets"].as_array().unwrap();
    let asr = assets
        .iter()
        .find(|a| a["role"] == json!("asr_mono"))
        .expect("asr asset");
    assert_eq!(asr["channels"], json!(1));

    // PUCK-01: USB puck button is active and starts recording inside the commands stream.
    puck.send_env(
        "button",
        None,
        &ButtonPayload {
            action: ButtonAction::Tap,
            press_id: Some(7),
            hold_ms: Some(120),
            gesture: None,
        },
    )
    .await;
    let got = client.drain(400).await;
    assert!(
        got.iter().any(|e| e.typ == "recording.started"),
        "USB puck button must start recording (PUCK-01)"
    );
    puck.send_env(
        "cancel",
        None,
        &voiceinput_protocol::msg::CancelPayload { prompt_id: None },
    )
    .await;
    let _ = client.drain(300).await;
    // Muted USB puck rejected on next audio.begin with error muted.
    puck.send_env(
        "mute.set",
        None,
        &voiceinput_protocol::msg::MuteSetPayload { muted: true },
    )
    .await;
    sleep(Duration::from_millis(150)).await;
    let _ = puck.drain(200).await;
    // Existing commands stream closed after mute (capture.stop reason muted).
    let stop = puck.wait_type("capture.stop", 1000).await;
    if let Some(stop) = stop {
        assert_eq!(stop.payload["reason"], json!("muted"));
    }
    let new_stream = valid_uuid();
    puck.send_env("audio.begin", None, &audio_begin_commands_puck(&new_stream))
        .await;
    let err = puck.wait_type("error", 1000).await.expect("error muted");
    assert_eq!(err.payload["code"], json!("muted"));
    puck.close().await;
    client.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cumulative_partial_commands_do_not_repeat_prompt() {
    use voice_input_server::asr::mock::{MockScript, MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    let snapshot = |at_s: f32, extra: Vec<MockWord>| {
        let mut open = vec![mw("начало", 0.1, 0.3), mw("промпта", 0.32, 0.45)];
        open.extend(extra);
        MockStreamEvent {
            at_sample: (at_s * 16000.0) as u64,
            event: "partial".into(),
            open,
            ..Default::default()
        }
    };
    let prompt_words = vec![mw("открой", 1.5, 2.0), mw("файл", 2.05, 2.5)];
    let mut with_prompt = prompt_words.clone();
    with_prompt.extend(vec![mw("конец", 3.2, 3.5), mw("промпта", 3.55, 4.0)]);
    let script = MockScript {
        stream_events: vec![
            snapshot(0.5, vec![]),
            snapshot(0.6, vec![]),
            snapshot(2.6, prompt_words.clone()),
            snapshot(3.2, prompt_words.clone()),
            snapshot(4.1, with_prompt.clone()),
            snapshot(4.2, with_prompt.clone()),
            // Cumulative snapshots keep old command words plus new speech.
            snapshot(5.0, {
                let mut v = with_prompt.clone();
                v.push(mw("тест", 4.5, 4.8));
                v
            }),
            snapshot(5.5, {
                let mut v = with_prompt.clone();
                v.push(mw("тест", 4.5, 4.8));
                v
            }),
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    };
    let server = spawn_mock(|_cfg| {}, script).await;
    let mut client = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "Mac", "mac", true);
    client.send_env("hello", None, &hello).await;
    let _ = client.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut client).await;
    client
        .send_env(
            "audio.begin",
            None,
            &audio_begin_commands_client(&stream_id),
        )
        .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut client, 450).await; // 9 s of audio, all scripted snapshots
    let events = client.drain(1500).await;
    let started = events
        .iter()
        .filter(|e| e.typ == "recording.started")
        .count();
    let finalized = events
        .iter()
        .filter(|e| e.typ == "recording.finalized")
        .count();
    let texts = events.iter().filter(|e| e.typ == "text").count();
    assert_eq!(started, 1, "exactly one prompt must start");
    assert_eq!(finalized, 1, "exactly one prompt must finalize");
    assert_eq!(texts, 1, "exactly one final text must be delivered");
    let fin = events
        .iter()
        .find(|e| e.typ == "recording.finalized")
        .expect("finalized event");
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["text"], json!("Открой файл"));
    client.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_auto_enter_phrase_sets_text_flag() {
    let server = spawn_mock(|_cfg| {}, commands_auto_enter_script()).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env("hello", None, &client_hello(&client_id, "Mac", "mac", true))
        .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await;
    let events = ws.collect_until(4000, |e| e.typ == "text").await;
    let started = events
        .iter()
        .filter(|e| e.typ == "recording.started")
        .count();
    let finalized = events
        .iter()
        .filter(|e| e.typ == "recording.finalized")
        .count();
    assert_eq!(started, 1);
    assert_eq!(finalized, 1);
    let text = events
        .iter()
        .find(|e| e.typ == "text")
        .expect("text delivered");
    assert_eq!(text.payload["text"], json!("Открой файл"));
    assert_eq!(text.payload["auto_enter"], json!(true));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_auto_enter_suffix_within_grace_window() {
    let server = spawn_mock(|_cfg| {}, commands_auto_enter_grace_script()).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env("hello", None, &client_hello(&client_id, "Mac", "mac", true))
        .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await;
    let events = ws.collect_until(4000, |e| e.typ == "text").await;
    let started = events
        .iter()
        .filter(|e| e.typ == "recording.started")
        .count();
    let finalized = events
        .iter()
        .filter(|e| e.typ == "recording.finalized")
        .count();
    assert_eq!(started, 1);
    assert_eq!(finalized, 1);
    let text = events
        .iter()
        .find(|e| e.typ == "text")
        .expect("text delivered");
    assert_eq!(text.payload["auto_enter"], json!(true));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn commands_auto_enter_detected_from_preview_only_delta() {
    let server = spawn_mock(|_cfg| {}, commands_auto_enter_preview_only_script()).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env("hello", None, &client_hello(&client_id, "Mac", "mac", true))
        .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await;
    let events = ws.collect_until(4000, |e| e.typ == "text").await;
    let text = events
        .iter()
        .find(|e| e.typ == "text")
        .expect("text delivered");
    assert_eq!(
        text.payload["auto_enter"],
        json!(true),
        "suffix in preview_only delta must set auto_enter"
    );
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn repeated_start_phrase_does_not_restart_prompt() {
    use voice_input_server::asr::mock::{MockScript, MockStreamEvent, MockWord};
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    let script = MockScript {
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
                words: vec![
                    mw("открой", 1.8, 2.4),
                    mw("начало", 2.5, 3.0),
                    mw("промпта", 3.1, 3.6),
                ],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6,
                event: "commit".into(),
                words: vec![mw("конец", 4.6, 5.2), mw("промпта", 5.25, 6.0)],
                ..Default::default()
            },
        ],
        final_text: "Открой начало промпта файл".into(),
        final_words: vec![
            mw("Открой", 0.5, 1.2),
            mw("начало", 1.3, 1.8),
            mw("промпта", 1.9, 2.4),
            mw("файл", 2.5, 3.0),
        ],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    };
    let server = spawn_mock(|_cfg| {}, script).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env("hello", None, &client_hello(&client_id, "Mac", "mac", true))
        .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await;
    let events = ws.collect_until(4000, |e| e.typ == "text").await;
    assert_eq!(
        events
            .iter()
            .filter(|e| e.typ == "recording.started")
            .count(),
        1,
        "repeated start phrase must not restart"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e.typ == "recording.finalized")
            .count(),
        1
    );
    let text = events.iter().find(|e| e.typ == "text").expect("text");
    assert_eq!(text.payload["text"], json!("Открой начало промпта файл"));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn puck_error_audio_unavailable_falls_back_immediately() {
    let server = spawn_mock(|_cfg| {}, commands_script()).await;
    let mut client = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "Mac", "mac", false);
    client.send_env("hello", None, &hello).await;
    let _ = client.wait_type("hello_ok", 1000).await.expect("hello_ok");

    let mut puck = WsClient::connect_puck(&server).await;
    let ph = puck_hello("puck-01", "mac", PowerSource::Usb, Some(true));
    puck.send_env("hello", None, &ph).await;
    let _ = puck
        .wait_type("hello_ok", 1000)
        .await
        .expect("puck hello_ok");
    let _stream_id = extract_stream_id(&mut puck).await;

    // Client now allows voice commands on its mic; puck is still preferred source.
    client
        .send_env("preferences.set", None, &json!({"voice_commands": true}))
        .await;
    sleep(Duration::from_millis(80)).await;
    let before = client.drain(100).await;
    assert!(
        !before.iter().any(|e| e.typ == "capture.start"),
        "client mic must not start while puck capture is pending"
    );

    let t0 = Instant::now();
    puck.send_env(
        "error",
        None,
        &json!({
            "code": "audio_unavailable",
            "message": "voice listen disabled on battery",
            "details": {"reason": "battery_policy"}
        }),
    )
    .await;
    let cs = client
        .wait_type("capture.start", 500)
        .await
        .expect("client capture.start on immediate fallback");
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "fallback must not wait for 800 ms timeout, took {elapsed:?}"
    );
    let c_stream = cs.payload["stream_id"].as_str().unwrap().to_string();
    assert_eq!(cs.payload["activation"], json!("commands"));
    assert_eq!(cs.payload["channels"], json!(1));
    client
        .send_env("audio.begin", None, &audio_begin_commands_client(&c_stream))
        .await;

    puck.close().await;
    client.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn graceful_shutdown_finalizes_active_recording_and_closes_4413() {
    let server = spawn_mock(|_cfg| {}, commands_script()).await;
    let mut client = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "Mac", "mac", true);
    client.send_env("hello", None, &hello).await;
    let _ = client.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut client).await;
    client
        .send_env(
            "audio.begin",
            None,
            &audio_begin_commands_client(&stream_id),
        )
        .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut client, 120).await;
    let started = client
        .wait_type("recording.started", 2000)
        .await
        .expect("recording.started");
    let prompt_id = started.payload["prompt_id"].as_str().unwrap().to_string();
    frames.send_frames(&mut client, 130).await; // total 5 s: prompt words committed at 4 s
    sleep(Duration::from_millis(150)).await;

    let t0 = Instant::now();
    server.engine.shutdown().await;
    let elapsed = t0.elapsed();
    assert!(
        elapsed < Duration::from_millis(2300),
        "graceful shutdown must finalize within ~2 s, took {elapsed:?}"
    );

    let fin = client
        .wait_type("recording.finalized", 1000)
        .await
        .expect("recording.finalized on shutdown");
    assert_eq!(fin.payload["prompt_id"], json!(prompt_id));
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["truncated"], json!(true));
    assert_eq!(fin.payload["error"]["code"], json!("server_shutdown"));
    let text = fin.payload["text"].as_str().unwrap_or_default();
    assert!(
        text.contains("открой"),
        "shutdown finalize should keep live fallback text, got {text:?}"
    );

    let (code, reason) = client
        .recv_close(1000)
        .await
        .expect("close frame 4413 on shutdown");
    assert_eq!(code, 4413);
    assert_eq!(reason, "server_shutdown");

    let row = server
        .app
        .db
        .get_prompt_row_only(&prompt_id)
        .unwrap()
        .expect("prompt row");
    assert_eq!(row.status, voiceinput_protocol::msg::PromptStatus::Ready);
    assert!(row.truncated);
    assert_eq!(
        row.error.as_ref().map(|e| e.code.as_str()),
        Some("server_shutdown")
    );
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hotkey_fresh_stream_delivery() {
    let server = spawn_mock(|_cfg| {}, text_only_script("Привет мир")).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    let hello = client_hello(&client_id, "Client", "mac", false);
    ws.send_env("hello", None, &hello).await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = valid_uuid();
    let begin = voiceinput_protocol::msg::AudioBeginPayload {
        stream_id: stream_id.clone(),
        activation: voiceinput_protocol::msg::Activation::Hotkey,
        started_reason: Some(voiceinput_protocol::msg::StartedReason::Hotkey),
        channels: 1,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(250),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
        input_device: None,
        session_id: None,
    };
    ws.send_env("audio.begin", None, &begin).await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 100).await; // 2s
    ws.send_env(
        "audio.end",
        None,
        &audio_end(&stream_id, AudioEndReason::HotkeyReleased),
    )
    .await;

    let finalized = ws
        .wait_type("recording.finalized", 3000)
        .await
        .expect("finalized");
    assert_eq!(finalized.payload["status"], json!("ready"));
    assert_eq!(finalized.payload["delivery_status"], json!("pending"));
    assert_eq!(finalized.payload["truncated"], json!(false));
    let prompt_id = finalized.payload["prompt_id"].as_str().unwrap().to_string();
    // started was broadcast earlier in queue; we may have missed if wait_type skipped it. Fetch via API.
    let text = ws.wait_type("text", 2000).await.expect("text");
    assert_eq!(text.payload["text"], json!("Привет мир"));
    assert_eq!(text.payload["prompt_id"], json!(prompt_id));
    ws.send_env(
        "text.ack",
        None,
        &TextAckPayload {
            prompt_id: prompt_id.clone(),
            ok: true,
            method: Some("clipboard_paste".into()),
            duplicate: Some(false),
            error: None,
        },
    )
    .await;
    sleep(Duration::from_millis(100)).await;
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    let p = &detail["prompt"];
    assert_eq!(p["activation"], json!("hotkey"));
    assert_eq!(p["target_client_id"], json!(client_id));
    assert_eq!(p["target_zone"], json!("mac"));
    assert_eq!(p["delivery_status"], json!("delivered"));
    assert_eq!(p["transcript"]["text"], json!("Привет мир"));
    assert_eq!(p["archive"]["available"], json!(true));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_flow_and_state_returns_listening() {
    let server = spawn_mock(|_cfg| {}, commands_script()).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 80).await; // 1.6s => start phrase at 1s
    let started = ws
        .wait_type("recording.started", 2000)
        .await
        .expect("started");
    let prompt_id = started.payload["prompt_id"].as_str().unwrap().to_string();
    ws.send_env(
        "cancel",
        None,
        &CancelPayload {
            prompt_id: Some(prompt_id.clone()),
        },
    )
    .await;
    let fin = ws
        .wait_type("recording.finalized", 2000)
        .await
        .expect("finalized cancelled");
    assert_eq!(fin.payload["prompt_id"], json!(prompt_id));
    assert_eq!(fin.payload["status"], json!("cancelled"));
    assert_eq!(fin.payload["delivery_status"], json!("not_required"));
    assert_eq!(fin.payload["error"]["code"], json!("recording_cancelled"));
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(detail["prompt"]["status"], json!("cancelled"));
    assert!(detail["prompt"]["transcript"].is_null());
    assert_eq!(detail["prompt"]["archive"]["available"], json!(false));
    assert_eq!(detail["assets"].as_array().unwrap().len(), 0);
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn source_lost_finalizes_truncated_without_redelivery() {
    let server = spawn_mock(
        |cfg| {
            cfg.dictation.source_lost_grace_ms_client = 150;
            cfg.dictation.auto_stop_on_silence_ms = 60_000;
        },
        commands_script(),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 220).await; // 4.4s: start phrase at 1s, prompt words at 4s
    let started = ws
        .wait_type("recording.started", 2000)
        .await
        .expect("started");
    let prompt_id = started.payload["prompt_id"].as_str().unwrap().to_string();
    ws.close().await; // abrupt source loss while recording

    // Wait for grace expiry + finalization (serve loop continues in background).
    sleep(Duration::from_millis(600)).await;
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    let p = &detail["prompt"];
    assert_eq!(p["status"], json!("ready"));
    assert_eq!(p["truncated"], json!(true));
    assert_eq!(p["error"]["code"], json!("source_lost"));
    assert_eq!(p["delivery_status"], json!("failed"));
    assert_eq!(p["delivery_error"], json!("target_offline"));
    assert_eq!(p["transcript"]["text"], json!("Открой файл"));

    // D20: reconnect does not deliver old text.
    let mut ws2 = WsClient::connect_client(&server).await;
    ws2.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", false),
    )
    .await;
    let msgs = ws2.drain(600).await;
    assert!(msgs.iter().any(|e| e.typ == "hello_ok"));
    assert!(!msgs.iter().any(|e| e.typ == "text"));
    ws2.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn resume_after_client_reconnect_continues_recording() {
    let server = spawn_mock(
        |cfg| {
            cfg.dictation.source_lost_grace_ms_client = 5000;
            cfg.dictation.auto_stop_on_silence_ms = 60_000;
        },
        commands_script(),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 200).await; // 4s
    let started = ws
        .wait_type("recording.started", 2000)
        .await
        .expect("started");
    let prompt_id = started.payload["prompt_id"].as_str().unwrap().to_string();
    let saved_seq = frames.seq;
    let saved_first = frames.first_sample;
    ws.close().await;
    sleep(Duration::from_millis(80)).await;

    // Reconnect same client and resume stream with continuation seq/first_sample.
    let mut ws2 = WsClient::connect_client(&server).await;
    ws2.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws2
        .wait_type("hello_ok", 1000)
        .await
        .expect("hello_ok reconnect");
    let new_stream_id = valid_uuid();
    let mut begin = audio_begin_commands_client(&new_stream_id);
    begin.started_reason = Some(voiceinput_protocol::msg::StartedReason::Resume);
    begin.resume_of_stream_id = Some(stream_id.clone());
    ws2.send_env("audio.begin", None, &begin).await;
    let mut frames2 = FrameGenerator::resume_from(1, saved_seq, saved_first);
    frames2.send_frames(&mut ws2, 320).await; // +6.4s => new Mock session reaches stop at 6s

    let fin = ws2
        .wait_type("recording.finalized", 4000)
        .await
        .expect("finalized after resume");
    assert_eq!(fin.payload["prompt_id"], json!(prompt_id));
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["truncated"], json!(false));
    assert_eq!(fin.payload["text"], json!("Открой файл"));
    // record_end should be stop phrase start in resumed session: base 64000 + (4.6s*16000=73600) - 480 = 137120
    assert_eq!(fin.payload["record_end_sample"], json!(137120));
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    assert_eq!(detail["prompt"]["status"], json!("ready"));
    assert_eq!(detail["prompt"]["truncated"], json!(false));
    assert_eq!(detail["prompt"]["archive"]["available"], json!(true));
    ws2.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn partial_two_updates_confirm_command_and_trim() {
    let mw = |t: &str, s: f32, e: f32| MockWord {
        text: t.to_string(),
        start_s: s,
        end_s: e,
    };
    let script = MockScript {
        stream_events: vec![
            MockStreamEvent {
                at_sample: 16_000,
                event: "partial".into(),
                open: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_100,
                event: "partial".into(),
                open: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 0.8)],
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
                event: "partial".into(),
                open: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                ..Default::default()
            },
            MockStreamEvent {
                at_sample: 16_000 * 6 + 100,
                event: "partial".into(),
                open: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                ..Default::default()
            },
        ],
        final_text: "Открой файл".into(),
        final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
        fail_final: false,
        fail_stream: false,
        final_delay_ms: 0,
    };
    let server = spawn_mock(|_| {}, script).await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 400).await;
    let fin = ws
        .wait_type("recording.finalized", 5000)
        .await
        .expect("finalized");
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["duration_ms"], json!(3720));
    assert_eq!(fin.payload["record_start_sample"], json!(13600));
    assert_eq!(fin.payload["record_end_sample"], json!(73120));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_stop_silence_and_max_prompt() {
    // auto stop silence
    let server = spawn_mock(
        |cfg| {
            cfg.dictation.auto_stop_on_silence_ms = 250;
        },
        commands_script(),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 70).await; // 1.4s -> start phrase at 1s triggers recording
    let started = ws
        .wait_type("recording.started", 2000)
        .await
        .expect("started");
    let prompt_id = started.payload["prompt_id"].as_str().unwrap().to_string();
    // no further speech; auto stop after 250ms wall clock
    let fin = ws
        .wait_type("recording.finalized", 3000)
        .await
        .expect("auto stop finalized");
    assert_eq!(fin.payload["prompt_id"], json!(prompt_id));
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["truncated"], json!(false));
    assert_eq!(fin.payload["text"], json!("Открой файл"));
    ws.close().await;
    server.stop().await;

    // max prompt limit
    let server = spawn_mock(
        |cfg| {
            cfg.dictation.max_prompt_ms = 1000;
            cfg.dictation.auto_stop_on_silence_ms = 60_000;
        },
        commands_script(),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Client", "mac", true),
    )
    .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = extract_stream_id(&mut ws).await;
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 160).await; // 3.2s; start at 1s, limit 1s => finalize ~1.85s
    let fin = ws
        .wait_type("recording.finalized", 4000)
        .await
        .expect("max prompt finalized");
    assert_eq!(fin.payload["status"], json!("ready"));
    assert_eq!(fin.payload["truncated"], json!(true));
    assert_eq!(fin.payload["error"]["code"], json!("recording_too_long"));
    assert_eq!(fin.payload["duration_ms"], json!(1000));
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ws_protocol_errors_auth_bad_frames_and_timeouts() {
    let server = spawn_mock(
        |cfg| {
            cfg.protocol.hello_timeout_ms = 150;
            cfg.protocol.client_idle_timeout_ms = 250;
        },
        text_only_script("текст"),
    )
    .await;
    // Wrong token -> HTTP 401 before upgrade.
    let url = format!("ws://{}/ws/client?token=wrong", server.addr);
    let err = WsClient::connect_url(&url).await.err().unwrap();
    assert!(err.to_lowercase().contains("401"), "err={err}");
    // Hello timeout closes 4408.
    let mut ws = WsClient::connect_client(&server).await;
    let closed = ws.ws.next().await.unwrap();
    match closed {
        Ok(tokio_tungstenite::tungstenite::Message::Close(Some(cf))) => {
            assert_eq!(u16::from(cf.code), 4408)
        }
        other => panic!("expected close 4408, got {other:?}"),
    }
    server.stop().await;

    // Bad JSON, unknown type ignored, version close 4402, bad frames -> error bad_frame.
    let server = spawn_mock(
        |cfg| {
            cfg.protocol.client_idle_timeout_ms = 20_000;
        },
        text_only_script("текст"),
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    ws.send_raw("{not json").await;
    let err = ws.wait_type("error", 1000).await.expect("bad json error");
    assert_eq!(err.payload["code"], json!("bad_message"));
    // unknown type ignored, no response expected
    ws.send_value(&json!({"v":1,"type":"some_future_type","payload":{}}))
        .await;
    let hello = client_hello(&valid_uuid(), "C", "mac", false);
    ws.send_env("hello", None, &hello).await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");
    let stream_id = valid_uuid();
    let begin = voiceinput_protocol::msg::AudioBeginPayload {
        stream_id: stream_id.clone(),
        activation: voiceinput_protocol::msg::Activation::Hotkey,
        started_reason: Some(voiceinput_protocol::msg::StartedReason::Hotkey),
        channels: 1,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(250),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
        input_device: None,
        session_id: None,
    };
    ws.send_env("audio.begin", None, &begin).await;
    // three bad frames (bad magic)
    let bad_bytes = vec![0u8; 20 + 640];
    ws.send_frame_bytes(bad_bytes.clone()).await;
    ws.send_frame_bytes(bad_bytes.clone()).await;
    ws.send_frame_bytes(bad_bytes).await;
    let err = ws.wait_type("error", 1500).await.expect("bad_frame error");
    assert_eq!(err.payload["code"], json!("bad_frame"));
    // Connection stays alive; ping gets pong.
    ws.send_env(
        "ping",
        Some("p1".into()),
        &voiceinput_protocol::msg::PingPayload { nonce: 42 },
    )
    .await;
    let pong = ws.wait_type("pong", 1000).await.expect("pong");
    assert_eq!(pong.payload["nonce"], json!(42));
    assert_eq!(pong.request_id, Some("p1".into()));
    // Version 2 closes 4402.
    ws.send_value(&json!({"v":2,"type":"ping","payload":{"nonce":1}}))
        .await;
    let err = ws.wait_type("error", 1000).await.expect("version error");
    assert_eq!(err.payload["code"], json!("protocol_version_unsupported"));
    let closed = ws.ws.next().await.unwrap();
    match closed {
        Ok(tokio_tungstenite::tungstenite::Message::Close(Some(cf))) => {
            assert_eq!(u16::from(cf.code), 4402)
        }
        other => panic!("expected 4402, got {other:?}"),
    }
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_finalization_limit_and_active_conflict() {
    let mut script = text_only_script("Открой файл");
    script.final_delay_ms = 400;
    let server = spawn_mock(
        |cfg| {
            cfg.dictation.max_background_finalizations = 1;
        },
        script,
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env("hello", None, &client_hello(&client_id, "C", "mac", false))
        .await;
    let _ = ws.wait_type("hello_ok", 1000).await.expect("hello_ok");

    // Fresh hotkey stream #1 starts recording immediately.
    let s1 = valid_uuid();
    let begin = voiceinput_protocol::msg::AudioBeginPayload {
        stream_id: s1.clone(),
        activation: voiceinput_protocol::msg::Activation::Hotkey,
        started_reason: Some(voiceinput_protocol::msg::StartedReason::Hotkey),
        channels: 1,
        sample_rate: 16_000,
        frame_ms: 20,
        pre_roll_ms: Some(250),
        resume_of_stream_id: None,
        language_hint: Some("ru".into()),
        input_device: None,
        session_id: None,
    };
    ws.send_env("audio.begin", None, &begin).await;
    let mut frames = FrameGenerator::new(1);
    frames.send_frames(&mut ws, 40).await; // 0.8s enough
    let started = ws
        .wait_type("recording.started", 1000)
        .await
        .expect("started1");
    let prompt1 = started.payload["prompt_id"].as_str().unwrap().to_string();

    // While recording active, another fresh stream is rejected (one active prompt).
    let s2 = valid_uuid();
    let mut begin2 = begin.clone();
    begin2.stream_id = s2.clone();
    ws.send_env("audio.begin", None, &begin2).await;
    let err = ws.wait_type("error", 1000).await.expect("conflict active");
    assert_eq!(err.payload["code"], json!("conflict"));

    // End stream #1 -> finalization starts (delayed 400ms due mock).
    ws.send_env(
        "audio.end",
        None,
        &audio_end(&s1, AudioEndReason::HotkeyReleased),
    )
    .await;

    // Wait until prompt1 is in finalizing (recording.finalized not yet sent); send new fresh stream #2.
    // Limit=1 background finalization is now used => conflict.
    sleep(Duration::from_millis(230)).await;
    let _ = ws.drain(50).await;
    let s3 = valid_uuid();
    let mut begin3 = begin.clone();
    begin3.stream_id = s3.clone();
    ws.send_env("audio.begin", None, &begin3).await;
    let err2 = ws
        .wait_type("error", 1000)
        .await
        .expect("conflict finalizing limit");
    assert_eq!(err2.payload["code"], json!("conflict"));
    let fin = ws
        .wait_type("recording.finalized", 3000)
        .await
        .expect("finalized1");
    assert_eq!(fin.payload["prompt_id"], json!(prompt1));
    assert_eq!(fin.payload["status"], json!("ready"));
    ws.close().await;
    server.stop().await;
}
