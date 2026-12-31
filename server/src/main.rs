use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::fs::OpenOptions;
use std::net::{IpAddr, SocketAddr};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use voice_input_server::app::build_app_with;
use voice_input_server::asr::build_asr_service;
use voice_input_server::asr::supervisor::MlxSupervisor;
use voice_input_server::config::{
    Config, ResolvedPaths, default_config_path, load_config, load_or_create_config,
};
use voice_input_server::db::Db;
use voice_input_server::models::{fetch_models, load_manifest, manifest_path};
use voice_input_server::util::{free_disk_bytes, generate_token, now_ms, utc_date_string};

#[derive(Parser, Debug)]
#[command(
    name = "voice-input-server",
    version,
    about = "VoiceInput hub server (WS audio ingest, TinyASR/MLX, archive, HTTP API)"
)]
struct Cli {
    /// Path to config.toml (default: $VOICEINPUT_CONFIG or ~/Library/Application Support/VoiceInputServer/config.toml)
    #[arg(long, global = true)]
    config: Option<PathBuf>,
    /// Override data dir (same as VOICEINPUT_DATA_DIR)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Run the server (WS + HTTP on port 8720 by default)
    Serve(ServeArgs),
    /// Model pack manifest utilities (HF revision + SHA-256)
    Models {
        #[command(subcommand)]
        action: ModelsCmd,
    },
    /// Diagnostics: config, dirs, DB/FTS5, models manifest, MLX health
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Role tokens utilities
    Tokens {
        #[command(subcommand)]
        action: TokensCmd,
    },
    /// SQLite schema utilities
    Db {
        #[command(subcommand)]
        action: DbCmd,
    },
    /// Print version
    Version,
}

#[derive(clap::Args, Debug)]
struct ServeArgs {
    #[arg(long)]
    port: Option<u16>,
    #[arg(long)]
    bind: Option<String>,
}

#[derive(Subcommand, Debug)]
enum ModelsCmd {
    /// Download TinyASR pack from HF (streaming) and write models/manifest.json
    Fetch,
    /// Show current models/manifest.json
    List,
}

#[derive(Subcommand, Debug)]
enum TokensCmd {
    /// Generate fresh tokens and print them as JSON (does not touch config)
    Generate,
    /// Check whether config has all tokens set (values are not printed)
    Check,
}

#[derive(Subcommand, Debug)]
enum DbCmd {
    /// Apply migrations (idempotent)
    Migrate,
    /// Show DB stats
    Stats,
}

#[tokio::main]
async fn main() {
    let code = run().await.unwrap_or_else(|e| {
        eprintln!("error: {e:#}");
        1
    });
    if code != 0 {
        std::process::exit(code);
    }
}

