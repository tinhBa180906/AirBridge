//! Typed domain and port error definitions.

use thiserror::Error;

/// Unified error type returned by `airbridge-core` domain services and ports.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CoreError {
    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("unauthorized: {0}")]
    Unauthorized(String),

    #[error("{entity} not found: {id}")]
    NotFound { entity: &'static str, id: String },

    #[error("conflict: {0}")]
    Conflict(String),

    #[error("path traversal attempt blocked: {0}")]
    PathTraversalAttempt(String),

    #[error("file size {size_bytes} bytes exceeds maximum allowed {max_bytes} bytes")]
    FileTooLarge { size_bytes: u64, max_bytes: u64 },

    #[error("insufficient disk space: required {required_bytes} bytes, available {available_bytes} bytes")]
    InsufficientDiskSpace {
        required_bytes: u64,
        available_bytes: u64,
    },

    #[error("BLE unavailable: {0}")]
    BleUnavailable(String),

    #[error("storage error: {0}")]
    Storage(String),

    #[error("transport error: {0}")]
    Transport(String),

    #[error("OS integration error: {0}")]
    OsIntegration(String),
}

/// Convenience result alias for `airbridge-core`.
pub type CoreResult<T> = Result<T, CoreError>;
