use crate::config::{Config, ResolvedPaths};
use crate::util::{atomic_write, now_ms};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{Notify, mpsc};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SupervisorSnapshot {
    pub ready: bool,
    pub model_loaded: bool,
    pub pid: Option<u32>,
    pub restarts: u32,
    pub last_error: Option<String>,
    pub rss_bytes: Option<u64>,
    pub managed: bool,
    pub warmup_in_progress: bool,
    pub last_health_ms: Option<u64>,
}

pub struct MlxSupervisor {
    status: Arc<Mutex<SupervisorSnapshot>>,
    shutdown: Arc<Notify>,
    handle: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl MlxSupervisor {
    pub fn start(cfg: Arc<Config>, paths: Arc<ResolvedPaths>) -> Arc<Self> {
        let sup = Arc::new(Self {
            status: Arc::new(Mutex::new(SupervisorSnapshot::default())),
            shutdown: Arc::new(Notify::new()),
            handle: Mutex::new(None),
        });
        let status = sup.status.clone();
        let shutdown = sup.shutdown.clone();
        let handle = tokio::spawn(async move {
            run_supervisor(cfg, paths, status, shutdown).await;
        });
        if let Ok(mut h) = sup.handle.lock() {
            *h = Some(handle);
        }
        sup
    }

    pub fn snapshot(&self) -> SupervisorSnapshot {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub async fn stop(&self) {
        self.shutdown.notify_waiters();
        let handle = self.handle.lock().ok().and_then(|mut h| h.take());
        if let Some(h) = handle {
            let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
        }
    }
}

fn update(status: &Arc<Mutex<SupervisorSnapshot>>, f: impl FnOnce(&mut SupervisorSnapshot)) {
    if let Ok(mut s) = status.lock() {
        f(&mut s);
    }
}

pub fn parse_base_url(url: &str) -> (String, u16) {
    let without_scheme = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(url);
    let host_port = without_scheme.split('/').next().unwrap_or("127.0.0.1:8731");
    match host_port.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().unwrap_or(8731)),
        None => (host_port.to_string(), 8731),
    }
}

async fn fetch_models(
    client: &reqwest::Client,
    base: &str,
    timeout_ms: u64,
) -> Result<Vec<String>, String> {
    let url = format!("{}/v1/models", base.trim_end_matches('/'));
    let resp = client
        .get(&url)
        .timeout(Duration::from_millis(timeout_ms.clamp(200, 5000)))
        .send()
        .await
        .map_err(|e| format!("health check failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("health check HTTP {}", resp.status()));
    }
    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("health parse: {e}"))?;
    let ids = v
        .get("data")
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(|s| s.to_string()))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(ids)
}

async fn warmup_model(
    client: &reqwest::Client,
    base: &str,
    model: &str,
    timeout_ms: u64,
    tx: mpsc::Sender<Result<(), String>>,
) {
    let url = format!("{}/v1/models", base.trim_end_matches('/'));
    let res = client
        .post(&url)
        .query(&[("model_name", model)])
        .timeout(Duration::from_millis(timeout_ms))
        .send()
        .await;
    let out = match res {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => Err(format!("warmup HTTP {}", r.status())),
        Err(e) => Err(format!("warmup failed: {e}")),
    };
    let _ = tx.send(out).await;
}

async fn discover_external_pid(host: &str, port: u16) -> Option<u32> {
    let out = Command::new("lsof")
        .args([
            "-nP",
            "-iTCP",
            &format!("{host}:{port}"),
            "-sTCP:LISTEN",
            "-t",
        ])
        .output()
        .await
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .find_map(|line| line.trim().parse::<u32>().ok())
}

async fn read_rss(pid: u32) -> Option<u64> {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .await
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    s.trim().parse::<u64>().ok().map(|kb| kb * 1024)
}

