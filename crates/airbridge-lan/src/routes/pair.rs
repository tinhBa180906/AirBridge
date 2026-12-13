//! `POST /api/v1/pair` one-time PIN verification and Bearer token issuance endpoint.

use std::time::Instant;

use axum::extract::State;
use axum::Json;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use airbridge_core::domain::entities::OsType;
use airbridge_core::domain::error::CoreError;

use crate::auth::ClientIp;
use crate::error::ApiError;
use crate::server::LanAppState;

#[derive(Debug, Deserialize)]
pub struct PairRequest {
    pub pin: String,
    pub device_name: String,
    pub os_type: OsType,
}

#[derive(Debug, Serialize)]
pub struct PairResponse {
    pub device_id: Uuid,
    pub auth_token: String,
    pub server_name: String,
}

/// Verifies a 120-second single-use pairing PIN with per-IP rate limiting.
pub async fn pair_handler(
    State(state): State<LanAppState>,
    ClientIp(client_ip): ClientIp,
    Json(req): Json<PairRequest>,
) -> Result<Json<PairResponse>, ApiError> {
    let now_inst = Instant::now();
    if !state.rate_limiter.check_allowed(client_ip, now_inst) {
        return Err(ApiError::rate_limited());
    }

    match state
        .pairing
        .complete_pairing(Utc::now(), &req.pin, req.device_name, req.os_type)
        .await
    {
        Ok(creds) => {
            state.rate_limiter.clear_ip(client_ip);
            Ok(Json(PairResponse {
                device_id: creds.device.device_id,
                auth_token: creds.auth_token,
                server_name: state.server_name,
            }))
        }
        Err(CoreError::Unauthorized(msg)) => {
            state.rate_limiter.record_failure(client_ip, now_inst);
            Err(ApiError::from(CoreError::Unauthorized(msg)))
        }
        Err(other) => Err(ApiError::from(other)),
    }
}
