pub mod migrations {
    pub const INIT_001: &str = include_str!("migrations/001_init.sql");
    pub const V002: &str = include_str!("migrations/002_voice_lock_and_selection.sql");
    pub const MIGRATIONS: &[(u32, &str)] = &[(1, INIT_001), (2, V002)];
    pub const LATEST_VERSION: u32 = 2;
}

use crate::util::{html_escape, now_ms};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use voiceinput_protocol::http::{
    ArchiveInfo, ErrorDetail, PageInfo, PromptDto, PromptPage, SearchItem, SearchResponse,
    TranscriptDto, WordDto,
};
use voiceinput_protocol::msg::{DeliveryStatus, ErrorCode, PromptStatus};

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("invalid data: {0}")]
    Data(String),
}

pub type DbResult<T> = Result<T, DbError>;

#[derive(Clone)]
pub struct Db {
    inner: Arc<DbInner>,
}

struct DbInner {
    path: PathBuf,
    conn: Mutex<Connection>,
}

#[derive(Debug, Clone)]
pub struct NewPrompt {
    pub id: String,
    pub kind: String,
    pub created_at_ms: u64,
    pub started_at_ms: u64,
    pub language: String,
    pub source_kind: String,
    pub source_id: String,
    pub target_client_id: Option<String>,
    pub target_zone: Option<String>,
    pub activation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordRecord {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

#[derive(Debug, Clone)]
pub struct TranscriptWrite {
    pub id: String,
    pub prompt_id: String,
    pub model: String,
    pub language: String,
    pub text: String,
    pub words: Vec<WordRecord>,
    pub source: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ArchiveRecord {
    pub source: String,
    pub path_rel: String,
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub bits: u8,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct FinalizeWrite {
    pub id: String,
    pub status: PromptStatus,
    pub truncated: bool,
    pub ended_at_ms: u64,
    pub duration_ms: u64,
    pub delivery_status: DeliveryStatus,
    pub delivery_error: Option<String>,
    pub archive: Option<ArchiveRecord>,
    pub archive_mismatch: bool,
    pub asr_audio_path: Option<String>,
    pub asr_model: Option<String>,
    pub asr_transcript_source: Option<String>,
    pub error_code: Option<String>,
    pub warnings_json: Option<String>,
    pub metadata_json: Option<String>,
    pub transcript: Option<TranscriptWrite>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct PromptListFilter {
    pub since_seq: Option<u64>,
    pub until_seq: Option<u64>,
    pub updated_mode: bool,
    pub since_updated_seq: Option<u64>,
    pub limit: usize,
    pub status: String, // ready|failed|cancelled|recording|processing|all
    pub kind: String,   // dictation|ambient|all
    pub source_kind: Option<String>,
    pub zone: Option<String>,
    pub language: Option<String>,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    pub include_transcript: bool,
    pub include_words: bool,
}

#[derive(Debug, Clone)]
pub struct SearchFilter {
    pub query: String,
    pub limit: usize,
    pub offset: usize,
    pub language: Option<String>,
    pub zone: Option<String>,
    pub source_kind: Option<String>,
    pub from_ms: Option<u64>,
    pub to_ms: Option<u64>,
    pub order: String, // relevance|time_desc
    pub fts_prefix: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbStats {
    pub prompts_total: u64,
    pub prompts_ready: u64,
    pub archive_bytes: u64,
    pub max_seq: u64,
    pub schema_version: u32,
}

#[derive(Debug, Clone)]
pub struct ClientRow {
    pub client_id: String,
    pub name: String,
    pub os: String,
    pub zone: String,
    pub app_version: Option<String>,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub last_ip: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PuckRow {
    pub device_id: String,
    pub name: String,
    pub hardware: Option<String>,
    pub fw_version: Option<String>,
    pub zone: String,
    pub muted: bool,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub last_battery_percent: Option<u8>,
    pub last_battery_charging: Option<bool>,
    pub last_ip: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AssetRows {
    pub archive_path: Option<String>,
    pub archive_codec: Option<String>,
    pub archive_sample_rate: Option<u32>,
    pub archive_channels: Option<u8>,
    pub archive_bits: Option<u8>,
    pub archive_size_bytes: Option<u64>,
    pub archive_sha256: Option<String>,
    pub archive_source: Option<String>,
    pub asr_audio_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AudioCandidate {
    pub id: String,
    pub archive_path: Option<String>,
    pub asr_audio_path: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PromptAssetMigration {
    pub id: String,
    pub started_at_ms: u64,
    pub archive_path: Option<String>,
    pub asr_audio_path: Option<String>,
    pub transcript_text: Option<String>,
}

impl Db {
    pub fn open(path: &Path) -> DbResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| DbError::Data(e.to_string()))?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000; PRAGMA temp_store = MEMORY;",
        )?;
        let db = Self {
            inner: Arc::new(DbInner {
                path: path.to_path_buf(),
                conn: Mutex::new(conn),
            }),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> DbResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let db = Self {
            inner: Arc::new(DbInner {
                path: PathBuf::from(":memory:"),
                conn: Mutex::new(conn),
            }),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.inner.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn migrate(&self) -> DbResult<()> {
        // Refuse databases created by a newer binary before touching anything.
        let current: u32 = {
            let conn = self.lock();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, applied_at_ms INTEGER NOT NULL);",
            )?;
            let version: i64 = conn.query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )?;
            version.max(0) as u32
        };
        if current > migrations::LATEST_VERSION {
            return Err(DbError::Data(format!(
                "database schema version {current} is newer than supported {}",
                migrations::LATEST_VERSION
            )));
        }
        let is_file_db = self.inner.path.to_string_lossy() != ":memory:";
        if current > 0 && current < migrations::LATEST_VERSION && is_file_db && self.inner.path.exists() {
            let backup = self
                .inner
                .path
                .with_extension(format!("bak.v{current}"));
            if !backup.exists() {
                let _ = std::fs::copy(&self.inner.path, &backup);
            }
        }
        let mut conn = self.lock();
        for &(version, sql) in migrations::MIGRATIONS {
            if version <= current {
                continue;
            }
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT OR REPLACE INTO schema_migrations(version, applied_at_ms) VALUES(?1, ?2)",
                params![version as i64, now_ms() as i64],
            )?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn schema_version(&self) -> DbResult<u32> {
        let conn = self.lock();
        let v: i64 = conn.query_row(
            "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
            [],
            |r| r.get(0),
        )?;
        Ok(v.max(0) as u32)
    }

    fn bump_updated_seq(conn: &Connection, now: u64) -> DbResult<u64> {
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key='updated_seq_counter'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        let current = raw
            .as_deref()
            .and_then(|s| {
                serde_json::from_str::<u64>(s)
                    .ok()
                    .or_else(|| s.parse::<u64>().ok())
            })
            .unwrap_or(0);
        let next = current + 1;
        conn.execute(
            "INSERT INTO settings(key, value_json, updated_at_ms) VALUES('updated_seq_counter', ?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at_ms=excluded.updated_at_ms",
            params![next.to_string(), now as i64],
        )?;
        Ok(next)
    }

    fn bump_prompt_updated(conn: &Connection, id: &str, now: u64) -> DbResult<u64> {
        let seq = Self::bump_updated_seq(conn, now)?;
        conn.execute(
            "UPDATE prompts SET updated_seq = ?1, updated_at_ms = ?2 WHERE id = ?3",
            params![seq as i64, now as i64, id],
        )?;
        Ok(seq)
    }

    pub fn insert_prompt_recording(&self, p: &NewPrompt) -> DbResult<u64> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO prompts(id, kind, status, created_at_ms, started_at_ms, language, source_kind, source_id,
                target_client_id, target_zone, activation, delivery_status, updated_seq, updated_at_ms)
             VALUES(?1, ?2, 'recording', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'pending', 0, ?11)",
            params![
                p.id,
                p.kind,
                p.created_at_ms as i64,
                p.started_at_ms as i64,
                p.language,
                p.source_kind,
                p.source_id,
                p.target_client_id,
                p.target_zone,
                p.activation,
                p.created_at_ms as i64,
            ],
        )?;
        let seq: i64 = conn.query_row(
            "SELECT seq FROM prompts WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )?;
        Ok(seq as u64)
    }

    pub fn finalize_prompt(&self, f: &FinalizeWrite) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let archive = f.archive.as_ref();
        tx.execute(
            "UPDATE prompts SET status=?2, truncated=?3, ended_at_ms=?4, duration_ms=?5,
                delivery_status=?6, delivery_error=?7,
                archive_source=?8, archive_path=?9, archive_codec=?10, archive_sample_rate=?11,
                archive_channels=?12, archive_bits=?13, archive_duration_ms=?14, archive_size_bytes=?15,
                archive_sha256=?16, archive_mismatch=?17,
                asr_audio_path=?18, asr_model=?19, asr_transcript_source=?20,
                error_code=?21, warnings_json=?22, metadata_json=?23, updated_at_ms=?24
             WHERE id=?1",
            params![
                f.id,
                prompt_status_str(f.status),
                f.truncated as i64,
                f.ended_at_ms as i64,
                f.duration_ms as i64,
                delivery_status_str(f.delivery_status),
                f.delivery_error,
                archive.map(|a| a.source.as_str()),
                archive.map(|a| a.path_rel.as_str()),
                archive.map(|a| a.codec.as_str()),
                archive.map(|a| a.sample_rate as i64),
                archive.map(|a| a.channels as i64),
                archive.map(|a| a.bits as i64),
                archive.map(|a| a.duration_ms as i64),
                archive.map(|a| a.size_bytes as i64),
                archive.map(|a| a.sha256.as_str()),
                f.archive_mismatch as i64,
                f.asr_audio_path,
                f.asr_model,
                f.asr_transcript_source,
                f.error_code,
                f.warnings_json,
                f.metadata_json,
                f.updated_at_ms as i64,
            ],
        )?;
        if let Some(t) = &f.transcript {
            let words_json = serde_json::to_string(&t.words).ok();
            tx.execute(
                "INSERT INTO transcripts(id, prompt_id, model, language, text, words_json, source, created_at_ms, updated_at_ms)
                 VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(prompt_id) DO UPDATE SET id=excluded.id, model=excluded.model, language=excluded.language,
                   text=excluded.text, words_json=excluded.words_json, source=excluded.source, updated_at_ms=excluded.updated_at_ms",
                params![
                    t.id,
                    t.prompt_id,
                    t.model,
                    t.language,
                    t.text,
                    words_json,
                    t.source,
                    t.created_at_ms as i64,
                    t.updated_at_ms as i64,
                ],
            )?;
            tx.execute(
                "DELETE FROM prompts_fts WHERE prompt_id = ?1",
                params![t.prompt_id],
            )?;
            tx.execute(
                "INSERT INTO prompts_fts(prompt_id, text) VALUES(?1, ?2)",
                params![t.prompt_id, t.text],
            )?;
        }
        Self::bump_prompt_updated(&tx, &f.id, f.updated_at_ms)?;
        tx.commit()?;
        Ok(())
    }

    pub fn mark_prompt_cancelled(
        &self,
        id: &str,
        error_code: &str,
        ended_at_ms: u64,
    ) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET status='cancelled', delivery_status='not_required', error_code=?2,
                ended_at_ms=?3, updated_at_ms=?4 WHERE id=?1",
            params![id, error_code, ended_at_ms as i64, ended_at_ms as i64],
        )?;
        Self::bump_prompt_updated(&tx, id, ended_at_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Persist processing status and asset paths right after archive write (HUB-4/6).
    pub fn mark_prompt_processing(
        &self,
        id: &str,
        archive: Option<&ArchiveRecord>,
        asr_audio_path: Option<&str>,
        now: u64,
    ) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        if let Some(a) = archive {
            tx.execute(
                "UPDATE prompts SET status='processing', processing_started_at_ms=?2,
                    archive_source=?3, archive_path=?4, archive_codec=?5, archive_sample_rate=?6,
                    archive_channels=?7, archive_bits=?8, archive_duration_ms=?9,
                    archive_size_bytes=?10, archive_sha256=?11, asr_audio_path=COALESCE(?12, asr_audio_path),
                    updated_at_ms=?13 WHERE id=?1",
                params![
                    id,
                    now as i64,
                    a.source,
                    a.path_rel,
                    a.codec,
                    a.sample_rate as i64,
                    a.channels as i64,
                    a.bits as i64,
                    a.duration_ms as i64,
                    a.size_bytes as i64,
                    a.sha256,
                    asr_audio_path,
                    now as i64,
                ],
            )?;
        } else {
            tx.execute(
                "UPDATE prompts SET status='processing', processing_started_at_ms=?2,
                    asr_audio_path=COALESCE(?3, asr_audio_path), updated_at_ms=?4 WHERE id=?1",
                params![id, now as i64, asr_audio_path, now as i64],
            )?;
        }
        Self::bump_prompt_updated(&tx, id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn mark_prompt_failed(&self, id: &str, error_code: &str, ended_at_ms: u64) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET status='failed', delivery_status='not_required', error_code=?2,
                ended_at_ms=?3, updated_at_ms=?4 WHERE id=?1",
            params![id, error_code, ended_at_ms as i64, ended_at_ms as i64],
        )?;
        Self::bump_prompt_updated(&tx, id, ended_at_ms)?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_delivery(
        &self,
        id: &str,
        status: DeliveryStatus,
        error: Option<&str>,
        method: Option<&str>,
        delivered_at_ms: Option<u64>,
        now: u64,
    ) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET delivery_status=?2, delivery_error=?3, delivery_method=?4,
                delivered_at_ms=?5, updated_at_ms=?6 WHERE id=?1",
            params![
                id,
                delivery_status_str(status),
                error,
                method,
                delivered_at_ms.map(|v| v as i64),
                now as i64,
            ],
        )?;
        Self::bump_prompt_updated(&tx, id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn replace_archive_meta(
        &self,
        id: &str,
        archive: &ArchiveRecord,
        mismatch: bool,
        now: u64,
    ) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET archive_source=?2, archive_path=?3, archive_codec=?4,
                archive_sample_rate=?5, archive_channels=?6, archive_bits=?7, archive_duration_ms=?8,
                archive_size_bytes=?9, archive_sha256=?10, archive_mismatch=?11, updated_at_ms=?12
             WHERE id=?1",
            params![
                id,
                archive.source,
                archive.path_rel,
                archive.codec,
                archive.sample_rate as i64,
                archive.channels as i64,
                archive.bits as i64,
                archive.duration_ms as i64,
                archive.size_bytes as i64,
                archive.sha256,
                mismatch as i64,
                now as i64,
            ],
        )?;
        Self::bump_prompt_updated(&tx, id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn prompt_exists_and_status(&self, id: &str) -> DbResult<Option<(PromptStatus, u64)>> {
        let conn = self.lock();
        let row: Option<(String, Option<i64>)> = conn
            .query_row(
                "SELECT status, duration_ms FROM prompts WHERE id=?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(s, d)| (parse_prompt_status(&s), d.unwrap_or(0) as u64)))
    }

    pub fn get_prompt(
        &self,
        id: &str,
        hermes_only_ready: bool,
        include_transcript: bool,
        include_words: bool,
    ) -> DbResult<Option<PromptDto>> {
        let conn = self.lock();
        let sql = format!("{PROMPT_SELECT_SQL} WHERE id = ?1");
        let mut stmt = conn.prepare(&sql)?;
        let dto = stmt.query_row(params![id], row_to_prompt).optional()?;
        let Some(mut dto) = dto else { return Ok(None) };
        if hermes_only_ready && dto.status != PromptStatus::Ready {
            return Ok(None);
        }
        if include_transcript {
            dto.transcript = self.load_transcript(&conn, id, include_words)?;
        }
        Ok(Some(dto))
    }

    pub fn get_prompt_row_only(&self, id: &str) -> DbResult<Option<PromptDto>> {
        let conn = self.lock();
        let sql = format!("{PROMPT_SELECT_SQL} WHERE id = ?1");
        let mut stmt = conn.prepare(&sql)?;
        let dto = stmt.query_row(params![id], row_to_prompt).optional()?;
        Ok(dto)
    }

    pub fn asset_rows(&self, id: &str) -> DbResult<Option<AssetRows>> {
        let conn = self.lock();
        let row = conn
            .query_row(
                "SELECT archive_path, archive_codec, archive_sample_rate, archive_channels, archive_bits,
                        archive_size_bytes, archive_sha256, archive_source, asr_audio_path
                 FROM prompts WHERE id=?1",
                params![id],
                |r| {
                    Ok(AssetRows {
                        archive_path: r.get(0)?,
                        archive_codec: r.get(1)?,
                        archive_sample_rate: r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
                        archive_channels: r.get::<_, Option<i64>>(3)?.map(|v| v as u8),
                        archive_bits: r.get::<_, Option<i64>>(4)?.map(|v| v as u8),
                        archive_size_bytes: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
                        archive_sha256: r.get(6)?,
                        archive_source: r.get(7)?,
                        asr_audio_path: r.get(8)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    #[allow(clippy::type_complexity)]
    fn load_transcript(
        &self,
        conn: &Connection,
        prompt_id: &str,
        include_words: bool,
    ) -> DbResult<Option<TranscriptDto>> {
        let row: Option<(String, String, String, String, Option<String>, i64, Option<String>)> = conn
            .query_row(
                "SELECT id, text, language, model, words_json, updated_at_ms, source FROM transcripts WHERE prompt_id=?1",
                params![prompt_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
            )
            .optional()?;
        let Some((id, text, language, model, words_json, updated_at_ms_i, source)) = row else {
            return Ok(None);
        };
        let updated_at_ms = updated_at_ms_i.max(0) as u64;
        let words = if include_words {
            words_json
                .as_deref()
                .and_then(|s| serde_json::from_str::<Vec<WordRecord>>(s).ok())
                .map(|ws| {
                    ws.into_iter()
                        .map(|w| WordDto {
                            text: w.text,
                            start_ms: w.start_ms,
                            end_ms: w.end_ms,
                        })
                        .collect()
                })
        } else {
            None
        };
        Ok(Some(TranscriptDto {
            transcript_id: id,
            text,
            language,
            model,
            updated_at_ms,
            words,
            source,
        }))
    }

    pub fn list_prompts(&self, f: &PromptListFilter) -> DbResult<PromptPage> {
        let conn = self.lock();
        let mut where_parts: Vec<String> = Vec::new();
        let mut args: Vec<rusqlite::types::Value> = Vec::new();
        if f.updated_mode {
            where_parts.push("updated_seq > ?".into());
            args.push(rusqlite::types::Value::Integer(
                f.since_updated_seq.unwrap_or(0) as i64,
            ));
            if f.status != "all" {
                where_parts.push("status = ?".into());
                args.push(rusqlite::types::Value::Text(f.status.clone()));
            }
        } else {
            where_parts.push("seq > ?".into());
            args.push(rusqlite::types::Value::Integer(
                f.since_seq.unwrap_or(0) as i64
            ));
            if let Some(u) = f.until_seq {
                where_parts.push("seq < ?".into());
                args.push(rusqlite::types::Value::Integer(u as i64));
            }
            if f.status != "all" {
                where_parts.push("status = ?".into());
                args.push(rusqlite::types::Value::Text(f.status.clone()));
            }
        }
        if f.kind != "all" {
            where_parts.push("kind = ?".into());
            args.push(rusqlite::types::Value::Text(f.kind.clone()));
        }
        if let Some(v) = &f.source_kind {
            where_parts.push("source_kind = ?".into());
            args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = &f.zone {
            where_parts.push("target_zone = ?".into());
            args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = &f.language {
            where_parts.push("language = ?".into());
            args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = f.from_ms {
            where_parts.push("created_at_ms >= ?".into());
            args.push(rusqlite::types::Value::Integer(v as i64));
        }
        if let Some(v) = f.to_ms {
            where_parts.push("created_at_ms <= ?".into());
            args.push(rusqlite::types::Value::Integer(v as i64));
        }
        let order = if f.updated_mode {
            "ORDER BY updated_seq ASC, seq ASC"
        } else {
            "ORDER BY seq ASC"
        };
        let sql = format!(
            "{PROMPT_SELECT_SQL} WHERE {} {} LIMIT ?",
            where_parts.join(" AND "),
            order
        );
        args.push(rusqlite::types::Value::Integer((f.limit + 1) as i64));
        let mut stmt = conn.prepare(&sql)?;
        let mut rows: Vec<PromptDto> = stmt
            .query_map(rusqlite::params_from_iter(args.iter()), |row| {
                row_to_prompt(row)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let has_more = rows.len() > f.limit;
        rows.truncate(f.limit);
        let mut items = Vec::with_capacity(rows.len());
        let mut max_seq = 0u64;
        let mut max_updated = 0u64;
        for mut dto in rows {
            if f.include_transcript {
                dto.transcript = self.load_transcript(&conn, &dto.id, f.include_words)?;
            }
            max_seq = max_seq.max(dto.seq);
            max_updated = max_updated.max(dto.updated_seq);
            items.push(dto);
        }
        let next_since_seq = if items.is_empty() {
            f.since_seq.unwrap_or(0)
        } else {
            max_seq
        };
        let next_since_updated_seq = if f.updated_mode {
            if items.is_empty() {
                f.since_updated_seq.unwrap_or(0)
            } else {
                max_updated
            }
        } else if items.is_empty() {
            0
        } else {
            max_updated
        };
        let count = items.len();
        Ok(PromptPage {
            v: voiceinput_protocol::PROTOCOL_VERSION,
            items,
            page: PageInfo {
                count,
                next_since_seq,
                next_since_updated_seq: Some(next_since_updated_seq),
                has_more,
            },
        })
    }

    pub fn search(&self, f: &SearchFilter) -> DbResult<SearchResponse> {
        let conn = self.lock();
        let escaped = escape_fts5_query(&f.query, f.fts_prefix);
        if escaped.trim().is_empty() {
            return Ok(SearchResponse {
                v: voiceinput_protocol::PROTOCOL_VERSION,
                query: f.query.clone(),
                total: 0,
                items: Vec::new(),
            });
        }
        let mut extra: Vec<String> = Vec::new();
        let mut filter_args: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(v) = &f.language {
            extra.push("p.language = ?".into());
            filter_args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = &f.zone {
            extra.push("p.target_zone = ?".into());
            filter_args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = &f.source_kind {
            extra.push("p.source_kind = ?".into());
            filter_args.push(rusqlite::types::Value::Text(v.clone()));
        }
        if let Some(v) = f.from_ms {
            extra.push("p.created_at_ms >= ?".into());
            filter_args.push(rusqlite::types::Value::Integer(v as i64));
        }
        if let Some(v) = f.to_ms {
            extra.push("p.created_at_ms <= ?".into());
            filter_args.push(rusqlite::types::Value::Integer(v as i64));
        }
        let extra_sql = if extra.is_empty() {
            String::new()
        } else {
            format!(" AND {}", extra.join(" AND "))
        };
        let count_sql = format!(
            "SELECT COUNT(*) FROM prompts_fts JOIN prompts p ON p.id = prompts_fts.prompt_id
             WHERE prompts_fts MATCH ? AND p.status='ready'{extra_sql}"
        );
        let mut count_args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(escaped.clone())];
        count_args.extend(filter_args.iter().cloned());
        let total: i64 = conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(count_args.iter()),
            |r| r.get(0),
        )?;
        let order_sql = if f.order == "time_desc" {
            "ORDER BY p.created_at_ms DESC, p.seq DESC"
        } else {
            "ORDER BY bm25(prompts_fts) ASC, p.seq DESC"
        };
        let sql = format!(
            "SELECT p.id, p.seq, p.created_at_ms, p.language, p.source_kind, p.target_zone,
                    snippet(prompts_fts, 1, char(1), char(2), '…', 12) AS snip, p.archive_path
             FROM prompts_fts JOIN prompts p ON p.id = prompts_fts.prompt_id
             WHERE prompts_fts MATCH ? AND p.status='ready'{extra_sql}
             {order_sql} LIMIT ? OFFSET ?"
        );
        let mut args: Vec<rusqlite::types::Value> =
            vec![rusqlite::types::Value::Text(escaped.clone())];
        args.extend(filter_args.iter().cloned());
        args.push(rusqlite::types::Value::Integer(f.limit as i64));
        args.push(rusqlite::types::Value::Integer(f.offset as i64));
        let mut stmt = conn.prepare(&sql)?;
        let mut items = Vec::new();
        let rows = stmt.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })?;
        for row in rows {
            let (id, seq, created, language, source_kind, zone, snip, archive_path) = row?;
            let raw = snip.unwrap_or_default();
            let escaped_html = html_escape(&raw);
            let snippet = escaped_html
                .replace('\u{1}', "<mark>")
                .replace('\u{2}', "</mark>");
            let audio_url = archive_path.map(|_| format!("/api/v1/prompts/{id}/audio"));
            items.push(SearchItem {
                prompt_id: id,
                seq: seq as u64,
                created_at_ms: created as u64,
                language,
                source_kind,
                zone,
                snippet,
                audio_url,
            });
        }
        Ok(SearchResponse {
            v: voiceinput_protocol::PROTOCOL_VERSION,
            query: f.query.clone(),
            total: total.max(0) as u64,
            items,
        })
    }

    pub fn upsert_client(&self, c: &ClientRow) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO clients(client_id, name, os, zone, app_version, first_seen_ms, last_seen_ms, last_ip)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(client_id) DO UPDATE SET name=excluded.name, os=excluded.os, zone=excluded.zone,
               app_version=excluded.app_version, last_seen_ms=excluded.last_seen_ms, last_ip=COALESCE(excluded.last_ip, clients.last_ip)",
            params![
                c.client_id,
                c.name,
                c.os,
                c.zone,
                c.app_version,
                c.first_seen_ms as i64,
                c.last_seen_ms as i64,
                c.last_ip,
            ],
        )?;
        Ok(())
    }

    pub fn upsert_puck(&self, p: &PuckRow) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO pucks(device_id, name, hardware, fw_version, zone, muted, first_seen_ms, last_seen_ms,
                last_battery_percent, last_battery_charging, last_ip)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(device_id) DO UPDATE SET name=excluded.name, hardware=excluded.hardware,
               fw_version=excluded.fw_version, zone=excluded.zone, muted=excluded.muted,
               last_seen_ms=excluded.last_seen_ms, last_battery_percent=excluded.last_battery_percent,
               last_battery_charging=excluded.last_battery_charging, last_ip=COALESCE(excluded.last_ip, pucks.last_ip)",
            params![
                p.device_id,
                p.name,
                p.hardware,
                p.fw_version,
                p.zone,
                p.muted as i64,
                p.first_seen_ms as i64,
                p.last_seen_ms as i64,
                p.last_battery_percent.map(|v| v as i64),
                p.last_battery_charging.map(|v| v as i64),
                p.last_ip,
            ],
        )?;
        Ok(())
    }

    pub fn puck_selected_client(&self, device_id: &str) -> DbResult<Option<String>> {
        let conn = self.lock();
        let v: Option<Option<String>> = conn
            .query_row(
                "SELECT selected_client_id FROM pucks WHERE device_id=?1",
                params![device_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.flatten())
    }

    pub fn set_puck_selected(
        &self,
        device_id: &str,
        selected_client_id: Option<&str>,
        now: u64,
    ) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE pucks SET selected_client_id=?2, selection_counter=selection_counter+1, last_seen_ms=?3 WHERE device_id=?1",
            params![device_id, selected_client_id, now as i64],
        )?;
        Ok(())
    }

    pub fn delete_client(&self, client_id: &str) -> DbResult<bool> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let rows = tx.execute("DELETE FROM clients WHERE client_id=?1", params![client_id])?;
        tx.execute(
            "UPDATE pucks SET selected_client_id=NULL, selection_counter=selection_counter+1 WHERE selected_client_id=?1",
            params![client_id],
        )?;
        tx.commit()?;
        Ok(rows > 0)
    }

    pub fn update_puck_zone(&self, device_id: &str, zone: &str, now: u64) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE pucks SET zone=?2, last_seen_ms=?3 WHERE device_id=?1",
            params![device_id, zone, now as i64],
        )?;
        Ok(())
    }

    pub fn set_puck_muted(&self, device_id: &str, muted: bool, now: u64) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE pucks SET muted=?2, last_seen_ms=?3 WHERE device_id=?1",
            params![device_id, muted as i64, now as i64],
        )?;
        Ok(())
    }

    pub fn list_known_clients(&self) -> DbResult<Vec<ClientRow>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT client_id, name, os, zone, app_version, first_seen_ms, last_seen_ms, last_ip FROM clients",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ClientRow {
                    client_id: r.get(0)?,
                    name: r.get(1)?,
                    os: r.get(2)?,
                    zone: r.get(3)?,
                    app_version: r.get(4)?,
                    first_seen_ms: r.get::<_, i64>(5)? as u64,
                    last_seen_ms: r.get::<_, i64>(6)? as u64,
                    last_ip: r.get(7)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_known_pucks(&self) -> DbResult<Vec<PuckRow>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT device_id, name, hardware, fw_version, zone, muted, first_seen_ms, last_seen_ms,
                last_battery_percent, last_battery_charging, last_ip FROM pucks",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PuckRow {
                    device_id: r.get(0)?,
                    name: r.get(1)?,
                    hardware: r.get(2)?,
                    fw_version: r.get(3)?,
                    zone: r.get(4)?,
                    muted: r.get::<_, i64>(5)? != 0,
                    first_seen_ms: r.get::<_, i64>(6)? as u64,
                    last_seen_ms: r.get::<_, i64>(7)? as u64,
                    last_battery_percent: r.get::<_, Option<i64>>(8)?.map(|v| v as u8),
                    last_battery_charging: r.get::<_, Option<i64>>(9)?.map(|v| v != 0),
                    last_ip: r.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn stats(&self) -> DbResult<DbStats> {
        let conn = self.lock();
        let prompts_total: i64 =
            conn.query_row("SELECT COUNT(*) FROM prompts", [], |r| r.get(0))?;
        let prompts_ready: i64 = conn.query_row(
            "SELECT COUNT(*) FROM prompts WHERE status='ready'",
            [],
            |r| r.get(0),
        )?;
        let archive_bytes: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(archive_size_bytes),0) FROM prompts WHERE archive_path IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let max_seq: i64 = conn
            .query_row("SELECT COALESCE(MAX(seq),0) FROM prompts", [], |r| r.get(0))
            .unwrap_or(0);
        let schema_version: u32 = conn
            .query_row(
                "SELECT COALESCE(MAX(version),0) FROM schema_migrations",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v.max(0) as u32)
            .unwrap_or(0);
        Ok(DbStats {
            prompts_total: prompts_total as u64,
            prompts_ready: prompts_ready as u64,
            archive_bytes: archive_bytes as u64,
            max_seq: max_seq as u64,
            schema_version,
        })
    }

    /// Startup recovery: stuck recording/processing -> failed(server_restart),
    /// pending delivery -> unknown(server_restart), with updated_seq bumps.
    pub fn recover_on_start(&self, now: u64) -> DbResult<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let affected: Vec<(String, String, Option<String>, Option<String>)> = {
            let mut stmt = tx.prepare(
                "SELECT id, status, archive_path, asr_audio_path FROM prompts WHERE status IN ('recording','processing')",
            )?;
            stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?
        };
        let affected_count = affected.len();
        let mut failed_count = 0usize;
        for (id, status, archive_path, asr_path) in &affected {
            // HUB-4: processing prompts with saved audio stay queued for finalization
            // after restart (re-queued by the engine from stored audio).
            if status == "processing" && (archive_path.is_some() || asr_path.is_some()) {
                tx.execute(
                    "UPDATE prompts SET updated_at_ms=?2 WHERE id=?1",
                    params![id, now as i64],
                )?;
                continue;
            }
            tx.execute(
                "UPDATE prompts SET status='failed', error_code='server_restart', delivery_status='not_required',
                    ended_at_ms=?2, updated_at_ms=?2 WHERE id=?1",
                params![id, now as i64],
            )?;
            Self::bump_prompt_updated(&tx, id, now)?;
            failed_count += 1;
        }
        let pending: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT id FROM prompts WHERE delivery_status='pending' AND status='ready'",
            )?;
            stmt.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for id in &pending {
            tx.execute(
                "UPDATE prompts SET delivery_status='unknown', delivery_error='server_restart', updated_at_ms=?2 WHERE id=?1",
                params![id, now as i64],
            )?;
            Self::bump_prompt_updated(&tx, id, now)?;
        }
        tx.commit()?;
        Ok(failed_count + pending.len() + if affected_count > failed_count { affected_count - failed_count } else { 0 })
    }

    pub fn text_retention_cleanup(&self, cutoff_ms: u64, now: u64) -> DbResult<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT p.id FROM transcripts t JOIN prompts p ON p.id=t.prompt_id WHERE p.created_at_ms < ?1",
            )?;
            stmt.query_map(params![cutoff_ms as i64], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
        };
        for id in &ids {
            tx.execute("DELETE FROM transcripts WHERE prompt_id=?1", params![id])?;
            tx.execute("DELETE FROM prompts_fts WHERE prompt_id=?1", params![id])?;
            Self::bump_prompt_updated(&tx, id, now)?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    pub fn audio_retention_candidates(&self, cutoff_ms: u64) -> DbResult<Vec<AudioCandidate>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, archive_path, asr_audio_path FROM prompts
             WHERE created_at_ms < ?1 AND status IN ('ready','failed')
               AND (archive_path IS NOT NULL OR asr_audio_path IS NOT NULL)",
        )?;
        let rows = stmt
            .query_map(params![cutoff_ms as i64], |r| {
                Ok(AudioCandidate {
                    id: r.get(0)?,
                    archive_path: r.get(1)?,
                    asr_audio_path: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn prompts_for_asset_migration(&self) -> DbResult<Vec<PromptAssetMigration>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.started_at_ms, p.archive_path, p.asr_audio_path, t.text
             FROM prompts p LEFT JOIN transcripts t ON t.prompt_id = p.id
             WHERE p.archive_path IS NOT NULL OR p.asr_audio_path IS NOT NULL
             ORDER BY p.started_at_ms ASC, p.seq ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(PromptAssetMigration {
                    id: r.get(0)?,
                    started_at_ms: r.get::<_, i64>(1)? as u64,
                    archive_path: r.get(2)?,
                    asr_audio_path: r.get(3)?,
                    transcript_text: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn update_archive_hash(
        &self,
        id: &str,
        sha256: &str,
        size_bytes: u64,
        now: u64,
    ) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET archive_sha256=?2, archive_size_bytes=?3, updated_at_ms=?4 WHERE id=?1",
            params![id, sha256, size_bytes as i64, now as i64],
        )?;
        Self::bump_prompt_updated(&tx, id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_processing_prompts(&self) -> DbResult<Vec<(String, String, Option<String>, Option<String>, String, u64, Option<String>, Option<String>, String, Option<String>)>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, status, archive_path, asr_audio_path, language, started_at_ms,
                    target_client_id, target_zone, activation, source_kind
             FROM prompts WHERE status='processing' ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i64>(5)? as u64,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, Option<String>>(9)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn prompts_for_hash_repair(&self) -> DbResult<Vec<(String, String, Option<String>, Option<u64>)>> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT id, archive_path, archive_sha256, archive_size_bytes FROM prompts
             WHERE archive_path IS NOT NULL AND archive_sha256 IS NOT NULL",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn relocate_asset_paths(
        &self,
        id: &str,
        archive_path: Option<&str>,
        asr_audio_path: Option<&str>,
    ) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "UPDATE prompts SET archive_path=?2, asr_audio_path=?3 WHERE id=?1",
            params![id, archive_path, asr_audio_path],
        )?;
        Ok(())
    }

    pub fn clear_audio_fields(&self, id: &str, now: u64) -> DbResult<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE prompts SET archive_path=NULL, archive_sha256=NULL, asr_audio_path=NULL,
                archive_source=NULL, archive_codec=NULL, archive_sample_rate=NULL, archive_channels=NULL,
                archive_bits=NULL, archive_duration_ms=NULL, archive_size_bytes=NULL, updated_at_ms=?2 WHERE id=?1",
            params![id, now as i64],
        )?;
        Self::bump_prompt_updated(&tx, id, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> DbResult<Option<Value>> {
        let conn = self.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str::<Value>(&s).ok()))
    }

    pub fn put_setting(&self, key: &str, value: &Value, now: u64) -> DbResult<()> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO settings(key, value_json, updated_at_ms) VALUES(?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at_ms=excluded.updated_at_ms",
            params![key, value.to_string(), now as i64],
        )?;
        Ok(())
    }
}

/// Escape user query for FTS5 MATCH: each whitespace token wrapped in quotes,
/// internal quotes doubled; prefix `*` appended for tokens with >=3 chars when enabled.
pub fn escape_fts5_query(q: &str, prefix: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    for raw in q.split_whitespace() {
        let token: String = raw
            .chars()
            .filter(|c| !c.is_control())
            .collect::<String>()
            .trim_matches('"')
            .to_string();
        if token.is_empty() {
            continue;
        }
        let escaped = token.replace('"', "\"\"");
        let len = token.chars().count();
        if prefix && len >= 3 {
            out.push(format!("\"{escaped}\"*"));
        } else {
            out.push(format!("\"{escaped}\""));
        }
    }
    out.join(" ")
}

fn prompt_status_str(s: PromptStatus) -> &'static str {
    match s {
        PromptStatus::Recording => "recording",
        PromptStatus::Processing => "processing",
        PromptStatus::Ready => "ready",
        PromptStatus::Failed => "failed",
        PromptStatus::Cancelled => "cancelled",
    }
}

fn parse_prompt_status(s: &str) -> PromptStatus {
    match s {
        "recording" => PromptStatus::Recording,
        "processing" => PromptStatus::Processing,
        "ready" => PromptStatus::Ready,
        "failed" => PromptStatus::Failed,
        "cancelled" => PromptStatus::Cancelled,
        _ => PromptStatus::Failed,
    }
}

fn delivery_status_str(s: DeliveryStatus) -> &'static str {
    match s {
        DeliveryStatus::Pending => "pending",
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Failed => "failed",
        DeliveryStatus::Unknown => "unknown",
        DeliveryStatus::NoTarget => "no_target",
        DeliveryStatus::NotRequired => "not_required",
    }
}

