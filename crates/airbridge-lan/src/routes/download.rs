//! Authenticated PC-to-iOS pending queue, thumbnail, streaming download, and ack routes.

use std::io::Cursor;
use std::path::Path;

use axum::body::Body;
use axum::extract::{Path as AxumPath, State};
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, Utc};
use image::codecs::jpeg::JpegEncoder;
use serde::Serialize;
use tokio_util::io::ReaderStream;
use uuid::Uuid;

use airbridge_core::domain::entities::{MediaFile, MediaFileStatus};
use airbridge_core::domain::error::CoreError;

use crate::auth::AuthenticatedDevice;
use crate::error::ApiError;
use crate::server::LanAppState;

const DOWNLOAD_STREAM_BUFFER: usize = 64 * 1024;
const THUMBNAIL_MAX_DIMENSION: u32 = 320;
const THUMBNAIL_JPEG_QUALITY: u8 = 80;

#[derive(Debug, Serialize)]
pub struct PendingFilesResponse {
    pub files: Vec<PendingFileDto>,
}

#[derive(Debug, Serialize)]
pub struct PendingFileDto {
    pub file_id: Uuid,
    pub session_id: Uuid,
    pub original_name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub expires_at: Option<DateTime<Utc>>,
    pub thumbnail_url: String,
    pub download_url: String,
}

#[derive(Debug, Serialize)]
pub struct AckResponse {
    pub file_id: Uuid,
    pub status: &'static str,
}

/// `GET /api/v1/transfer/pending` — lists non-expired files queued for iOS download.
pub async fn pending_handler(
    AuthenticatedDevice(_device): AuthenticatedDevice,
    State(state): State<LanAppState>,
) -> Result<Json<PendingFilesResponse>, ApiError> {
    let now = Utc::now();
    let files = state
        .transfer_repo
        .list_pending_downloads(now)
        .await
        .map_err(ApiError::from)?;

    let dtos = files
        .into_iter()
        .map(|f| PendingFileDto {
            file_id: f.file_id,
            session_id: f.session_id,
            original_name: f.original_name,
            mime_type: f.mime_type,
            size_bytes: f.file_size_bytes,
            expires_at: f.expires_at,
            thumbnail_url: format!("/api/v1/transfer/thumbnail/{}", f.file_id),
            download_url: format!("/api/v1/transfer/download/{}", f.file_id),
        })
        .collect();

    Ok(Json(PendingFilesResponse { files: dtos }))
}

/// `GET /api/v1/transfer/thumbnail/{file_id}` — returns <= 320px JPEG or inline SVG placeholder.
pub async fn thumbnail_handler(
    AuthenticatedDevice(_device): AuthenticatedDevice,
    State(state): State<LanAppState>,
    AxumPath(file_id): AxumPath<Uuid>,
) -> Result<Response, ApiError> {
    let media = load_active_media(&state, file_id).await?;
    let path = std::path::PathBuf::from(&media.stored_path);

    if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
        return Err(ApiError::from(CoreError::NotFound {
            entity: "MediaFile",
            id: file_id.to_string(),
        }));
    }

    let original_name = media.original_name.clone();
    let encoded_jpeg = tokio::task::spawn_blocking(move || generate_jpeg_thumbnail(&path))
        .await
        .map_err(|_| {
            ApiError::from(CoreError::OsIntegration(
                "thumbnail worker task failed".to_string(),
            ))
        })?;

    match encoded_jpeg {
        Some(bytes) => Ok((
            StatusCode::OK,
            [(CONTENT_TYPE, HeaderValue::from_static("image/jpeg"))],
            bytes,
        )
            .into_response()),
        None => {
            let ext = original_name
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_uppercase())
                .filter(|e| !e.is_empty() && e.len() <= 6)
                .unwrap_or_else(|| "FILE".to_string());
            let svg = placeholder_svg(&ext);
            Ok((
                StatusCode::OK,
                [(CONTENT_TYPE, HeaderValue::from_static("image/svg+xml"))],
                svg,
            )
                .into_response())
        }
    }
}

