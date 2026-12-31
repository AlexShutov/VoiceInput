use crate::archive::ArchiveManager;
use crate::config::Config;
use crate::db::Db;
use crate::util::{free_disk_bytes, now_ms};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct RetentionReport {
    pub audio_prompts_cleared: usize,
    pub files_removed: usize,
    pub texts_removed: usize,
    pub tmp_removed: usize,
}

/// Run retention pass: audio files older than configured days, text rows older than configured days,
/// stale tmp cleanup. Returns what was removed. 0 days means forever.
pub fn run_retention(
    cfg: &Arc<Config>,
    paths: &Arc<crate::config::ResolvedPaths>,
    db: &Arc<Db>,
) -> RetentionReport {
    let mut report = RetentionReport::default();
    let now = now_ms();
    let day_ms = 24 * 3600 * 1000u64;
    if cfg.storage.archive_audio_retention_days > 0 {
        let cutoff = now.saturating_sub(cfg.storage.archive_audio_retention_days as u64 * day_ms);
        if let Ok(cands) = db.audio_retention_candidates(cutoff) {
            for c in cands {
                let mut removed = 0;
                let mut parents: Vec<PathBuf> = Vec::new();
                for rel in [&c.archive_path, &c.asr_audio_path].into_iter().flatten() {
                    let path = resolve_rel(paths, rel);
                    if path.exists() && std::fs::remove_file(&path).is_ok() {
                        removed += 1;
                        if let Some(parent) = path.parent() {
                            parents.push(parent.to_path_buf());
                        }
                    }
                }
                for parent in parents {
                    let _ = std::fs::remove_dir(&parent);
                }
                if db.clear_audio_fields(&c.id, now).is_ok() {
                    report.audio_prompts_cleared += 1;
                    report.files_removed += removed;
                }
            }
        }
    }
    if cfg.storage.text_retention_days > 0 {
        let cutoff = now.saturating_sub(cfg.storage.text_retention_days as u64 * day_ms);
        if let Ok(n) = db.text_retention_cleanup(cutoff, now) {
            report.texts_removed = n;
        }
    }
    let archive = ArchiveManager {
        cfg: cfg.clone(),
        paths: paths.clone(),
        db: db.clone(),
    };
    report.tmp_removed = archive.cleanup_tmp();
    report
}

fn resolve_rel(paths: &crate::config::ResolvedPaths, rel: &str) -> PathBuf {
    let p = PathBuf::from(rel);
    if p.is_absolute() {
        p
    } else {
        paths.data_dir.join(rel)
    }
}

pub fn disk_warning(
    cfg: &Arc<Config>,
    paths: &Arc<crate::config::ResolvedPaths>,
) -> Option<String> {
    let free = free_disk_bytes(&paths.audio_dir)?;
    let min = cfg.storage.min_free_disk_mb * 1024 * 1024;
    if free < min {
        Some(format!(
            "low disk space: {} MiB free < {} MiB",
            free / (1024 * 1024),
            cfg.storage.min_free_disk_mb
        ))
    } else {
        None
    }
}