fn parse_delivery_status(s: &str) -> DeliveryStatus {
    match s {
        "pending" => DeliveryStatus::Pending,
        "delivered" => DeliveryStatus::Delivered,
        "failed" => DeliveryStatus::Failed,
        "unknown" => DeliveryStatus::Unknown,
        "no_target" => DeliveryStatus::NoTarget,
        "not_required" => DeliveryStatus::NotRequired,
        _ => DeliveryStatus::Unknown,
    }
}

const PROMPT_SELECT_SQL: &str = "SELECT seq, updated_seq, id, kind, status, created_at_ms, started_at_ms, ended_at_ms, duration_ms, language, source_kind, source_id, target_client_id, target_zone, activation, delivery_status, delivery_error, truncated, archive_source, archive_path, archive_codec, archive_sample_rate, archive_channels, archive_bits, archive_duration_ms, archive_size_bytes, archive_sha256, archive_mismatch, error_code FROM prompts";

fn row_to_prompt(r: &rusqlite::Row<'_>) -> rusqlite::Result<PromptDto> {
    let status_s: String = r.get(4)?;
    let delivery_s: String = r.get(15)?;
    let archive_path: Option<String> = r.get(19)?;
    let available = archive_path.is_some();
    let id: String = r.get(2)?;
    let error_code: Option<String> = r.get(28)?;
    let archive = ArchiveInfo {
        available,
        source: r.get(18)?,
        codec: r.get(20)?,
        sample_rate: r.get::<_, Option<i64>>(21)?.map(|v| v as u32),
        channels: r.get::<_, Option<i64>>(22)?.map(|v| v as u8),
        bits: r.get::<_, Option<i64>>(23)?.map(|v| v as u8),
        duration_ms: r.get::<_, Option<i64>>(24)?.map(|v| v as u64),
        size_bytes: r.get::<_, Option<i64>>(25)?.map(|v| v as u64),
        sha256: r.get(26)?,
        audio_url: if available {
            Some(format!("/api/v1/prompts/{id}/audio"))
        } else {
            None
        },
        archive_mismatch: Some(r.get::<_, i64>(27)? != 0),
    };
    let error = error_code.map(|code| ErrorDetail {
        code: code.clone(),
        message: code,
        details: Value::Object(Default::default()),
    });
    Ok(PromptDto {
        seq: r.get::<_, i64>(0)? as u64,
        updated_seq: r.get::<_, i64>(1)? as u64,
        id,
        kind: r.get(3)?,
        status: parse_prompt_status(&status_s),
        created_at_ms: r.get::<_, i64>(5)? as u64,
        started_at_ms: r.get::<_, i64>(6)? as u64,
        ended_at_ms: r.get::<_, Option<i64>>(7)?.map(|v| v as u64),
        duration_ms: r.get::<_, Option<i64>>(8)?.map(|v| v as u64),
        language: r.get(9)?,
        source_kind: r.get(10)?,
        source_id: r.get(11)?,
        target_client_id: r.get(12)?,
        target_zone: r.get(13)?,
        activation: r.get(14)?,
        delivery_status: parse_delivery_status(&delivery_s),
        delivery_error: r.get(16)?,
        truncated: r.get::<_, i64>(17)? != 0,
        archive,
        transcript: None,
        error,
    })
}

