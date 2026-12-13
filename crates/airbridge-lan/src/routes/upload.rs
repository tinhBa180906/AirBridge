//! `POST /api/v1/transfer/upload` streaming photo/file upload endpoint.
//!
//! Supports both `multipart/form-data` (single & batch) and raw binary body
//! streams (Apple Shortcuts) with 64 KB buffered `.part` writes, on-the-fly
//! SHA-256 hashing, disk-space & max-size guards, and single-image auto-clipboard.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{FromRequest, Multipart, State};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::http::Request;
use axum::Json;
use chrono::Utc;
use futures_util::StreamExt;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncWriteExt, BufWriter};
use uuid::Uuid;

use airbridge_core::domain::entities::{
    MediaFile, MediaFileStatus, TransferDirection, TransferSession, TransferSessionStatus,
};
use airbridge_core::domain::error::CoreError;
use airbridge_core::services::{
    detect_image_mime, resolve_target_directory, resolve_unique_filepath, sanitize_filename,
    DEFAULT_MAX_FILE_SIZE_BYTES, MIN_REQUIRED_FREE_DISK_BYTES,
};

use crate::auth::AuthenticatedDevice;
use crate::error::ApiError;
use crate::server::LanAppState;

const STREAM_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize)]
pub struct UploadResponse {
    pub session_id: Uuid,
    pub status: &'static str,
    pub total_files: u32,
    pub total_bytes: u64,
    pub files: Vec<UploadedFileItem>,
}

#[derive(Debug, Serialize)]
pub struct UploadedFileItem {
    pub file_id: Uuid,
    pub original_name: String,
    pub saved_name: String,
    pub size_bytes: u64,
    pub sha256_hash: String,
    pub copied_to_clipboard: bool,
}