fn spawn_mlx_process(
    cfg: &Config,
    paths: &ResolvedPaths,
) -> Result<(Child, u32, std::fs::File), String> {
    let (host, port) = parse_base_url(&cfg.asr.mlx_base_url);
    let python = paths.mlx_venv_dir.join("bin").join("python");
    let python = if python.exists() {
        python.to_string_lossy().to_string()
    } else {
        "python3".to_string()
    };
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&paths.mlx_log_file)
        .map_err(|e| format!("open mlx log: {e}"))?;
    let log_err = log
        .try_clone()
        .map_err(|e| format!("clone log file: {e}"))?;
    let mut cmd = Command::new(&python);
    cmd.arg("-m")
        .arg("mlx_audio.server")
        .arg("--host")
        .arg(&host)
        .arg("--port")
        .arg(port.to_string())
        .arg("--log-dir")
        .arg(&paths.log_dir)
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err))
        .stdin(Stdio::null());
    cmd.env("HF_HOME", &paths.mlx_cache_dir);
    cmd.env("HF_HUB_CACHE", paths.mlx_cache_dir.join("hub"));
    cmd.env("MLX_AUDIO_MAX_LOADED_MODELS", "1");
    cmd.env("PYTHONUNBUFFERED", "1");
    let child = cmd
        .spawn()
        .map_err(|e| format!("spawn mlx-audio.server: {e}"))?;
    let pid = child.id().unwrap_or(0);
    Ok((
        child,
        pid,
        std::fs::File::open(&paths.mlx_log_file)
            .unwrap_or_else(|_| std::fs::File::open("/dev/null").expect("devnull")),
    ))
}

