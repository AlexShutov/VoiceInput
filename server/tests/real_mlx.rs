mod common;

use common::*;
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use voice_input_server::archive::wav::read_wav_pcm16;
use voice_input_server::asr::mlx::MlxAsrEngine;
use voice_input_server::asr::{AsrEngine, AsrEvent, BiasContext, FileOptions, StreamOptions};
use voiceinput_protocol::audio::AudioFrameHeader;

const BASE: &str = "http://127.0.0.1:8731";
const MODEL: &str = "TelegramMessenger/TinyASR";

async fn mlx_available() -> bool {
    let client = reqwest::Client::new();
    match client
        .get(format!("{BASE}/v1/models"))
        .timeout(Duration::from_millis(1500))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => {
            let v: serde_json::Value = r.json().await.unwrap_or_default();
            let loaded = v["data"]
                .as_array()
                .map(|a| a.iter().any(|m| m["id"] == json!(MODEL)))
                .unwrap_or(false);
            if !loaded {
                eprintln!("SKIP real MLX test: server reachable but model {MODEL} is not loaded");
            }
            loaded
        }
        _ => {
            eprintln!("SKIP real MLX test: mlx-audio server not reachable at {BASE}");
            false
        }
    }
}

fn fixture_pcm(name: &str) -> Vec<f32> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let (info, pcm) = read_wav_pcm16(&path).expect("fixture wav");
    assert_eq!(info.sample_rate, 16_000);
    assert_eq!(info.channels, 1);
    voiceinput_protocol::audio::s16le_to_f32(&pcm)
}

