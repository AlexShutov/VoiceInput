use crate::api_error::ApiError;
use crate::archive::ArchiveError;
use crate::archive::retention::disk_warning;
use crate::auth::{self, AuthRole};
use crate::state::AppState;
use crate::util::{free_disk_bytes, now_ms, sha256_file};
use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Path, Query};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;
use voiceinput_protocol::http::{
    ActiveSourceDto, ArchiveInfo, AsrStatus, AssetDto, ClientsResponse, ConfigPublic,
    ExportQueryParams, HealthResponse, LanguageRequest, LanguageResponse, LimitsStatus,
    PromptDetailResponse, PromptDto, PromptPage, PromptQueryParams, PuckStatus, PucksResponse,
    SearchQueryParams, SearchResponse, StatusDto, StorageStatus, TargetRequest, UploadArchiveInfo,
    UploadArchiveResponse,
};
use voiceinput_protocol::msg::{
    DeliveryStatus, HubState, LanguagePayload, PromptStatus, SelectMode, SelectTargetPayload,
    ServerCaps, SourceKind, TargetMode, TargetRef,
};
use voiceinput_protocol::{PROTOCOL_VERSION, Validate};

fn role_auth(
    app: &AppState,
    headers: &HeaderMap,
    allowed: &[AuthRole],
) -> Result<AuthRole, ApiError> {
    auth::require_role(&app.cfg, headers, allowed).map_err(ApiError::from_protocol)
}

