use std::path::{Path, PathBuf};
use std::time::Duration;

use flacenc::error::{SourceError, Verify};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;

use crate::archive_ring::ArchiveError;
use crate::config::archive_cache_dir;
use crate::logger;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveSlice {
    pub native_rate: u32,
    pub channels: u16,
    pub pcm_i16: Vec<i16>,
    pub frames: u64,
    pub clipped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadResult {
    pub prompt_id: String,
    pub status_code: u16,
    pub size_bytes: usize,
    pub sha256: String,
    pub archive_mismatch: bool,
    pub attempts: u32,
}

#[derive(Debug, Error)]
pub enum UploadError {
    #[error("ошибка кодирования FLAC: {0}")]
    Encode(String),
    #[error("ошибка ввода-вывода: {0}")]
    Io(String),
    #[error("ошибка HTTP: {0}")]
    Http(String),
}

impl From<ArchiveError> for UploadError {
    fn from(value: ArchiveError) -> Self {
        match value {
            ArchiveError::Encode(s) => Self::Encode(s),
            ArchiveError::Io(s) => Self::Io(s),
            ArchiveError::Http(s) => Self::Http(s),
            other => Self::Encode(other.to_string()),
        }
    }
}

struct I16Source<'a> {
    samples: &'a [i16],
    channels: usize,
    sample_rate: usize,
    position_frames: usize,
    total_frames: usize,
}

impl<'a> I16Source<'a> {
    fn new(samples: &'a [i16], channels: usize, sample_rate: u32) -> Self {
        let channels = channels.max(1);
        Self {
            samples,
            channels,
            sample_rate: sample_rate as usize,
            position_frames: 0,
            total_frames: samples.len() / channels,
        }
    }
}

impl flacenc::source::Source for I16Source<'_> {
    fn channels(&self) -> usize {
        self.channels
    }

    fn bits_per_sample(&self) -> usize {
        16
    }

    fn sample_rate(&self) -> usize {
        self.sample_rate
    }

    fn read_samples<F: flacenc::source::Fill>(
        &mut self,
        block_size: usize,
        dest: &mut F,
    ) -> Result<usize, SourceError> {
        let remaining = self.total_frames.saturating_sub(self.position_frames);
        let frames = remaining.min(block_size);
        if frames == 0 {
            return Ok(0);
        }
        let start = self.position_frames * self.channels;
        let end = start + frames * self.channels;
        let mut block: Vec<i32> = Vec::with_capacity(frames * self.channels);
        block.extend(self.samples[start..end].iter().map(|&s| i32::from(s)));
        dest.fill_interleaved(&block)?;
        self.position_frames += frames;
        Ok(frames)
    }

    fn len_hint(&self) -> Option<usize> {
        Some(self.total_frames)
    }
}