async fn run() -> Result<i32> {
    let cli = Cli::parse();
    if let Some(d) = &cli.data_dir {
        unsafe {
            std::env::set_var("VOICEINPUT_DATA_DIR", d);
        }
    }
    let config_path = cli.config.clone().unwrap_or_else(default_config_path);
    match cli.command.unwrap_or(Commands::Serve(ServeArgs {
        port: None,
        bind: None,
    })) {
        Commands::Version => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
        Commands::Tokens { action } => match action {
            TokensCmd::Generate => {
                let v = json!({
                    "client_token": generate_token(),
                    "puck_token": generate_token(),
                    "hermes_token": generate_token(),
                });
                println!("{}", serde_json::to_string_pretty(&v)?);
                Ok(0)
            }
            TokensCmd::Check => {
                if !config_path.exists() {
                    println!(
                        "{}",
                        json!({"config_exists": false, "tokens_present": false})
                    );
                    return Ok(1);
                }
                let cfg = load_config(&config_path)?;
                let ok = !voice_input_server::util::tokens_missing(&cfg);
                println!("{}", json!({"config_exists": true, "tokens_present": ok}));
                Ok(if ok { 0 } else { 1 })
            }
        },
        Commands::Models { action } => match action {
            ModelsCmd::List => {
                let cfg = load_or_create_config(&config_path)?;
                let paths = cfg.resolve_paths(&config_path);
                match load_manifest(&paths)? {
                    Some(m) => println!("{}", serde_json::to_string_pretty(&m)?),
                    None => println!(
                        "{}",
                        json!({"manifest": null, "path": manifest_path(&paths).to_string_lossy()})
                    ),
                }
                Ok(0)
            }
            ModelsCmd::Fetch => {
                let cfg = load_or_create_config(&config_path)?;
                let paths = cfg.resolve_paths(&config_path);
                init_logging(&cfg, &paths)?;
                let m = fetch_models(&cfg, &paths).await?;
                tracing::info!(pack_sha256 = %m.pack_sha256, revision = %m.hf_revision, "model manifest written");
                println!("{}", serde_json::to_string_pretty(&m)?);
                Ok(0)
            }
        },
        Commands::Db { action } => match action {
            DbCmd::Migrate => {
                let cfg = load_or_create_config(&config_path)?;
                let paths = cfg.resolve_paths(&config_path);
                Config::ensure_dirs(&paths)?;
                let db = Db::open(&paths.db_path)?;
                let v = db.schema_version()?;
                println!(
                    "{}",
                    json!({"ok": true, "schema_version": v, "db_path": paths.db_path.to_string_lossy()})
                );
                Ok(0)
            }
            DbCmd::Stats => {
                let cfg = load_or_create_config(&config_path)?;
                let paths = cfg.resolve_paths(&config_path);
                Config::ensure_dirs(&paths)?;
                let db = Db::open(&paths.db_path)?;
                let stats = db.stats()?;
                println!("{}", serde_json::to_string_pretty(&stats)?);
                Ok(0)
            }
        },
        Commands::Doctor { json } => doctor(&config_path, cli.data_dir.is_some(), json).await,
        Commands::Serve(args) => serve(&config_path, args).await,
    }
}

fn init_logging(
    cfg: &Config,
    paths: &ResolvedPaths,
) -> Result<Option<tracing_appender::non_blocking::WorkerGuard>> {
    let filter = EnvFilter::try_new(&cfg.logging.level).unwrap_or_else(|_| EnvFilter::new("info"));
    if cfg.logging.file_enabled {
        std::fs::create_dir_all(&paths.log_dir)?;
        let appender = tracing_appender::rolling::daily(&paths.log_dir, "server.log");
        let (writer, guard) = tracing_appender::non_blocking(appender);
        tracing_subscriber::registry()
            .with(filter)
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(writer)
                    .with_ansi(false)
                    .with_target(false),
            )
            .try_init()
            .ok();
        Ok(Some(guard))
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer().with_ansi(false))
            .try_init()
            .ok();
        Ok(None)
    }
}

fn apply_serve_overrides(cfg: &mut Config, args: &ServeArgs) -> Result<()> {
    if let Some(p) = args.port {
        cfg.server.port = p;
    }
    if let Some(b) = &args.bind {
        cfg.server.bind = b.clone();
    }
    cfg.validate()
}

