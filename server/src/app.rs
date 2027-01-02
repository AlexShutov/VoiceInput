use crate::archive::ArchiveManager;
use crate::asr::AsrService;
use crate::asr::supervisor::MlxSupervisor;
use crate::config::{Config, ResolvedPaths};
use crate::db::Db;
use crate::engine::{EngineHandle, start_engine};
use crate::http_api;
use crate::state::{AppState, RateLimiter};
use crate::util::now_ms;
use crate::ws;
use anyhow::Result;
use axum::Router;
use axum::extract::Request;
use axum::http::header;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use std::sync::Arc;
use std::time::Instant;

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(http_api::health))
        .route("/ws/client", get(ws::ws_client_handler))
        .route("/ws/puck", get(ws::ws_puck_handler))
        .route("/api/v1/status", get(http_api::status))
        .route("/api/v1/prompts", get(http_api::list_prompts))
        .route("/api/v1/prompts/{id}", get(http_api::get_prompt))
        .route("/api/v1/prompts/{id}/audio", get(http_api::get_audio))
        .route(
            "/api/v1/prompts/{id}/asr-audio",
            get(http_api::get_asr_audio),
        )
        .route(
            "/api/v1/prompts/{id}/archive-audio",
            put(http_api::put_archive_audio),
        )
        .route("/api/v1/search", get(http_api::search))
        .route("/api/v1/export.jsonl", get(http_api::export_jsonl))
        .route("/api/v1/clients", get(http_api::list_clients))
        .route("/api/v1/clients/{id}", delete(http_api::delete_client))
        .route("/api/v1/devices", get(http_api::list_devices))
        .route("/api/v1/pucks", get(http_api::list_pucks))
        .route("/api/v1/target", post(http_api::post_target))
        .route("/api/v1/language", post(http_api::post_language))
        .route("/api/v1/config/public", get(http_api::config_public))
        .layer(middleware::from_fn(http_log_middleware))
        .with_state(state)
}

async fn http_log_middleware(req: Request, next: Next) -> Response {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let start = std::time::Instant::now();
    let resp = next.run(req).await;
    let status = resp.status().as_u16();
    let ms = start.elapsed().as_millis();
    tracing::info!(%method, path = %path, status, ms, "http");
    resp
}

pub struct RunningApp {
    pub state: AppState,
    pub router: Router,
    pub engine: EngineHandle,
    pub engine_join: tokio::task::JoinHandle<()>,
}

/// Build all components: open DB + recover, archive manager, engine actor, router.
pub async fn build_app_with(
    cfg: Arc<Config>,
    paths: Arc<ResolvedPaths>,
    asr: Arc<AsrService>,
    supervisor: Option<Arc<MlxSupervisor>>,
) -> Result<RunningApp> {
    Config::ensure_dirs(&paths)?;
    let db = Arc::new(Db::open(&paths.db_path)?);
    let recovered = db.recover_on_start(now_ms()).unwrap_or(0);
    if recovered > 0 {
        tracing::info!(
            recovered,
            "recovered interrupted prompts/deliveries on startup"
        );
    }
    let migrated = crate::archive::userdir::migrate_legacy_layout(&paths, &db);
    if migrated > 0 {
        tracing::info!(migrated, "legacy prompt audio migrated to Documents layout");
    }
    let archive = Arc::new(ArchiveManager::new(cfg.clone(), paths.clone(), db.clone()));
    let repaired = archive.repair_archive_hashes();
    if repaired > 0 {
        tracing::warn!(repaired, "repaired archive hash mismatches at startup");
    }
    let (engine, engine_join) = start_engine(
        cfg.clone(),
        paths.clone(),
        db.clone(),
        archive.clone(),
        asr.clone(),
    );
    let state = AppState {
        cfg,
        paths,
        db,
        archive,
        asr,
        engine: engine.clone(),
        supervisor,
        started: Instant::now(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        rate_limiter: Arc::new(RateLimiter::new()),
    };
    let router = build_router(state.clone());
    Ok(RunningApp {
        state,
        router,
        engine,
        engine_join,
    })
}

/// Marker helper to keep `header` import referenced in middleware-related code.
pub fn _header_const() -> axum::http::HeaderName {
    header::CONTENT_TYPE
}
