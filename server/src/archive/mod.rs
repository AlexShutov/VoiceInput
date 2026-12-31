pub mod flac;
pub mod retention;
pub mod userdir;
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

    fn archive_path_for(&self, prompt_id: &str, started_at_ms: u64, codec: &str) -> PathBuf {
        userdir::archive_path(&self.paths, started_at_ms, prompt_id, codec)
    }

    fn asr_path_for(&self, prompt_id: &str, started_at_ms: u64) -> PathBuf {
        userdir::asr_path(&self.paths, started_at_ms, prompt_id)
    }

    pub fn relative_path(&self, path: &Path) -> String {
        userdir::db_path(&self.paths, path)
    }

    pub fn path_archive(&self, prompt_id: &str) -> Option<PathBuf> {
        let rows = self.db.asset_rows(prompt_id).ok().flatten();
        if let Some(rel) = rows.as_ref().and_then(|r| r.archive_path.as_deref()) {
            let p = userdir::resolve_rel(&self.paths, rel);
            if p.exists() {
                return Some(p);
            }
        }
        if let Ok(Some(prompt)) = self.db.get_prompt_row_only(prompt_id) {
            for codec in ["flac", "wav"] {
                let p = self.archive_path_for(prompt_id, prompt.started_at_ms, codec);
                if p.exists() {
                    return Some(p);
                }
            }
        }
        let legacy_dir = self.paths.audio_dir.join("prompts").join(prompt_id);
        for name in ["archive.flac", "archive.wav"] {
            let p = legacy_dir.join(name);
            if p.exists() {
                return Some(p);
            }
        }
        None
    }

    pub fn path_asr(&self, prompt_id: &str) -> PathBuf {
        let rows = self.db.asset_rows(prompt_id).ok().flatten();
        if let Some(rel) = rows.as_ref().and_then(|r| r.asr_audio_path.as_deref()) {
            let p = userdir::resolve_rel(&self.paths, rel);
            if p.exists() {
                return p;
            }
        }
        if let Ok(Some(prompt)) = self.db.get_prompt_row_only(prompt_id) {
            return self.asr_path_for(prompt_id, prompt.started_at_ms);
        }
        self.paths
            .audio_dir
            .join("prompts")
            .join(prompt_id)
            .join("asr_mono.wav")
    }

    /// Append a prompt transcript/error to the day's `transcriptions.txt`.
    pub fn append_daily_transcript(
        &self,
        started_at_ms: u64,
        text: Option<&str>,
        error_code: Option<&str>,
    ) -> Result<PathBuf, ArchiveError> {
        userdir::append_daily_entry(&self.paths, started_at_ms, text, error_code)
            .map_err(|e| ArchiveError::Storage(e.to_string()))
    }

    pub fn tmp_upload_path(&self, prompt_id: &str) -> PathBuf {
        self.paths.tmp_dir.join(format!("{prompt_id}.upload.tmp"))
    }

    /// Write server-side archive from recorded stream (FLAC lossless) and asr_mono.wav.
    pub fn write_stream_archive(
        &self,
        prompt_id: &str,
        started_at_ms: u64,
        mono: &[f32],
        raw_stereo: Option<&[i16]>,
        keep_asr_audio: bool,
    ) -> Result<ArchiveAssets, ArchiveError> {
        let dir = userdir::date_dir(&self.paths, started_at_ms);
        fs::create_dir_all(&dir).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        let archive_path = userdir::archive_path(&self.paths, started_at_ms, prompt_id, "flac");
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
            let asr_path = self.asr_path_for(prompt_id, started_at_ms);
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
            let existing_codec = prompt_row
                .archive
                .codec
                .clone()
                .unwrap_or_else(|| "flac".into());
            let existing_path = self
                .db
                .asset_rows(prompt_id)
                .ok()
                .flatten()
                .and_then(|r| r.archive_path)
                .unwrap_or_else(|| {
                    let p =
                        self.archive_path_for(prompt_id, prompt_row.started_at_ms, &existing_codec);
                    self.relative_path(&p)
                });
            let info = ArchiveRecord {
                source: "client_upload".into(),
                path_rel: existing_path,
                codec: existing_codec,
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
        let target = self.archive_path_for(prompt_id, prompt_row.started_at_ms, codec);
        let other = self.archive_path_for(
            prompt_id,
            prompt_row.started_at_ms,
            if codec == "wav" { "flac" } else { "wav" },
        );
        let dir = target
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| userdir::date_dir(&self.paths, prompt_row.started_at_ms));
        fs::create_dir_all(&dir).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        // fsync uploaded tmp, then atomic move into the user Documents day folder.
        if let Ok(f) = OpenOptions::new().write(true).open(tmp_path) {
            let _ = f.sync_all();
        }
        userdir::relocate_file(tmp_path, &target)
            .map_err(|e| ArchiveError::Storage(e.to_string()))?;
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
        if let Some(p) = self.path_archive(prompt_id)
            && p.exists()
        {
            fs::remove_file(&p).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        }
        let asr = self.path_asr(prompt_id);
        if asr.exists() {
            fs::remove_file(&asr).map_err(|e| ArchiveError::Storage(e.to_string()))?;
        }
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