// Avoid unused warning for ErrorCode import if not used; keep code list linked.
const _ERROR_CODE_HINT: ErrorCode = ErrorCode::NotFound;

#[cfg(test)]
mod tests {
    use super::*;
    use voiceinput_protocol::http::PromptQueryParams;

    fn sample_prompt(id: &str) -> NewPrompt {
        NewPrompt {
            id: id.to_string(),
            kind: "dictation".into(),
            created_at_ms: 1_000,
            started_at_ms: 1_000,
            language: "ru".into(),
            source_kind: "puck".into(),
            source_id: "puck-01".into(),
            target_client_id: Some("7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10".into()),
            target_zone: Some("mac".into()),
            activation: "button".into(),
        }
    }

    fn finalize_write(id: &str, text: &str, status: PromptStatus) -> FinalizeWrite {
        FinalizeWrite {
            id: id.to_string(),
            status,
            truncated: false,
            ended_at_ms: 5_000,
            duration_ms: 4_000,
            delivery_status: DeliveryStatus::Pending,
            delivery_error: None,
            archive: Some(ArchiveRecord {
                source: "server_stream".into(),
                path_rel: format!("audio/prompts/{id}/archive.flac"),
                codec: "flac".into(),
                sample_rate: 16000,
                channels: 2,
                bits: 16,
                duration_ms: 4_000,
                size_bytes: 12345,
                sha256: "abc".into(),
            }),
            archive_mismatch: false,
            asr_audio_path: Some(format!("audio/prompts/{id}/asr_mono.wav")),
            asr_model: Some("tinyasr".into()),
            asr_transcript_source: Some("final_pass".into()),
            error_code: None,
            warnings_json: None,
            metadata_json: None,
            transcript: if status == PromptStatus::Ready {
                Some(TranscriptWrite {
                    id: voiceinput_protocol::NewId::generate().to_string(),
                    prompt_id: id.to_string(),
                    model: "tinyasr".into(),
                    language: "ru".into(),
                    text: text.into(),
                    words: vec![WordRecord {
                        text: text.into(),
                        start_ms: 100,
                        end_ms: 900,
                    }],
                    source: "final_pass".into(),
                    created_at_ms: 5_000,
                    updated_at_ms: 5_000,
                })
            } else {
                None
            },
            updated_at_ms: 5_000,
        }
    }