async fn run_supervisor(
    cfg: Arc<Config>,
    paths: Arc<ResolvedPaths>,
    status: Arc<Mutex<SupervisorSnapshot>>,
    shutdown: Arc<Notify>,
) {
    let client = reqwest::Client::new();
    let base = cfg.asr.mlx_base_url.clone();
    let model = cfg.asr.mlx_model.clone();
    let interval_ms = cfg.asr.mlx_health_interval_ms.clamp(500, 10_000);
    let base_backoff = cfg.asr.mlx_restart_backoff_ms.max(200);
    let max_backoff = 30_000u64;
    let mut interval = tokio::time::interval(Duration::from_millis(interval_ms));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut child: Option<Child> = None;
    let mut pid: Option<u32> = None;
    let mut failures: u32 = 0;
    let mut warming = false;
    let mut next_restart: Option<tokio::time::Instant> = None;
    let mut backoff_ms = base_backoff;
    let mut spawn_count: u32 = 0;
    let mut spawn_times: VecDeque<tokio::time::Instant> = VecDeque::new();
    let mut stable_since: Option<tokio::time::Instant> = None;
    let (warm_tx, mut warm_rx) = mpsc::channel::<Result<(), String>>(4);

    // Initial probe: reuse an already running mlx-audio.server if healthy; otherwise spawn.
    if fetch_models(&client, &base, 800).await.is_ok() {
        let (host, port) = parse_base_url(&base);
        let adopted_pid = discover_external_pid(&host, port).await;
        pid = adopted_pid;
        update(&status, |s| {
            s.managed = false;
            s.pid = adopted_pid;
            s.last_health_ms = Some(now_ms());
        });
    } else {
        match spawn_mlx_process(&cfg, &paths) {
            Ok((ch, p, _)) => {
                spawn_count += 1;
                spawn_times.push_back(tokio::time::Instant::now());
                child = Some(ch);
                pid = Some(p);
                let _ = atomic_write(&paths.mlx_pid_file, p.to_string().as_bytes(), 0o644);
                update(&status, |s| {
                    s.managed = true;
                    s.pid = Some(p);
                });
                tracing::info!(pid = p, "spawned mlx-audio.server");
            }
            Err(e) => {
                update(&status, |s| s.last_error = Some(e.clone()));
                tracing::warn!(error = %e, "failed to spawn mlx-audio.server");
                next_restart =
                    Some(tokio::time::Instant::now() + Duration::from_millis(backoff_ms));
            }
        }
    }

    loop {
        tokio::select! {
            _ = interval.tick() => {
                // reap exited child
                if let Some(ch) = child.as_mut() {
                    match ch.try_wait() {
                        Ok(Some(st)) => {
                            tracing::warn!(status = %st, "mlx-audio.server exited");
                            child = None;
                            pid = None;
                            warming = false;
                            update(&status, |s| {
                                s.ready = false;
                                s.model_loaded = false;
                                s.pid = None;
                                s.warmup_in_progress = false;
                                s.last_error = Some(format!("mlx-audio exited: {st}"));
                            });
                            let _ = std::fs::remove_file(&paths.mlx_pid_file);
                            schedule_restart(&mut next_restart, &mut backoff_ms, base_backoff, max_backoff);
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::warn!(error = %e, "try_wait mlx-audio failed");
                        }
                    }
                }

                // health check
                let health = fetch_models(&client, &base, 1500).await;
                match health {
                    Ok(ids) => {
                        failures = 0;
                        let loaded = ids.iter().any(|id| id == &model);
                        if stable_since.is_none() {
                            stable_since = Some(tokio::time::Instant::now());
                        } else if stable_since.map(|t| t.elapsed().as_secs() >= 60).unwrap_or(false) {
                            backoff_ms = base_backoff;
                        }
                        update(&status, |s| {
                            s.last_health_ms = Some(now_ms());
                            s.model_loaded = loaded;
                            s.pid = pid;
                        });
                        if loaded {
                            warming = false;
                            update(&status, |s| {
                                s.ready = true;
                                s.warmup_in_progress = false;
                            });
                        } else {
                            update(&status, |s| s.ready = false);
                            if cfg.asr.mlx_warmup_on_start && !warming {
                                warming = true;
                                update(&status, |s| s.warmup_in_progress = true);
                                let client2 = client.clone();
                                let base2 = base.clone();
                                let model2 = model.clone();
                                let timeout = cfg.asr.mlx_request_timeout_ms;
                                let tx = warm_tx.clone();
                                tokio::spawn(async move {
                                    warmup_model(&client2, &base2, &model2, timeout, tx).await;
                                });
                                tracing::info!(model = %model, "warming up mlx-audio model");
                            }
                        }
                    }
                    Err(e) => {
                        if !warming {
                            failures += 1;
                            if failures >= 3 {
                                update(&status, |s| {
                                    s.ready = false;
                                    s.model_loaded = false;
                                    s.last_error = Some(e.clone());
                                });
                                if child.is_some() {
                                    if let Some(mut ch) = child.take() {
                                        let _ = terminate_child(&mut ch).await;
                                    }
                                    pid = None;
                                    update(&status, |s| s.pid = None);
                                    let _ = std::fs::remove_file(&paths.mlx_pid_file);
                                    schedule_restart(&mut next_restart, &mut backoff_ms, base_backoff, max_backoff);
                                } else if next_restart.is_none() {
                                    schedule_restart(&mut next_restart, &mut backoff_ms, base_backoff, max_backoff);
                                }
                            } else if failures == 1 {
                                update(&status, |s| s.last_health_ms = Some(now_ms()));
                            }
                        }
                    }
                }

                // RSS update (throttled)
                if let Some(p) = pid
                    && let Some(rss) = read_rss(p).await {
                        update(&status, |s| s.rss_bytes = Some(rss));
                    }

                // restart when due
                if let Some(due) = next_restart
                    && tokio::time::Instant::now() >= due && !warming {
                        if child.is_none() {
                            // restart-loop protection
                            let now = tokio::time::Instant::now();
                            while let Some(front) = spawn_times.front() {
                                if now.duration_since(*front).as_secs() > 600 {
                                    spawn_times.pop_front();
                                } else {
                                    break;
                                }
                            }
                            let limit = cfg.asr.mlx_max_restarts_per_10min.max(1);
                            if spawn_times.len() as u32 >= limit {
                                backoff_ms = max_backoff;
                                update(&status, |s| {
                                    if s.last_error.is_none() {
                                        s.last_error = Some("restart loop protection engaged".into());
                                    }
                                });
                            }
                            match spawn_mlx_process(&cfg, &paths) {
                                Ok((ch, p, _)) => {
                                    child = Some(ch);
                                    pid = Some(p);
                                    spawn_count += 1;
                                    spawn_times.push_back(now);
                                    let _ = atomic_write(&paths.mlx_pid_file, p.to_string().as_bytes(), 0o644);
                                    let count = spawn_count.saturating_sub(1);
                                    update(&status, |s| {
                                        s.managed = true;
                                        s.pid = Some(p);
                                        s.restarts = count;
                                        s.ready = false;
                                        s.model_loaded = false;
                                        s.warmup_in_progress = false;
                                    });
                                    tracing::info!(pid = p, restarts = count, "restarted mlx-audio.server");
                                    next_restart = None;
                                    failures = 0;
                                    stable_since = None;
                                }
                                Err(e) => {
                                    update(&status, |s| s.last_error = Some(e.clone()));
                                    backoff_ms = (backoff_ms * 2).min(max_backoff);
                                    next_restart = Some(now + Duration::from_millis(backoff_ms));
                                }
                            }
                        } else {
                            next_restart = None;
                        }
                    }
            }
            Some(res) = warm_rx.recv() => {
                warming = false;
                match res {
                    Ok(()) => {
                        update(&status, |s| {
                            s.warmup_in_progress = false;
                            s.last_error = None;
                        });
                        tracing::info!("mlx-audio model warmup finished");
                    }
                    Err(e) => {
                        update(&status, |s| {
                            s.warmup_in_progress = false;
                            s.last_error = Some(e.clone());
                        });
                        tracing::warn!(error = %e, "mlx-audio model warmup failed");
                    }
                }
            }
            _ = shutdown.notified() => {
                break;
            }
        }
    }

    if let Some(mut ch) = child.take() {
        let _ = terminate_child(&mut ch).await;
    }
    let _ = std::fs::remove_file(&paths.mlx_pid_file);
    update(&status, |s| {
        s.ready = false;
        s.pid = None;
    });
}

