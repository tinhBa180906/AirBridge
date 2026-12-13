//! `GET /api/v1/health` public endpoint.

use axum::Json;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub app_name: &'static str,
    pub version: &'static str,
}

/// Public health check endpoint.
pub async fn health_handler() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        app_name: "AirBridge",
        version: env!("CARGO_PKG_VERSION"),
    })
}