/// Закодировать срез в FLAC lossless (16 бит, нативные частота/каналы).
pub fn encode_flac(slice: &ArchiveSlice) -> Result<Vec<u8>, UploadError> {
    if slice.pcm_i16.is_empty() || slice.frames == 0 {
        return Err(UploadError::Encode("пустой срез аудио".to_string()));
    }
    let channels = usize::from(slice.channels.max(1));
    let source = I16Source::new(&slice.pcm_i16, channels, slice.native_rate);
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(|(_, err)| UploadError::Encode(err.to_string()))?;
    let block_size = config.block_size;
    let stream = flacenc::encode_with_fixed_block_size(&config, source, block_size)
        .map_err(|err| UploadError::Encode(format!("{err:?}")))?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    flacenc::component::BitRepr::write(&stream, &mut sink)
        .map_err(|err| UploadError::Encode(err.to_string()))?;
    Ok(sink.into_inner())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetryOutcome {
    Success,
    RetryConflictAfter(Duration),
    RetryAfter(Duration),
    GiveUp,
}

fn classify_status(status: u16) -> RetryOutcome {
    match status {
        200..=299 => RetryOutcome::Success,
        409 => RetryOutcome::RetryConflictAfter(Duration::from_secs(1)),
        408 | 429 | 500..=599 => RetryOutcome::RetryAfter(Duration::from_millis(500)),
        _ => RetryOutcome::GiveUp,
    }
}

/// HTTP-загрузчик оригинального аудио: PUT /api/v1/prompts/{id}/archive-audio.
#[derive(Clone)]
pub struct ArchiveUploader {
    client: reqwest::Client,
    http_base: String,
    client_token: String,
    client_id: String,
    cache_dir: PathBuf,
}

impl ArchiveUploader {
    pub fn new(http_base: String, client_token: String, client_id: String) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            client,
            http_base: http_base.trim_end_matches('/').to_string(),
            client_token,
            client_id,
            cache_dir: archive_cache_dir(),
        }
    }

    pub fn with_cache_dir(mut self, dir: PathBuf) -> Self {
        self.cache_dir = dir;
        self
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    pub async fn upload_flac(
        &self,
        prompt_id: &str,
        slice: ArchiveSlice,
    ) -> Result<UploadResult, UploadError> {
        let prompt_id_owned = prompt_id.to_string();
        let bytes = tokio::task::spawn_blocking(move || encode_flac(&slice))
            .await
            .map_err(|e| UploadError::Encode(format!("spawn_blocking: {e}")))??;
        self.upload_bytes(&prompt_id_owned, bytes).await
    }

    pub async fn upload_bytes(
        &self,
        prompt_id: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadResult, UploadError> {
        let sha = sha256_hex(&bytes);
        let size_bytes = bytes.len();
        self.write_cache_file(prompt_id, &bytes);
        let url = format!(
            "{}/api/v1/prompts/{}/archive-audio",
            self.http_base,
            url_encode_segment(prompt_id)
        );

        let mut conflict_retries = 0u32;
        let mut transient_retries = 0u32;
        let mut last_error = String::new();
        let max_attempts = 6u32;
        for attempt in 1..=max_attempts {
            let req = self
                .client
                .put(&url)
                .header("Authorization", format!("Bearer {}", self.client_token))
                .header("Content-Type", "audio/flac")
                .header("X-Audio-Sha256", &sha)
                .header("X-Client-Id", &self.client_id)
                .body(bytes.clone());
            let response = match req.send().await {
                Ok(resp) => resp,
                Err(err) => {
                    last_error = format!("transport: {err}");
                    if transient_retries >= 3 || attempt == max_attempts {
                        break;
                    }
                    transient_retries += 1;
                    tokio::time::sleep(backoff_duration(transient_retries)).await;
                    continue;
                }
            };
            let status = response.status().as_u16();
            match classify_status(status) {
                RetryOutcome::Success => {
                    let archive_mismatch = response
                        .text()
                        .await
                        .ok()
                        .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                        .and_then(|v| v.get("archive_mismatch").and_then(|m| m.as_bool()))
                        .unwrap_or(false);
                    self.remove_cache_file(prompt_id);
                    return Ok(UploadResult {
                        prompt_id: prompt_id.to_string(),
                        status_code: status,
                        size_bytes,
                        sha256: sha,
                        archive_mismatch,
                        attempts: attempt,
                    });
                }
                RetryOutcome::RetryConflictAfter(delay) => {
                    let body = response.text().await.unwrap_or_default();
                    last_error = format!("HTTP 409: {body}");
                    if conflict_retries >= 3 || attempt == max_attempts {
                        break;
                    }
                    conflict_retries += 1;
                    tokio::time::sleep(delay).await;
                }
                RetryOutcome::RetryAfter(delay) => {
                    let body = response.text().await.unwrap_or_default();
                    last_error = format!("HTTP {status}: {body}");
                    if transient_retries >= 3 || attempt == max_attempts {
                        break;
                    }
                    transient_retries += 1;
                    tokio::time::sleep(delay * transient_retries).await;
                }
                RetryOutcome::GiveUp => {
                    let body = response.text().await.unwrap_or_default();
                    last_error = format!("HTTP {status}: {body}");
                    break;
                }
            }
        }
        logger::warn(
            "archive.upload_failed",
            format!("prompt_id={prompt_id} error={last_error}"),
        );
        Err(UploadError::Http(last_error))
    }

    fn write_cache_file(&self, prompt_id: &str, bytes: &[u8]) {
        if let Err(err) = std::fs::create_dir_all(&self.cache_dir) {
            logger::warn("archive.cache_dir", format!("error={err}"));
            return;
        }
        let path = self
            .cache_dir
            .join(format!("{}.flac", sanitize_file_name(prompt_id)));
        let tmp = self.cache_dir.join(format!(
            ".{}.tmp-{}",
            sanitize_file_name(prompt_id),
            Uuid::new_v4()
        ));
        let write_result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(err) = write_result {
            let _ = std::fs::remove_file(&tmp);
            logger::warn("archive.cache_write", format!("error={err}"));
        }
    }

    fn remove_cache_file(&self, prompt_id: &str) {
        let path = self
            .cache_dir
            .join(format!("{}.flac", sanitize_file_name(prompt_id)));
        let _ = std::fs::remove_file(path);
    }

    pub fn cleanup_old_cache(&self, max_age: Duration, max_total_bytes: u64) {
        let Ok(entries) = std::fs::read_dir(&self.cache_dir) else {
            return;
        };
        let mut files: Vec<(std::time::SystemTime, PathBuf, u64)> = Vec::new();
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            files.push((modified, entry.path(), meta.len()));
        }
        let now = std::time::SystemTime::now();
        for (modified, path, _) in &files {
            if now.duration_since(*modified).unwrap_or_default() > max_age {
                let _ = std::fs::remove_file(path);
            }
        }
        files.retain(|(_, path, _)| path.exists());
        files.sort_by_key(|(modified, _, _)| *modified);
        let mut total: u64 = files.iter().map(|(_, _, size)| *size).sum();
        for (_, path, size) in files {
            if total <= max_total_bytes {
                break;
            }
            let _ = std::fs::remove_file(&path);
            total = total.saturating_sub(size);
        }
    }
}