fn schedule_restart(
    next_restart: &mut Option<tokio::time::Instant>,
    backoff_ms: &mut u64,
    base: u64,
    max: u64,
) {
    let delay = (*backoff_ms).max(base).min(max);
    *next_restart = Some(tokio::time::Instant::now() + Duration::from_millis(delay));
    *backoff_ms = (delay * 2).min(max);
}

async fn terminate_child(ch: &mut Child) -> Result<(), String> {
    if let Some(p) = ch.id() {
        unsafe {
            libc::kill(p as i32, libc::SIGTERM);
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            match ch.try_wait() {
                Ok(Some(_)) => return Ok(()),
                Ok(None) => {
                    if tokio::time::Instant::now() >= deadline {
                        let _ = ch.start_kill();
                        let _ = ch.wait().await;
                        return Ok(());
                    }
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_urls() {
        assert_eq!(
            parse_base_url("http://127.0.0.1:8731"),
            ("127.0.0.1".into(), 8731)
        );
        assert_eq!(
            parse_base_url("http://localhost:9000/foo"),
            ("localhost".into(), 9000)
        );
        assert_eq!(parse_base_url("127.0.0.1"), ("127.0.0.1".into(), 8731));
    }

    #[test]
    fn backoff_grows_and_caps() {
        let mut next = None;
        let mut backoff = 1000;
        schedule_restart(&mut next, &mut backoff, 1000, 30_000);
        assert!(next.is_some());
        assert_eq!(backoff, 2000);
        for _ in 0..10 {
            schedule_restart(&mut next, &mut backoff, 1000, 30_000);
        }
        assert_eq!(backoff, 30_000);
    }
}
