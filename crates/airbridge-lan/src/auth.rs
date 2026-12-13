//! Bearer token authentication extractor and per-IP pairing rate limiter.

use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use chrono::Utc;

use airbridge_core::domain::entities::Device;

use crate::error::ApiError;
use crate::server::LanAppState;

/// Maximum failed pairing attempts allowed per IP within the sliding window.
pub const MAX_PAIR_FAILURES_PER_MINUTE: usize = 5;

const RATE_WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED_IPS: usize = 1024;

/// Axum extractor that validates `Authorization: Bearer <token>` and yields the active [`Device`].
#[derive(Debug, Clone)]
pub struct AuthenticatedDevice(pub Device);

impl FromRequestParts<LanAppState> for AuthenticatedDevice {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &LanAppState,
    ) -> Result<Self, Self::Rejection> {
        let Some(header_val) = parts.headers.get(AUTHORIZATION) else {
            return Err(ApiError::invalid_token("missing Authorization header"));
        };

        let Ok(raw_header) = header_val.to_str() else {
            return Err(ApiError::invalid_token("malformed Authorization header"));
        };

        let token = raw_header
            .strip_prefix("Bearer ")
            .or_else(|| raw_header.strip_prefix("bearer "))
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| ApiError::invalid_token("expected Bearer token"))?;

        let device = state
            .pairing
            .authenticate_token(Utc::now(), token)
            .await
            .map_err(|_| ApiError::invalid_token("invalid or revoked bearer token"))?;

        Ok(Self(device))
    }
}

/// Extracts the client IP from `ConnectInfo<SocketAddr>` if present, falling back to `127.0.0.1` in `oneshot` tests.
#[derive(Debug, Clone, Copy)]
pub struct ClientIp(pub IpAddr);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ConnectInfo(addr)| addr.ip())
            .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
        Ok(Self(ip))
    }
}

/// Sliding-window per-IP rate limiter for `POST /api/v1/pair`.
#[derive(Debug, Default)]
pub struct PairRateLimiter {
    attempts: Mutex<HashMap<IpAddr, VecDeque<Instant>>>,
}

impl PairRateLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `ip` has fewer than [`MAX_PAIR_FAILURES_PER_MINUTE`] failures in the last 60s.
    pub fn check_allowed(&self, ip: IpAddr, now: Instant) -> bool {
        let Ok(mut map) = self.attempts.lock() else {
            return false;
        };
        if let Some(queue) = map.get_mut(&ip) {
            prune_old(queue, now);
            queue.len() < MAX_PAIR_FAILURES_PER_MINUTE
        } else {
            true
        }
    }

    /// Records a failed pairing attempt for `ip`.
    pub fn record_failure(&self, ip: IpAddr, now: Instant) {
        let Ok(mut map) = self.attempts.lock() else {
            return;
        };
        if map.len() >= MAX_TRACKED_IPS && !map.contains_key(&ip) {
            map.retain(|_, q| {
                prune_old(q, now);
                !q.is_empty()
            });
            if map.len() >= MAX_TRACKED_IPS {
                map.clear();
            }
        }
        let queue = map.entry(ip).or_default();
        prune_old(queue, now);
        queue.push_back(now);
    }

    /// Clears rate-limit history for `ip` after a successful pairing.
    pub fn clear_ip(&self, ip: IpAddr) {
        if let Ok(mut map) = self.attempts.lock() {
            map.remove(&ip);
        }
    }
}

fn prune_old(queue: &mut VecDeque<Instant>, now: Instant) {
    while let Some(&front) = queue.front() {
        if now.saturating_duration_since(front) >= RATE_WINDOW {
            queue.pop_front();
        } else {
            break;
        }
    }
}