/// RAII drop guard that deletes an incomplete `.part` file if not disarmed.
struct PartFileGuard {
    path: Option<PathBuf>,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct SavedTempResult {
    file_id: Uuid,
    original_name: String,
    saved_name: String,
    final_path: PathBuf,
    mime_type: String,
    size_bytes: u64,
    sha256_hash: String,
}

/// Authenticated streaming upload handler supporting `multipart/form-data` and raw binary bodies.
pub async fn upload_handler(
    AuthenticatedDevice(device): AuthenticatedDevice,
    State(state): State<LanAppState>,
    req: Request<Body>,
) -> Result<Json<UploadResponse>, ApiError> {
    let now = Utc::now();
    let cfg = load_upload_config(&state).await?;

    let target_dir = resolve_target_directory(&cfg.base_save_dir, cfg.organize_by_date, now);
    tokio::fs::create_dir_all(&target_dir).await.map_err(|e| {
        ApiError::from(CoreError::Storage(format!(
            "failed to create target save directory: {e}"
        )))
    })?;

    let available_bytes = state
        .disk_space
        .available_bytes(&target_dir)
        .map_err(ApiError::from)?;
    if available_bytes < MIN_REQUIRED_FREE_DISK_BYTES {
        return Err(ApiError::from(CoreError::InsufficientDiskSpace {
            required_bytes: MIN_REQUIRED_FREE_DISK_BYTES,
            available_bytes,
        }));
    }

    let session_id = Uuid::new_v4();
    let session = TransferSession {
        session_id,
        device_id: Some(device.device_id),
        direction: TransferDirection::PhoneToPc,
        total_files: 0,
        total_bytes: 0,
        status: TransferSessionStatus::InProgress,
        created_at: now,
        completed_at: None,
    };
    state
        .transfer_repo
        .create_session(&session)
        .await
        .map_err(ApiError::from)?;

    let content_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_default();

    let saved_results = if content_type
        .to_ascii_lowercase()
        .starts_with("multipart/form-data")
    {
        handle_multipart_upload(&state, req, &target_dir, cfg.max_file_size_bytes).await
    } else {
        handle_raw_upload(
            req,
            &target_dir,
            &content_type,
            cfg.max_file_size_bytes,
            now,
        )
        .await
    };

    let saved_items = match saved_results {
        Ok(items) => items,
        Err(err) => {
            let _ = state
                .transfer_repo
                .finalize_session(
                    session_id,
                    0,
                    0,
                    TransferSessionStatus::Failed,
                    Some(Utc::now()),
                )
                .await;
            return Err(err);
        }
    };

    let mut total_bytes: u64 = 0;
    let mut response_files = Vec::with_capacity(saved_items.len());
    let single_file = saved_items.len() == 1;

    for item in saved_items {
        total_bytes = total_bytes.saturating_add(item.size_bytes);
        let mut copied_to_clipboard = false;

        if cfg.auto_copy_clipboard && single_file {
            match state.clipboard.copy_image_from_path(&item.final_path).await {
                Ok(true) => copied_to_clipboard = true,
                Ok(false) => {
                    tracing::warn!("auto-clipboard skipped or unsupported format");
                }
                Err(err) => {
                    tracing::warn!(error = %err, "auto-clipboard copy failed; upload preserved");
                }
            }
        }

        let media = MediaFile {
            file_id: item.file_id,
            session_id,
            original_name: item.original_name.clone(),
            stored_path: item.final_path.to_string_lossy().into_owned(),
            mime_type: item.mime_type,
            file_size_bytes: item.size_bytes,
            sha256_hash: Some(item.sha256_hash.clone()),
            status: MediaFileStatus::Saved,
            copied_to_clipboard,
            is_temp_source: false,
            expires_at: None,
            created_at: Utc::now(),
        };
        state
            .transfer_repo
            .add_media_file(&media)
            .await
            .map_err(ApiError::from)?;

        response_files.push(UploadedFileItem {
            file_id: item.file_id,
            original_name: item.original_name,
            saved_name: item.saved_name,
            size_bytes: item.size_bytes,
            sha256_hash: item.sha256_hash,
            copied_to_clipboard,
        });
    }

    let total_files = u32::try_from(response_files.len()).unwrap_or(u32::MAX);
    state
        .transfer_repo
        .finalize_session(
            session_id,
            total_files,
            total_bytes,
            TransferSessionStatus::Completed,
            Some(Utc::now()),
        )
        .await
        .map_err(ApiError::from)?;

    Ok(Json(UploadResponse {
        session_id,
        status: TransferSessionStatus::Completed.as_db_str(),
        total_files,
        total_bytes,
        files: response_files,
    }))
}

struct UploadConfig {
    base_save_dir: PathBuf,
    organize_by_date: bool,
    max_file_size_bytes: u64,
    auto_copy_clipboard: bool,
}

async fn load_upload_config(state: &LanAppState) -> Result<UploadConfig, ApiError> {
    let save_dir_setting = state
        .settings_repo
        .get_setting("save_directory")
        .await
        .map_err(ApiError::from)?;
    let base_save_dir = save_dir_setting
        .map(|s| s.setting_value.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| state.default_save_dir.clone());

    let organize_by_date = state
        .settings_repo
        .get_setting("organize_by_date")
        .await
        .map_err(ApiError::from)?
        .is_some_and(|s| s.setting_value.eq_ignore_ascii_case("true"));

    let max_file_size_bytes = state
        .settings_repo
        .get_setting("max_file_size_mb")
        .await
        .map_err(ApiError::from)?
        .and_then(|s| s.setting_value.trim().parse::<u64>().ok())
        .filter(|&mb| mb > 0)
        .map(|mb| mb.saturating_mul(1024 * 1024))
        .unwrap_or(DEFAULT_MAX_FILE_SIZE_BYTES);

    let auto_copy_clipboard = state
        .settings_repo
        .get_setting("auto_copy_clipboard")
        .await
        .map_err(ApiError::from)?
        .is_none_or(|s| !s.setting_value.eq_ignore_ascii_case("false"));

    Ok(UploadConfig {
        base_save_dir,
        organize_by_date,
        max_file_size_bytes,
        auto_copy_clipboard,
    })
}

async fn handle_multipart_upload(
    state: &LanAppState,
    req: Request<Body>,
    target_dir: &Path,
    max_file_size_bytes: u64,
) -> Result<Vec<SavedTempResult>, ApiError> {
    let mut multipart = Multipart::from_request(req, state)
        .await
        .map_err(|e| ApiError::from(CoreError::InvalidInput(format!("invalid multipart: {e}"))))?;

    let mut saved = Vec::new();
    while let Some(mut field) = multipart.next_field().await.map_err(|e| {
        ApiError::from(CoreError::InvalidInput(format!(
            "multipart stream error: {e}"
        )))
    })? {
        let Some(raw_filename) = field.file_name().map(str::to_string) else {
            continue;
        };
        let sanitized = sanitize_filename(&raw_filename).map_err(ApiError::from)?;
        let header_mime = field.content_type().map(str::to_string);
        let mime_type = detect_image_mime(&sanitized, header_mime.as_deref());

        let file_id = Uuid::new_v4();
        let part_path = target_dir.join(format!("{file_id}.part"));
        let mut guard = PartFileGuard::new(part_path.clone());

        let file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|e| ApiError::from(CoreError::Storage(format!("create .part failed: {e}"))))?;
        let mut writer = BufWriter::with_capacity(STREAM_BUFFER_BYTES, file);
        let mut hasher = Sha256::new();
        let mut written_bytes: u64 = 0;

        while let Some(chunk) = field.chunk().await.map_err(|e| {
            ApiError::from(CoreError::Transport(format!(
                "multipart chunk read failed: {e}"
            )))
        })? {
            written_bytes = written_bytes.saturating_add(chunk.len() as u64);
            if written_bytes > max_file_size_bytes {
                drop(writer);
                drop(guard);
                return Err(ApiError::from(CoreError::FileTooLarge {
                    size_bytes: written_bytes,
                    max_bytes: max_file_size_bytes,
                }));
            }
            hasher.update(&chunk);
            writer.write_all(&chunk).await.map_err(|e| {
                ApiError::from(CoreError::Storage(format!("write .part failed: {e}")))
            })?;
        }

        let final_path =
            finalize_part_file(writer, &part_path, target_dir, &sanitized, &mut guard).await?;

        let saved_name = final_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&sanitized)
            .to_string();

