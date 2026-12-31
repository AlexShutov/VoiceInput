use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const APP_ID: &str = "com.alex.voiceinput.mac";
pub const CONFIG_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ClientConfig {
    pub version: u32,
    pub client_id: String,
    pub name: String,
    pub zone: String,
    pub server: ServerConfig,
    pub ui: UiConfig,
    pub hotkey: HotkeyConfig,
    pub capture: CaptureConfig,
    pub injection: InjectionConfig,
    pub language: LanguageConfig,
    pub logging: LoggingConfig,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            client_id: Uuid::new_v4().to_string(),
            name: default_client_name(),
            zone: "mac".to_string(),
            server: ServerConfig::default(),
            ui: UiConfig::default(),
            hotkey: HotkeyConfig::default(),
            capture: CaptureConfig::default(),
            injection: InjectionConfig::default(),
            language: LanguageConfig::default(),
            logging: LoggingConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ServerConfig {
    pub ws_url: String,
    pub http_base: String,
    pub client_token: String,
    pub discover_mdns: bool,
    pub connect_timeout_ms: u64,
}

impl<'de> Deserialize<'de> for ServerConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        struct Raw {
            ws_url: Option<String>,
            http_base: Option<String>,
            client_token: Option<String>,
            discover_mdns: Option<bool>,
            connect_timeout_ms: Option<u64>,
        }
        let raw = Raw::deserialize(deserializer)?;
        let defaults = ServerConfig::default();
        let ws_url = raw.ws_url.unwrap_or(defaults.ws_url);
        let http_base = raw
            .http_base
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| http_base_from_ws(&ws_url));
        Ok(ServerConfig {
            ws_url,
            http_base,
            client_token: raw.client_token.unwrap_or(defaults.client_token),
            discover_mdns: raw.discover_mdns.unwrap_or(defaults.discover_mdns),
            connect_timeout_ms: raw
                .connect_timeout_ms
                .unwrap_or(defaults.connect_timeout_ms),
        })
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            ws_url: "ws://127.0.0.1:8720/ws/client".to_string(),
            http_base: "http://127.0.0.1:8720".to_string(),
            client_token: "REPLACE_ME".to_string(),
            discover_mdns: true,
            connect_timeout_ms: 3000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UiConfig {
    pub show_in_dock: bool,
    pub launch_at_login: bool,
    pub menu_bar_icon: bool,
    pub hud_toast_on_target_change: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            show_in_dock: true,
            launch_at_login: true,
            menu_bar_icon: true,
            hud_toast_on_target_change: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HotkeyConfig {
    pub enabled: bool,
    pub keycode: u16,
    pub is_modifier: bool,
    pub side: Option<String>,
    pub label: String,
    pub mode: String,
    pub hold_threshold_ms: u32,
    pub double_tap_ms: u32,
    pub esc_cancels: bool,
    #[serde(default)]
    pub modifiers: u32,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            keycode: 61,
            is_modifier: true,
            side: Some("right".to_string()),
            label: "Правый Option".to_string(),
            mode: "both".to_string(),
            hold_threshold_ms: 200,
            double_tap_ms: 350,
            esc_cancels: true,
            modifiers: 0,
        }
    }
}

impl HotkeyConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.mode = match cfg.mode.as_str() {
            "hold" | "tap" | "both" => cfg.mode.clone(),
            _ => "both".to_string(),
        };
        if cfg.hold_threshold_ms == 0 {
            cfg.hold_threshold_ms = 200;
        }
        cfg.hold_threshold_ms = cfg.hold_threshold_ms.clamp(40, 2000);
        if cfg.double_tap_ms == 0 {
            cfg.double_tap_ms = 350;
        }
        cfg.double_tap_ms = cfg.double_tap_ms.clamp(120, 1500);
        cfg
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CaptureConfig {
    pub device_id: Option<String>,
    pub mic_warm_policy: String,
    pub pre_roll_ms: u32,
    pub archive_ring_ms: u32,
    pub archive_upload_enabled: bool,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            device_id: None,
            mic_warm_policy: "ac_only".to_string(),
            pre_roll_ms: 250,
            archive_ring_ms: 330_000,
            archive_upload_enabled: true,
        }
    }
}