pub async fn health(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Result<Json<HealthResponse>, ApiError> {
    let loopback = peer.ip().is_loopback();
    if !(app.cfg.server.health_public || loopback) {
        let _ = auth::authenticate(&app.cfg, &headers).map_err(ApiError::from_protocol)?;
    }
    Ok(Json(HealthResponse {
        ok: true,
        service: "voice-input-server".into(),
        version: app.version.clone(),
        uptime_s: app.started.elapsed().as_secs(),
    }))
}

pub async fn status(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
) -> Result<Json<StatusDto>, ApiError> {
    let role = role_auth(
        &app,
        &headers,
        &[AuthRole::Client, AuthRole::Hermes, AuthRole::Puck],
    )?;
    let snap = app.engine.query().await;
    let ready = if let Some(sup) = &snap.supervisor {
        sup.ready
    } else {
        tokio::time::timeout(std::time::Duration::from_millis(1500), app.asr.ready())
            .await
            .unwrap_or(false)
    };
    let info = snap.asr_info.clone().unwrap_or_else(|| app.asr.info());
    let sup = snap.supervisor.clone();
    let stats = app.db.stats().unwrap_or(crate::db::DbStats {
        prompts_total: 0,
        prompts_ready: 0,
        archive_bytes: 0,
        max_seq: 0,
        schema_version: 0,
    });
    let mut warnings = Vec::new();
    if let Some(w) = disk_warning(&app.cfg, &app.paths) {
        warnings.push(w);
    }
    let storage = StorageStatus {
        db_path: if role == AuthRole::Client {
            Some(app.paths.db_path.to_string_lossy().to_string())
        } else {
            None
        },
        audio_dir: if role == AuthRole::Client {
            Some(app.paths.audio_dir.to_string_lossy().to_string())
        } else {
            None
        },
        archive_bytes: stats.archive_bytes,
        prompts: stats.prompts_total,
        free_bytes: free_disk_bytes(&app.paths.audio_dir),
        warnings,
    };
    let asr = AsrStatus {
        ready,
        engine: info.engine,
        model: info.model_name,
        model_revision: Some(info.revision),
        threads: Some(app.cfg.asr.threads),
        languages: app.cfg.asr.allowed_languages.clone(),
        active_sessions: snap.active_sessions,
        jobs_queued: snap.jobs_queued,
        backend: Some(if app.cfg.asr.engine == "mlx_audio" {
            "mlx_audio".to_string()
        } else {
            app.cfg.asr.engine.clone()
        }),
        mlx_pid: sup.as_ref().and_then(|s| s.pid),
        mlx_restarts: sup.as_ref().map(|s| s.restarts).unwrap_or(0),
        mlx_last_error: sup.as_ref().and_then(|s| s.last_error.clone()),
        mlx_rss_bytes: sup.as_ref().and_then(|s| s.rss_bytes),
    };
    let payload = StatusDto {
        v: PROTOCOL_VERSION,
        server_time_ms: now_ms(),
        version: app.version.clone(),
        protocol_version: PROTOCOL_VERSION,
        asr,
        state: snap.state,
        language: snap.language,
        allowed_languages: app.cfg.asr.allowed_languages.clone(),
        target: snap.target,
        pinned: snap.pinned,
        clients: snap.clients,
        pucks: snap.pucks,
        active_source: snap.active_source,
        active_prompt_id: snap.active_prompt_id,
        storage: Some(storage),
        limits: LimitsStatus {
            max_prompt_ms: app.cfg.dictation.max_prompt_ms,
            max_frame_bytes: app.cfg.audio.max_frame_bytes as u32,
            max_archive_bytes: app.cfg.storage.max_archive_bytes,
        },
        server_caps: Some(ServerCaps {
            stereo_mics: true,
            archive_flac: Some(true),
            fts_search: Some(true),
            receiver_select: Some(true),
            biometric: Some(true),
        }),
    };
    Ok(Json(payload))
}

pub async fn list_prompts(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Query(params): Query<PromptQueryParams>,
) -> Result<Json<PromptPage>, ApiError> {
    let role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let limit = params.limit.unwrap_or(50) as usize;
    if !(1..=200).contains(&limit) {
        return Err(ApiError::validation("limit", "limit must be 1..=200"));
    }
    let updated_mode = params.use_updated_mode();
    let mut status = if updated_mode {
        if role == AuthRole::Hermes {
            "ready".to_string()
        } else {
            "all".to_string()
        }
    } else {
        params.status.clone().unwrap_or_else(|| "ready".into())
    };
    if role == AuthRole::Hermes {
        status = "ready".into();
    }
    if !matches!(
        status.as_str(),
        "ready" | "failed" | "cancelled" | "recording" | "processing" | "all"
    ) {
        return Err(ApiError::validation("status", "invalid status filter"));
    }
    let kind = params.kind.clone().unwrap_or_else(|| "dictation".into());
    if !matches!(kind.as_str(), "dictation" | "ambient" | "all") {
        return Err(ApiError::validation("kind", "invalid kind filter"));
    }
    const VALID_SOURCE: [&str; 5] = ["puck", "mac_mic", "win_mic", "android_mic", "ambient_node"];
    if let Some(sk) = &params.source_kind
        && !VALID_SOURCE.contains(&sk.as_str())
    {
        return Err(ApiError::validation("source_kind", "invalid source_kind"));
    }
    let include_transcript = params.wants("transcript");
    let include_words = params.wants("words");
    let filter = crate::db::PromptListFilter {
        since_seq: params.since_seq,
        until_seq: params.until_seq,
        updated_mode,
        since_updated_seq: Some(params.since_updated_seq.unwrap_or(0)),
        limit,
        status,
        kind,
        source_kind: params.source_kind.clone(),
        zone: params.zone.clone(),
        language: params.language.clone(),
        from_ms: params.from_ms,
        to_ms: params.to_ms,
        include_transcript,
        include_words,
    };
    let page = app
        .db
        .list_prompts(&filter)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(page))
}

