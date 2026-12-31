use crate::archive::ArchiveManager;
use crate::asr::AsrService;
use crate::asr::supervisor::MlxSupervisor;
use crate::config::{Config, ResolvedPaths};
use crate::db::Db;
use crate::engine::EngineHandle;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug)]
pub struct RateLimiter {
    windows: Mutex<HashMap<String, (u64, u32)>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// Returns true if allowed (increments counter within current fixed 60s window).
    pub fn allow(&self, key: &str, limit: u32, now_ms: u64) -> bool {
        let window = now_ms / 60_000;
        let mut map = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let entry = map.entry(key.to_string()).or_insert((window, 0));
        if entry.0 != window {
            *entry = (window, 0);
        }
        if entry.1 >= limit {
            return false;
        }
        entry.1 += 1;
        true
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct AppState {
    pub cfg: Arc<Config>,
    pub paths: Arc<ResolvedPaths>,
    pub db: Arc<Db>,
    pub archive: Arc<ArchiveManager>,
    pub asr: Arc<AsrService>,
    pub engine: EngineHandle,
    pub supervisor: Option<Arc<MlxSupervisor>>,
    pub started: Instant,
    pub version: String,
    pub rate_limiter: Arc<RateLimiter>,
}
