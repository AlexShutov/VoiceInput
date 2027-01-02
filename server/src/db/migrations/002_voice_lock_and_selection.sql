-- VoiceInput server schema 002: per-puck selection, revisions, Voice Lock, archive card deliveries
ALTER TABLE pucks ADD COLUMN selected_client_id TEXT;
ALTER TABLE pucks ADD COLUMN pin_on_return INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pucks ADD COLUMN pinned_by TEXT;
ALTER TABLE pucks ADD COLUMN selection_counter INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pucks ADD COLUMN muted_changed_at_ms INTEGER;
ALTER TABLE pucks ADD COLUMN muted_revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pucks ADD COLUMN lock_enabled INTEGER;
ALTER TABLE pucks ADD COLUMN lock_revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pucks ADD COLUMN archive_enabled INTEGER;
ALTER TABLE pucks ADD COLUMN archive_revision INTEGER NOT NULL DEFAULT 0;
ALTER TABLE pucks ADD COLUMN archive_storage_json TEXT;

ALTER TABLE prompts ADD COLUMN processing_started_at_ms INTEGER;
ALTER TABLE prompts ADD COLUMN gaps_json TEXT;
ALTER TABLE prompts ADD COLUMN archive_location TEXT;

CREATE TABLE IF NOT EXISTS lock_registry (
  source_kind TEXT NOT NULL,
  device_id TEXT NOT NULL,
  lock_enabled INTEGER,
  lock_revision INTEGER NOT NULL DEFAULT 0,
  archive_enabled INTEGER,
  archive_revision INTEGER NOT NULL DEFAULT 0,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (source_kind, device_id)
);

CREATE TABLE IF NOT EXISTS voiceprints (
  voiceprint_id TEXT PRIMARY KEY,
  speaker TEXT,
  source_kind TEXT NOT NULL,
  device_id TEXT,
  envelope_json TEXT,
  payload TEXT,
  checksum_sha256 TEXT,
  model_name TEXT,
  model_version TEXT,
  model_sha256 TEXT,
  preprocessing TEXT,
  embedding BLOB,
  thresholds_json TEXT,
  audio_sha256 TEXT,
  reference_path TEXT,
  purpose TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  deleted_at_ms INTEGER
);
CREATE INDEX IF NOT EXISTS idx_voiceprints_source ON voiceprints(source_kind, device_id);
CREATE INDEX IF NOT EXISTS idx_voiceprints_deleted ON voiceprints(deleted_at_ms);

CREATE TABLE IF NOT EXISTS biometric_thresholds (
  source_kind TEXT NOT NULL,
  hardware TEXT NOT NULL,
  owner REAL NOT NULL,
  command REAL NOT NULL,
  verify REAL NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (source_kind, hardware)
);

CREATE TABLE IF NOT EXISTS archive_cards (
  card_id TEXT PRIMARY KEY,
  device_id TEXT,
  epoch INTEGER NOT NULL DEFAULT 0,
  total_bytes INTEGER,
  free_bytes INTEGER,
  last_seen_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS archive_deliveries (
  delivery_id TEXT PRIMARY KEY,
  prompt_id TEXT,
  device_id TEXT,
  card_id TEXT,
  sha256 TEXT NOT NULL,
  size_bytes INTEGER NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending',
  attempts INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  acked_at_ms INTEGER
);
CREATE INDEX IF NOT EXISTS idx_archive_deliveries_status ON archive_deliveries(status, created_at_ms);

INSERT OR IGNORE INTO settings(key, value_json, updated_at_ms) VALUES('layout_migrated', 'false', 0);