async fn build_assets(app: &AppState, prompt: &PromptDto) -> Vec<AssetDto> {
    let Ok(Some(rows)) = app.db.asset_rows(&prompt.id) else {
        return Vec::new();
    };
    let mut assets = Vec::new();
    if let Some(codec) = rows.archive_codec.clone() {
        let path_rel = rows.archive_path.clone();
        let (size, sha) = match (&rows.archive_size_bytes, &rows.archive_sha256) {
            (Some(sz), Some(sh)) => (*sz, sh.clone()),
            _ => {
                let p = path_rel.as_deref().map(|rel| {
                    let pp = PathBuf::from(rel);
                    if pp.is_absolute() {
                        pp
                    } else {
                        app.paths.data_dir.join(rel)
                    }
                });
                match p {
                    Some(path) if path.exists() => {
                        let path2 = path.clone();
                        tokio::task::spawn_blocking(move || {
                            sha256_file(&path2)
                                .map(|(s, n)| (n, s))
                                .unwrap_or((0, String::new()))
                        })
                        .await
                        .unwrap_or((0, String::new()))
                    }
                    _ => (0, String::new()),
                }
            }
        };
        assets.push(AssetDto {
            role: "archive".into(),
            codec,
            sample_rate: rows.archive_sample_rate.unwrap_or(16_000),
            channels: rows.archive_channels.unwrap_or(1),
            bits: rows.archive_bits.unwrap_or(16),
            size_bytes: size,
            sha256: sha,
            path_rel,
        });
    }
    if let Some(asr_rel) = rows.asr_audio_path.clone() {
        let p = if PathBuf::from(&asr_rel).is_absolute() {
            PathBuf::from(&asr_rel)
        } else {
            app.paths.data_dir.join(&asr_rel)
        };
        if p.exists() {
            let p2 = p.clone();
            let info = tokio::task::spawn_blocking(move || {
                let size = std::fs::metadata(&p2).map(|m| m.len()).unwrap_or(0);
                let sha = sha256_file(&p2).map(|(s, _)| s).unwrap_or_default();
                (size, sha)
            })
            .await
            .unwrap_or((0, String::new()));
            assets.push(AssetDto {
                role: "asr_mono".into(),
                codec: "wav".into(),
                sample_rate: 16_000,
                channels: 1,
                bits: 16,
                size_bytes: info.0,
                sha256: info.1,
                path_rel: Some(asr_rel),
            });
        }
    }
    assets
}

pub async fn get_prompt(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Json<PromptDetailResponse>, ApiError> {
    let role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let prompt = app
        .db
        .get_prompt(&id, role == AuthRole::Hermes, true, true)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("prompt not found"))?;
    let assets = build_assets(&app, &prompt).await;
    Ok(Json(PromptDetailResponse {
        v: PROTOCOL_VERSION,
        prompt,
        assets,
    }))
}

fn parse_range_header(value: &str, total: u64) -> Result<(u64, u64), ()> {
    let v = value.trim();
    let rest = v.strip_prefix("bytes=").ok_or(())?;
    if rest.contains(',') {
        return Err(());
    }
    let (a, b) = rest.split_once('-').ok_or(())?;
    if a.is_empty() {
        // suffix range
        let suffix: u64 = b.parse().map_err(|_| ())?;
        if suffix == 0 || total == 0 {
            return Err(());
        }
        let start = total.saturating_sub(suffix);
        return Ok((start, total - 1));
    }
    let start: u64 = a.parse().map_err(|_| ())?;
    if start >= total {
        return Err(());
    }
    let end = if b.is_empty() {
        total - 1
    } else {
        let e: u64 = b.parse().map_err(|_| ())?;
        e.min(total - 1)
    };
    if end < start {
        return Err(());
    }
    Ok((start, end))
}

async fn serve_file_range(
    headers: &HeaderMap,
    path: &PathBuf,
    content_type: &str,
    etag_sha: &str,
) -> Result<Response, ApiError> {
    let meta = tokio::fs::metadata(path)
        .await
        .map_err(|_| ApiError::not_found("audio file not found"))?;
    let total = meta.len();
    let range_header = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let (start, end, partial) = match range_header {
        Some(r) => {
            if total == 0 {
                return Err(ApiError::new(
                    416,
                    "validation_failed",
                    "range not satisfiable",
                ));
            }
            match parse_range_header(&r, total) {
                Ok((s, e)) => (s, e, true),
                Err(_) => {
                    return Err(ApiError::new(
                        416,
                        "validation_failed",
                        "range not satisfiable",
                    ));
                }
            }
        }
        None => {
            if total == 0 {
                (0, 0, false)
            } else {
                (0, total - 1, false)
            }
        }
    };
    let len = if total == 0 { 0 } else { end - start + 1 };
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|_| ApiError::not_found("audio file not found"))?;
    if start > 0 {
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?;
    }
    let body = if len == 0 {
        Body::empty()
    } else {
        let reader = file.take(len);
        Body::from_stream(ReaderStream::new(reader))
    };
    let mut resp = Response::new(body);
    *resp.status_mut() = if partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_str(content_type)
            .unwrap_or(header::HeaderValue::from_static("application/octet-stream")),
    );
    h.insert(
        header::ACCEPT_RANGES,
        header::HeaderValue::from_static("bytes"),
    );
    h.insert(
        header::CONTENT_LENGTH,
        header::HeaderValue::from_str(&len.to_string()).unwrap(),
    );
    if !etag_sha.is_empty() {
        h.insert(
            header::ETAG,
            header::HeaderValue::from_str(&format!("\"{etag_sha}\"")).unwrap(),
        );
    }
    if partial {
        h.insert(
            header::CONTENT_RANGE,
            header::HeaderValue::from_str(&format!("bytes {start}-{end}/{total}")).unwrap(),
        );
    }
    Ok(resp)
}

