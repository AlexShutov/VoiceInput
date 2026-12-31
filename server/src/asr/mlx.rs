use super::{
    AsrEngine, AsrError, AsrEvent, AsrStream, BiasContext, FileOptions, FileTranscript, ModelInfo,
    StreamOptions, Word, words_from_text_span,
};
use crate::archive::wav::build_wav_pcm16;
use crate::config::{Config, ResolvedPaths};
use crate::util::now_ms;
use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

pub struct MlxAsrEngine {
    base_url: String,
    model: String,
    revision: String,
    languages: Vec<String>,
    request_timeout_ms: u64,
    client: reqwest::Client,
}

impl MlxAsrEngine {
    pub fn new(
        cfg: &Config,
        paths: &ResolvedPaths,
        _supervisor: Option<Arc<super::supervisor::MlxSupervisor>>,
    ) -> Self {
        let revision =
            read_manifest_revision(paths).unwrap_or_else(|| cfg.asr.mlx_pinned_revision.clone());
        Self {
            base_url: cfg.asr.mlx_base_url.trim_end_matches('/').to_string(),
            model: cfg.asr.mlx_model.clone(),
            revision,
            languages: vec!["ru".into(), "en".into(), "uk".into()],
            request_timeout_ms: cfg.asr.mlx_request_timeout_ms,
            client: reqwest::Client::new(),
        }
    }

