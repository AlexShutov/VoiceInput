use crate::config::Config;
use crate::util::ct_eq;
use axum::http::HeaderMap;
use std::collections::HashMap;
use voiceinput_protocol::ErrorCode;
use voiceinput_protocol::ProtocolError;
use voiceinput_protocol::http::ErrorBody;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthRole {
    Client,
    Puck,
    Hermes,
}

impl AuthRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuthRole::Client => "client",
            AuthRole::Puck => "puck",
            AuthRole::Hermes => "hermes",
        }
    }
}

/// Parse `Authorization: Bearer <token>` (scheme case-insensitive).
pub fn token_from_headers(headers: &HeaderMap) -> Option<String> {
    let value = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?;
    let trimmed = value.trim();
    let (scheme, rest) = trimmed.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return None;
    }
    let token = rest.trim();
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

pub fn extract_ws_token(headers: &HeaderMap, query: &HashMap<String, String>) -> Option<String> {
    if let Some(t) = token_from_headers(headers) {
        return Some(t);
    }
    query.get("token").filter(|s| !s.is_empty()).cloned()
}

pub fn match_role(cfg: &Config, token: &str) -> Option<AuthRole> {
    if ct_eq(token.as_bytes(), cfg.auth.client_token.as_bytes()) {
        Some(AuthRole::Client)
    } else if ct_eq(token.as_bytes(), cfg.auth.puck_token.as_bytes()) {
        Some(AuthRole::Puck)
    } else if ct_eq(token.as_bytes(), cfg.auth.hermes_token.as_bytes()) {
        Some(AuthRole::Hermes)
    } else {
        None
    }
}

pub fn authenticate(cfg: &Config, headers: &HeaderMap) -> Result<AuthRole, ProtocolError> {
    let token = token_from_headers(headers)
        .ok_or_else(|| ProtocolError::new(ErrorCode::AuthFailed, "missing bearer token"))?;
    match_role(cfg, &token)
        .ok_or_else(|| ProtocolError::new(ErrorCode::AuthFailed, "invalid bearer token"))
}

pub fn require_role(
    cfg: &Config,
    headers: &HeaderMap,
    allowed: &[AuthRole],
) -> Result<AuthRole, ProtocolError> {
    let role = authenticate(cfg, headers)?;
    if allowed.contains(&role) {
        Ok(role)
    } else {
        Err(ProtocolError::new(ErrorCode::Forbidden, "role not allowed"))
    }
}

/// HTTP error response body helper.
pub fn error_body_from(err: &ProtocolError) -> ErrorBody {
    ErrorBody::from_protocol(err)
}
