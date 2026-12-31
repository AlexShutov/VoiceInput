pub mod mlx;
pub mod mock;
pub mod supervisor;

use crate::config::{AsrConfig, Config, ResolvedPaths};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start_s: f32,
    pub end_s: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AsrEvent {
    Commit {
        words: Vec<Word>,
    },
    Partial {
        open: Vec<Word>,
        tail: Vec<Word>,
        preview_only: bool,
    },
    Replace {
        words: Vec<Word>,
    },
    Eou {
        at_s: f32,
        p: f32,
    },
}

#[derive(Debug, Clone, Default)]
pub struct BiasContext {
    pub keywords: Vec<String>,
    pub score: f32,
}

#[derive(Debug, Clone)]
pub struct StreamOptions {
    pub language: String,
    pub beam: u32,
    pub low_cpu: bool,
    pub context: BiasContext,
}

#[derive(Debug, Clone)]
pub struct FileOptions {
    pub language: String,
    pub beam: u32,
    pub context: BiasContext,
}

#[derive(Debug, Clone)]
pub struct FileTranscript {
    pub text: String,
    pub words: Vec<Word>,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub engine: String,
    pub model_name: String,
    pub revision: String,
    pub abi_version: u32,
    pub languages: Vec<String>,
    pub chunk_ms: u32,
}

#[derive(Debug, Clone, Error)]
#[error("ASR error: {message}")]
pub struct AsrError {
    pub message: String,
}

impl AsrError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

#[async_trait]
pub trait AsrEngine: Send + Sync {
    async fn load(&self, cfg: &AsrConfig) -> Result<ModelInfo, AsrError>;
    fn model_info(&self) -> ModelInfo;
    async fn open_stream(&self, opts: StreamOptions) -> Result<Box<dyn AsrStream>, AsrError>;
    async fn transcribe_file(
        &self,
        pcm: Arc<[f32]>,
        opts: FileOptions,
    ) -> Result<FileTranscript, AsrError>;
    async fn check_ready(&self) -> bool;
}

#[async_trait]
pub trait AsrStream: Send {
    async fn push(&mut self, pcm: &[f32]) -> Result<Vec<AsrEvent>, AsrError>;
    /// Drain asynchronous events without new audio (e.g. live WS completions). Default: none.
    async fn poll_events(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        Ok(Vec::new())
    }
    async fn finish(&mut self) -> Result<Vec<AsrEvent>, AsrError>;
    async fn set_context(&mut self, ctx: BiasContext) -> Result<(), AsrError>;
    fn language(&self) -> String;
    fn dropped_warnings(&mut self) -> Vec<String>;
}

/// Service wrapper with counters and current readiness/supervisor snapshot.
#[derive(Clone)]
pub struct AsrService {
    pub engine: Arc<dyn AsrEngine>,
    pub info: Arc<RwLock<ModelInfo>>,
    active_sessions: Arc<AtomicU32>,
    jobs_queued: Arc<AtomicU64>,
    supervisor: Option<Arc<supervisor::MlxSupervisor>>,
}

impl AsrService {
    pub fn new(
        engine: Arc<dyn AsrEngine>,
        supervisor: Option<Arc<supervisor::MlxSupervisor>>,
    ) -> Self {
        let info = engine.model_info();
        Self {
            engine,
            info: Arc::new(RwLock::new(info)),
            active_sessions: Arc::new(AtomicU32::new(0)),
            jobs_queued: Arc::new(AtomicU64::new(0)),
            supervisor,
        }
    }

    pub async fn load(&self, cfg: &AsrConfig) -> Result<ModelInfo, AsrError> {
        let info = self.engine.load(cfg).await?;
        if let Ok(mut w) = self.info.write() {
            *w = info.clone();
        }
        Ok(info)
    }