    pub fn from_base_url(base_url: &str, model: &str) -> Self {
        Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            revision: "unpinned".into(),
            languages: vec!["ru".into(), "en".into(), "uk".into()],
            request_timeout_ms: 120_000,
            client: reqwest::Client::new(),
        }
    }

    async fn list_models(&self) -> Result<Vec<String>, AsrError> {
        let url = format!("{}/v1/models", self.base_url);
        let resp = self
            .client
            .get(&url)
            .timeout(Duration::from_millis(1500))
            .send()
            .await
            .map_err(|e| AsrError::new(format!("mlx health failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(AsrError::new(format!("mlx health HTTP {}", resp.status())));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| AsrError::new(e.to_string()))?;
        Ok(v.get("data")
            .and_then(|d| d.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default())
    }

    fn ws_url(&self) -> String {
        let base = if let Some(rest) = self.base_url.strip_prefix("http://") {
            format!("ws://{rest}")
        } else if let Some(rest) = self.base_url.strip_prefix("https://") {
            format!("wss://{rest}")
        } else {
            self.base_url.clone()
        };
        format!("{base}/v1/audio/transcriptions/realtime")
    }
}

fn read_manifest_revision(paths: &ResolvedPaths) -> Option<String> {
    let p = paths.models_dir.join("manifest.json");
    let text = std::fs::read_to_string(p).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let rev = v
        .get("hf_revision")
        .or_else(|| v.get("revision"))
        .and_then(|x| x.as_str());
    let sha = v
        .get("pack_sha256")
        .or_else(|| v.get("sha256"))
        .and_then(|x| x.as_str());
    match (rev, sha) {
        (Some(r), Some(s)) => Some(format!("{r} sha256:{s}")),
        (Some(r), None) => Some(r.to_string()),
        _ => None,
    }
}

#[async_trait]
impl AsrEngine for MlxAsrEngine {
    async fn load(&self, _cfg: &crate::config::AsrConfig) -> Result<ModelInfo, AsrError> {
        // Warm up model if server is reachable and model is not loaded yet.
        if let Ok(ids) = self.list_models().await
            && !ids.iter().any(|id| id == &self.model)
        {
            let url = format!("{}/v1/models", self.base_url);
            let _ = self
                .client
                .post(&url)
                .query(&[("model_name", self.model.as_str())])
                .timeout(Duration::from_millis(self.request_timeout_ms))
                .send()
                .await;
        }
        Ok(self.model_info())
    }

    fn model_info(&self) -> ModelInfo {
        ModelInfo {
            engine: "tinyasr".into(),
            model_name: self.model.clone(),
            revision: self.revision.clone(),
            abi_version: 0,
            languages: self.languages.clone(),
            chunk_ms: 20,
        }
    }

    async fn check_ready(&self) -> bool {
        self.list_models()
            .await
            .map(|ids| ids.iter().any(|id| id == &self.model))
            .unwrap_or(false)
    }

    async fn open_stream(&self, opts: StreamOptions) -> Result<Box<dyn AsrStream>, AsrError> {
        let url = self.ws_url();
        let (ws, _resp) = connect_async(&url)
            .await
            .map_err(|e| AsrError::new(format!("mlx realtime connect failed: {e}")))?;
        let (mut sink, mut stream) = ws.split();
        let cfg_msg = json!({
            "model": self.model,
            "language": opts.language,
            "sample_rate": 16000,
            "streaming": true,
        });
        sink.send(Message::Text(cfg_msg.to_string().into()))
            .await
            .map_err(|e| AsrError::new(format!("mlx realtime send config failed: {e}")))?;
        let (tx, rx) = mpsc::channel::<MlxSinkMsg>(128);
        let tx_reader = tx.clone();
        tokio::spawn(async move {
            while let Some(msg) = stream.next().await {
                match msg {
                    Ok(Message::Text(text)) => {
                        let raw = text.as_str();
                        if let Ok(v) = serde_json::from_str::<Value>(raw) {
                            let out = normalize_realtime_message(&v);
                            if let Some(m) = out
                                && tx_reader.send(m).await.is_err()
                            {
                                break;
                            }
                        }
                    }
                    Ok(Message::Binary(_)) => {}
                    Ok(Message::Close(_)) => {
                        let _ = tx_reader.send(MlxSinkMsg::Closed).await;
                        break;
                    }
                    Ok(Message::Ping(_)) | Ok(Message::Pong(_)) | Ok(Message::Frame(_)) => {}
                    Err(e) => {
                        let _ = tx_reader.send(MlxSinkMsg::Error(e.to_string())).await;
                        break;
                    }
                }
            }
            let _ = tx_reader.send(MlxSinkMsg::Closed).await;
        });
        // Wait for ready signal (model may still be loading on first request).
        let deadline = tokio::time::Instant::now() + Duration::from_millis(self.request_timeout_ms);
        let mut rx = rx;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(AsrError::new("mlx realtime timeout waiting for ready"));
            }
            match tokio::time::timeout(remaining, rx.recv()).await {
                Ok(Some(MlxSinkMsg::Status(s))) if s == "ready" => break,
                Ok(Some(MlxSinkMsg::Error(e))) => {
                    return Err(AsrError::new(format!("mlx realtime error: {e}")));
                }
                Ok(Some(MlxSinkMsg::Closed)) | Ok(None) => {
                    return Err(AsrError::new("mlx realtime closed before ready"));
                }
                Ok(Some(_)) => {}
                Err(_) => return Err(AsrError::new("mlx realtime timeout waiting for ready")),
            }
        }
        Ok(Box::new(MlxAsrStream {
            sink,
            rx,
            fed_samples: 0,
            partial_text: String::new(),
            speech_onset: None,
            last_speech_sample: 0,
            prev_complete_fed: 0,
            language: opts.language,
            context: opts.context,
            warnings: Vec::new(),
            closed: false,
            send_buf: Vec::new(),
        }))
    }

    async fn transcribe_file(
        &self,
        pcm: Arc<[f32]>,
        opts: FileOptions,
    ) -> Result<FileTranscript, AsrError> {
        let pcm16 = voiceinput_protocol::audio::f32_to_s16le(&pcm);
        let wav = build_wav_pcm16(16_000, 1, &pcm16);
        let part = reqwest::multipart::Part::bytes(wav)
            .file_name("audio.wav")
            .mime_str("audio/wav")
            .map_err(|e| AsrError::new(e.to_string()))?;
        let form = reqwest::multipart::Form::new()
            .part("file", part)
            .text("model", self.model.clone())
            .text("language", opts.language.clone())
            .text("response_format", "verbose_json")
            .text("word_timestamps", "true");
        let url = format!("{}/v1/audio/transcriptions", self.base_url);
        let started = std::time::Instant::now();
        let resp = self
            .client
            .post(&url)
            .multipart(form)
            .timeout(Duration::from_millis(self.request_timeout_ms))
            .send()
            .await
            .map_err(|e| AsrError::new(format!("mlx transcription request failed: {e}")))?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| AsrError::new(e.to_string()))?;
        if !status.is_success() {
            let snippet: String = body.chars().take(500).collect();
            return Err(AsrError::new(format!(
                "mlx transcription HTTP {status}: {snippet}"
            )));
        }
        let v: Value = serde_json::from_str(&body)
            .map_err(|e| AsrError::new(format!("mlx transcription JSON parse: {e}")))?;
        let text = v
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut words: Vec<Word> = Vec::new();
        if let Some(segments) = v.get("segments").and_then(|s| s.as_array()) {
            for seg in segments {
                if let Some(ws) = seg.get("words").and_then(|w| w.as_array()) {
                    for w in ws {
                        let wt = w
                            .get("word")
                            .or_else(|| w.get("text"))
                            .and_then(|t| t.as_str())
                            .unwrap_or("")
                            .to_string();
                        if wt.trim().is_empty() {
                            continue;
                        }
                        let start = w.get("start").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
                        let end =
                            w.get("end")
                                .and_then(|x| x.as_f64())
                                .unwrap_or(start as f64 + 0.04) as f32;
                        words.push(Word {
                            text: wt,
                            start_s: start,
                            end_s: end.max(start),
                        });
                    }
                }
            }
        }
        if words.is_empty() && !text.is_empty() {
            let dur = pcm.len() as u64;
            words = words_from_text_span(&text, 0, dur.max(1600), 16_000);
        }
        let elapsed_ms = started.elapsed().as_millis() as u64;
        tracing::debug!(
            elapsed_ms,
            audio_ms = pcm.len() as u64 * 1000 / 16000,
            words = words.len(),
            "mlx final pass done"
        );
        Ok(FileTranscript {
            text,
            words,
            language: opts.language,
        })
    }
}

