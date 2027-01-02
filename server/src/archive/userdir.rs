use crate::config::ResolvedPaths;
use crate::db::Db;
use crate::util::local_date_time_parts;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const DAILY_TEXT_FILE: &str = "transcriptions.txt";
static DAILY_LOG_LOCK: Mutex<()> = Mutex::new(());

/// User-facing folder for one local day: `~/Documents/voice/input/YYYY-MM-DD`.
pub fn date_dir(paths: &ResolvedPaths, started_at_ms: u64) -> PathBuf {
    let (date, _, _) = local_date_time_parts(started_at_ms);
    paths.prompts_dir.join(date)
}

pub fn prompt_stem(started_at_ms: u64, prompt_id: &str) -> String {
    let (_, hms, _) = local_date_time_parts(started_at_ms);
    format!("{hms}_{prompt_id}")
}

pub fn archive_path(
    paths: &ResolvedPaths,
    started_at_ms: u64,
    prompt_id: &str,
    codec: &str,
) -> PathBuf {
    let ext = if codec.eq_ignore_ascii_case("wav") {
        "wav"
    } else {
        "flac"
    };
    date_dir(paths, started_at_ms).join(format!("{}.{ext}", prompt_stem(started_at_ms, prompt_id)))
}

pub fn asr_path(paths: &ResolvedPaths, started_at_ms: u64, prompt_id: &str) -> PathBuf {
    date_dir(paths, started_at_ms)
        .join(format!("{}_asr.wav", prompt_stem(started_at_ms, prompt_id)))
}

pub fn daily_text_path(paths: &ResolvedPaths, started_at_ms: u64) -> PathBuf {
    date_dir(paths, started_at_ms).join(DAILY_TEXT_FILE)
}

pub fn resolve_rel(paths: &ResolvedPaths, rel: &str) -> PathBuf {
    let p = PathBuf::from(rel);
    if p.is_absolute() {
        p
    } else {
        paths.data_dir.join(rel)
    }
}

/// Path stored in SQLite/API: relative to DATA when possible, otherwise absolute.
pub fn db_path(paths: &ResolvedPaths, path: &Path) -> String {
    path.strip_prefix(&paths.data_dir)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| path.to_string_lossy().to_string())
}

/// Append one prompt to the day's `transcriptions.txt` as a new paragraph.
/// Ready prompts store the transcript text; failed prompts store an error marker.
pub fn append_daily_entry(
    paths: &ResolvedPaths,
    started_at_ms: u64,
    text: Option<&str>,
    error_code: Option<&str>,
) -> io::Result<PathBuf> {
    let dir = date_dir(paths, started_at_ms);
    fs::create_dir_all(&dir)?;
    let path = dir.join(DAILY_TEXT_FILE);
    let (_, _, stamp) = local_date_time_parts(started_at_ms);
    let entry = match text.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => format!("[{stamp}] {t}\n\n"),
        None => {
            let suffix = error_code
                .filter(|c| !c.is_empty())
                .map(|c| format!(": {c}"))
                .unwrap_or_default();
            format!("[{stamp}] [not recognized{suffix}]\n\n")
        }
    };
    let _guard = DAILY_LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(entry.as_bytes())?;
    file.sync_all()?;
    if let Ok(dirf) = File::open(&dir) {
        let _ = dirf.sync_all();
    }
    Ok(path)
}

/// Replace destination with `src` atomically: rename over target (same fs),
/// fallback copy + fsync + rename for cross-filesystem moves. Unlike
/// `relocate_file` an existing destination is overwritten (HUB-1).
pub fn replace_file(src: &Path, dst: &Path) -> io::Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dst).is_ok() {
        if let Some(parent) = dst.parent()
            && let Ok(dirf) = File::open(parent)
        {
            let _ = dirf.sync_all();
        }
        return Ok(());
    }
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let name = dst
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    let tmp = parent.join(format!(".{name}.replace.{}.tmp", std::process::id()));
    fs::copy(src, &tmp)?;
    if let Ok(f) = OpenOptions::new().write(true).open(&tmp) {
        let _ = f.sync_all();
    }
    fs::rename(&tmp, dst)?;
    if let Ok(dirf) = File::open(parent) {
        let _ = dirf.sync_all();
    }
    let _ = fs::remove_file(src);
    Ok(())
}

/// Atomic move across the same or different filesystems; creates destination directories.
/// Keeps an existing destination (used for legacy migration).
pub fn relocate_file(src: &Path, dst: &Path) -> io::Result<()> {
    if src == dst {
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        fs::remove_file(src)?;
        return Ok(());
    }
    if fs::rename(src, dst).is_ok() {
        if let Some(parent) = dst.parent()
            && let Ok(dirf) = File::open(parent)
        {
            let _ = dirf.sync_all();
        }
        return Ok(());
    }
    fs::copy(src, dst)?;
    if let Ok(f) = OpenOptions::new().write(true).open(dst) {
        let _ = f.sync_all();
    }
    fs::remove_file(src)?;
    if let Some(parent) = dst.parent()
        && let Ok(dirf) = File::open(parent)
    {
        let _ = dirf.sync_all();
    }
    Ok(())
}