fn backoff_duration(attempt: u32) -> Duration {
    let ms = 250u64.saturating_mul(1u64 << attempt.min(5));
    Duration::from_millis(ms.min(2000))
}

fn sanitize_file_name(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn url_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flac_encoding_has_magic_and_streaminfo() {
        let samples: Vec<i16> = (0..48_000)
            .map(|i| {
                (((i as f32 / 48_000.0 * 440.0 * 2.0 * std::f32::consts::PI).sin()) * 12000.0)
                    as i16
            })
            .collect();
        let slice = ArchiveSlice {
            native_rate: 48_000,
            channels: 1,
            frames: 48_000,
            clipped: false,
            pcm_i16: samples,
        };
        let bytes = encode_flac(&slice).expect("encode");
        assert!(bytes.len() > 44);
        assert_eq!(&bytes[..4], b"fLaC");
        // StreamInfo: sample rate 48000 (20 bits) лежит в байтах 18..21 метаданных (после блок-заголовка)
        // Проверим, что частота закодирована в заголовке: биты 18..21 после "fLaC" + 4 байта block header.
        let si = &bytes[8..];
        let sr_bits =
            (u32::from(si[10]) << 12) | (u32::from(si[11]) << 4) | (u32::from(si[12]) >> 4);
        assert_eq!(sr_bits, 48_000);
    }

    #[test]
    fn empty_slice_fails() {
        let slice = ArchiveSlice {
            native_rate: 48_000,
            channels: 1,
            frames: 0,
            clipped: false,
            pcm_i16: Vec::new(),
        };
        assert!(encode_flac(&slice).is_err());
    }

    #[test]
    fn sha256_is_hex() {
        let h = sha256_hex(b"abc");
        assert_eq!(
            h,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn status_classification() {
        assert_eq!(classify_status(200), RetryOutcome::Success);
        assert_eq!(classify_status(413), RetryOutcome::GiveUp);
        assert!(matches!(
            classify_status(409),
            RetryOutcome::RetryConflictAfter(_)
        ));
        assert!(matches!(classify_status(503), RetryOutcome::RetryAfter(_)));
        assert_eq!(classify_status(404), RetryOutcome::GiveUp);
    }

    #[test]
    fn url_and_filename_sanitization() {
        assert_eq!(url_encode_segment("abc-123"), "abc-123");
        assert_eq!(sanitize_file_name("0195/../../x"), "0195_______x");
    }
}