async fn get_audio_inner(
    app: &AppState,
    headers: &HeaderMap,
    id: &str,
    asr: bool,
) -> Result<Response, ApiError> {
    let role = role_auth(app, headers, &[AuthRole::Client, AuthRole::Hermes, AuthRole::Puck])?;
    let exists = app
        .db
        .prompt_exists_and_status(id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("prompt not found"))?;
    let (status, _dur) = exists;
    if role == AuthRole::Hermes && status != PromptStatus::Ready {
        return Err(ApiError::not_found("prompt not found"));
    }
    if role == AuthRole::Client && status == PromptStatus::Processing {
        return Err(ApiError::from_code(
            409,
            voiceinput_protocol::ErrorCode::AudioNotReady,
            "audio not finalized yet",
        ));
    }
    let path = if asr {
        let p = app.archive.path_asr(id);
        if p.exists() { Some(p) } else { None }
    } else {
        app.archive.path_archive(id)
    };
    let Some(path) = path else {
        return Err(ApiError::not_found("audio not archived"));
    };
    let is_flac = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("flac"))
        .unwrap_or(false);
    let content_type = if is_flac { "audio/flac" } else { "audio/wav" };
    let rows = app.db.asset_rows(id).ok().flatten();
    let sha = if asr {
        let p = path.clone();
        tokio::task::spawn_blocking(move || sha256_file(&p).map(|(s, _)| s).unwrap_or_default())
            .await
            .unwrap_or_default()
    } else {
        rows.and_then(|r| r.archive_sha256).unwrap_or_default()
    };
    serve_file_range(headers, &path, content_type, &sha).await
}

pub async fn get_audio(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    get_audio_inner(&app, &headers, &id, false).await
}

pub async fn get_asr_audio(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    get_audio_inner(&app, &headers, &id, true).await
}

fn archive_err_to_api(e: ArchiveError) -> ApiError {
    let status = e.http_status();
    let code = e.error_code();
    ApiError::from_code(status, code, e.to_string())
}

pub async fn put_archive_audio(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Body,
) -> Result<Json<UploadArchiveResponse>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client])?;
    let ct = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| {
            s.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if ct != "audio/flac" && ct != "audio/wav" {
        return Err(ApiError::from_code(
            415,
            voiceinput_protocol::ErrorCode::UnsupportedMediaType,
            "Content-Type must be audio/flac or audio/wav",
        ));
    }
    let exists = app
        .db
        .prompt_exists_and_status(&id)
        .map_err(|e| ApiError::internal(e.to_string()))?
        .ok_or_else(|| ApiError::not_found("prompt not found"))?;
    if exists.0 != PromptStatus::Ready {
        return Err(ApiError::from_code(
            409,
            voiceinput_protocol::ErrorCode::Conflict,
            "archive upload allowed only for ready prompts",
        ));
    }
    let tmp = app.archive.tmp_upload_path(&id);
    if let Some(parent) = tmp.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let max_bytes = app
        .cfg
        .http
        .max_upload_bytes
        .min(app.cfg.storage.max_archive_bytes);
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| ApiError::internal(format!("create upload tmp: {e}")))?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| ApiError::validation("body", format!("read body: {e}")))?;
        total += bytes.len() as u64;
        if total > max_bytes {
            drop(file);
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(ApiError::from_code(
                413,
                voiceinput_protocol::ErrorCode::PayloadTooLarge,
                "archive upload exceeds max bytes",
            ));
        }
        file.write_all(&bytes)
            .await
            .map_err(|e| ApiError::internal(format!("write upload tmp: {e}")))?;
        hasher.update(&bytes);
    }
    file.sync_all()
        .await
        .map_err(|e| ApiError::internal(format!("fsync upload tmp: {e}")))?;
    drop(file);
    let expected_sha = headers
        .get("x-audio-sha256")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let _computed = hex::encode(hasher.finalize());
    let archive = app.archive.clone();
    let id2 = id.clone();
    let tmp2 = tmp.clone();
    let result = tokio::task::spawn_blocking(move || {
        archive.accept_upload_file(&id2, &tmp2, expected_sha.as_deref())
    })
    .await
    .map_err(|e| ApiError::internal(format!("upload task: {e}")))?;
    match result {
        Ok(outcome) => Ok(Json(UploadArchiveResponse {
            v: PROTOCOL_VERSION,
            prompt_id: id,
            archive: UploadArchiveInfo {
                source: outcome.info.source,
                codec: outcome.info.codec,
                sample_rate: outcome.info.sample_rate,
                channels: outcome.info.channels,
                bits: outcome.info.bits,
                duration_ms: outcome.info.duration_ms,
                size_bytes: outcome.info.size_bytes,
                sha256: outcome.info.sha256,
            },
            archive_mismatch: outcome.mismatch,
        })),
        Err(e) => {
            let _ = tokio::fs::remove_file(&tmp).await;
            Err(archive_err_to_api(e))
        }
    }
}

