pub mod flac;
pub mod retention;
pub mod wav;

use crate::archive::flac::{FlacEncodeSpec, encode_pcm16_to_flac_file, parse_flac_file};
use crate::archive::wav::{parse_wav_file, write_wav_f32_file};
use crate::config::{Config, ResolvedPaths};
use crate::db::{ArchiveRecord, Db, DbError};
use crate::util::{atomic_write, now_ms, sha256_file};
use std::fs;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use thiserror::Error;
use voiceinput_protocol::msg::{ErrorCode, PromptStatus};

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("bad audio: {0}")]
    BadAudio(String),
    #[error("unsupported media type: {0}")]
    UnsupportedMediaType(String),
    #[error("payload too large")]
    PayloadTooLarge,
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("storage error: {0}")]
    Storage(String),
}

impl ArchiveError {
    pub fn error_code(&self) -> ErrorCode {
        match self {
            ArchiveError::BadAudio(_) => ErrorCode::BadAudio,
            ArchiveError::UnsupportedMediaType(_) => ErrorCode::UnsupportedMediaType,
            ArchiveError::PayloadTooLarge => ErrorCode::PayloadTooLarge,
            ArchiveError::NotFound(_) => ErrorCode::NotFound,
            ArchiveError::Conflict(_) => ErrorCode::Conflict,
            ArchiveError::Storage(_) => ErrorCode::StorageError,
        }
    }

    pub fn http_status(&self) -> u16 {
        match self {
            ArchiveError::BadAudio(_) => 400,
            ArchiveError::UnsupportedMediaType(_) => 415,
            ArchiveError::PayloadTooLarge => 413,
            ArchiveError::NotFound(_) => 404,
            ArchiveError::Conflict(_) => 409,
            ArchiveError::Storage(_) => 507,
        }
    }
}