impl CaptureConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.mic_warm_policy = match cfg.mic_warm_policy.as_str() {
            "ac_only" | "always" | "never" => cfg.mic_warm_policy.clone(),
            _ => "ac_only".to_string(),
        };
        cfg.pre_roll_ms = cfg.pre_roll_ms.min(2000);
        cfg.archive_ring_ms = cfg.archive_ring_ms.clamp(10_000, 1_200_000);
        cfg
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct InjectionConfig {
    pub method: String,
    pub restore_clipboard: bool,
    pub restore_delay_ms: u32,
    pub unicode_char_delay_ms: u32,
}

impl Default for InjectionConfig {
    fn default() -> Self {
        Self {
            method: "clipboard_paste".to_string(),
            restore_clipboard: true,
            restore_delay_ms: 300,
            unicode_char_delay_ms: 1,
        }
    }
}

impl InjectionConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        cfg.method = match cfg.method.as_str() {
            "clipboard_paste" | "unicode_typing" => cfg.method.clone(),
            _ => "clipboard_paste".to_string(),
        };
        cfg.restore_delay_ms = cfg.restore_delay_ms.clamp(100, 1500);
        cfg.unicode_char_delay_ms = cfg.unicode_char_delay_ms.min(20);
        cfg
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LanguageConfig {
    pub preferred: String,
    pub voice_commands_on_builtin_mic: bool,
}

impl Default for LanguageConfig {
    fn default() -> Self {
        Self {
            preferred: "ru".to_string(),
            voice_commands_on_builtin_mic: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: String,
    pub log_transcripts: bool,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: "info".to_string(),
            log_transcripts: false,
        }
    }
}

impl ClientConfig {
    pub fn normalized(&self) -> Self {
        let mut cfg = self.clone();
        if cfg.client_id.trim().is_empty() || Uuid::parse_str(&cfg.client_id).is_err() {
            cfg.client_id = Uuid::new_v4().to_string();
        }
        if cfg.name.trim().is_empty() {
            cfg.name = default_client_name();
        }
        if cfg.zone.trim().is_empty() {
            cfg.zone = "mac".to_string();
        }
        if cfg.server.http_base.trim().is_empty() {
            cfg.server.http_base = http_base_from_ws(&cfg.server.ws_url);
        }
        if cfg.server.connect_timeout_ms == 0 {
            cfg.server.connect_timeout_ms = 3000;
        }
        cfg.server.connect_timeout_ms = cfg.server.connect_timeout_ms.clamp(250, 30_000);
        cfg.hotkey = cfg.hotkey.normalized();
        cfg.capture = cfg.capture.normalized();
        cfg.injection = cfg.injection.normalized();
        if cfg.language.preferred != "ru" && cfg.language.preferred != "en" {
            cfg.language.preferred = "ru".to_string();
        }
        cfg.version = CONFIG_VERSION;
        cfg
    }

    pub fn validate(&self) -> Result<(), String> {
        let ws = self.server.ws_url.trim();
        if !(ws.starts_with("ws://") || ws.starts_with("wss://")) {
            return Err("server.ws_url должен начинаться с ws:// или wss://".to_string());
        }
        let http = self.server.http_base.trim();
        if !(http.starts_with("http://") || http.starts_with("https://")) {
            return Err("server.http_base должен начинаться с http:// или https://".to_string());
        }
        if self.server.client_token.is_empty() {
            return Err("server.client_token не может быть пустым".to_string());
        }
        if Uuid::parse_str(&self.client_id).is_err() {
            return Err("client_id должен быть UUID".to_string());
        }
        Ok(())
    }

    pub fn redacted_debug(&self) -> String {
        format!(
            "client_id={} name={} ws_url={} token={}",
            self.client_id,
            self.name,
            self.server.ws_url,
            redact_token(&self.server.client_token)
        )
    }
}

pub fn redact_token(token: &str) -> String {
    if token.is_empty() {
        return String::new();
    }
    if token.len() <= 6 {
        return "***".to_string();
    }
    format!("{}***", &token[..3])
}