async fn serve(config_path: &Path, args: ServeArgs) -> Result<i32> {
    let mut cfg = load_or_create_config(config_path)?;
    apply_serve_overrides(&mut cfg, &args)?;
    let paths = cfg.resolve_paths(config_path);
    Config::ensure_dirs(&paths)?;
    let cfg = Arc::new(cfg);
    let paths = Arc::new(paths);
    let _log_guard = init_logging(&cfg, &paths)?;
    // Single instance lock
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&paths.server_lock_file)
        .with_context(|| format!("open lock {}", paths.server_lock_file.display()))?;
    let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        return Err(anyhow!(
            "another voice-input-server instance holds {}",
            paths.server_lock_file.display()
        ));
    }
    let supervisor = if cfg.asr.engine == "mlx_audio" {
        Some(MlxSupervisor::start(cfg.clone(), paths.clone()))
    } else {
        None
    };
    let asr = build_asr_service(&cfg, &paths, supervisor.clone());
    if supervisor.is_none() && cfg.asr.engine == "mlx_audio" {
        let _ = asr.load(&cfg.asr).await;
    }
    let running =
        build_app_with(cfg.clone(), paths.clone(), asr.clone(), supervisor.clone()).await?;
    let ip_str = match cfg.server.bind.as_str() {
        "localhost" => "127.0.0.1".to_string(),
        other => other.to_string(),
    };
    let ip: IpAddr = ip_str
        .parse()
        .with_context(|| format!("invalid server.bind {ip_str}"))?;
    let addr = SocketAddr::new(ip, cfg.server.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    tracing::info!(
        addr = %addr,
        version = env!("CARGO_PKG_VERSION"),
        engine = %cfg.asr.engine,
        model = %cfg.asr.mlx_model,
        data_dir = %paths.data_dir.display(),
        "voice-input-server listening"
    );
    let (sig_tx, mut sig_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        wait_for_signal().await;
        let _ = sig_tx.send(true);
    });
    let engine = running.engine.clone();
    let sup_for_stop = supervisor.clone();
    let (power_stop_tx, power_stop_rx) = tokio::sync::oneshot::channel::<()>();
    let power_cfg = cfg.clone();
    let power_engine = running.engine.clone();
    let power_task = tokio::spawn(async move {
        voice_input_server::power::run_power_manager(power_cfg, power_engine, power_stop_rx).await;
    });
    let make_service = running
        .router
        .into_make_service_with_connect_info::<SocketAddr>();
    let mut sig_rx_serve = sig_rx.clone();
    let serve_fut = async move {
        axum::serve(listener, make_service)
            .with_graceful_shutdown(async move {
                let _ = sig_rx_serve.changed().await;
            })
            .await
    };
    tokio::pin!(serve_fut);
    let res: Result<(), std::io::Error> = tokio::select! {
        r = &mut serve_fut => r,
        _ = sig_rx.changed() => {
            tracing::info!("shutdown signal received");
            engine.shutdown().await;
            let _ = tokio::time::timeout(Duration::from_millis(500), &mut serve_fut).await;
            if let Some(sup) = sup_for_stop {
                sup.stop().await;
            }
            Ok(())
        }
    };
    let _ = power_stop_tx.send(());
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), power_task).await;
    match res {
        Ok(()) => Ok(0),
        Err(e) => {
            tracing::error!(error = %e, "server loop error");
            Err(anyhow!("server error: {e}"))
        }
    }
}

