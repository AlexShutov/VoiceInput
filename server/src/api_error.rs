use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use voiceinput_protocol::http::ErrorBody;
use voiceinput_protocol::{ErrorCode, ProtocolError};

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: String,
    pub message: String,
    pub details: Value,
    pub retry_after_s: Option<u64>,
}

impl ApiError {
    pub fn new(status: u16, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            code: code.into(),
            message: message.into(),
            details: Value::Object(Default::default()),
            retry_after_s: None,
        }
    }

    pub fn from_protocol(err: ProtocolError) -> Self {
        let status = err.code.http_status();
        let details = if err.details.is_null() {
            match &err.field {
                Some(f) => serde_json::json!({"field": f}),
                None => Value::Object(Default::default()),
            }
        } else {
            err.details.clone()
        };
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            code: err.code.as_str().to_string(),
            message: err.message,
            details,
            retry_after_s: None,
        }
    }

    pub fn from_code(status: u16, code: ErrorCode, message: impl Into<String>) -> Self {
        Self::new(status, code.as_str(), message)
    }

    pub fn validation(field: &str, message: impl Into<String>) -> Self {
        let mut e = Self::from_protocol(ProtocolError::validation(field, message));
        e.status = StatusCode::BAD_REQUEST;
        e
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::from_code(404, ErrorCode::NotFound, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::from_code(500, ErrorCode::InternalError, message)
    }

    pub fn with_retry_after(mut self, secs: u64) -> Self {
        self.retry_after_s = Some(secs);
        self
    }

    pub fn body(&self) -> ErrorBody {
        let mut body = ErrorBody::new(self.code.clone(), self.message.clone());
        body.error.details = self.details.clone();
        body
    }
}

impl From<ProtocolError> for ApiError {
    fn from(err: ProtocolError) -> Self {
        Self::from_protocol(err)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut resp = (self.status, Json(self.body())).into_response();
        if let Some(secs) = self.retry_after_s
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            resp.headers_mut().insert(header::RETRY_AFTER, v);
        }
        resp
    }
}