pub fn http_base_from_ws(ws_url: &str) -> String {
    let mut base = ws_url.trim().to_string();
    if let Some(rest) = base.strip_prefix("wss://") {
        base = format!("https://{rest}");
    } else if let Some(rest) = base.strip_prefix("ws://") {
        base = format!("http://{rest}");
    }
    if let Some(idx) = base.find("/ws/") {
        base.truncate(idx);
    }
    while base.ends_with('/') {
        base.pop();
    }
    base
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_support_dir() -> PathBuf {
    home_dir()
        .join("Library")
        .join("Application Support")
        .join(APP_ID)
}

pub fn config_path() -> PathBuf {
    app_support_dir().join("config.json")
}

pub fn cache_dir() -> PathBuf {
    home_dir().join("Library").join("Caches").join(APP_ID)
}

pub fn archive_cache_dir() -> PathBuf {
    cache_dir().join("archive")
}

pub fn log_dir() -> PathBuf {
    home_dir().join("Library").join("Logs").join("VoiceInput")
}

pub fn log_file_path() -> PathBuf {
    log_dir().join("mac-client.log")
}

fn default_client_name() -> String {
    if let Ok(out) = std::process::Command::new("scutil")
        .arg("--get")
        .arg("ComputerName")
        .output()
    {
        if out.status.success() {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    if let Ok(name) = std::env::var("HOSTNAME") {
        if !name.trim().is_empty() {
            return name.trim().to_string();
        }
    }
    "MacBook".to_string()
}

#[derive(Debug)]
pub struct LoadOutcome {
    pub config: ClientConfig,
    pub created: bool,
    pub warning: Option<String>,
}

pub fn load_or_create(path: &Path) -> LoadOutcome {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str::<ClientConfig>(&raw) {
            Ok(cfg) => {
                let mut normalized = cfg.normalized();
                let changed = normalized != cfg;
                if changed {
                    let _ = save_atomic(path, &normalized);
                }
                if normalized.version == CONFIG_VERSION {
                    normalized.version = CONFIG_VERSION;
                }
                LoadOutcome {
                    config: normalized,
                    created: false,
                    warning: None,
                }
            }
            Err(err) => {
                let backup = backup_path(path);
                let warning = match fs::rename(path, &backup) {
                    Ok(()) => format!(
                        "Повреждён {} ({err}); сохранён как {}",
                        path.display(),
                        backup.display()
                    ),
                    Err(rename_err) => format!(
                        "Повреждён {} ({err}); не удалось сделать бэкап: {rename_err}",
                        path.display()
                    ),
                };
                let cfg = ClientConfig::default();
                let _ = save_atomic(path, &cfg);
                LoadOutcome {
                    config: cfg,
                    created: true,
                    warning: Some(warning),
                }
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let cfg = ClientConfig::default();
            let _ = save_atomic(path, &cfg);
            LoadOutcome {
                config: cfg,
                created: true,
                warning: None,
            }
        }
        Err(err) => {
            let cfg = ClientConfig::default();
            let warning = format!(
                "Не удалось прочитать {}: {err}; используются значения по умолчанию",
                path.display()
            );
            LoadOutcome {
                config: cfg,
                created: true,
                warning: Some(warning),
            }
        }
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let basic = PathBuf::from(format!("{}.bak", path.display()));
    if !basic.exists() {
        return basic;
    }
    let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
    PathBuf::from(format!("{}.bak.{stamp}", path.display()))
}

pub fn save_atomic(path: &Path, cfg: &ClientConfig) -> Result<(), String> {
    let normalized = cfg.normalized();
    normalized.validate()?;
    let parent = path
        .parent()
        .ok_or_else(|| "нет родительского каталога".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("create_dir_all {}: {e}", parent.display()))?;
    let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
    let tmp = parent.join(format!(".config.json.tmp-{}", Uuid::new_v4()));
    let data =
        serde_json::to_vec_pretty(&normalized).map_err(|e| format!("serialize config: {e}"))?;
    {
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("open {}: {e}", tmp.display()))?;
        file.write_all(&data)
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        file.write_all(b"\n")
            .map_err(|e| format!("write {}: {e}", tmp.display()))?;
        file.sync_all()
            .map_err(|e| format!("fsync {}: {e}", tmp.display()))?;
    }
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("voiceinput-test-{name}-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn defaults_match_plan() {
        let cfg = ClientConfig::default();
        assert_eq!(cfg.version, 1);
        assert_eq!(cfg.zone, "mac");
        assert_eq!(cfg.server.ws_url, "ws://127.0.0.1:8720/ws/client");
        assert_eq!(cfg.server.http_base, "http://127.0.0.1:8720");
        assert_eq!(cfg.hotkey.keycode, 61);
        assert!(cfg.hotkey.is_modifier);
        assert_eq!(cfg.hotkey.mode, "both");
        assert_eq!(cfg.hotkey.hold_threshold_ms, 200);
        assert_eq!(cfg.hotkey.double_tap_ms, 350);
        assert_eq!(cfg.capture.mic_warm_policy, "ac_only");
        assert_eq!(cfg.capture.pre_roll_ms, 250);
        assert_eq!(cfg.capture.archive_ring_ms, 330_000);
        assert_eq!(cfg.injection.method, "clipboard_paste");
        assert_eq!(cfg.injection.restore_delay_ms, 300);
        assert_eq!(cfg.language.preferred, "ru");
        assert!(!cfg.language.voice_commands_on_builtin_mic);
        assert!(cfg.ui.show_in_dock);
        assert!(cfg.ui.launch_at_login);
    }

    #[test]
    fn missing_and_unknown_fields_are_tolerated() {
        let raw = r#"{
            "name": "Custom",
            "unknown_root": 42,
            "hotkey": { "keycode": 62, "unknown_nested": true },
            "server": { "ws_url": "ws://127.0.0.1:9000/ws/client" }
        }"#;
        let cfg: ClientConfig = serde_json::from_str(raw).expect("parse");
        let cfg = cfg.normalized();
        assert_eq!(cfg.name, "Custom");
        assert_eq!(cfg.hotkey.keycode, 62);
        assert_eq!(cfg.hotkey.mode, "both");
        assert_eq!(cfg.server.ws_url, "ws://127.0.0.1:9000/ws/client");
        // http_base is derived from ws_url when missing
        assert_eq!(cfg.server.http_base, "http://127.0.0.1:9000");
        assert!(!cfg.client_id.is_empty());
        assert!(Uuid::parse_str(&cfg.client_id).is_ok());
    }

    #[test]
    fn corrupted_json_is_backed_up_not_deleted() {
        let dir = temp_dir("corrupt");
        let path = dir.join("config.json");
        fs::write(&path, "{ not json").expect("write");
        let outcome = load_or_create(&path);
        assert!(outcome.created);
        assert!(outcome.warning.is_some());
        let bak = PathBuf::from(format!("{}.bak", path.display()));
        assert!(bak.exists());
        assert_eq!(fs::read_to_string(bak).expect("bak"), "{ not json");
        assert!(path.exists());
    }

    #[test]
    fn atomic_save_uses_0600_and_roundtrips() {
        let dir = temp_dir("save");
        let path = dir.join("config.json");
        let mut cfg = ClientConfig {
            name: "Тест".into(),
            ..ClientConfig::default()
        };
        cfg.server.client_token = "secret-token-123".into();
        save_atomic(&path, &cfg).expect("save");
        let mode = fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let loaded: ClientConfig =
            serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("parse");
        assert_eq!(loaded.name, "Тест");
        assert_eq!(loaded.server.client_token, "secret-token-123");
        assert!(!loaded.redacted_debug().contains("secret-token-123"));
    }

    #[test]
    fn normalization_clamps_values() {
        let mut cfg = ClientConfig::default();
        cfg.capture.pre_roll_ms = 9999;
        cfg.capture.archive_ring_ms = 5;
        cfg.capture.mic_warm_policy = "weird".into();
        cfg.hotkey.mode = "weird".into();
        cfg.hotkey.hold_threshold_ms = 1;
        cfg.hotkey.double_tap_ms = 99999;
        cfg.injection.method = "other".into();
        cfg.injection.restore_delay_ms = 5000;
        let n = cfg.normalized();
        assert_eq!(n.capture.pre_roll_ms, 2000);
        assert_eq!(n.capture.archive_ring_ms, 10_000);
        assert_eq!(n.capture.mic_warm_policy, "ac_only");
        assert_eq!(n.hotkey.mode, "both");
        assert_eq!(n.hotkey.hold_threshold_ms, 40);
        assert_eq!(n.hotkey.double_tap_ms, 1500);
        assert_eq!(n.injection.method, "clipboard_paste");
        assert_eq!(n.injection.restore_delay_ms, 1500);
    }

    #[test]
    fn http_base_derivation() {
        assert_eq!(
            http_base_from_ws("ws://127.0.0.1:8720/ws/client"),
            "http://127.0.0.1:8720"
        );
        assert_eq!(
            http_base_from_ws("wss://host.local:8720/ws/client"),
            "https://host.local:8720"
        );
        assert_eq!(http_base_from_ws("ws://host:9000"), "http://host:9000");
    }

    #[test]
    fn redaction_hides_token() {
        assert_eq!(redact_token("abcdef123456"), "abc***");
        assert_eq!(redact_token("abc"), "***");
        assert_eq!(redact_token(""), "");
    }
}