/// One-time migration of legacy `$DATA/audio/prompts/<id>/...` files into
/// `~/Documents/voice/input/YYYY-MM-DD/<HHMMSS>_<id>{,_asr}.{flac,wav}` and
/// population of daily transcript files for already transcribed prompts.
pub fn migrate_legacy_layout(paths: &ResolvedPaths, db: &Db) -> usize {
    // One-shot migration guarded by settings.layout_migrated (HUB-2): never
    // recompute paths for already migrated rows, even after TZ/prompts_dir change.
    if db
        .get_setting("layout_migrated")
        .ok()
        .flatten()
        .and_then(|v| v.as_bool())
        == Some(true)
    {
        return 0;
    }
    let Ok(rows) = db.prompts_for_asset_migration() else {
        return 0;
    };
    let legacy_root = paths.audio_dir.join("prompts");
    let is_legacy = |rel: &str| -> bool {
        let cur = resolve_rel(paths, rel);
        cur.starts_with(&legacy_root) || rel.replace('\\', "/").contains("audio/prompts/")
    };
    let mut migrated = 0usize;
    for row in rows {
        let mut new_archive = row.archive_path.clone();
        let mut new_asr = row.asr_audio_path.clone();
        let mut changed = false;
        let mut old_dirs: Vec<PathBuf> = Vec::new();

        if let Some(rel) = row.archive_path.as_deref()
            && is_legacy(rel)
        {
            let cur = resolve_rel(paths, rel);
            let ext = cur
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .filter(|e| e == "wav")
                .unwrap_or_else(|| "flac".into());
            let target = archive_path(paths, row.started_at_ms, &row.id, &ext);
            if cur != target && (cur.exists() || target.exists()) {
                if cur.exists() {
                    if relocate_file(&cur, &target).is_ok() {
                        changed = true;
                        if let Some(parent) = cur.parent() {
                            old_dirs.push(parent.to_path_buf());
                        }
                    } else {
                        tracing::warn!(prompt_id = %row.id, src = %cur.display(), dst = %target.display(), "legacy archive move failed");
                    }
                } else {
                    changed = true;
                }
                if target.exists() {
                    new_archive = Some(db_path(paths, &target));
                }
            }
        }
        if let Some(rel) = row.asr_audio_path.as_deref()
            && is_legacy(rel)
        {
            let cur = resolve_rel(paths, rel);
            let target = asr_path(paths, row.started_at_ms, &row.id);
            if cur != target && (cur.exists() || target.exists()) {
                if cur.exists() {
                    if relocate_file(&cur, &target).is_ok() {
                        changed = true;
                        if let Some(parent) = cur.parent() {
                            old_dirs.push(parent.to_path_buf());
                        }
                    } else {
                        tracing::warn!(prompt_id = %row.id, src = %cur.display(), dst = %target.display(), "legacy asr audio move failed");
                    }
                } else {
                    changed = true;
                }
                if target.exists() {
                    new_asr = Some(db_path(paths, &target));
                }
            }
        }
        for dir in old_dirs {
            let _ = fs::remove_dir(&dir);
        }
        if !changed {
            continue;
        }
        if let Err(e) = db.relocate_asset_paths(&row.id, new_archive.as_deref(), new_asr.as_deref())
        {
            tracing::warn!(prompt_id = %row.id, error = %e, "relocate asset paths failed");
            continue;
        }
        migrated += 1;
        if let Some(text) = row.transcript_text.as_deref()
            && !text.trim().is_empty()
            && let Err(e) = append_daily_entry(paths, row.started_at_ms, Some(text), None)
        {
            tracing::warn!(prompt_id = %row.id, error = %e, "daily transcript write failed");
        }
    }
    let _ = db.put_setting("layout_migrated", &serde_json::json!(true), crate::util::now_ms());
    if migrated > 0 {
        tracing::info!(
            migrated,
            dir = %paths.prompts_dir.display(),
            "migrated prompt audio into user Documents layout"
        );
    }
    migrated
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db::{ArchiveRecord, FinalizeWrite, NewPrompt, TranscriptWrite};
    use std::time::{SystemTime, UNIX_EPOCH};
    use voiceinput_protocol::msg::{DeliveryStatus, PromptStatus};

    fn temp_paths(root: &Path) -> ResolvedPaths {
        let mut paths = Config::default().resolve_paths(&root.join("config.toml"));
        paths.data_dir = root.to_path_buf();
        paths.audio_dir = root.join("audio");
        paths.tmp_dir = root.join("audio/tmp");
        paths.prompts_dir = root.join("Documents/voice/input");
        paths
    }

    fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    #[test]
    fn layout_uses_date_folder_and_time_prefix() {
        let root = tempfile::TempDir::new().unwrap();
        let paths = temp_paths(root.path());
        let ms = 1_767_225_600_000u64;
        let (date, hms, _) = local_date_time_parts(ms);
        let dir = date_dir(&paths, ms);
        assert_eq!(dir, paths.prompts_dir.join(&date));
        let flac = archive_path(&paths, ms, "prompt-1", "flac");
        assert_eq!(flac, dir.join(format!("{hms}_prompt-1.flac")));
        assert_eq!(
            asr_path(&paths, ms, "prompt-1"),
            dir.join(format!("{hms}_prompt-1_asr.wav"))
        );
        assert_eq!(daily_text_path(&paths, ms), dir.join("transcriptions.txt"));
    }

    #[test]
    fn append_daily_entries_creates_readable_paragraphs() {
        let root = tempfile::TempDir::new().unwrap();
        let paths = temp_paths(root.path());
        let ms = 1_767_225_600_000u64;
        let p1 = append_daily_entry(&paths, ms, Some("Первый тест"), None).unwrap();
        let p2 = append_daily_entry(&paths, ms, Some("Второй тест"), None).unwrap();
        assert_eq!(p1, p2);
        let content = fs::read_to_string(&p1).unwrap();
        let (_, _, stamp) = local_date_time_parts(ms);
        assert!(content.starts_with(&format!("[{stamp}] Первый тест\n\n")));
        assert!(content.contains(&format!("[{stamp}] Второй тест\n\n")));
        assert_eq!(content.matches("\n\n").count(), 2);
        let failed = append_daily_entry(&paths, ms, None, Some("asr_error")).unwrap();
        let content = fs::read_to_string(&failed).unwrap();
        assert!(content.contains(&format!("[{stamp}] [not recognized: asr_error]\n\n")));
    }

    #[test]
    fn migration_moves_legacy_files_and_builds_daily_text() {
        let root = tempfile::TempDir::new().unwrap();
        let paths = temp_paths(root.path());
        fs::create_dir_all(&paths.audio_dir).unwrap();
        let db = Db::open(&root.path().join("db.sqlite3")).unwrap();
        let ms = 1_767_225_600_000u64;
        let id = "01a2cc62-93bc-7097-9f99-ca3f1615427b";
        db.insert_prompt_recording(&NewPrompt {
            id: id.into(),
            kind: "dictation".into(),
            created_at_ms: ms,
            started_at_ms: ms,
            language: "ru".into(),
            source_kind: "puck".into(),
            source_id: "p1".into(),
            target_client_id: None,
            target_zone: Some("mac".into()),
            activation: "commands".into(),
        })
        .unwrap();
        let legacy_dir = paths.audio_dir.join("prompts").join(id);
        fs::create_dir_all(&legacy_dir).unwrap();
        let legacy_flac = legacy_dir.join("archive.flac");
        let legacy_asr = legacy_dir.join("asr_mono.wav");
        fs::write(&legacy_flac, b"flac-data").unwrap();
        fs::write(&legacy_asr, b"wav-data").unwrap();
        let legacy_flac_rel = format!("audio/prompts/{id}/archive.flac");
        let legacy_asr_rel = format!("audio/prompts/{id}/asr_mono.wav");
        db.finalize_prompt(&FinalizeWrite {
            id: id.into(),
            status: PromptStatus::Ready,
            truncated: false,
            ended_at_ms: ms + 1000,
            duration_ms: 1000,
            delivery_status: DeliveryStatus::NotRequired,
            delivery_error: None,
            archive: Some(ArchiveRecord {
                source: "server_stream".into(),
                path_rel: legacy_flac_rel.clone(),
                codec: "flac".into(),
                sample_rate: 16_000,
                channels: 1,
                bits: 16,
                duration_ms: 1000,
                size_bytes: 9,
                sha256: "abc".into(),
            }),
            archive_mismatch: false,
            asr_audio_path: Some(legacy_asr_rel),
            asr_model: Some("mock".into()),
            asr_transcript_source: Some("final_pass".into()),
            error_code: None,
            warnings_json: None,
            metadata_json: None,
            transcript: Some(TranscriptWrite {
                id: "tr-1".into(),
                prompt_id: id.into(),
                model: "mock".into(),
                language: "ru".into(),
                text: "Тест миграции".into(),
                words: vec![],
                source: "final_pass".into(),
                created_at_ms: ms + 1000,
                updated_at_ms: ms + 1000,
            }),
            updated_at_ms: ms + 1000,
        })
        .unwrap();
        let moved = migrate_legacy_layout(&paths, &db);
        assert_eq!(moved, 1);
        let new_flac = archive_path(&paths, ms, id, "flac");
        let new_asr = asr_path(&paths, ms, id);
        assert!(new_flac.exists() && new_asr.exists());
        assert!(!legacy_flac.exists() && !legacy_asr.exists());
        let rows = db.asset_rows(id).unwrap().unwrap();
        assert_eq!(
            rows.archive_path.as_deref(),
            Some(db_path(&paths, &new_flac).as_str())
        );
        assert_eq!(
            rows.asr_audio_path.as_deref(),
            Some(db_path(&paths, &new_asr).as_str())
        );
        let text = fs::read_to_string(daily_text_path(&paths, ms)).unwrap();
        assert!(text.contains("Тест миграции"));
        // repeated migration is a no-op
        assert_eq!(migrate_legacy_layout(&paths, &db), 0);
        let _ = now_ms();
        let _ = root;
    }
}