        saved.push(SavedTempResult {
            file_id,
            original_name: sanitized,
            saved_name,
            final_path,
            mime_type,
            size_bytes: written_bytes,
            sha256_hash: digest_to_hex(hasher.finalize()),
        });
    }

    if saved.is_empty() {
        return Err(ApiError::from(CoreError::InvalidInput(
            "multipart request contained no file fields".to_string(),
        )));
    }

    Ok(saved)
}

async fn handle_raw_upload(
    req: Request<Body>,
    target_dir: &Path,
    content_type: &str,
    max_file_size_bytes: u64,
    now: chrono::DateTime<Utc>,
) -> Result<Vec<SavedTempResult>, ApiError> {
    let expected_len = req
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok());

    if let Some(len) = expected_len {
        if len > max_file_size_bytes {
            return Err(ApiError::from(CoreError::FileTooLarge {
                size_bytes: len,
                max_bytes: max_file_size_bytes,
            }));
        }
    }

    let raw_name = req
        .headers()
        .get("x-file-name")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode_utf8)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_filename_from_mime(content_type, now));

    let sanitized = sanitize_filename(&raw_name).map_err(ApiError::from)?;
    let mime_type = detect_image_mime(&sanitized, Some(content_type));

    let file_id = Uuid::new_v4();
    let part_path = target_dir.join(format!("{file_id}.part"));
    let mut guard = PartFileGuard::new(part_path.clone());

    let file = tokio::fs::File::create(&part_path)
        .await
        .map_err(|e| ApiError::from(CoreError::Storage(format!("create .part failed: {e}"))))?;
    let mut writer = BufWriter::with_capacity(STREAM_BUFFER_BYTES, file);
    let mut hasher = Sha256::new();
    let mut written_bytes: u64 = 0;

    let mut stream = req.into_body().into_data_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| {
            ApiError::from(CoreError::Transport(format!("raw body stream error: {e}")))
        })?;
        written_bytes = written_bytes.saturating_add(chunk.len() as u64);
        if written_bytes > max_file_size_bytes {
            drop(writer);
            drop(guard);
            return Err(ApiError::from(CoreError::FileTooLarge {
                size_bytes: written_bytes,
                max_bytes: max_file_size_bytes,
            }));
        }
        hasher.update(&chunk);
        writer
            .write_all(&chunk)
            .await
            .map_err(|e| ApiError::from(CoreError::Storage(format!("write .part failed: {e}"))))?;
    }

    if let Some(expected) = expected_len {
        if written_bytes != expected {
            drop(writer);
            drop(guard);
            return Err(ApiError::from(CoreError::InvalidInput(format!(
                "Content-Length mismatch: expected {expected} bytes, received {written_bytes}"
            ))));
        }
    }

    if written_bytes == 0 {
        drop(writer);
        drop(guard);
        return Err(ApiError::from(CoreError::InvalidInput(
            "upload body is empty".to_string(),
        )));
    }

    let final_path =
        finalize_part_file(writer, &part_path, target_dir, &sanitized, &mut guard).await?;
    let saved_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&sanitized)
        .to_string();

    Ok(vec![SavedTempResult {
        file_id,
        original_name: sanitized,
        saved_name,
        final_path,
        mime_type,
        size_bytes: written_bytes,
        sha256_hash: digest_to_hex(hasher.finalize()),
    }])
}

