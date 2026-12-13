//! Embedded static web portal (`apps/ios-portal/dist`) served via `rust-embed`.

use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use crate::error::ApiError;

#[derive(RustEmbed)]
#[folder = "../../apps/ios-portal/dist"]
struct PortalAssets;

/// Fallback handler serving the embedded iOS Safari portal while keeping `/api/*` 404s as JSON.
pub async fn portal_fallback_handler(uri: Uri) -> Response {
    let path = uri.path();
    if path.starts_with("/api/") || path == "/api" {
        return ApiError::new(StatusCode::NOT_FOUND, "NOT_FOUND", "API endpoint not found")
            .into_response();
    }

    let trimmed = path.trim_start_matches('/');
    let asset_path = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    if let Some(content) = PortalAssets::get(asset_path) {
        return asset_response(asset_path, content.data.into_owned());
    }

    if let Some(index) = PortalAssets::get("index.html") {
        return asset_response("index.html", index.data.into_owned());
    }

    ApiError::new(
        StatusCode::NOT_FOUND,
        "PORTAL_UNAVAILABLE",
        "embedded portal assets not found",
    )
    .into_response()
}

fn asset_response(path: &str, bytes: Vec<u8>) -> Response {
    let mime = guess_mime(path);
    (
        StatusCode::OK,
        [(CONTENT_TYPE, HeaderValue::from_static(mime))],
        bytes,
    )
        .into_response()
}

fn guess_mime(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".js") {
        "application/javascript; charset=utf-8"
    } else if lower.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}
