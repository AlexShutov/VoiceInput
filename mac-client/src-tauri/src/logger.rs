use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::{Local, Utc};
use serde::Serialize;

const MAX_RECENT: usize = 200;
const KEEP_FILES: usize = 7;

#[derive(Debug, Clone, Serialize)]
pub struct LogEvent {
    pub ts_ms: i64,
    pub level: String,
    pub event: String,
    pub message: String,
}

struct LoggerState {
    dir: PathBuf,
    current_day: String,
    level: LogLevel,
    recent: VecDeque<LogEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "debug" => Self::Debug,
            "warn" | "warning" => Self::Warn,
            "error" => Self::Error,
            _ => Self::Info,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }

    fn enabled(self, configured: LogLevel) -> bool {
        let rank = |l: LogLevel| match l {
            LogLevel::Debug => 0,
            LogLevel::Info => 1,
            LogLevel::Warn => 2,
            LogLevel::Error => 3,
        };
        rank(self) >= rank(configured)
    }
}

static LOGGER: OnceLock<Mutex<LoggerState>> = OnceLock::new();

pub fn init(dir: &Path, level: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("create_dir_all {}: {e}", dir.display()))?;
    let today = Local::now().format("%Y-%m-%d").to_string();
    rotate_if_needed(dir, &today);
    prune_old_logs(dir);
    let state = LoggerState {
        dir: dir.to_path_buf(),
        current_day: today,
        level: LogLevel::parse(level),
        recent: VecDeque::with_capacity(MAX_RECENT),
    };
    if LOGGER.set(Mutex::new(state)).is_err() {
        if let Some(lock) = LOGGER.get() {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.dir = dir.to_path_buf();
            guard.level = LogLevel::parse(level);
            guard.current_day = Local::now().format("%Y-%m-%d").to_string();
            rotate_if_needed(dir, &guard.current_day);
        }
    }
    Ok(())
}

pub fn set_level(level: &str) {
    if let Some(lock) = LOGGER.get() {
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.level = LogLevel::parse(level);
    }
}

pub fn log(level: LogLevel, event: &str, message: impl Into<String>) {
    let message = message.into();
    let now = Utc::now();
    let ts_ms = now.timestamp_millis();
    let sanitized = sanitize(&message);
    let entry = LogEvent {
        ts_ms,
        level: level.as_str().to_string(),
        event: event.to_string(),
        message: sanitized.clone(),
    };
    if let Some(lock) = LOGGER.get() {
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !level.enabled(guard.level) && level != LogLevel::Error {
            // error всегда пишем
        }
        if guard.recent.len() == MAX_RECENT {
            guard.recent.pop_front();
        }
        guard.recent.push_back(entry);
        if level.enabled(guard.level) {
            let today = Local::now().format("%Y-%m-%d").to_string();
            if today != guard.current_day {
                rotate_if_needed(&guard.dir, &today);
                guard.current_day = today;
                prune_old_logs(&guard.dir);
            }
            let line = format!(
                "{} {} event={} {}\n",
                now.format("%Y-%m-%dT%H:%M:%S%.3fZ"),
                level.as_str(),
                event,
                sanitized
            );
            let path = guard.dir.join("mac-client.log");
            if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
                let _ = file.write_all(line.as_bytes());
            }
        }
    }
}

pub fn info(event: &str, message: impl Into<String>) {
    log(LogLevel::Info, event, message);
}

pub fn warn(event: &str, message: impl Into<String>) {
    log(LogLevel::Warn, event, message);
}

pub fn error(event: &str, message: impl Into<String>) {
    log(LogLevel::Error, event, message);
}

pub fn debug(event: &str, message: impl Into<String>) {
    log(LogLevel::Debug, event, message);
}

pub fn recent(limit: usize) -> Vec<LogEvent> {
    let Some(lock) = LOGGER.get() else {
        return Vec::new();
    };
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let take = limit.min(guard.recent.len());
    guard
        .recent
        .iter()
        .skip(guard.recent.len() - take)
        .cloned()
        .collect()
}

/// Убирает переводы строк и управляющие символы, чтобы лог оставался построчным.
fn sanitize(message: &str) -> String {
    message
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn rotate_if_needed(dir: &Path, today: &str) {
    let live = dir.join("mac-client.log");
    if live.exists() {
        let meta = fs::metadata(&live).ok();
        let modified_day = meta.and_then(|m| m.modified().ok()).map(|t| {
            chrono::DateTime::<Local>::from(t)
                .format("%Y-%m-%d")
                .to_string()
        });
        if let Some(day) = modified_day {
            if day != today {
                let rotated = dir.join(format!("mac-client.{day}.log"));
                let _ = fs::rename(&live, rotated);
            }
        }
    }
}

fn prune_old_logs(dir: &Path) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut rotated: Vec<(String, PathBuf)> = Vec::new();
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if let Some(rest) = name.strip_prefix("mac-client.") {
            if rest != "log" && rest.ends_with(".log") {
                rotated.push((name, entry.path()));
            }
        }
    }
    rotated.sort();
    while rotated.len() > KEEP_FILES {
        let (_, path) = rotated.remove(0);
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_removes_newlines() {
        assert_eq!(sanitize("a\nb\r c\t"), "a b  c");
    }

    #[test]
    fn log_level_order() {
        assert!(LogLevel::Error.enabled(LogLevel::Info));
        assert!(LogLevel::Info.enabled(LogLevel::Info));
        assert!(!LogLevel::Debug.enabled(LogLevel::Info));
        assert!(LogLevel::Debug.enabled(LogLevel::Debug));
    }

    #[test]
    fn init_and_log_work() {
        let dir =
            std::env::temp_dir().join(format!("voiceinput-log-test-{}", uuid::Uuid::new_v4()));
        init(&dir, "info").expect("init");
        info("test.event", "hello token=***\nline2");
        let events = recent(5);
        assert!(events.iter().any(|e| e.event == "test.event"));
        let text = fs::read_to_string(dir.join("mac-client.log")).expect("read log");
        assert!(text.contains("event=test.event"));
        assert!(!text.contains('\n',) || text.lines().count() >= 1);
        let _ = fs::remove_dir_all(dir);
    }
}