async fn finalize_part_file(
    mut writer: BufWriter<tokio::fs::File>,
    part_path: &Path,
    target_dir: &Path,
    sanitized_name: &str,
    guard: &mut PartFileGuard,
) -> Result<PathBuf, ApiError> {
    writer
        .flush()
        .await
        .map_err(|e| ApiError::from(CoreError::Storage(format!("flush .part failed: {e}"))))?;
    let inner = writer.into_inner();
    inner
        .sync_all()
        .await
        .map_err(|e| ApiError::from(CoreError::Storage(format!("sync_all .part failed: {e}"))))?;
    drop(inner);

    let final_path = resolve_unique_filepath(target_dir, sanitized_name).map_err(ApiError::from)?;
    tokio::fs::rename(part_path, &final_path)
        .await
        .map_err(|e| ApiError::from(CoreError::Storage(format!("atomic rename failed: {e}"))))?;
    guard.disarm();
    Ok(final_path)
}

fn digest_to_hex(digest: impl AsRef<[u8]>) -> String {
    let mut hex = String::with_capacity(64);
    for b in digest.as_ref() {
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

fn fallback_filename_from_mime(content_type: &str, now: chrono::DateTime<Utc>) -> String {
    let lower = content_type.to_ascii_lowercase();
    let ext = if lower.contains("heic") {
        "HEIC"
    } else if lower.contains("heif") {
        "HEIF"
    } else if lower.contains("jpeg") || lower.contains("jpg") {
        "JPG"
    } else if lower.contains("png") {
        "PNG"
    } else if lower.contains("webp") {
        "WEBP"
    } else {
        "bin"
    };
    format!("photo_{}.{ext}", now.format("%Y%m%d_%H%M%S"))
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'%') {
            if let (Some(&h1), Some(&h2)) = (bytes.get(i + 1), bytes.get(i + 2)) {
                if let (Some(d1), Some(d2)) = ((h1 as char).to_digit(16), (h2 as char).to_digit(16))
                {
                    out.push(((d1 << 4) | d2) as u8);
                    i += 3;
                    continue;
                }
            }
        }
        if let Some(&b) = bytes.get(i) {
            out.push(b);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
