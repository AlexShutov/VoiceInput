use super::{
    AsrEngine, AsrError, AsrEvent, AsrStream, BiasContext, FileOptions, FileTranscript, ModelInfo,
    StreamOptions, Word, words_from_text_span,
};
use crate::config::AsrConfig;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MockWord {
    pub text: String,
    pub start_s: f32,
    pub end_s: f32,
}

impl From<MockWord> for Word {
    fn from(w: MockWord) -> Self {
        Word {
            text: w.text,
            start_s: w.start_s,
            end_s: w.end_s,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MockStreamEvent {
    pub at_sample: u64,
    #[serde(default = "default_event_kind")]
    pub event: String,
    pub preview_only: bool,
    #[serde(default)]
    pub words: Vec<MockWord>,
    #[serde(default)]
    pub open: Vec<MockWord>,
    #[serde(default)]
    pub tail: Vec<MockWord>,
    #[serde(default)]
    pub at_s: f32,
    #[serde(default)]
    pub p: f32,
}

fn default_event_kind() -> String {
    "commit".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MockScript {
    #[serde(default)]
    pub stream_events: Vec<MockStreamEvent>,
    #[serde(default)]
    pub final_text: String,
    #[serde(default)]
    pub final_words: Vec<MockWord>,
    #[serde(default)]
    pub fail_final: bool,
    #[serde(default)]
    pub fail_stream: bool,
    #[serde(default)]
    pub final_delay_ms: u64,
}

impl MockScript {
    pub fn default_demo() -> Self {
        let mw = |t: &str, s: f32, e: f32| MockWord {
            text: t.to_string(),
            start_s: s,
            end_s: e,
        };
        Self {
            stream_events: vec![
                MockStreamEvent {
                    at_sample: 16_000,
                    event: "commit".into(),
                    words: vec![mw("начало", 0.3, 0.7), mw("промпта", 0.75, 1.3)],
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
                    event: "commit".into(),
                    words: vec![mw("конец", 4.6, 5.1), mw("промпта", 5.2, 5.8)],
                    ..Default::default()
                },
            ],
            final_text: "Открой файл".into(),
            final_words: vec![mw("Открой", 0.5, 1.2), mw("файл", 1.3, 2.0)],
            fail_final: false,
            fail_stream: false,
            final_delay_ms: 0,
        }
    }
}

pub struct MockAsrEngine {
    script: Arc<MockScript>,
    info: ModelInfo,
}

impl MockAsrEngine {
    pub fn new(script: MockScript) -> Self {
        Self {
            script: Arc::new(script),
            info: ModelInfo {
                engine: "mock".into(),
                model_name: "mock-tinyasr".into(),
                revision: "mock".into(),
                abi_version: 1,
                languages: vec!["ru".into(), "en".into()],
                chunk_ms: 20,
            },
        }
    }

    pub fn from_env_or_demo() -> Self {
        let script = std::env::var("VOICEINPUT_MOCK_SCRIPT")
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<MockScript>(&s).ok())
            .unwrap_or_else(MockScript::default_demo);
        Self::new(script)
    }
}

struct MockAsrStream {
    script: Arc<MockScript>,
    cursor: usize,
    samples: u64,
    language: String,
}

fn event_from_mock(ev: &MockStreamEvent) -> AsrEvent {
    match ev.event.as_str() {
        "partial" => AsrEvent::Partial {
            open: ev.open.iter().cloned().map(Word::from).collect(),
            tail: ev.tail.iter().cloned().map(Word::from).collect(),
            preview_only: ev.preview_only,
        },
        "replace" => AsrEvent::Replace {
            words: ev.words.iter().cloned().map(Word::from).collect(),
        },
        "eou" => AsrEvent::Eou {
            at_s: ev.at_s,
            p: ev.p,
        },
        _ => AsrEvent::Commit {
            words: ev.words.iter().cloned().map(Word::from).collect(),
        },
    }
}

#[async_trait]
impl AsrStream for MockAsrStream {
    async fn push(&mut self, pcm: &[f32]) -> Result<Vec<AsrEvent>, AsrError> {
        if self.script.fail_stream {
            return Err(AsrError::new("mock stream failure"));
        }
        self.samples += pcm.len() as u64;
        let mut out = Vec::new();
        while self.cursor < self.script.stream_events.len() {
            let ev = &self.script.stream_events[self.cursor];
            if ev.at_sample <= self.samples {
                out.push(event_from_mock(ev));
                self.cursor += 1;
            } else {
                break;
            }
        }
        Ok(out)
    }

    async fn finish(&mut self) -> Result<Vec<AsrEvent>, AsrError> {
        let mut out = Vec::new();
        while self.cursor < self.script.stream_events.len() {
            let ev = &self.script.stream_events[self.cursor];
            if ev.at_sample <= self.samples {
                out.push(event_from_mock(ev));
                self.cursor += 1;
            } else {
                break;
            }
        }
        Ok(out)
    }

    async fn set_context(&mut self, _ctx: BiasContext) -> Result<(), AsrError> {
        Ok(())
    }

    fn language(&self) -> String {
        self.language.clone()
    }

    fn dropped_warnings(&mut self) -> Vec<String> {
        Vec::new()
    }
}

#[async_trait]
impl AsrEngine for MockAsrEngine {
    async fn load(&self, _cfg: &AsrConfig) -> Result<ModelInfo, AsrError> {
        Ok(self.info.clone())
    }

    fn model_info(&self) -> ModelInfo {
        self.info.clone()
    }

    async fn open_stream(&self, opts: StreamOptions) -> Result<Box<dyn AsrStream>, AsrError> {
        Ok(Box::new(MockAsrStream {
            script: self.script.clone(),
            cursor: 0,
            samples: 0,
            language: opts.language,
        }))
    }

    async fn transcribe_file(
        &self,
        pcm: Arc<[f32]>,
        opts: FileOptions,
    ) -> Result<FileTranscript, AsrError> {
        if self.script.final_delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.script.final_delay_ms)).await;
        }
        if self.script.fail_final {
            return Err(AsrError::new("mock final pass failure"));
        }
        let mut words: Vec<Word> = self
            .script
            .final_words
            .iter()
            .cloned()
            .map(Word::from)
            .collect();
        let mut text = self.script.final_text.clone();
        if text.is_empty() && !words.is_empty() {
            text = words
                .iter()
                .map(|w| w.text.clone())
                .collect::<Vec<_>>()
                .join(" ");
        }
        if words.is_empty() && !text.is_empty() {
            let dur = pcm.len() as u64;
            words = words_from_text_span(&text, 0, dur.max(1600), 16000);
        }
        Ok(FileTranscript {
            text,
            words,
            language: opts.language,
        })
    }

    async fn check_ready(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_stream_emits_scripted_events() {
        let engine = MockAsrEngine::new(MockScript::default_demo());
        let mut s = engine
            .open_stream(StreamOptions {
                language: "ru".into(),
                beam: 0,
                low_cpu: false,
                context: BiasContext::default(),
            })
            .await
            .unwrap();
        let pcm = vec![0.1f32; 16_000];
        let mut events = Vec::new();
        for _ in 0..6 {
            events.extend(s.push(&pcm).await.unwrap());
        }
        assert_eq!(events.len(), 3);
        match &events[0] {
            AsrEvent::Commit { words } => assert_eq!(words[0].text, "начало"),
            _ => panic!(),
        }
        let fin = engine
            .transcribe_file(
                Arc::from(vec![0.0f32; 32_000]),
                FileOptions {
                    language: "ru".into(),
                    beam: 4,
                    context: BiasContext::default(),
                },
            )
            .await
            .unwrap();
        assert_eq!(fin.text, "Открой файл");
        assert_eq!(fin.words.len(), 2);
    }
}