impl From<DbError> for ArchiveError {
    fn from(e: DbError) -> Self {
        ArchiveError::Storage(e.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct AssetMeta {
    pub role: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub sha256: String,
    pub source: String,
    pub path_rel: String,
}

#[derive(Debug, Clone)]
pub struct ArchiveAssets {
    pub archive: AssetMeta,
    pub asr_mono: Option<AssetMeta>,
}

#[derive(Debug, Clone)]
pub struct UploadOutcome {
    pub info: ArchiveRecord,
    pub mismatch: bool,
    pub replaced: bool,
}

#[derive(Clone)]
pub struct ArchiveManager {
    pub cfg: Arc<Config>,
    pub paths: Arc<ResolvedPaths>,
    pub db: Arc<Db>,
}

impl ArchiveManager {
    pub fn new(cfg: Arc<Config>, paths: Arc<ResolvedPaths>, db: Arc<Db>) -> Self {
        Self { cfg, paths, db }
    }

    fn prompt_dir(&self, prompt_id: &str) -> PathBuf {
        self.paths.prompts_dir.join(prompt_id)
    }

    pub fn relative_path(&self, path: &Path) -> String {
        path.strip_prefix(&self.paths.data_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| path.to_string_lossy().to_string())
    }

    pub fn path_archive_for_codec(&self, prompt_id: &str, codec: &str) -> PathBuf {
        self.prompt_dir(prompt_id).join(if codec == "wav" {
            "archive.wav"
        } else {
            "archive.flac"
        })
    }

    pub fn path_archive(&self, prompt_id: &str) -> Option<PathBuf> {
        let flac = self.prompt_dir(prompt_id).join("archive.flac");
        if flac.exists() {
            return Some(flac);
        }
        let wav = self.prompt_dir(prompt_id).join("archive.wav");
        if wav.exists() {
            return Some(wav);
        }
        None
    }

    pub fn path_asr(&self, prompt_id: &str) -> PathBuf {
        self.prompt_dir(prompt_id).join("asr_mono.wav")
    }

    pub fn tmp_upload_path(&self, prompt_id: &str) -> PathBuf {
        self.paths.tmp_dir.join(format!("{prompt_id}.upload.tmp"))
    }

    /// Write server-side archive from recorded stream (FLAC lossless) and asr_mono.wav.
    pub fn write_stream_archive(
        &self,
        prompt_id: &str,
        mono: &[f32],
        raw_stereo: Option<&[i16]>,
        keep_asr_audio: bool,
    ) -> Result<ArchiveAssets, ArchiveError> {
        let dir = self.prompt_dir(prompt_id);
        fs::create_dir_all(&dir).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        let archive_path = dir.join("archive.flac");
        let (codec_spec, flac_info) = if let Some(stereo) = raw_stereo {
            let spec = FlacEncodeSpec {
                sample_rate: 16_000,
                channels: 2,
                bits_per_sample: 16,
            };
            let info = encode_pcm16_to_flac_file(
                &spec,
                stereo,
                &archive_path,
                self.cfg.storage.flac_compression_level,
            )
            .map_err(|e| ArchiveError::Storage(e.to_string()))?;
            (spec, info)
        } else {
            let pcm = voiceinput_protocol::audio::f32_to_s16le(mono);
            let spec = FlacEncodeSpec {
                sample_rate: 16_000,
                channels: 1,
                bits_per_sample: 16,
            };
            let info = encode_pcm16_to_flac_file(
                &spec,
                &pcm,
                &archive_path,
                self.cfg.storage.flac_compression_level,
            )
            .map_err(|e| ArchiveError::Storage(e.to_string()))?;
            (spec, info)
        };
        let archive = AssetMeta {
            role: "archive".into(),
            codec: "flac".into(),
            sample_rate: codec_spec.sample_rate,
            channels: codec_spec.channels,
            bits: codec_spec.bits_per_sample,
            duration_ms: flac_info.duration_ms,
            size_bytes: flac_info.size_bytes,
            sha256: flac_info.sha256,
            source: "server_stream".into(),
            path_rel: self.relative_path(&archive_path),
        };
        let asr_mono = if keep_asr_audio {
            let asr_path = self.path_asr(prompt_id);
            write_wav_f32_file(&asr_path, 16_000, mono)
                .map_err(|e| ArchiveError::Storage(e.to_string()))?;
            let (sha, size) =
                sha256_file(&asr_path).map_err(|e| ArchiveError::Storage(e.to_string()))?;
            let frames = mono.len() as u64;
            Some(AssetMeta {
                role: "asr_mono".into(),
                codec: "wav".into(),
                sample_rate: 16_000,
                channels: 1,
                bits: 16,
                duration_ms: frames * 1000 / 16_000,
                size_bytes: size,
                sha256: sha,
                source: "server_stream".into(),
                path_rel: self.relative_path(&asr_path),
            })
        } else {
            None
        };
        Ok(ArchiveAssets { archive, asr_mono })
    }

    /// Validate and accept uploaded archive file already streamed to `tmp_path`.
    pub fn accept_upload_file(
        &self,
        prompt_id: &str,
        tmp_path: &Path,
        expected_sha: Option<&str>,
    ) -> Result<UploadOutcome, ArchiveError> {
        let meta = fs::metadata(tmp_path).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        let size_bytes = meta.len();
        if size_bytes == 0 {
            return Err(ArchiveError::BadAudio("empty upload".into()));
        }
        if size_bytes > self.cfg.storage.max_archive_bytes {
            return Err(ArchiveError::PayloadTooLarge);
        }
        let mut head = [0u8; 12];
        {
            let mut f =
                fs::File::open(tmp_path).map_err(|e| ArchiveError::Storage(e.to_string()))?;
            let n = f
                .read(&mut head)
                .map_err(|e| ArchiveError::Storage(e.to_string()))?;
            if n < 12 {
                return Err(ArchiveError::BadAudio("file too short".into()));
            }
        }
        let is_flac = &head[0..4] == b"fLaC";
        let is_wav = &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE";
        if !is_flac && !is_wav {
            return Err(ArchiveError::BadAudio("not FLAC or WAV".into()));
        }
        let (sha256, computed_size) =
            sha256_file(tmp_path).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        if computed_size != size_bytes {
            return Err(ArchiveError::Storage(
                "upload size changed while reading".into(),
            ));
        }
        if let Some(exp) = expected_sha
            && !exp.eq_ignore_ascii_case(&sha256)
        {
            return Err(ArchiveError::BadAudio("sha256 mismatch".into()));
        }
        let prompt_row = self
            .db
            .get_prompt_row_only(prompt_id)
            .map_err(|e| ArchiveError::Storage(e.to_string()))?
            .ok_or_else(|| ArchiveError::NotFound(format!("prompt {prompt_id}")))?;
        if prompt_row.status != PromptStatus::Ready {
            return Err(ArchiveError::Conflict(format!(
                "prompt status is {:?}, upload allowed only in ready",
                prompt_row.status
            )));
        }
        // Idempotent re-upload with same sha256.
        if prompt_row.archive.sha256.as_deref() == Some(sha256.as_str())
            && prompt_row.archive.available
        {
            let info = ArchiveRecord {
                source: "client_upload".into(),
                path_rel: prompt_row
                    .archive
                    .codec
                    .as_deref()
                    .map(|c| {
                        format!(
                            "audio/prompts/{prompt_id}/archive.{}",
                            if c == "wav" { "wav" } else { "flac" }
                        )
                    })
                    .unwrap_or_else(|| format!("audio/prompts/{prompt_id}/archive.flac")),
                codec: prompt_row
                    .archive
                    .codec
                    .clone()
                    .unwrap_or_else(|| "flac".into()),
                sample_rate: prompt_row.archive.sample_rate.unwrap_or(16_000),
                channels: prompt_row.archive.channels.unwrap_or(1),
                bits: prompt_row.archive.bits.unwrap_or(16),
                duration_ms: prompt_row
                    .archive
                    .duration_ms
                    .unwrap_or(prompt_row.duration_ms.unwrap_or(0)),
                size_bytes: prompt_row.archive.size_bytes.unwrap_or(size_bytes),
                sha256,
            };
            let _ = fs::remove_file(tmp_path);
            return Ok(UploadOutcome {
                mismatch: prompt_row.archive.archive_mismatch.unwrap_or(false),
                info,
                replaced: false,
            });
        }
        let (codec, sample_rate, channels, bits, duration_ms) = if is_flac {
            let meta =
                parse_flac_file(tmp_path).map_err(|e| ArchiveError::BadAudio(e.to_string()))?;
            let samples = meta.total_samples.filter(|s| *s > 0).ok_or_else(|| {
                ArchiveError::BadAudio("FLAC total_samples is missing/zero".into())
            })?;
            let dur = samples * 1000 / meta.sample_rate as u64;
            ("flac", meta.sample_rate, meta.channels, meta.bits, dur)
        } else {
            let info =
                parse_wav_file(tmp_path).map_err(|e| ArchiveError::BadAudio(e.to_string()))?;
            if info.frames == 0 {
                return Err(ArchiveError::BadAudio("WAV has no audio frames".into()));
            }
            (
                "wav",
                info.sample_rate,
                info.channels,
                info.bits,
                info.duration_ms,
            )
        };
        if duration_ms > self.cfg.storage.max_archive_duration_ms {
            return Err(ArchiveError::BadAudio(format!(
                "duration {duration_ms} ms exceeds {} ms limit",
                self.cfg.storage.max_archive_duration_ms
            )));
        }
        let dir = self.prompt_dir(prompt_id);
        fs::create_dir_all(&dir).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        let target = self.path_archive_for_codec(prompt_id, codec);
        let other =
            self.path_archive_for_codec(prompt_id, if codec == "wav" { "flac" } else { "wav" });
        // fsync uploaded tmp, then atomic rename into prompt dir (same volume under audio_dir).
        if let Ok(f) = OpenOptions::new().write(true).open(tmp_path) {
            let _ = f.sync_all();
        }
        fs::rename(tmp_path, &target).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        if let Ok(dirf) = fs::File::open(&dir) {
            let _ = dirf.sync_all();
        }
        let _ = fs::remove_file(&other);
        let stream_ms = prompt_row.duration_ms.unwrap_or(0);
        let mismatch = if stream_ms > 0 {
            let delta = (duration_ms as f64 - stream_ms as f64).abs();
            delta / (stream_ms as f64) > self.cfg.storage.archive_mismatch_tolerance
        } else {
            false
        };
        let info = ArchiveRecord {
            source: "client_upload".into(),
            path_rel: self.relative_path(&target),
            codec: codec.into(),
            sample_rate,
            channels,
            bits,
            duration_ms,
            size_bytes,
            sha256,
        };
        self.db
            .replace_archive_meta(prompt_id, &info, mismatch, now_ms())
            .map_err(|e| ArchiveError::Storage(e.to_string()))?;
        Ok(UploadOutcome {
            info,
            mismatch,
            replaced: true,
        })
    }

    pub fn delete_audio(&self, prompt_id: &str) -> Result<(), ArchiveError> {
        let dir = self.prompt_dir(prompt_id);
        for name in ["archive.flac", "archive.wav", "asr_mono.wav"] {
            let p = dir.join(name);
            if p.exists() {
                fs::remove_file(&p).map_err(|e| ArchiveError::Storage(e.to_string()))?;
            }
        }
        let _ = fs::remove_dir(&dir);
        Ok(())
    }

    /// Remove stale tmp files (>24h) and stale tmp prompt dirs (>7d).
    pub fn cleanup_tmp(&self) -> usize {
        let mut removed = 0;
        let Ok(rd) = fs::read_dir(&self.paths.tmp_dir) else {
            return 0;
        };
        let now = SystemTime::now();
        for entry in rd.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            let age = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .unwrap_or(Duration::ZERO);
            let max_age = if meta.is_dir() {
                Duration::from_secs(7 * 24 * 3600)
            } else {
                Duration::from_secs(24 * 3600)
            };
            if age > max_age {
                if meta.is_dir() {
                    if fs::remove_dir_all(&path).is_ok() {
                        removed += 1;
                    }
                } else if fs::remove_file(&path).is_ok() {
                    removed += 1;
                }
            }
        }
        removed
    }
}

/// Write bytes atomically helper re-export for upload tests.
pub fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<(), ArchiveError> {
    atomic_write(path, bytes, 0o644).map_err(|e| ArchiveError::Storage(e.to_string()))
}