pub async fn search(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Query(params): Query<SearchQueryParams>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Result<Json<SearchResponse>, ApiError> {
    let role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let q = params.q.clone().unwrap_or_default();
    let qlen = q.chars().count();
    if !(2..=256).contains(&qlen) {
        return Err(ApiError::validation("q", "q must be 2..=256 characters"));
    }
    let limit = params.limit.unwrap_or(20) as usize;
    if !(1..=100).contains(&limit) {
        return Err(ApiError::validation("limit", "limit must be 1..=100"));
    }
    let offset = params.offset.unwrap_or(0) as usize;
    if offset > 100_000 {
        return Err(ApiError::validation("offset", "offset too large"));
    }
    let order = params.order.clone().unwrap_or_else(|| "relevance".into());
    if !matches!(order.as_str(), "relevance" | "time_desc") {
        return Err(ApiError::validation(
            "order",
            "order must be relevance or time_desc",
        ));
    }
    let rl_key = format!("search:{}:{}", role.as_str(), peer.ip());
    if !app
        .rate_limiter
        .allow(&rl_key, app.cfg.http.rate_limit_search_per_min, now_ms())
    {
        return Err(ApiError::from_code(
            429,
            voiceinput_protocol::ErrorCode::RateLimited,
            "search rate limit exceeded",
        )
        .with_retry_after(60));
    }
    let filter = crate::db::SearchFilter {
        query: q,
        limit,
        offset,
        language: params.language.clone(),
        zone: params.zone.clone(),
        source_kind: params.source_kind.clone(),
        from_ms: params.from_ms,
        to_ms: params.to_ms,
        order,
        fts_prefix: app.cfg.storage.fts_prefix,
    };
    let resp = app
        .db
        .search(&filter)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(resp))
}

pub async fn export_jsonl(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    Query(params): Query<ExportQueryParams>,
) -> Result<Response, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let since_seq = params.since_seq.unwrap_or(0);
    let limit = params.limit.unwrap_or(200) as usize;
    if !(1..=1000).contains(&limit) {
        return Err(ApiError::validation("limit", "limit must be 1..=1000"));
    }
    let include_transcript = params
        .include
        .as_deref()
        .map(|raw| {
            raw.split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("transcript"))
        })
        .unwrap_or(true);
    let include_words = params
        .include
        .as_deref()
        .map(|raw| {
            raw.split(',')
                .any(|s| s.trim().eq_ignore_ascii_case("words"))
        })
        .unwrap_or(false);
    let filter = crate::db::PromptListFilter {
        since_seq: Some(since_seq),
        until_seq: None,
        updated_mode: false,
        since_updated_seq: None,
        limit,
        status: "ready".into(),
        kind: "all".into(),
        source_kind: None,
        zone: None,
        language: None,
        from_ms: None,
        to_ms: None,
        include_transcript,
        include_words,
    };
    let page = app
        .db
        .list_prompts(&filter)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let next_seq = page.items.last().map(|p| p.seq).unwrap_or(since_seq);
    let lines: Vec<Bytes> = page
        .items
        .iter()
        .filter_map(|p| serde_json::to_string(p).ok())
        .map(|mut s| {
            s.push('\n');
            Bytes::from(s)
        })
        .collect();
    let stream = futures_util::stream::iter(lines.into_iter().map(Ok::<Bytes, std::io::Error>));
    let mut resp = Response::new(Body::from_stream(stream));
    let h = resp.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/x-ndjson; charset=utf-8"),
    );
    h.insert(
        "x-next-since-seq",
        header::HeaderValue::from_str(&next_seq.to_string()).unwrap(),
    );
    Ok(resp)
}