    #[test]
    fn migrations_idempotent_and_prompt_lifecycle() {
        let db = Db::open_in_memory().unwrap();
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), migrations::LATEST_VERSION);
        let id = voiceinput_protocol::NewId::generate().to_string();
        let seq = db.insert_prompt_recording(&sample_prompt(&id)).unwrap();
        assert_eq!(seq, 1);
        let dto = db.get_prompt(&id, false, true, true).unwrap().unwrap();
        assert_eq!(dto.status, PromptStatus::Recording);
        assert_eq!(dto.updated_seq, 0);
        db.finalize_prompt(&finalize_write(&id, "Открыла файл", PromptStatus::Ready))
            .unwrap();
        let dto = db.get_prompt(&id, true, true, true).unwrap().unwrap();
        assert_eq!(dto.status, PromptStatus::Ready);
        assert!(dto.updated_seq > 0);
        assert!(dto.archive.available);
        assert_eq!(dto.transcript.as_ref().unwrap().text, "Открыла файл");
        assert_eq!(
            dto.transcript
                .as_ref()
                .unwrap()
                .words
                .as_ref()
                .unwrap()
                .len(),
            1
        );
        assert!(
            db.get_prompt(&id, false, false, false)
                .unwrap()
                .unwrap()
                .transcript
                .is_none()
        );
    }

    #[test]
    fn fts_prefix_search_and_escaping() {
        let db = Db::open_in_memory().unwrap();
        let mk = |text: &str| -> String {
            let id = voiceinput_protocol::NewId::generate().to_string();
            db.insert_prompt_recording(&sample_prompt(&id)).unwrap();
            db.finalize_prompt(&finalize_write(&id, text, PromptStatus::Ready))
                .unwrap();
            id
        };
        let id1 = mk("Я открыла файл и сказала привет");
        let id2 = mk("Открыл \"дверь\" (осторожно)");
        let _id3 = mk("просто текст");

        let res = db
            .search(&SearchFilter {
                query: "открыл".into(),
                limit: 20,
                offset: 0,
                language: None,
                zone: None,
                source_kind: None,
                from_ms: None,
                to_ms: None,
                order: "relevance".into(),
                fts_prefix: true,
            })
            .unwrap();
        assert_eq!(res.total, 2);
        let ids: Vec<&str> = res.items.iter().map(|i| i.prompt_id.as_str()).collect();
        assert!(ids.contains(&id1.as_str()));
        assert!(ids.contains(&id2.as_str()));
        assert!(res.items.iter().any(|i| i.snippet.contains("<mark>")));

        let exact_no_prefix = db
            .search(&SearchFilter {
                query: "открыл".into(),
                limit: 20,
                offset: 0,
                language: None,
                zone: None,
                source_kind: None,
                from_ms: None,
                to_ms: None,
                order: "relevance".into(),
                fts_prefix: false,
            })
            .unwrap();
        assert_eq!(exact_no_prefix.total, 1); // only "Открыл", not "открыла"

        // quotes/operators escaped, no panic/syntax error
        for q in ["\"дверь\"", "файл OR текст", "привет*", "(((", "\"", "a\"b"]
        {
            let _ = db
                .search(&SearchFilter {
                    query: q.into(),
                    limit: 5,
                    offset: 0,
                    language: None,
                    zone: None,
                    source_kind: None,
                    from_ms: None,
                    to_ms: None,
                    order: "relevance".into(),
                    fts_prefix: true,
                })
                .unwrap();
        }
        let quoted = db
            .search(&SearchFilter {
                query: "\"дверь\"".into(),
                limit: 5,
                offset: 0,
                language: None,
                zone: None,
                source_kind: None,
                from_ms: None,
                to_ms: None,
                order: "relevance".into(),
                fts_prefix: true,
            })
            .unwrap();
        assert_eq!(quoted.total, 1);
    }

    #[test]
    fn list_prompts_cursors_and_updated_mode() {
        let db = Db::open_in_memory().unwrap();
        let mut ready_ids = Vec::new();
        for i in 0..5 {
            let id = voiceinput_protocol::NewId::generate().to_string();
            db.insert_prompt_recording(&sample_prompt(&id)).unwrap();
            if i == 2 {
                db.mark_prompt_cancelled(&id, "recording_cancelled", 2_000)
                    .unwrap();
            } else {
                db.finalize_prompt(&finalize_write(
                    &id,
                    &format!("промпт номер {i}"),
                    PromptStatus::Ready,
                ))
                .unwrap();
                ready_ids.push(id);
            }
        }
        let f = PromptListFilter {
            since_seq: Some(0),
            until_seq: None,
            updated_mode: false,
            since_updated_seq: None,
            limit: 2,
            status: "ready".into(),
            kind: "dictation".into(),
            source_kind: None,
            zone: None,
            language: None,
            from_ms: None,
            to_ms: None,
            include_transcript: true,
            include_words: false,
        };
        let page1 = db.list_prompts(&f).unwrap();
        assert_eq!(page1.items.len(), 2);
        assert!(page1.page.has_more);
        let cursor = page1.page.next_since_seq;
        let f2 = PromptListFilter {
            since_seq: Some(cursor),
            limit: 10,
            ..f.clone()
        };
        let page2 = db.list_prompts(&f2).unwrap();
        assert_eq!(page2.items.len(), 2);
        assert!(!page2.page.has_more);
        let all: Vec<_> = page1
            .items
            .iter()
            .chain(page2.items.iter())
            .map(|p| p.id.clone())
            .collect();
        for id in &ready_ids {
            assert!(all.contains(id));
        }
        // empty page keeps cursor
        let empty = db
            .list_prompts(&PromptListFilter {
                since_seq: Some(999),
                limit: 10,
                ..f.clone()
            })
            .unwrap();
        assert_eq!(empty.page.next_since_seq, 999);
        assert!(!empty.page.has_more);

        // updated mode: delivery change bumps and returns only changed prompt
        let first = &ready_ids[0];
        db.update_delivery(
            first,
            DeliveryStatus::Delivered,
            None,
            Some("clipboard_paste"),
            Some(9_000),
            9_000,
        )
        .unwrap();
        let upd = db
            .list_prompts(&PromptListFilter {
                updated_mode: true,
                since_updated_seq: Some(0),
                status: "all".into(),
                limit: 50,
                ..f.clone()
            })
            .unwrap();
        assert!(
            upd.items
                .iter()
                .any(|p| p.id == *first && p.delivery_status == DeliveryStatus::Delivered)
        );
        let cursor2 = upd.page.next_since_updated_seq.unwrap();
        let none = db
            .list_prompts(&PromptListFilter {
                updated_mode: true,
                since_updated_seq: Some(cursor2),
                ..f.clone()
            })
            .unwrap();
        assert!(none.items.is_empty());
        assert_eq!(none.page.next_since_updated_seq, Some(cursor2));
    }

    #[test]
    fn recovery_and_retention() {
        let db = Db::open_in_memory().unwrap();
        let id_rec = voiceinput_protocol::NewId::generate().to_string();
        let id_proc = voiceinput_protocol::NewId::generate().to_string();
        let id_pend = voiceinput_protocol::NewId::generate().to_string();
        db.insert_prompt_recording(&sample_prompt(&id_rec)).unwrap();
        db.insert_prompt_recording(&sample_prompt(&id_proc))
            .unwrap();
        db.insert_prompt_recording(&sample_prompt(&id_pend))
            .unwrap();
        db.finalize_prompt(&finalize_write(&id_pend, "текст", PromptStatus::Ready))
            .unwrap();
        // simulate stuck states
        let conn = db.lock();
        conn.execute(
            "UPDATE prompts SET status='processing' WHERE id=?1",
            params![id_proc],
        )
        .unwrap();
        drop(conn);
        let n = db.recover_on_start(10_000).unwrap();
        assert!(n >= 2);
        let rec = db
            .get_prompt(&id_rec, false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(rec.status, PromptStatus::Failed);
        assert_eq!(rec.error.as_ref().unwrap().code, "server_restart");
        let pend = db
            .get_prompt(&id_pend, false, false, false)
            .unwrap()
            .unwrap();
        assert_eq!(pend.delivery_status, DeliveryStatus::Unknown);
        assert_eq!(pend.delivery_error.as_deref(), Some("server_restart"));

        let removed = db.text_retention_cleanup(999_999, 20_000).unwrap();
        assert!(removed >= 1);
        assert!(
            db.get_prompt(&id_pend, false, true, false)
                .unwrap()
                .unwrap()
                .transcript
                .is_none()
        );
        let cands = db.audio_retention_candidates(999_999).unwrap();
        assert!(!cands.is_empty());
    }

    #[test]
    fn escape_fts_cases() {
        let params = PromptQueryParams {
            limit: Some(10),
            ..Default::default()
        };
        assert!(!params.use_updated_mode());
        let p2 = PromptQueryParams {
            since_updated_seq: Some(5),
            ..Default::default()
        };
        assert!(p2.use_updated_mode());
        let p3 = PromptQueryParams {
            since_updated_seq: Some(5),
            since_seq: Some(0),
            ..Default::default()
        };
        assert!(!p3.use_updated_mode());
        let p4 = PromptQueryParams {
            since_updated_seq: Some(5),
            status: Some("ready".into()),
            ..Default::default()
        };
        assert!(!p4.use_updated_mode());
        assert_eq!(
            escape_fts5_query("привет мир", true),
            "\"привет\"* \"мир\"*"
        );
        assert_eq!(escape_fts5_query("ok go", true), "\"ok\" \"go\"");
        assert_eq!(escape_fts5_query("a\"b", false), "\"a\"\"b\"");
    }
}
