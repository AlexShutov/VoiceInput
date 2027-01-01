use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

fn default_audio_engine() -> String {
    "mlx_audio".to_string()
}
fn default_mlx_base_url() -> String {
    "http://127.0.0.1:8731".to_string()
}
fn default_mlx_model() -> String {
    "TelegramMessenger/TinyASR".to_string()
}
fn default_mlx_pack() -> String {
    "en-ru-uk".to_string()
}
fn default_pinned() -> String {
    "pinned".to_string()
}
fn default_ru() -> String {
    "ru".to_string()
}
fn default_allowed_langs() -> Vec<String> {
    vec!["ru".to_string()]
}
fn default_prompts_dir() -> String {
    String::new()
}
fn default_max_prompt_ms() -> u64 {
    300_000
}
fn default_pre_roll_clients() -> u32 {
    250
}
fn default_pre_roll_puck() -> u32 {
    1000
}
fn default_start_guard() -> u32 {
    50
}
fn default_end_guard() -> u32 {
    30
}
fn default_min_prompt() -> u64 {
    150
}
fn default_start_commands() -> Vec<String> {
    [
        "начало промпта",
        "начало промта",
        "начало промт",
        "начало промпт",
        "начала промпта",
        "начала промта",
        "начала промт",
        "начала промпт",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_stop_commands() -> Vec<String> {
    [
        "конец промпта",
        "конец промта",
        "конец промт",
        "конец промпт",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_auto_enter_commands() -> Vec<String> {
    [
        "конец промпта и ввод",
        "конец промта и ввод",
        "конец промт и ввод",
        "конец промпт и ввод",
        "конец промпта ввод",
        "конец промта ввод",
        "конец промт ввод",
        "конец промпт ввод",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
fn default_auto_enter_grace() -> u64 {
    450
}
fn default_fuzzy() -> usize {
    1
}
fn default_window_tokens() -> usize {
    4
}
fn default_button_mode() -> String {
    "toggle".to_string()
}
fn default_long_press() -> u32 {
    2000
}
fn default_auto_stop_silence() -> u64 {
    30_000
}
fn default_grace_puck() -> u64 {
    90_000
}
fn default_grace_client() -> u64 {
    10_000
}
fn default_max_bg_finalizations() -> usize {
    2
}
fn default_zone() -> String {
    "mac".to_string()
}
fn default_heartbeat_timeout() -> u64 {
    5000
}
fn default_switch_hysteresis() -> u64 {
    800
}
fn default_current_idle_before_switch() -> u64 {
    2000
}
fn default_debounce() -> u64 {
    500
}
fn default_activity_fresh() -> u64 {
    5000
}
fn default_max_archive_bytes() -> u64 {
    536_870_912
}
fn default_max_archive_duration() -> u64 {
    3_600_000
}
fn default_mismatch_tol() -> f64 {
    0.20
}
fn default_min_free_disk() -> u64 {
    2048
}
fn default_flac_level() -> u8 {
    5
}
fn default_max_files() -> usize {
    14
}
fn default_max_json_body() -> usize {
    1_048_576
}
fn default_request_timeout() -> u64 {
    30_000
}
fn default_rate_limit() -> u32 {
    120
}
fn default_max_json_msg() -> usize {
    16_384
}
fn default_hello_timeout() -> u64 {
    2000
}
fn default_ping_interval() -> u64 {
    15_000
}
fn default_client_idle() -> u64 {
    10_000
}
fn default_puck_idle() -> u64 {
    60_000
}
fn default_port() -> u16 {
    8720
}
fn default_bind() -> String {
    "0.0.0.0".to_string()
}
fn default_lan_policy() -> String {
    "always".to_string()
}
fn default_instance() -> String {
    "voiceinput".to_string()
}
fn default_mlx_req_timeout() -> u64 {
    120_000
}
fn default_mlx_health_interval() -> u64 {
    2000
}
fn default_mlx_restart_backoff() -> u64 {
    1000
}
fn default_mlx_max_restarts() -> u32 {
    10
}
fn default_max_pending_jobs() -> usize {
    16
}
fn default_max_queued_ms() -> u32 {
    3000
}
fn default_max_gap_ms() -> u64 {
    2000
}
fn default_mic_order() -> String {
    "left_mic1_right_mic2".to_string()
}
fn default_beamform_mode() -> String {
    "select_mic1".to_string()
}
fn default_max_abs_delay() -> f64 {
    8.0
}
fn default_calibration() -> String {
    "manual".to_string()
}
fn default_threads() -> u32 {
    2
}
fn default_stream_beam() -> u32 {
    0
}
fn default_final_beam() -> u32 {
    4
}
fn default_max_live_sessions() -> u32 {
    2
}
fn default_session_rotate() -> u64 {
    480_000
}
fn default_silence_rotate() -> u64 {
    120_000
}
fn default_keyword_score() -> f32 {
    1.5
}
fn default_log_level() -> String {
    "info".to_string()
}
fn default_assert_reason() -> String {
    "VoiceInput hub".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub server: ServerConfig,
    pub auth: AuthConfig,
    pub paths: PathsConfig,
    pub asr: AsrConfig,
    pub audio: AudioConfig,
    pub beamform: BeamformConfig,
    pub dictation: DictationConfig,
    pub routing: RoutingConfig,
    pub storage: StorageConfig,
    pub power: PowerConfig,
    pub logging: LoggingConfig,
    pub http: HttpConfig,
    pub protocol: ProtocolConfig,
    pub future: FutureConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: 1,
            server: ServerConfig::default(),
            auth: AuthConfig::default(),
            paths: PathsConfig::default(),
            asr: AsrConfig::default(),
            audio: AudioConfig::default(),
            beamform: BeamformConfig::default(),
            dictation: DictationConfig::default(),
            routing: RoutingConfig::default(),
            storage: StorageConfig::default(),
            power: PowerConfig::default(),
            logging: LoggingConfig::default(),
            http: HttpConfig::default(),
            protocol: ProtocolConfig::default(),
            future: FutureConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    pub bind: String,
    pub lan_policy: String,
    pub port: u16,
    pub instance_name: String,
    pub mdns_enabled: bool,
    pub health_public: bool,
}
impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: default_bind(),
            lan_policy: default_lan_policy(),
            port: default_port(),
            instance_name: default_instance(),
            mdns_enabled: true,
            health_public: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AuthConfig {
    pub puck_token: String,
    pub client_token: String,
    pub hermes_token: String,
}
impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            puck_token: "REPLACE_ME".into(),
            client_token: "REPLACE_ME".into(),
            hermes_token: "REPLACE_ME".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct PathsConfig {
    pub data_dir: String,
    pub models_dir: String,
    pub audio_dir: String,
    pub db_path: String,
    pub log_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AsrConfig {
    pub engine: String,
    pub mlx_base_url: String,
    pub mlx_model: String,
    pub mlx_pack: String,
    pub mlx_pinned_revision: String,
    pub mlx_final_beam: u32,
    pub mlx_stream_greedy: bool,
    pub mlx_request_timeout_ms: u64,
    pub mlx_health_interval_ms: u64,
    pub mlx_restart_backoff_ms: u64,
    pub mlx_max_restarts_per_10min: u32,
    pub mlx_warmup_on_start: bool,
    pub default_language: String,
    pub allowed_languages: Vec<String>,
    pub max_pending_jobs: usize,
    pub model: String,
    pub model_revision: String,
    pub threads: u32,
    pub stream_beam: u32,
    pub final_beam: u32,
    pub low_cpu_streaming: bool,
    pub max_live_sessions: u32,
    pub session_rotate_ms: u64,
    pub silence_rotate_ms: u64,
    pub bias: BiasConfig,
}
impl Default for AsrConfig {
    fn default() -> Self {
        Self {
            engine: default_audio_engine(),
            mlx_base_url: default_mlx_base_url(),
            mlx_model: default_mlx_model(),
            mlx_pack: default_mlx_pack(),
            mlx_pinned_revision: default_pinned(),
            mlx_final_beam: 4,
            mlx_stream_greedy: true,
            mlx_request_timeout_ms: default_mlx_req_timeout(),
            mlx_health_interval_ms: default_mlx_health_interval(),
            mlx_restart_backoff_ms: default_mlx_restart_backoff(),
            mlx_max_restarts_per_10min: default_mlx_max_restarts(),
            mlx_warmup_on_start: true,
            default_language: default_ru(),
            allowed_languages: default_allowed_langs(),
            max_pending_jobs: default_max_pending_jobs(),
            model: default_mlx_pack(),
            model_revision: default_pinned(),
            threads: default_threads(),
            stream_beam: default_stream_beam(),
            final_beam: default_final_beam(),
            low_cpu_streaming: true,
            max_live_sessions: default_max_live_sessions(),
            session_rotate_ms: default_session_rotate(),
            silence_rotate_ms: default_silence_rotate(),
            bias: BiasConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BiasConfig {
    pub keywords: Vec<String>,
    pub score: f32,
}
impl Default for BiasConfig {
    fn default() -> Self {
        Self {
            keywords: Vec::new(),
            score: default_keyword_score(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub frame_ms: u16,
    pub channels_clients: u8,
    pub channels_puck: u8,
    pub max_frame_bytes: usize,
    pub max_queued_audio_ms: u32,
    pub max_stream_gap_ms: u64,
    pub puck_mic_order: String,
}
impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16_000,
            frame_ms: 20,
            channels_clients: 1,
            channels_puck: 2,
            max_frame_bytes: 4096,
            max_queued_audio_ms: default_max_queued_ms(),
            max_stream_gap_ms: default_max_gap_ms(),
            puck_mic_order: default_mic_order(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BeamformConfig {
    pub enabled: bool,
    pub mode: String,
    pub delay_samples_mic1_to_mic2: f64,
    pub max_abs_delay_samples: f64,
    pub calibration: String,
}
impl Default for BeamformConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: default_beamform_mode(),
            delay_samples_mic1_to_mic2: 0.0,
            max_abs_delay_samples: default_max_abs_delay(),
            calibration: default_calibration(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DictationConfig {
    pub max_prompt_ms: u64,
    pub pre_roll_ms_clients: u32,
    pub pre_roll_ms_puck: u32,
    pub start_guard_ms: u32,
    pub end_guard_ms: u32,
    pub min_prompt_ms: u64,
    pub commands: Vec<String>,
    pub stop_commands: Vec<String>,
    #[serde(default = "default_auto_enter_commands")]
    pub auto_enter_commands: Vec<String>,
    #[serde(default = "default_auto_enter_grace")]
    pub auto_enter_grace_ms: u64,
    pub command_fuzzy_max_distance: usize,
    pub command_match_window_tokens: usize,
    pub listen_when_no_puck_commands_enabled: bool,
    pub button_mode: String,
    pub button_long_press_ms: u32,
    pub auto_stop_on_silence_ms: u64,
    pub auto_stop_on_max: bool,
    pub source_lost_grace_ms_puck: u64,
    pub source_lost_grace_ms_client: u64,
    pub max_background_finalizations: usize,
    pub preview_enabled: bool,
    pub silence_peak_dbfs: f32,
    pub tail_grace_ms: u64,
}
impl Default for DictationConfig {
    fn default() -> Self {
        Self {
            max_prompt_ms: default_max_prompt_ms(),
            pre_roll_ms_clients: default_pre_roll_clients(),
            pre_roll_ms_puck: default_pre_roll_puck(),
            start_guard_ms: default_start_guard(),
            end_guard_ms: default_end_guard(),
            min_prompt_ms: default_min_prompt(),
            commands: default_start_commands(),
            stop_commands: default_stop_commands(),
            auto_enter_commands: default_auto_enter_commands(),
            auto_enter_grace_ms: default_auto_enter_grace(),
            command_fuzzy_max_distance: default_fuzzy(),
            command_match_window_tokens: default_window_tokens(),
            listen_when_no_puck_commands_enabled: false,
            button_mode: default_button_mode(),
            button_long_press_ms: default_long_press(),
            auto_stop_on_silence_ms: default_auto_stop_silence(),
            auto_stop_on_max: true,
            source_lost_grace_ms_puck: default_grace_puck(),
            source_lost_grace_ms_client: default_grace_client(),
            max_background_finalizations: default_max_bg_finalizations(),
            preview_enabled: true,
            silence_peak_dbfs: -55.0,
            tail_grace_ms: 150,
        }
    }
}

impl DictationConfig {
    pub fn all_stop_phrases(&self) -> Vec<String> {
        self.stop_commands
            .iter()
            .chain(self.auto_enter_commands.iter())
            .cloned()
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RoutingConfig {
    pub default_zone: String,
    pub auto_enabled_default: bool,
    pub activity_heartbeat_timeout_ms: u64,
    pub switch_hysteresis_ms: u64,
    pub current_idle_before_switch_ms: u64,
    pub debounce_ms: u64,
    pub activity_fresh_ms: u64,
    pub lock_target_on_recording: bool,
    pub trigger_target_one_shot: bool,
    pub puck_zone_default: String,
    pub prefer_puck_for_matching_zone: bool,
}
impl Default for RoutingConfig {
    fn default() -> Self {
        Self {
            default_zone: default_zone(),
            auto_enabled_default: true,
            activity_heartbeat_timeout_ms: default_heartbeat_timeout(),
            switch_hysteresis_ms: default_switch_hysteresis(),
            current_idle_before_switch_ms: default_current_idle_before_switch(),
            debounce_ms: default_debounce(),
            activity_fresh_ms: default_activity_fresh(),
            lock_target_on_recording: true,
            trigger_target_one_shot: true,
            puck_zone_default: default_zone(),
            prefer_puck_for_matching_zone: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageConfig {
    pub prompts_dir: String,
    pub keep_asr_audio: bool,
    pub archive_audio_retention_days: u32,
    pub text_retention_days: u32,
    pub max_archive_bytes: u64,
    pub max_archive_duration_ms: u64,
    pub archive_mismatch_tolerance: f64,
    pub min_free_disk_mb: u64,
    pub flac_compression_level: u8,
    pub vacuum_on_start: bool,
    pub fts_prefix: bool,
}
impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            prompts_dir: default_prompts_dir(),
            keep_asr_audio: true,
            archive_audio_retention_days: 0,
            text_retention_days: 0,
            max_archive_bytes: default_max_archive_bytes(),
            max_archive_duration_ms: default_max_archive_duration(),
            archive_mismatch_tolerance: default_mismatch_tol(),
            min_free_disk_mb: default_min_free_disk(),
            flac_compression_level: default_flac_level(),
            vacuum_on_start: false,
            fts_prefix: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerConfig {
    pub keep_awake_on_ac: bool,
    pub keep_awake_while_recording: bool,
    pub assertion_reason: String,
}
impl Default for PowerConfig {
    fn default() -> Self {
        Self {
            keep_awake_on_ac: true,
            keep_awake_while_recording: true,
            assertion_reason: default_assert_reason(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LoggingConfig {
    pub level: String,
    pub file_enabled: bool,
    pub max_files: usize,
    pub log_transcripts: bool,
}
impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
            file_enabled: true,
            max_files: default_max_files(),
            log_transcripts: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HttpConfig {
    pub max_json_body_bytes: usize,
    pub max_upload_bytes: u64,
    pub request_timeout_ms: u64,
    pub rate_limit_search_per_min: u32,
}
impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            max_json_body_bytes: default_max_json_body(),
            max_upload_bytes: 536_870_912,
            request_timeout_ms: default_request_timeout(),
            rate_limit_search_per_min: default_rate_limit(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProtocolConfig {
    pub version: u16,
    pub max_json_message_bytes: usize,
    pub hello_timeout_ms: u64,
    pub ping_interval_ms: u64,
    pub client_idle_timeout_ms: u64,
    pub puck_idle_timeout_ms: u64,
}
impl Default for ProtocolConfig {
    fn default() -> Self {
        Self {
            version: 1,
            max_json_message_bytes: default_max_json_msg(),
            hello_timeout_ms: default_hello_timeout(),
            ping_interval_ms: default_ping_interval(),
            client_idle_timeout_ms: default_client_idle(),
            puck_idle_timeout_ms: default_puck_idle(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FutureConfig {
    pub ambient_enabled: bool,
}

/// Resolved filesystem paths derived from config + data dir.
#[derive(Debug, Clone)]
pub struct ResolvedPaths {
    pub data_dir: PathBuf,
    pub config_path: PathBuf,
    pub models_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub prompts_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub db_path: PathBuf,
    pub log_dir: PathBuf,
    pub run_dir: PathBuf,
    pub mlx_venv_dir: PathBuf,
    pub mlx_cache_dir: PathBuf,
    pub mlx_pid_file: PathBuf,
    pub mlx_log_file: PathBuf,
    pub server_lock_file: PathBuf,
}

impl Config {
    fn user_home_dir() -> PathBuf {
        if let Ok(v) = std::env::var("VOICEINPUT_HOME")
            && !v.trim().is_empty()
        {
            return PathBuf::from(v);
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home)
    }

    pub fn validate(&self) -> Result<()> {
        if self.server.port == 0 {
            return Err(anyhow!("server.port must be > 0"));
        }
        if self.server.lan_policy != "always" {
            // MVP supports always; accept loopback bind manually, warn elsewhere.
        }
        if !matches!(
            self.asr.engine.as_str(),
            "mlx_audio" | "mock" | "tinyasr_cpu"
        ) {
            return Err(anyhow!("asr.engine must be mlx_audio|mock|tinyasr_cpu"));
        }
        if self.dictation.pre_roll_ms_puck > 2000 {
            return Err(anyhow!("dictation.pre_roll_ms_puck must be <= 2000"));
        }
        if self.dictation.max_prompt_ms > 600_000 || self.dictation.max_prompt_ms == 0 {
            return Err(anyhow!("dictation.max_prompt_ms must be in 1..=600000"));
        }
        if self.beamform.delay_samples_mic1_to_mic2.abs() > self.beamform.max_abs_delay_samples {
            return Err(anyhow!(
                "beamform.delay_samples_mic1_to_mic2 exceeds max_abs_delay_samples"
            ));
        }
        if self.asr.allowed_languages.is_empty() {
            return Err(anyhow!("asr.allowed_languages must not be empty"));
        }
        for l in &self.asr.allowed_languages {
            if !matches!(l.as_str(), "ru" | "en" | "uk") {
                return Err(anyhow!("unsupported language in allowed_languages: {l}"));
            }
        }
        if !self
            .asr
            .allowed_languages
            .contains(&self.asr.default_language)
        {
            return Err(anyhow!(
                "asr.default_language {} is not in allowed_languages",
                self.asr.default_language
            ));
        }
        if self.dictation.max_background_finalizations > 8 {
            return Err(anyhow!("dictation.max_background_finalizations too large"));
        }
        if self.storage.archive_mismatch_tolerance < 0.0 {
            return Err(anyhow!("storage.archive_mismatch_tolerance must be >= 0"));
        }
        if !matches!(
            self.beamform.mode.as_str(),
            "select_mic1" | "delay_and_sum" | "select_best"
        ) {
            return Err(anyhow!("invalid beamform.mode"));
        }
        Ok(())
    }

    pub fn default_data_dir() -> PathBuf {
        if let Ok(v) = std::env::var("VOICEINPUT_DATA_DIR")
            && !v.trim().is_empty()
        {
            return PathBuf::from(v);
        }
        let home = Self::user_home_dir();
        home.join("Library")
            .join("Application Support")
            .join("VoiceInputServer")
    }

    /// User-facing root for prompt audio and daily transcripts when
    /// `[storage].prompts_dir` is empty: `~/Documents/voice/input`.
    pub fn default_user_prompts_dir() -> PathBuf {
        Self::user_home_dir()
            .join("Documents")
            .join("voice")
            .join("input")
    }

    pub fn resolve_paths(&self, config_path: &Path) -> ResolvedPaths {
        let data_dir = if self.paths.data_dir.trim().is_empty() {
            Self::default_data_dir()
        } else {
            PathBuf::from(&self.paths.data_dir)
        };
        let models_dir = if self.paths.models_dir.trim().is_empty() {
            data_dir.join("models")
        } else {
            PathBuf::from(&self.paths.models_dir)
        };
        let audio_dir = if self.paths.audio_dir.trim().is_empty() {
            data_dir.join("audio")
        } else {
            PathBuf::from(&self.paths.audio_dir)
        };
        let prompts_dir = if self.storage.prompts_dir.trim().is_empty() {
            Self::default_user_prompts_dir()
        } else {
            PathBuf::from(&self.storage.prompts_dir)
        };
        let db_path = if self.paths.db_path.trim().is_empty() {
            data_dir.join("voiceinput.sqlite3")
        } else {
            PathBuf::from(&self.paths.db_path)
        };
        let log_dir = if self.paths.log_dir.trim().is_empty() {
            data_dir.join("logs")
        } else {
            PathBuf::from(&self.paths.log_dir)
        };
        let run_dir = data_dir.join("run");
        let mlx_venv_dir = data_dir.join("mlx-venv");
        let mlx_cache_dir = data_dir.join("mlx-cache");
        ResolvedPaths {
            config_path: config_path.to_path_buf(),
            models_dir,
            audio_dir: audio_dir.clone(),
            prompts_dir,
            tmp_dir: audio_dir.join("tmp"),
            db_path,
            log_dir,
            run_dir: run_dir.clone(),
            mlx_venv_dir,
            mlx_cache_dir,
            mlx_pid_file: run_dir.join("mlx-audio.pid"),
            mlx_log_file: run_dir.join("..").join("logs").join("mlx-audio.log"),
            server_lock_file: run_dir.join("server.lock"),
            data_dir,
        }
    }

    pub fn ensure_dirs(p: &ResolvedPaths) -> Result<()> {
        for d in [
            &p.data_dir,
            &p.models_dir,
            &p.audio_dir,
            &p.prompts_dir,
            &p.tmp_dir,
            &p.log_dir,
            &p.run_dir,
            &p.mlx_cache_dir,
        ] {
            fs::create_dir_all(d).with_context(|| format!("create dir {}", d.display()))?;
        }
        Ok(())
    }
}

/// Default config path: env VOICEINPUT_CONFIG or $DATA/config.toml.
pub fn default_config_path() -> PathBuf {
    if let Ok(v) = std::env::var("VOICEINPUT_CONFIG")
        && !v.trim().is_empty()
    {
        return PathBuf::from(v);
    }
    Config::default_data_dir().join("config.toml")
}

pub fn load_config(path: &Path) -> Result<Config> {
    let text =
        fs::read_to_string(path).with_context(|| format!("read config {}", path.display()))?;
    let cfg: Config =
        toml::from_str(&text).with_context(|| format!("parse config {}", path.display()))?;
    cfg.validate()?;
    Ok(cfg)
}

/// Load config or create default config with generated tokens on first run.
pub fn load_or_create_config(path: &Path) -> Result<Config> {
    if !path.exists() {
        let mut cfg = Config::default();
        crate::util::fill_missing_tokens(&mut cfg);
        save_config(path, &cfg)?;
        return Ok(cfg);
    }
    let mut cfg = load_config(path)?;
    if crate::util::tokens_missing(&cfg) {
        crate::util::fill_missing_tokens(&mut cfg);
        save_config(path, &cfg)?;
    }
    Ok(cfg)
}

pub fn save_config(path: &Path, cfg: &Config) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(cfg)?;
    crate::util::atomic_write(path, text.as_bytes(), 0o600)?;
    Ok(())
}
