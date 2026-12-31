mod common;

use common::*;
use serde_json::json;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn search_rate_limit_returns_429() {
    let server = spawn_mock(
        |cfg| {
            cfg.http.rate_limit_search_per_min = 2;
        },
        text_only_script("текст"),
    )
    .await;
    let _id = seed_ready_prompt(&server, "Открыла файл настроек");
    let q = "%D1%84%D0%B0%D0%B9%D0%BB"; // файл
    for i in 0..2 {
        let (st, body) = http_get(
            &server.base,
            &format!("/api/v1/search?q={q}"),
            Some(CLIENT_TOKEN),
        )
        .await;
        assert_eq!(st, 200, "search #{i}: {body}");
        assert_eq!(body["total"], json!(1));
    }
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{}/api/v1/search?q={q}", server.base))
        .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 429);
    assert_eq!(resp.headers()["retry-after"].to_str().unwrap(), "60");
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["error"]["code"], json!("rate_limited"));
    server.stop().await;
}

fn rss_kb(pid: u32) -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    out.parse::<u64>().unwrap_or(0)
}

fn build_200mib_wav(path: &std::path::Path) -> u64 {
    use std::io::Write;
    // 48 kHz stereo 16-bit PCM, 200 MiB data chunk (u32 size valid).
    let data_len: u64 = 200 * 1024 * 1024;
    let frames = data_len / 4;
    let duration_ms = frames * 1000 / 48_000;
    let mut f = std::fs::File::create(path).unwrap();
    f.write_all(b"RIFF").unwrap();
    f.write_all(&((36 + data_len) as u32).to_le_bytes())
        .unwrap();
    f.write_all(b"WAVE").unwrap();
    f.write_all(b"fmt ").unwrap();
    f.write_all(&16u32.to_le_bytes()).unwrap();
    f.write_all(&1u16.to_le_bytes()).unwrap();
    f.write_all(&2u16.to_le_bytes()).unwrap();
    f.write_all(&48_000u32.to_le_bytes()).unwrap();
    f.write_all(&(48_000u32 * 2 * 2).to_le_bytes()).unwrap();
    f.write_all(&4u16.to_le_bytes()).unwrap();
    f.write_all(&16u16.to_le_bytes()).unwrap();
    f.write_all(b"data").unwrap();
    f.write_all(&(data_len as u32).to_le_bytes()).unwrap();
    let mut buf = vec![0u8; 1024 * 1024];
    let mut remaining = data_len;
    while remaining > 0 {
        let n = remaining.min(buf.len() as u64) as usize;
        buf[..n].fill(0);
        f.write_all(&buf[..n]).unwrap();
        remaining -= n as u64;
    }
    f.sync_all().unwrap();
    duration_ms
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn upload_200mib_streaming_does_not_blow_rss() {
    let server = spawn_mock(|_| {}, text_only_script("текст")).await;
    let prompt_id = seed_ready_prompt(&server, "Большой файл");
    // Adjust prompt duration isn't needed: mismatch flag is allowed, upload still succeeds.
    let path = server.tmp.path().join("big.wav");
    let path2 = path.clone();
    let duration_ms = tokio::task::spawn_blocking(move || build_200mib_wav(&path2))
        .await
        .unwrap();
    assert!(duration_ms > 1_000_000 && duration_ms < 3_600_000);

    let pid = std::process::id();
    let baseline_kb = rss_kb(pid);
    let mut peak_kb = baseline_kb;

    let prompt_id_for_upload = prompt_id.clone();
    let upload = {
        let base = server.base.clone();
        let path = path.clone();
        tokio::spawn(async move {
            let prompt_id = prompt_id_for_upload;
            let file = tokio::fs::File::open(&path).await.unwrap();
            struct State {
                file: tokio::fs::File,
                buf: Vec<u8>,
            }
            let st = State {
                file,
                buf: vec![0u8; 64 * 1024],
            };
            let stream = futures_util::stream::unfold(st, |mut st| async move {
                use tokio::io::AsyncReadExt;
                match st.file.read(&mut st.buf).await {
                    Ok(0) => None,
                    Ok(n) => {
                        let chunk = st.buf[..n].to_vec();
                        Some((
                            Ok::<axum::body::Bytes, std::io::Error>(axum::body::Bytes::from(chunk)),
                            st,
                        ))
                    }
                    Err(e) => Some((Err(e), st)),
                }
            });
            let client = reqwest::Client::new();
            let resp = client
                .put(format!("{base}/api/v1/prompts/{prompt_id}/archive-audio"))
                .header("Authorization", format!("Bearer {CLIENT_TOKEN}"))
                .header("Content-Type", "audio/wav")
                .body(reqwest::Body::wrap_stream(stream))
                .send()
                .await
                .unwrap();
            let status = resp.status().as_u16();
            let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
            (status, body)
        })
    };
    tokio::pin!(upload);
    let mut upload_done = false;
    let mut upload_result = None;
    while !upload_done {
        tokio::select! {
            res = &mut upload => {
                upload_result = Some(res.unwrap());
                upload_done = true;
            }
            _ = tokio::time::sleep(Duration::from_millis(40)) => {
                let cur = rss_kb(pid);
                if cur > peak_kb { peak_kb = cur; }
            }
        }
        let cur = rss_kb(pid);
        if cur > peak_kb {
            peak_kb = cur;
        }
    }
    let (status, body) = upload_result.unwrap();
    assert_eq!(status, 200, "upload failed: {body}");
    assert_eq!(body["archive"]["codec"], json!("wav"));
    assert_eq!(body["archive"]["size_bytes"], json!(200 * 1024 * 1024 + 44));
    assert_eq!(body["archive_mismatch"], json!(true));
    let peak_delta_kb = peak_kb.saturating_sub(baseline_kb);
    let prompt = server
        .app
        .db
        .get_prompt(&prompt_id, false, false, false)
        .unwrap()
        .unwrap();
    assert!(prompt.archive.available);
    assert!(
        peak_delta_kb < 30 * 1024,
        "RSS grew by {} KiB during 200MiB upload (baseline {} KiB, peak {} KiB)",
        peak_delta_kb,
        baseline_kb,
        peak_kb
    );
    // Verify file stored streaming and valid WAV header.
    let stored = server.app.archive.path_archive(&prompt_id).unwrap();
    assert_eq!(
        std::fs::metadata(&stored).unwrap().len(),
        200 * 1024 * 1024 + 44
    );
    let _ = std::fs::remove_file(&path);
    server.stop().await;
}
