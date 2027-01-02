use std::sync::Arc;
use voice_input_server::archive::flac::{FlacEncodeSpec, encode_pcm16_to_flac_file};
use voice_input_server::archive::userdir;
use voice_input_server::archive::{ArchiveManager};
use voice_input_server::config::Config;
use voice_input_server::db::{ArchiveRecord, Db, FinalizeWrite, NewPrompt, TranscriptWrite};
use voice_input_server::util::sha256_file;
use voiceinput_protocol::msg::{DeliveryStatus, PromptStatus};

fn setup() -> (tempfile::TempDir, Arc<Config>, Arc<voice_input_server::config::ResolvedPaths>, Arc<Db>, ArchiveManager, String, u64) {
    let root = tempfile::TempDir::new().unwrap();
    let mut cfg = Config::default();
    cfg.paths.data_dir = root.path().join("data").to_string_lossy().to_string();
    cfg.storage.prompts_dir = root.path().join("Documents/voice/input").to_string_lossy().to_string();
    let cfg = Arc::new(cfg);
    let paths = Arc::new(cfg.resolve_paths(&root.path().join("config.toml")));
    std::fs::create_dir_all(&paths.tmp_dir).unwrap();
    std::fs::create_dir_all(&paths.prompts_dir).unwrap();
    let db = Arc::new(Db::open(&paths.db_path).unwrap());
    let archive = ArchiveManager::new(cfg.clone(), paths.clone(), db.clone());
    let ms = 1_767_225_600_000u64;
    let id = "0195c1a0-1111-7222-8333-444455556666".to_string();
    db.insert_prompt_recording(&NewPrompt {
        id: id.clone(),
        kind: "dictation".into(),
        created_at_ms: ms,
        started_at_ms: ms,
        language: "en".into(),
        source_kind: "puck".into(),
        source_id: "puck-01".into(),
        target_client_id: None,
        target_zone: Some("mac".into()),
        activation: "button".into(),
    })
    .unwrap();
    (root, cfg, paths, db, archive, id, ms)
}

fn finalize_with_archive(db: &Db, archive: &ArchiveManager, id: &str, ms: u64, mono: &[f32]) {
    let assets = archive
        .write_stream_archive(id, ms, mono, None, false)
        .unwrap();
    let meta = assets.archive.clone();
    db.finalize_prompt(&FinalizeWrite {
        id: id.into(),
        status: PromptStatus::Ready,
        truncated: false,
        ended_at_ms: ms + 1000,
        duration_ms: 1000,
        delivery_status: DeliveryStatus::NotRequired,
        delivery_error: None,
        archive: Some(ArchiveRecord {
            source: meta.source,
            path_rel: meta.path_rel,
            codec: meta.codec,
            sample_rate: meta.sample_rate,
            channels: meta.channels,
            bits: meta.bits,
            duration_ms: meta.duration_ms,
            size_bytes: meta.size_bytes,
            sha256: meta.sha256,
        }),
        archive_mismatch: false,
        asr_audio_path: None,
        asr_model: None,
        asr_transcript_source: None,
        error_code: None,
        warnings_json: None,
        metadata_json: None,
        transcript: Some(TranscriptWrite {
            id: "0195c1b1-1111-7222-8333-444455556666".into(),
            prompt_id: id.into(),
            model: "mock".into(),
            language: "en".into(),
            text: "Open the file".into(),
            words: vec![],
            source: "final_pass".into(),
            created_at_ms: ms + 1000,
            updated_at_ms: ms + 1000,
        }),
        updated_at_ms: ms + 1000,
    })
    .unwrap();
}

fn write_flac(path: &std::path::Path, rate: u32, channels: u8, samples: &[i16]) {
    encode_pcm16_to_flac_file(
        &FlacEncodeSpec {
            sample_rate: rate,
            channels,
            bits_per_sample: 16,
        },
        samples,
        path,
        2,
    )
    .unwrap();
}

#[test]
fn client_upload_replaces_server_archive_file_and_metadata() {
    let (_root, _cfg, paths, db, archive, id, ms) = setup();
    let mono = vec![0.1f32; 16_000];
    finalize_with_archive(&db, &archive, &id, ms, &mono);
    let server_path = archive.path_archive(&id).unwrap();
    let (server_sha, _) = sha256_file(&server_path).unwrap();

    let upload = paths.tmp_dir.join("upload.flac");
    let samples: Vec<i16> = (0..48_000).map(|i| ((i % 3000) as i16) - 1500).collect();
    write_flac(&upload, 48_000, 1, &samples);
    let (upload_sha, upload_size) = sha256_file(&upload).unwrap();
    assert_ne!(server_sha, upload_sha);

    let out = archive
        .accept_upload_file(&id, &upload, Some(&upload_sha))
        .unwrap();
    assert!(out.replaced);
    assert!(!upload.exists());
    let final_path = archive.path_archive(&id).unwrap();
    assert_eq!(final_path, server_path);
    let (final_sha, final_size) = sha256_file(&final_path).unwrap();
    assert_eq!(final_sha, upload_sha);
    assert_eq!(final_size, upload_size);
    let rows = db.asset_rows(&id).unwrap().unwrap();
    assert_eq!(rows.archive_sha256.as_deref(), Some(upload_sha.as_str()));
    assert_eq!(rows.archive_sample_rate, Some(48_000));
    assert_eq!(rows.archive_source.as_deref(), Some("client_upload"));
}

#[test]
fn repair_pass_fixes_hash_mismatch() {
    let (_root, _cfg, paths, db, archive, id, ms) = setup();
    let mono = vec![0.0f32; 16_000];
    finalize_with_archive(&db, &archive, &id, ms, &mono);
    let path = archive.path_archive(&id).unwrap();
    // Overwrite archive file behind the DB's back.
    let samples: Vec<i16> = vec![1234; 8000];
    write_flac(&path, 16_000, 1, &samples);
    let (new_sha, new_size) = sha256_file(&path).unwrap();
    assert_eq!(archive.repair_archive_hashes(), 1);
    let rows = db.asset_rows(&id).unwrap().unwrap();
    assert_eq!(rows.archive_sha256.as_deref(), Some(new_sha.as_str()));
    assert_eq!(rows.archive_size_bytes, Some(new_size));
    assert_eq!(archive.repair_archive_hashes(), 0);
    let _ = paths;
}

#[test]
fn deleted_server_archive_is_restored_by_idempotent_upload() {
    let (_root, _cfg, paths, db, archive, id, ms) = setup();
    let mono = vec![0.05f32; 16_000];
    finalize_with_archive(&db, &archive, &id, ms, &mono);
    let path = archive.path_archive(&id).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let (sha, _) = sha256_file(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let upload = paths.tmp_dir.join("restore.flac");
    std::fs::write(&upload, &bytes).unwrap();
    let out = archive.accept_upload_file(&id, &upload, Some(&sha)).unwrap();
    assert!(out.replaced);
    assert!(path.exists());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    let _ = userdir::db_path(&paths, &path);
}