    pub fn info(&self) -> ModelInfo {
        self.info
            .read()
            .map(|v| v.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }

    pub async fn ready(&self) -> bool {
        self.engine.check_ready().await
    }

    pub fn active_sessions(&self) -> u32 {
        self.active_sessions.load(Ordering::SeqCst)
    }

    pub fn jobs_queued(&self) -> u32 {
        self.jobs_queued.load(Ordering::SeqCst) as u32
    }

    pub fn supervisor_status(&self) -> Option<supervisor::SupervisorSnapshot> {
        self.supervisor.as_ref().map(|s| s.snapshot())
    }

    pub async fn open_stream(&self, opts: StreamOptions) -> Result<Box<dyn AsrStream>, AsrError> {
        let inner = self.engine.open_stream(opts).await?;
        self.active_sessions.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(CountingStream {
            inner,
            counter: self.active_sessions.clone(),
        }))
    }

    pub async fn transcribe_file(
        &self,
        pcm: Arc<[f32]>,
        opts: FileOptions,
    ) -> Result<FileTranscript, AsrError> {
        self.jobs_queued.fetch_add(1, Ordering::SeqCst);
        let res = self.engine.transcribe_file(pcm, opts).await;
        self.jobs_queued.fetch_sub(1, Ordering::SeqCst);
        res
    }
}

struct CountingStream {
    inner: Box<dyn AsrStream>,
    counter: Arc<AtomicU32>,
}

#[async_trait]
impl AsrStream for CountingStream {
    async fn push(&mut self, pcm: &[f32]) -> Result<Vec<AsrEvent>, AsrError> {
        self.inner.push(pcm).await
    }
    async fn poll_events(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        self.inner.poll_events().await
    }
    async fn finish(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        self.inner.finish().await
    }
    async fn set_context(&mut self, ctx: BiasContext) -> Result<(), AsrError> {
        self.inner.set_context(ctx).await
    }
    fn language(&self) -> String {
        self.inner.language()
    }
    fn dropped_warnings(&mut self) -> Vec<String> {
        self.inner.dropped_warnings()
    }
}

impl Drop for CountingStream {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Build ASR service from config; supervisor optional for mlx_audio backend.
pub fn build_asr_service(
    cfg: &Config,
    paths: &ResolvedPaths,
    supervisor: Option<Arc<supervisor::MlxSupervisor>>,
) -> Arc<AsrService> {
    match cfg.asr.engine.as_str() {
        "mock" => {
            let engine = mock::MockAsrEngine::from_env_or_demo();
            Arc::new(AsrService::new(Arc::new(engine), None))
        }
        "mlx_audio" => {
            let engine = mlx::MlxAsrEngine::new(cfg, paths, supervisor.clone());
            Arc::new(AsrService::new(Arc::new(engine), supervisor))
        }
        _ => {
            let engine = mock::MockAsrEngine::from_env_or_demo();
            Arc::new(AsrService::new(Arc::new(engine), None))
        }
    }
}

/// Shared helper: split text into approximate timed words over a sample span.
pub fn words_from_text_span(
    text: &str,
    start_sample: u64,
    end_sample: u64,
    sample_rate: u64,
) -> Vec<Word> {
    let tokens: Vec<&str> = text.split_whitespace().filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let total_chars: usize = tokens.iter().map(|t| t.chars().count().max(1)).sum();
    let span = end_sample.saturating_sub(start_sample);
    let span_samples = if span == 0 {
        320u64 * tokens.len() as u64
    } else {
        span
    };
    let mut cursor = start_sample as f64;
    let mut out = Vec::with_capacity(tokens.len());
    for tok in &tokens {
        let share = tok.chars().count().max(1) as f64 / total_chars as f64;
        let dur = (span_samples as f64 * share).max(160.0);
        let s = cursor / sample_rate as f64;
        let e = (cursor + dur) / sample_rate as f64;
        out.push(Word {
            text: (*tok).to_string(),
            start_s: s as f32,
            end_s: e as f32,
        });
        cursor += dur;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_from_text_span_proportional() {
        let ws = words_from_text_span("раз два три", 0, 48000, 16000);
        assert_eq!(ws.len(), 3);
        assert!((ws[0].start_s - 0.0).abs() < 1e-3);
        assert!(ws[2].end_s > 2.9 && ws[2].end_s < 3.1);
        for w in ws.windows(2) {
            assert!(w[0].end_s <= w[1].start_s + 1e-3);
        }
    }

    #[test]
    fn words_empty() {
        assert!(words_from_text_span("   ", 0, 16000, 16000).is_empty());
    }
}
