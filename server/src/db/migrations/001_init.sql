-- VoiceInput server schema 001_init
CREATE TABLE IF NOT EXISTS schema_migrations (
  version INTEGER PRIMARY KEY,
  applied_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS clients (
  client_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  os TEXT NOT NULL CHECK (os IN ('macos','windows')),
  zone TEXT NOT NULL,
  app_version TEXT,
  first_seen_ms INTEGER NOT NULL,
  last_seen_ms INTEGER NOT NULL,
  last_ip TEXT
);

CREATE TABLE IF NOT EXISTS pucks (
  device_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  hardware TEXT,
  fw_version TEXT,
  zone TEXT NOT NULL,
  muted INTEGER NOT NULL DEFAULT 0,
  first_seen_ms INTEGER NOT NULL,
  last_seen_ms INTEGER NOT NULL,
  last_battery_percent INTEGER,
  last_battery_charging INTEGER,
  last_ip TEXT
);

CREATE TABLE IF NOT EXISTS prompts (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  updated_seq INTEGER NOT NULL DEFAULT 0,
  id TEXT NOT NULL UNIQUE,
  kind TEXT NOT NULL DEFAULT 'dictation',
  status TEXT NOT NULL,
  truncated INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  started_at_ms INTEGER NOT NULL,
  ended_at_ms INTEGER,
  duration_ms INTEGER,
  language TEXT NOT NULL,
  source_kind TEXT NOT NULL,
  source_id TEXT NOT NULL,
  target_client_id TEXT,
  target_zone TEXT,
  activation TEXT NOT NULL,
  delivery_status TEXT NOT NULL DEFAULT 'pending',
  delivery_error TEXT,
  delivered_at_ms INTEGER,
  delivery_method TEXT,
  archive_source TEXT,
  archive_path TEXT,
  archive_codec TEXT,
  archive_sample_rate INTEGER,
  archive_channels INTEGER,
  archive_bits INTEGER,
  archive_duration_ms INTEGER,
  archive_size_bytes INTEGER,
  archive_sha256 TEXT,
  archive_mismatch INTEGER NOT NULL DEFAULT 0,
  asr_audio_path TEXT,
  asr_model TEXT,
  asr_transcript_source TEXT,
  error_code TEXT,
  warnings_json TEXT,
  metadata_json TEXT,
  updated_at_ms INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_prompts_status_seq ON prompts(status, seq);
CREATE INDEX IF NOT EXISTS idx_prompts_created ON prompts(created_at_ms);
CREATE INDEX IF NOT EXISTS idx_prompts_target ON prompts(target_client_id, created_at_ms);
CREATE INDEX IF NOT EXISTS idx_prompts_source ON prompts(source_kind, source_id, created_at_ms);
CREATE INDEX IF NOT EXISTS idx_prompts_updated_seq ON prompts(updated_seq);

CREATE TABLE IF NOT EXISTS transcripts (
  id TEXT PRIMARY KEY,
  prompt_id TEXT NOT NULL UNIQUE REFERENCES prompts(id) ON DELETE CASCADE,
  model TEXT NOT NULL,
  language TEXT NOT NULL,
  text TEXT NOT NULL,
  words_json TEXT,
  source TEXT NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_transcripts_language ON transcripts(language);

CREATE VIRTUAL TABLE IF NOT EXISTS prompts_fts USING fts5(
  prompt_id UNINDEXED,
  text,
  tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