async fn wait_for_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        let mut sigint = signal(SignalKind::interrupt()).ok();
        match (&mut sigterm, &mut sigint) {
            (Some(t), Some(i)) => {
                tokio::select! {
                    _ = t.recv() => {},
                    _ = i.recv() => {},
                }
            }
            (Some(t), None) => {
                t.recv().await;
            }
            (None, Some(i)) => {
                i.recv().await;
            }
            (None, None) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn doctor(config_path: &Path, data_dir_overridden: bool, as_json: bool) -> Result<i32> {
    let _ = data_dir_overridden;
    let config_exists = config_path.exists();
    let mut report = serde_json::Map::new();
    report.insert("config_path".into(), json!(config_path.to_string_lossy()));
    report.insert("config_exists".into(), json!(config_exists));
    let mut critical_ok = true;
    let mut config_valid = true;
    let cfg = if config_exists {
        match load_config(config_path) {
            Ok(c) => c,
            Err(e) => {
                config_valid = false;
                report.insert("config_valid".into(), json!(false));
                report.insert("config_error".into(), json!(e.to_string()));
                critical_ok = false;
                Config::default()
            }
        }
    } else {
        load_or_create_config(config_path)?
    };
    report.insert("config_valid".into(), json!(config_valid));
    let paths = cfg.resolve_paths(config_path);
    let dirs_ok = Config::ensure_dirs(&paths).is_ok()
        && OpenOptions::new()
            .create(true)
            .truncate(false)
            .append(true)
            .open(paths.log_dir.join(".write_test"))
            .is_ok();
    report.insert("data_dir".into(), json!(paths.data_dir.to_string_lossy()));
    report.insert("data_dir_writable".into(), json!(dirs_ok));
    if !dirs_ok {
        critical_ok = false;
    }
    report.insert(
        "tokens_present".into(),
        json!(!voice_input_server::util::tokens_missing(&cfg)),
    );
    let db_res = Db::open(&paths.db_path);
    match &db_res {
        Ok(db) => {
            report.insert("db_ok".into(), json!(true));
            report.insert(
                "db_schema_version".into(),
                json!(db.schema_version().unwrap_or(0)),
            );
            report.insert("db_path".into(), json!(paths.db_path.to_string_lossy()));
        }
        Err(e) => {
            report.insert("db_ok".into(), json!(false));
            report.insert("db_error".into(), json!(e.to_string()));
            critical_ok = false;
        }
    }
    let fts_ok = rusqlite::Connection::open_in_memory()
        .and_then(|c| c.execute_batch("CREATE VIRTUAL TABLE temp.fts_check USING fts5(text, tokenize='unicode61 remove_diacritics 2');"))
        .is_ok();
    report.insert("fts5_ok".into(), json!(fts_ok));
    if !fts_ok {
        critical_ok = false;
    }
    match load_manifest(&paths) {
        Ok(Some(m)) => {
            report.insert("models_manifest_ok".into(), json!(true));
            report.insert("models_manifest".into(), json!(m));
            report.insert(
                "models_manifest_path".into(),
                json!(manifest_path(&paths).to_string_lossy()),
            );
        }
        Ok(None) => {
            report.insert("models_manifest_ok".into(), json!(false));
            report.insert(
                "models_manifest_error".into(),
                json!("manifest.json not found (run models fetch)"),
            );
        }
        Err(e) => {
            report.insert("models_manifest_ok".into(), json!(false));
            report.insert("models_manifest_error".into(), json!(e.to_string()));
        }
    }
    // MLX server health
    let client = reqwest::Client::new();
    let models_url = format!("{}/v1/models", cfg.asr.mlx_base_url.trim_end_matches('/'));
    match client
        .get(&models_url)
        .timeout(Duration::from_millis(1500))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => {
            let v: serde_json::Value = r.json().await.unwrap_or_default();
            let ids: Vec<String> = v
                .get("data")
                .and_then(|d| d.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            report.insert("mlx_reachable".into(), json!(true));
            report.insert("mlx_models".into(), json!(ids));
            report.insert(
                "mlx_model_loaded".into(),
                json!(ids.iter().any(|i| i == &cfg.asr.mlx_model)),
            );
        }
        Ok(r) => {
            report.insert("mlx_reachable".into(), json!(false));
            report.insert("mlx_error".into(), json!(format!("HTTP {}", r.status())));
        }
        Err(e) => {
            report.insert("mlx_reachable".into(), json!(false));
            report.insert("mlx_error".into(), json!(e.to_string()));
        }
    }
    report.insert(
        "free_disk_mb".into(),
        json!(free_disk_bytes(&paths.audio_dir).map(|b| b / (1024 * 1024))),
    );
    report.insert("platform".into(), json!("macos"));
    report.insert("checked_at_utc".into(), json!(utc_date_string(now_ms())));
    let value = serde_json::Value::Object(report);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        println!("VoiceInput doctor: {}", config_path.display());
        print_json_lines(&value, "");
    }
    Ok(if critical_ok { 0 } else { 1 })
}

fn print_json_lines(v: &serde_json::Value, indent: &str) {
    match v {
        serde_json::Value::Object(map) => {
            for (k, val) in map {
                match val {
                    serde_json::Value::Object(_) | serde_json::Value::Array(_) => {
                        println!("{indent}{k}:");
                        print_json_lines(val, &format!("{indent}  "));
                    }
                    other => println!("{indent}{k}: {other}"),
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                println!(
                    "{indent}- {}",
                    serde_json::to_string(item).unwrap_or_default()
                );
            }
        }
        other => println!("{indent}{other}"),
    }
}
