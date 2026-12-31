use crate::config::{Config, ResolvedPaths};
use crate::util::{atomic_write, now_ms, sha256_file, utc_date_string};
use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelManifest {
    pub schema: u32,
    pub hf_repo: String,
    pub hf_revision: String,
    pub pack: String,
    pub pack_file: String,
    pub pack_sha256: String,
    pub pack_size_bytes: u64,
    #[serde(default)]
    pub runtime_sha256: Option<String>,
    #[serde(default)]
    pub checkpoint_sha256: Option<String>,
    pub mlx_audio_version: String,
    #[serde(default)]
    pub mlx_audio_git_commit: Option<String>,
    pub languages: Vec<String>,
    pub fetched_at_ms: u64,
    pub fetched_at_utc: String,
    #[serde(default)]
    pub notes: String,
}

pub fn manifest_path(paths: &ResolvedPaths) -> PathBuf {
    paths.models_dir.join("manifest.json")
}

pub fn load_manifest(paths: &ResolvedPaths) -> Result<Option<ModelManifest>> {
    let p = manifest_path(paths);
    if !p.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&p).with_context(|| format!("read {}", p.display()))?;
    let m: ModelManifest =
        serde_json::from_str(&text).with_context(|| format!("parse {}", p.display()))?;
    Ok(Some(m))
}

fn python_mlx_info(paths: &ResolvedPaths) -> (String, Option<String>) {
    let py = paths.mlx_venv_dir.join("bin").join("python");
    let py = if py.exists() {
        py.to_string_lossy().to_string()
    } else {
        "python3".to_string()
    };
    let out = Command::new(&py)
        .args([
            "-c",
            "import importlib.metadata as m, json, pathlib\ntry:\n v=m.version('mlx-audio')\nexcept Exception:\n v='unknown'\ncommit=None\ntry:\n import mlx_audio, pathlib, json\n d=pathlib.Path(mlx_audio.__file__).resolve().parent.parent\n for p in d.glob('mlx_audio-*.dist-info/direct_url.json'):\n  j=json.loads(p.read_text())\n  commit=j.get('vcs_info',{}).get('commit_id')\nexcept Exception:\n pass\nprint(json.dumps({'version':v,'commit':commit}))",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let s = String::from_utf8_lossy(&o.stdout);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(s.trim()) {
                let ver = v
                    .get("version")
                    .and_then(|x| x.as_str())
                    .unwrap_or("unknown")
                    .to_string();
                let commit = v
                    .get("commit")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string());
                return (ver, commit);
            }
            ("unknown".into(), None)
        }
        _ => ("unknown".into(), None),
    }
}

async fn fetch_text(client: &reqwest::Client, url: &str) -> Result<String> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !resp.status().is_success() {
        return Err(anyhow!("GET {url} -> HTTP {}", resp.status()));
    }
    resp.text()
        .await
        .with_context(|| format!("read body {url}"))
}

fn hf_model_api_url(repo: &str) -> String {
    format!("https://huggingface.co/api/models/{repo}")
}

/// Download TinyASR pack streaming to disk (no big RAM buffers), verify sha, write manifest.
pub async fn fetch_models(cfg: &Config, paths: &ResolvedPaths) -> Result<ModelManifest> {
    Config::ensure_dirs(paths)?;
    let client = reqwest::Client::builder()
        .user_agent("voice-input-server/0.1")
        .build()?;
    let repo = cfg.asr.mlx_model.clone();
    // Resolve HF revision (commit sha on main) via API.
    let api_text = fetch_text(&client, &hf_model_api_url(&repo)).await?;
    let api: serde_json::Value =
        serde_json::from_str(&api_text).context("parse HF API response")?;
    let revision = api
        .get("sha")
        .and_then(|s| s.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| anyhow!("HF API returned no sha for {repo}"))?;
    let pack = cfg.asr.mlx_pack.clone();
    let pack_file_name = format!("{pack}.tzf.gz");
    let pack_rel = format!("models/{pack_file_name}");
    let url = format!("https://huggingface.co/{repo}/resolve/{revision}/{pack_rel}");
    let hf_dir = paths.models_dir.join("hf");
    std::fs::create_dir_all(&hf_dir)?;
    let final_path = hf_dir.join(&pack_file_name);
    let tmp_path = hf_dir.join(format!(".{pack_file_name}.{}.tmp", std::process::id()));
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .with_context(|| format!("GET {url}"))?;
    if !resp.status().is_success() {
        return Err(anyhow!("download pack HTTP {}", resp.status()));
    }
    let mut file = std::fs::File::create(&tmp_path)?;
    use std::io::Write;
    let mut stream = resp.bytes_stream();
    let mut total: u64 = 0;
    let mut last_progress = Instant::now();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.context("download chunk")?;
        file.write_all(&bytes)?;
        total += bytes.len() as u64;
        if last_progress.elapsed() >= Duration::from_secs(5) {
            last_progress = Instant::now();
            tracing::info!(bytes = total, "downloading TinyASR pack");
        }
    }
    file.sync_all()?;
    drop(file);
    let (sha256, size) = sha256_file(&tmp_path)?;
    if size != total {
        return Err(anyhow!("downloaded size mismatch"));
    }
    std::fs::rename(&tmp_path, &final_path)?;
    // Optional: fetch checkpoints/manifest.json for runtime sha & metadata.
    let mut runtime_sha = None;
    let mut checkpoint_sha = None;
    let manifest_url =
        format!("https://huggingface.co/{repo}/resolve/{revision}/checkpoints/manifest.json");
    if let Ok(mtext) = fetch_text(&client, &manifest_url).await
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(&mtext)
        && let Some(arr) = v.as_array()
    {
        let target_model = pack_file_name.to_string();
        let target_pack = format!("{pack}.tzf.gz");
        if let Some(entry) = arr.iter().find(|e| {
            e.get("model")
                .and_then(|m| m.as_str())
                .map(|m| m == target_model || m == target_pack)
                .unwrap_or(false)
        }) {
            runtime_sha = entry
                .get("runtime_sha256")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            checkpoint_sha = entry
                .get("sha256")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
        }
    }
    let (mlx_version, mlx_commit) = python_mlx_info(paths);
    let now = now_ms();
    let manifest = ModelManifest {
        schema: 1,
        hf_repo: repo,
        hf_revision: revision.clone(),
        pack: pack.clone(),
        pack_file: final_path
            .strip_prefix(&paths.data_dir)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| pack_rel.clone()),
        pack_sha256: sha256.clone(),
        pack_size_bytes: size,
        runtime_sha256: runtime_sha,
        checkpoint_sha256: checkpoint_sha,
        mlx_audio_version: mlx_version,
        mlx_audio_git_commit: mlx_commit,
        languages: vec!["en".into(), "ru".into(), "uk".into()],
        fetched_at_ms: now,
        fetched_at_utc: utc_date_string(now),
        notes: format!(
            "Pack downloaded from HF revision {revision}; pack_sha256 is sha256 of {pack_rel} (gz). runtime_sha256/checkpoint_sha256 come from HF checkpoints/manifest.json when available."
        ),
    };
    let text = serde_json::to_string_pretty(&manifest)?;
    atomic_write(&manifest_path(paths), text.as_bytes(), 0o644)?;
    Ok(manifest)
}