enum MlxSinkMsg {
    Status(String),
    Delta(String),
    /// End of a streaming `is_partial=true` request: authoritative snapshot of the
    /// current buffer (NOT a final commit of the utterance).
    PartialComplete(String),
    Complete(String),
    Error(String),
    Closed,
}

fn normalize_realtime_message(v: &Value) -> Option<MlxSinkMsg> {
    if let Some(status) = v.get("status").and_then(|s| s.as_str()) {
        if status == "ready" {
            return Some(MlxSinkMsg::Status("ready".into()));
        }
        if status == "error" || v.get("error").is_some() {
            let msg = v
                .get("error")
                .and_then(|e| {
                    e.as_str().map(|s| s.to_string()).or_else(|| {
                        e.get("message")
                            .and_then(|m| m.as_str())
                            .map(|s| s.to_string())
                    })
                })
                .unwrap_or_else(|| "unknown realtime error".into());
            return Some(MlxSinkMsg::Error(msg));
        }
    }
    if let Some(t) = v.get("type").and_then(|t| t.as_str()) {
        match t {
            "delta" => {
                let d = v.get("delta").and_then(|d| d.as_str()).unwrap_or("");
                return Some(MlxSinkMsg::Delta(d.to_string()));
            }
            "complete" => {
                let text = v.get("text").and_then(|d| d.as_str()).unwrap_or("");
                let is_partial = v
                    .get("is_partial")
                    .and_then(|p| p.as_bool())
                    .unwrap_or(false);
                if is_partial {
                    return Some(MlxSinkMsg::PartialComplete(text.to_string()));
                }
                return Some(MlxSinkMsg::Complete(text.to_string()));
            }
            _ => return None,
        }
    }
    if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
        return Some(MlxSinkMsg::Error(err.to_string()));
    }
    if let Some(text) = v.get("text").and_then(|t| t.as_str()) {
        let partial = v
            .get("is_partial")
            .and_then(|p| p.as_bool())
            .unwrap_or(false);
        if partial {
            return Some(MlxSinkMsg::PartialComplete(text.to_string()));
        }
        return Some(MlxSinkMsg::Complete(text.to_string()));
    }
    None
}

pub struct MlxAsrStream {
    sink: futures_util::stream::SplitSink<WebSocketStream<MaybeTlsStream<TcpStream>>, Message>,
    rx: mpsc::Receiver<MlxSinkMsg>,
    fed_samples: u64,
    partial_text: String,
    speech_onset: Option<u64>,
    last_speech_sample: u64,
    prev_complete_fed: u64,
    language: String,
    context: BiasContext,
    warnings: Vec<String>,
    closed: bool,
    send_buf: Vec<f32>,
}

impl MlxAsrStream {
    fn process_message(&mut self, msg: MlxSinkMsg) -> Vec<AsrEvent> {
        let mut out = Vec::new();
        match msg {
            MlxSinkMsg::Delta(d) => {
                self.partial_text.push_str(&d);
                if !self.partial_text.trim().is_empty() {
                    let start = self.speech_onset.unwrap_or(self.prev_complete_fed);
                    let end = self.last_speech_sample.max(start + 320);
                    let words = words_from_text_span(&self.partial_text, start, end, 16_000);
                    out.push(AsrEvent::Partial {
                        open: words,
                        tail: Vec::new(),
                        preview_only: true,
                    });
                }
            }
            MlxSinkMsg::PartialComplete(text) => {
                // Authoritative snapshot of the partial buffer; replaces (not appends to)
                // the live preview and does not consume the utterance.
                self.partial_text.clear();
                if !text.trim().is_empty() {
                    let start = self.speech_onset.unwrap_or(self.prev_complete_fed);
                    let end = self.last_speech_sample.max(start + 320);
                    let words = words_from_text_span(&text, start, end, 16_000);
                    out.push(AsrEvent::Partial {
                        open: words,
                        tail: Vec::new(),
                        preview_only: false,
                    });
                }
            }
            MlxSinkMsg::Complete(text) => {
                let start = self.speech_onset.unwrap_or(self.prev_complete_fed);
                let end = self.last_speech_sample.max(start + 320);
                if !text.trim().is_empty() {
                    let words = words_from_text_span(&text, start, end, 16_000);
                    out.push(AsrEvent::Commit { words });
                }
                self.partial_text.clear();
                self.speech_onset = None;
                self.last_speech_sample = 0;
                self.prev_complete_fed = self.fed_samples;
            }
            MlxSinkMsg::Error(e) => {
                self.warnings.push(format!("mlx realtime: {e}"));
            }
            MlxSinkMsg::Status(_) | MlxSinkMsg::Closed => {}
        }
        out
    }

