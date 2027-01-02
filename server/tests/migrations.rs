use rusqlite::{Connection, params};
use voice_input_server::db::{Db, migrations};
use std::path::PathBuf;

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("voiceinput_migrations_{}_{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("hub.db")
}

#[test]
fn v1_fixture_migrates_to_v2_and_keeps_rows() {
    let path = temp_db("v1_to_v2");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(migrations::INIT_001).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations(version, applied_at_ms) VALUES(1, 1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO pucks(device_id,name,zone,first_seen_ms,last_seen_ms) VALUES('puck-01','Desk','mac',1,1)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO clients(client_id,name,os,zone,first_seen_ms,last_seen_ms) VALUES('7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10','Mac','macos','mac',1,1)",
            [],
        )
        .unwrap();
    }
    let db = Db::open(&path).expect("migrate v1 to v2");
    assert_eq!(db.schema_version().unwrap(), migrations::LATEST_VERSION);
    assert!(path.with_extension("bak.v1").exists(), "backup before migration");
    let conn = Connection::open(&path).unwrap();
    let row: (String, Option<String>, i64, i64) = conn
        .query_row(
            "SELECT name, selected_client_id, lock_revision, archive_revision FROM pucks WHERE device_id='puck-01'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(row.0, "Desk");
    assert_eq!(row.1, None);
    assert_eq!(row.2, 0);
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM clients WHERE client_id='7c0a1f52-8e0c-4a51-9d66-0f4c1c9b1a10'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    let layout: String = conn
        .query_row("SELECT value_json FROM settings WHERE key='layout_migrated'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(layout, "false");
    // Re-running is a no-op at the current version.
    let db2 = Db::open(&path).unwrap();
    assert_eq!(db2.schema_version().unwrap(), migrations::LATEST_VERSION);
}

#[test]
fn newer_schema_is_refused() {
    let path = temp_db("newer");
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(migrations::INIT_001).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations(version, applied_at_ms) VALUES(999, 1)",
            [],
        )
        .unwrap();
    }
    let err = Db::open(&path).err().expect("must refuse newer schema");
    assert!(err.to_string().contains("newer"), "{err}");
}

#[test]
fn in_memory_db_migrates_to_latest() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), migrations::LATEST_VERSION);
    let _ = params![];
}