fn frames(pcm: &[f32]) -> Vec<(AudioFrameHeader, Vec<i16>)> {
    let pcm16 = voiceinput_protocol::audio::f32_to_s16le(pcm);
    let mut out = Vec::new();
    for (idx, chunk) in pcm16.chunks(320).enumerate() {
        let mut samples = chunk.to_vec();
        if samples.len() < 320 {
            samples.resize(320, 0);
        }
        let flags = if idx == 0 {
            voiceinput_protocol::audio::FLAG_FIRST
        } else {
            0
        };
        out.push((
            AudioFrameHeader::new(1, flags, idx as u32, idx as u64 * 320),
            samples,
        ));
    }
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_mlx_final_transcribe_fixtures() {
    if !mlx_available().await {
        return;
    }
    let engine = MlxAsrEngine::from_base_url(BASE, MODEL);
    let info = engine.model_info();
    assert_eq!(info.engine, "tinyasr");
    // warmup
    let _ = engine
        .transcribe_file(
            Arc::from(fixture_pcm("ru_short.wav")),
            FileOptions {
                language: "ru".into(),
                beam: 4,
                context: BiasContext::default(),
            },
        )
        .await
        .expect("warmup final pass");

    for (name, must_words, forbidden) in [
        ("ru_prompt.wav", vec!["файл", "настройки"], vec!["конец"]),
        ("ru_commands.wav", vec!["файл", "начало", "конец"], vec![]),
    ] {
        let pcm = fixture_pcm(name);
        let audio_ms = pcm.len() as u64 * 1000 / 16_000;
        let t0 = Instant::now();
        let res = engine
            .transcribe_file(
                Arc::from(pcm.clone()),
                FileOptions {
                    language: "ru".into(),
                    beam: 4,
                    context: BiasContext::default(),
                },
            )
            .await
            .expect("final transcription");
        let elapsed = t0.elapsed();
        let text_lc = res.text.to_lowercase();
        for w in &must_words {
            assert!(
                text_lc.contains(w),
                "{name}: expected '{w}' in '{}'",
                res.text
            );
        }
        for w in &forbidden {
            assert!(
                !text_lc.contains(w),
                "{name}: unexpected '{w}' in '{}'",
                res.text
            );
        }
        assert!(!res.words.is_empty(), "{name}: words expected");
        eprintln!(
            "MLX final {name}: audio={audio_ms}ms latency={}ms RTFx={:.2} words={} text={}",
            elapsed.as_millis(),
            audio_ms as f64 / elapsed.as_millis().max(1) as f64,
            res.words.len(),
            res.text
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_mlx_streaming_transcribe_fixture() {
    if !mlx_available().await {
        return;
    }
    let engine = Arc::new(MlxAsrEngine::from_base_url(BASE, MODEL));
    let pcm = fixture_pcm("ru_prompt.wav");
    let audio_ms = pcm.len() as u64 * 1000 / 16_000;
    let t0 = Instant::now();
    let mut stream = engine
        .open_stream(StreamOptions {
            language: "ru".into(),
            beam: 0,
            low_cpu: true,
            context: BiasContext::default(),
        })
        .await
        .expect("open mlx live stream");
    let mut commits: Vec<String> = Vec::new();
    let mut partials = 0usize;
    for (_h, samples) in frames(&pcm) {
        let f32s = voiceinput_protocol::audio::s16le_to_f32(&samples);
        let evs = stream.push(&f32s).await.expect("stream push");
        for e in evs {
            match e {
                AsrEvent::Commit { words } => {
                    let t = words
                        .iter()
                        .map(|w| w.text.as_str())
                        .collect::<Vec<_>>()
                        .join(" ");
                    eprintln!("MLX stream commit: {t}");
                    commits.push(t);
                }
                AsrEvent::Partial { .. } => partials += 1,
                _ => {}
            }
        }
    }
    let fin_events = stream.finish().await.expect("stream finish");
    for e in fin_events {
        if let AsrEvent::Commit { words } = e {
            let t = words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            eprintln!("MLX stream finish commit: {t}");
            commits.push(t);
        }
    }
    let elapsed = t0.elapsed();
    let all = commits.join(" ").to_lowercase();
    eprintln!(
        "MLX stream ru_prompt: audio={audio_ms}ms latency={}ms RTFx={:.2} partials={} commits={} text={}",
        elapsed.as_millis(),
        audio_ms as f64 / elapsed.as_millis().max(1) as f64,
        partials,
        commits.len(),
        all
    );
    assert!(!commits.is_empty(), "expected live commits");
    assert!(
        all.contains("файл") || all.contains("настрой"),
        "live text missing keywords: '{all}'"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_mlx_end_to_end_commands_via_server() {
    if !mlx_available().await {
        return;
    }
    let engine = Arc::new(MlxAsrEngine::from_base_url(BASE, MODEL));
    let server = spawn_with_engine(
        |cfg| {
            cfg.asr.engine = "mlx_audio".into();
            cfg.dictation.auto_stop_on_silence_ms = 60_000;
            cfg.protocol.client_idle_timeout_ms = 30_000;
        },
        engine,
    )
    .await;
    let mut ws = WsClient::connect_client(&server).await;
    let client_id = valid_uuid();
    ws.send_env(
        "hello",
        None,
        &client_hello(&client_id, "Real MLX", "mac", true),
    )
    .await;
    let first = ws.recv_env(2000).await.expect("hello_ok");
    assert_eq!(first.typ, "hello_ok");
    let stream_id = match ws.wait_type("capture.start", 3000).await {
        Some(e) => e.payload["stream_id"].as_str().unwrap().to_string(),
        None => panic!("capture.start missing"),
    };
    ws.send_env(
        "audio.begin",
        None,
        &audio_begin_commands_client(&stream_id),
    )
    .await;

    let pcm = fixture_pcm("ru_commands.wav");
    let mut generator = FrameGenerator::new(1);
    let sent_end_clock = Instant::now();
    for chunk in pcm.chunks(320) {
        let mut samples: Vec<i16> = chunk
            .iter()
            .map(|v| voiceinput_protocol::audio::f32_to_s16le(&[*v])[0])
            .collect();
        if samples.len() < 320 {
            samples.resize(320, 0);
        }
        let h = generator.next_header();
        ws.send_frame(&h, &samples).await;
        // pace near real-time: mlx-audio realtime endpoint uses wall-clock silence gap
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // append trailing silence (~0.8s wall time) so VAD finalizes utterance with stop phrase
    for _ in 0..40 {
        let h = generator.next_header();
        let pcm_sil = vec![0i16; 320];
        ws.send_frame(&h, &pcm_sil).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = sent_end_clock;
    let events = ws
        .collect_until(25_000, |e| e.typ == "recording.finalized")
        .await;
    let started_count = events
        .iter()
        .filter(|e| e.typ == "recording.started")
        .count();
    assert_eq!(
        started_count, 1,
        "only one prompt must start before finalize"
    );
    let finalized = events
        .iter()
        .find(|e| e.typ == "recording.finalized")
        .cloned()
        .expect("recording.finalized after real MLX commands");
    assert_eq!(
        finalized.payload["status"],
        json!("ready"),
        "finalized={finalized:?}"
    );
    let text = finalized.payload["text"]
        .as_str()
        .unwrap_or("")
        .to_lowercase();
    eprintln!(
        "MLX e2e commands finalized: text='{text}' duration={} error={:?}",
        finalized.payload["duration_ms"], finalized.payload["error"]
    );
    assert!(
        text.contains("файл") || text.contains("настро"),
        "e2e text missing prompt words: '{text}'"
    );
    assert!(!text.contains("начало"), "start command leaked: '{text}'");
    assert!(!text.contains("конец"), "stop command leaked: '{text}'");
    let prompt_id = finalized.payload["prompt_id"].as_str().unwrap().to_string();
    ws.send_env(
        "audio.end",
        None,
        &audio_end(
            &stream_id,
            voiceinput_protocol::msg::AudioEndReason::ServerRequest,
        ),
    )
    .await;
    let text_env = ws.wait_type("text", 3000).await.expect("text delivered");
    assert_eq!(text_env.payload["prompt_id"], json!(prompt_id));
    // Cumulative realtime partial snapshots still contain the old start/stop phrases:
    // extra silence must not restart a prompt from those stale words.
    for _ in 0..45 {
        let h = generator.next_header();
        ws.send_frame(&h, &vec![0i16; 320]).await;
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let after = ws
        .collect_until(1200, |e| e.typ == "recording.started")
        .await;
    assert!(
        !after.iter().any(|e| e.typ == "recording.started"),
        "cumulative partial snapshots restarted a prompt: {after:?}"
    );
    let (st, detail) = http_get(
        &server.base,
        &format!("/api/v1/prompts/{prompt_id}"),
        Some(CLIENT_TOKEN),
    )
    .await;
    assert_eq!(st, 200);
    eprintln!(
        "MLX e2e prompt: status={} duration={} archive={} transcript={}",
        detail["prompt"]["status"],
        detail["prompt"]["duration_ms"],
        detail["prompt"]["archive"]["available"],
        detail["prompt"]["transcript"]["text"]
    );
    ws.close().await;
    server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "benchmark: run explicitly with --ignored --nocapture"]
async fn real_mlx_bench() {
    if !mlx_available().await {
        return;
    }
    let engine = MlxAsrEngine::from_base_url(BASE, MODEL);
    let pcm_short = fixture_pcm("ru_short.wav");
    let pcm_prompt = fixture_pcm("ru_prompt.wav");
    let _ = engine
        .transcribe_file(
            Arc::from(pcm_short.clone()),
            FileOptions {
                language: "ru".into(),
                beam: 4,
                context: BiasContext::default(),
            },
        )
        .await
        .expect("warmup");
    for (label, pcm) in [("ru_short", &pcm_short), ("ru_prompt", &pcm_prompt)] {
        let audio_ms = pcm.len() as u64 * 1000 / 16_000;
        let mut times = Vec::new();
        for _ in 0..5 {
            let t0 = Instant::now();
            let res = engine
                .transcribe_file(
                    Arc::from(pcm.clone()),
                    FileOptions {
                        language: "ru".into(),
                        beam: 4,
                        context: BiasContext::default(),
                    },
                )
                .await
                .expect("bench final");
            let ms = t0.elapsed().as_millis() as u64;
            times.push((ms, res.text));
        }
        let avg: f64 = times.iter().map(|(t, _)| *t as f64).sum::<f64>() / times.len() as f64;
        let min = times.iter().map(|(t, _)| *t).min().unwrap();
        let max = times.iter().map(|(t, _)| *t).max().unwrap();
        eprintln!(
            "BENCH final {label}: audio={audio_ms}ms avg={avg:.0}ms min={min}ms max={max}ms RTFx(avg)={:.2} text={}",
            audio_ms as f64 / avg.max(1.0),
            times[0].1
        );
    }
    // streaming bench on prompt fixture
    let audio_ms = pcm_prompt.len() as u64 * 1000 / 16_000;
    let mut times = Vec::new();
    for _ in 0..3 {
        let t0 = Instant::now();
        let mut stream = engine
            .open_stream(StreamOptions {
                language: "ru".into(),
                beam: 0,
                low_cpu: true,
                context: BiasContext::default(),
            })
            .await
            .expect("bench stream open");
        let mut words = Vec::new();
        for (_, samples) in frames(&pcm_prompt) {
            let f32s = voiceinput_protocol::audio::s16le_to_f32(&samples);
            for e in stream.push(&f32s).await.expect("push") {
                if let AsrEvent::Commit { words: ws } = e {
                    words.extend(ws.into_iter().map(|w| w.text));
                }
            }
        }
        for e in stream.finish().await.expect("finish") {
            if let AsrEvent::Commit { words: ws } = e {
                words.extend(ws.into_iter().map(|w| w.text));
            }
        }
        let ms = t0.elapsed().as_millis() as u64;
        times.push((ms, words.join(" ")));
    }
    let avg: f64 = times.iter().map(|(t, _)| *t as f64).sum::<f64>() / times.len() as f64;
    eprintln!(
        "BENCH streaming ru_prompt: audio={audio_ms}ms avg={avg:.0}ms RTFx(avg)={:.2} text={}",
        audio_ms as f64 / avg.max(1.0),
        times[0].1
    );
}