/// `GET /api/v1/transfer/download/{file_id}` — streams the untouched original file (64 KB chunks).
pub async fn download_handler(
    AuthenticatedDevice(_device): AuthenticatedDevice,
    State(state): State<LanAppState>,
    AxumPath(file_id): AxumPath<Uuid>,
) -> Result<Response, ApiError> {
    let media = load_active_media(&state, file_id).await?;
    let path = std::path::PathBuf::from(&media.stored_path);

    let file = tokio::fs::File::open(&path).await.map_err(|_| {
        ApiError::from(CoreError::NotFound {
            entity: "MediaFile",
            id: file_id.to_string(),
        })
    })?;
    let metadata = file.metadata().await.map_err(|e| {
        ApiError::from(CoreError::Storage(format!(
            "failed to read file metadata: {e}"
        )))
    })?;

    let stream = ReaderStream::with_capacity(file, DOWNLOAD_STREAM_BUFFER);
    let body = Body::from_stream(stream);

    let content_type = HeaderValue::from_str(&media.mime_type)
        .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream"));
    let content_len = HeaderValue::from_str(&metadata.len().to_string())
        .unwrap_or_else(|_| HeaderValue::from_static("0"));
    let disp_val = format!(
        "attachment; filename=\"{}\"",
        sanitize_disposition_filename(&media.original_name)
    );
    let content_disp = HeaderValue::from_str(&disp_val)
        .unwrap_or_else(|_| HeaderValue::from_static("attachment; filename=\"download.bin\""));

    let _ = state
        .transfer_repo
        .mark_media_downloaded(file_id, Utc::now())
        .await
        .map_err(ApiError::from)?;

    Ok((
        StatusCode::OK,
        [
            (CONTENT_TYPE, content_type),
            (CONTENT_LENGTH, content_len),
            (CONTENT_DISPOSITION, content_disp),
        ],
        body,
    )
        .into_response())
}

/// `POST /api/v1/transfer/ack/{file_id}` — marks a file downloaded and completes session if done.
pub async fn ack_handler(
    AuthenticatedDevice(_device): AuthenticatedDevice,
    State(state): State<LanAppState>,
    AxumPath(file_id): AxumPath<Uuid>,
) -> Result<Json<AckResponse>, ApiError> {
    let maybe_session = state
        .transfer_repo
        .mark_media_downloaded(file_id, Utc::now())
        .await
        .map_err(ApiError::from)?;

    if maybe_session.is_none() {
        return Err(ApiError::from(CoreError::NotFound {
            entity: "MediaFile",
            id: file_id.to_string(),
        }));
    }

    Ok(Json(AckResponse {
        file_id,
        status: MediaFileStatus::Downloaded.as_db_str(),
    }))
}

async fn load_active_media(state: &LanAppState, file_id: Uuid) -> Result<MediaFile, ApiError> {
    let Some(media) = state
        .transfer_repo
        .get_media_file(file_id)
        .await
        .map_err(ApiError::from)?
    else {
        return Err(ApiError::from(CoreError::NotFound {
            entity: "MediaFile",
            id: file_id.to_string(),
        }));
    };

    let now = Utc::now();
    if media.status == MediaFileStatus::Expired || media.expires_at.is_some_and(|exp| exp <= now) {
        return Err(ApiError::from(CoreError::NotFound {
            entity: "MediaFile",
            id: file_id.to_string(),
        }));
    }

    Ok(media)
}

fn generate_jpeg_thumbnail(path: &Path) -> Option<Vec<u8>> {
    let img = image::open(path).ok()?;
    let thumb = img.thumbnail(THUMBNAIL_MAX_DIMENSION, THUMBNAIL_MAX_DIMENSION);
    let mut out = Cursor::new(Vec::new());
    let encoder = JpegEncoder::new_with_quality(&mut out, THUMBNAIL_JPEG_QUALITY);
    thumb.to_rgb8().write_with_encoder(encoder).ok()?;
    Some(out.into_inner())
}

fn placeholder_svg(ext: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="320" viewBox="0 0 320 320"><rect width="320" height="320" rx="24" fill="#1c1c1e"/><text x="160" y="172" text-anchor="middle" fill="#f5f5f7" font-family="-apple-system,sans-serif" font-size="42" font-weight="700">{ext}</text></svg>"##
    )
}

fn sanitize_disposition_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| c.is_ascii() && !c.is_control() && c != '"' && c != '\\' && c != ';')
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "download.bin".to_string()
    } else {
        trimmed.to_string()
    }
}