    fn update_energy(&mut self, pcm: &[f32]) {
        let mut pos = self.fed_samples;
        for frame in pcm.chunks(320) {
            let rms = if frame.is_empty() {
                0.0
            } else {
                let sum: f32 = frame.iter().map(|x| x * x).sum();
                (sum / frame.len() as f32).sqrt()
            };
            let frame_start = pos;
            let frame_end = pos + frame.len() as u64;
            if rms > 0.008 {
                if self.speech_onset.is_none() {
                    self.speech_onset = Some(frame_start);
                }
                self.last_speech_sample = frame_end;
            }
            pos = frame_end;
        }
    }
}

impl MlxAsrStream {
    fn drain_rx(&mut self) -> Vec<AsrEvent> {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(msg) => {
                    if matches!(msg, MlxSinkMsg::Closed) {
                        self.closed = true;
                        break;
                    }
                    out.extend(self.process_message(msg));
                }
                Err(mpsc::error::TryRecvError::Empty) => break,
                Err(mpsc::error::TryRecvError::Disconnected) => {
                    self.closed = true;
                    break;
                }
            }
        }
        out
    }
}

#[async_trait]
impl AsrStream for MlxAsrStream {
    async fn push(&mut self, pcm: &[f32]) -> Result<Vec<AsrEvent>, AsrError> {
        if self.closed {
            return Err(AsrError::new("mlx realtime stream closed"));
        }
        self.update_energy(pcm);
        // The mlx-audio realtime endpoint runs WebRTC VAD on fixed 30ms frames per message,
        // so send PCM in multiples of 480 samples (960 samples = 60ms chunks) instead of 20ms frames.
        self.send_buf.extend_from_slice(pcm);
        while self.send_buf.len() >= 960 {
            let chunk: Vec<f32> = self.send_buf.drain(..960).collect();
            let pcm16 = voiceinput_protocol::audio::f32_to_s16le(&chunk);
            let mut bytes = Vec::with_capacity(pcm16.len() * 2);
            for s in pcm16 {
                bytes.extend_from_slice(&s.to_le_bytes());
            }
            self.sink
                .send(Message::Binary(bytes.into()))
                .await
                .map_err(|e| AsrError::new(format!("mlx realtime send audio failed: {e}")))?;
        }
        self.fed_samples += pcm.len() as u64;
        Ok(self.drain_rx())
    }

    async fn poll_events(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        Ok(self.drain_rx())
    }

    async fn finish(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        let mut out = Vec::new();
        if !self.closed {
            if !self.send_buf.is_empty() {
                let rem = self.send_buf.len() % 480;
                let pad = if rem == 0 { 0 } else { 480 - rem };
                self.send_buf.extend(std::iter::repeat_n(0.0f32, pad));
                let chunk: Vec<f32> = std::mem::take(&mut self.send_buf);
                if !chunk.is_empty() {
                    let pcm16 = voiceinput_protocol::audio::f32_to_s16le(&chunk);
                    let mut bytes = Vec::with_capacity(pcm16.len() * 2);
                    for s in pcm16 {
                        bytes.extend_from_slice(&s.to_le_bytes());
                    }
                    let _ = self.sink.send(Message::Binary(bytes.into())).await;
                }
            }
            let _ = self
                .sink
                .send(Message::Text(json!({"action":"stop"}).to_string().into()))
                .await;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match tokio::time::timeout(remaining, self.rx.recv()).await {
                    Ok(Some(MlxSinkMsg::Closed)) | Ok(None) => break,
                    Ok(Some(msg)) => out.extend(self.process_message(msg)),
                    Err(_) => break,
                }
            }
            let _ = self.sink.close().await;
            self.closed = true;
        }
        if let Some(e) = self.warnings.last() {
            tracing::warn!(warning = %e, "mlx realtime warning");
        }
        Ok(out)
    }

    async fn set_context(&mut self, ctx: BiasContext) -> Result<(), AsrError> {
        self.context = ctx;
        Ok(())
    }

    fn language(&self) -> String {
        self.language.clone()
    }

    fn dropped_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

// silence unused timestamp helper
const _: fn() -> u64 = now_ms;
