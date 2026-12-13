//! HTTP API error responses conforming to the AirBridge Phase 2.4A JSON schema.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

use airbridge_core::domain::error::CoreError;

#[derive(Debug, Serialize)]
struct ErrorEnvelope<'a> {
    error: ErrorBody<'a>,
}

#[derive(Debug, Serialize)]
struct ErrorBody<'a> {
    code: &'a str,
    message: &'a str,
}

/// Structured HTTP error returned by all `airbridge-lan` endpoints.
#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    #[must_use]
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn invalid_token(message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "INVALID_TOKEN", message)
    }

    #[must_use]
    pub fn rate_limited() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "RATE_LIMITED",
            "too many failed pairing attempts; try again in 60 seconds",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorEnvelope {
            error: ErrorBody {
                code: self.code,
                message: &self.message,
            },
        };
        (self.status, Json(body)).into_response()
    }
}

impl From<CoreError> for ApiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::InvalidInput(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "INVALID_INPUT", msg)
            }
            CoreError::Unauthorized(msg) => {
                Self::new(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", msg)
            }
            CoreError::NotFound { entity, id } => Self::new(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                format!("{entity} not found: {id}"),
            ),
            CoreError::Conflict(msg) => Self::new(StatusCode::CONFLICT, "CONFLICT", msg),
            CoreError::PathTraversalAttempt(msg) => {
                Self::new(StatusCode::BAD_REQUEST, "PATH_TRAVERSAL_BLOCKED", msg)
            }
            CoreError::FileTooLarge {
                size_bytes,
                max_bytes,
            } => Self::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "FILE_TOO_LARGE",
                format!("file size {size_bytes} exceeds limit of {max_bytes} bytes"),
            ),
            CoreError::InsufficientDiskSpace {
                required_bytes,
                available_bytes,
            } => Self::new(
                StatusCode::INSUFFICIENT_STORAGE,
                "INSUFFICIENT_DISK_SPACE",
                format!("insufficient disk space: need {required_bytes}, have {available_bytes}"),
            ),
            CoreError::BleUnavailable(_)
            | CoreError::Storage(_)
            | CoreError::Transport(_)
            | CoreError::OsIntegration(_) => Self::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL_ERROR",
                "internal server error",
            ),
        }
    }
}
