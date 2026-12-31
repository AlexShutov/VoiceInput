mod common;

use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use voice_input_server::asr::supervisor::MlxSupervisor;
use voice_input_server::config::{Config, ResolvedPaths};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn supervisor_adopts_running_mlx_server_and_reports_status() {
    let client = reqwest::Client::new();
    let ok = client
        .get("http://127.0.0.1:8731/v1/models")
        .timeout(Duration::from_millis(1200))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    if !ok {
        eprintln!("SKIP supervisor test: mlx-audio server not reachable at 127.0.0.1:8731");
        return;
    }
    let tmp = TempDir::new().unwrap();
    let mut cfg = Config::default();
    cfg.paths.data_dir = tmp.path().to_string_lossy().to_string();
    cfg.asr.mlx_base_url = "http://127.0.0.1:8731".into();
    cfg.asr.mlx_health_interval_ms = 500;
    cfg.asr.mlx_warmup_on_start = true;
    cfg.server.port = 8720;
    let cfg = Arc::new(cfg);
    let paths = Arc::new(ResolvedPaths {
        config_path: tmp.path().join("config.toml"),
        data_dir: tmp.path().to_path_buf(),
        models_dir: tmp.path().join("models"),
        audio_dir: tmp.path().join("audio"),
        prompts_dir: tmp.path().join("Documents/voice/input"),
        tmp_dir: tmp.path().join("audio/tmp"),
        db_path: tmp.path().join("db.sqlite3"),
        log_dir: tmp.path().join("logs"),
        run_dir: tmp.path().join("run"),
        mlx_venv_dir: tmp.path().join("mlx-venv"),
        mlx_cache_dir: tmp.path().join("mlx-cache"),
        mlx_pid_file: tmp.path().join("run/mlx-audio.pid"),
        mlx_log_file: tmp.path().join("logs/mlx-audio.log"),
        server_lock_file: tmp.path().join("run/server.lock"),
    });
    for d in [
        &paths.log_dir,
        &paths.run_dir,
        &paths.models_dir,
        &paths.mlx_cache_dir,
    ] {
        std::fs::create_dir_all(d).unwrap();
    }
    let sup = MlxSupervisor::start(cfg, paths);
    let mut snap = sup.snapshot();
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        snap = sup.snapshot();
        if snap.ready && snap.model_loaded {
            break;
        }
    }
    assert!(
        snap.last_health_ms.is_some(),
        "supervisor never completed health check"
    );
    assert!(
        snap.model_loaded,
        "supervisor should detect loaded TinyASR model: {snap:?}"
    );
    assert!(snap.ready, "supervisor should report ready: {snap:?}");
    assert!(
        snap.pid.is_none(),
        "adopted external server should not be managed: {snap:?}"
    );
    assert!(snap.restarts == 0);
    // stopping supervisor must not kill adopted external server
    sup.stop().await;
    let still_up = client
        .get("http://127.0.0.1:8731/v1/models")
        .timeout(Duration::from_millis(1200))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false);
    assert!(
        still_up,
        "adopted external MLX server should stay alive after supervisor.stop"
    );
}