pub async fn list_clients(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ClientsResponse>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let snap = app.engine.query().await;
    Ok(Json(ClientsResponse {
        v: PROTOCOL_VERSION,
        clients: snap.clients,
    }))
}

pub async fn list_pucks(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
) -> Result<Json<PucksResponse>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let snap = app.engine.query().await;
    Ok(Json(PucksResponse {
        v: PROTOCOL_VERSION,
        pucks: snap.pucks,
    }))
}

pub async fn list_devices(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
) -> Result<Json<voiceinput_protocol::http::DevicesResponse>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    let snap = app.engine.query().await;
    Ok(Json(voiceinput_protocol::http::DevicesResponse {
        v: PROTOCOL_VERSION,
        devices: snap.devices,
        revision: None,
    }))
}

pub async fn delete_client(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    axum::extract::Path(client_id): axum::extract::Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client, AuthRole::Hermes])?;
    if !voiceinput_protocol::ids::is_valid_uuid(&client_id) {
        return Err(ApiError::validation("client_id", "client_id must be a UUID"));
    }
    let removed = app.engine.delete_client(client_id).await;
    if removed {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::from_protocol(voiceinput_protocol::ProtocolError::new(
            voiceinput_protocol::ErrorCode::UnknownClient,
            "unknown client",
        )))
    }
}

pub async fn post_target(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<TargetRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<TargetRef>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client])?;
    let Json(req) =
        payload.map_err(|e| ApiError::validation("body", format!("invalid JSON: {e}")))?;
    req.validate().map_err(ApiError::from_protocol)?;
    let mode = match req.mode.as_str() {
        "self" => SelectMode::SelfTarget,
        "auto" => SelectMode::Auto,
        "explicit" => SelectMode::Explicit,
        _ => return Err(ApiError::validation("mode", "invalid mode")),
    };
    let caller = req
        .caller_client_id
        .clone()
        .or_else(|| req.client_id.clone())
        .unwrap_or_default();
    let sel = SelectTargetPayload {
        mode,
        target_client_id: req.client_id.clone(),
        source: Some("http".into()),
    };
    let target = app
        .engine
        .select_target_http(caller, sel)
        .await
        .map_err(ApiError::from_protocol)?;
    Ok(Json(target))
}

pub async fn post_language(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
    payload: Result<Json<LanguageRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<LanguageResponse>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client])?;
    let Json(req) =
        payload.map_err(|e| ApiError::validation("body", format!("invalid JSON: {e}")))?;
    req.validate().map_err(ApiError::from_protocol)?;
    let language = req.language.clone();
    app.engine
        .set_language_http(voiceinput_protocol::msg::SetLanguagePayload {
            language: language.clone(),
        })
        .await
        .map_err(ApiError::from_protocol)?;
    Ok(Json(LanguageResponse {
        v: PROTOCOL_VERSION,
        language,
        allowed: app.cfg.asr.allowed_languages.clone(),
    }))
}

pub async fn config_public(
    axum::extract::State(app): axum::extract::State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ConfigPublic>, ApiError> {
    let _role = role_auth(&app, &headers, &[AuthRole::Client])?;
    Ok(Json(ConfigPublic {
        v: PROTOCOL_VERSION,
        server_version: app.version.clone(),
        protocol_version: PROTOCOL_VERSION,
        allowed_languages: app.cfg.asr.allowed_languages.clone(),
        max_prompt_ms: app.cfg.dictation.max_prompt_ms,
        max_frame_bytes: app.cfg.audio.max_frame_bytes as u32,
        max_archive_bytes: app.cfg.storage.max_archive_bytes,
        fts_prefix: app.cfg.storage.fts_prefix,
    }))
}

// keep unused imports stable for downstream changes
const _: Option<ActiveSourceDto> = None;
const _: Option<ArchiveInfo> = None;
const _: Option<DeliveryStatus> = None;
const _: Option<HubState> = None;
const _: Option<LanguagePayload> = None;
const _: Option<PuckStatus> = None;
const _: Option<ServerCaps> = None;
const _: Option<SourceKind> = None;
const _: Option<TargetMode> = None;
