//! Pure filename sanitization, MIME detection, path containment checks,
//! and conflict-free file path resolution for AirBridge transfers.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::domain::entities::{
    MediaFile, MediaFileStatus, TransferDirection, TransferSession, TransferSessionStatus,
};
use crate::domain::error::{CoreError, CoreResult};
use crate::ports::{SettingsRepository, TransferRepository};

const DEFAULT_PENDING_DOWNLOAD_TTL_MINUTES: i64 = 30;

/// Minimum free disk space required before accepting an incoming upload (500 MB).
pub const MIN_REQUIRED_FREE_DISK_BYTES: u64 = 500 * 1024 * 1024;

/// Default maximum upload size per file (100 MB).
pub const DEFAULT_MAX_FILE_SIZE_BYTES: u64 = 100 * 1024 * 1024;

const MAX_FILENAME_CHARS: usize = 180;

const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const FORBIDDEN_FILENAME_CHARS: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

/// Validates and sanitizes an untrusted filename from an HTTP upload.
///
/// Rejects path traversal attempts (`..`, `/`, `\`, `\0`) and Windows reserved
/// device names, strips control/forbidden characters, and caps length at 180 chars
/// while preserving the file extension.
pub fn sanitize_filename(raw_name: &str) -> CoreResult<String> {
    if raw_name.contains('\0')
        || raw_name.contains('/')
        || raw_name.contains('\\')
        || raw_name == "."
        || raw_name == ".."
        || raw_name.contains("..")
    {
        return Err(CoreError::PathTraversalAttempt(
            "filename contains forbidden path traversal or separator characters".to_string(),
        ));
    }

    let cleaned: String = raw_name
        .chars()
        .filter(|&c| !c.is_control() && !FORBIDDEN_FILENAME_CHARS.contains(&c))
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']);

    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(CoreError::InvalidInput(
            "filename is empty after sanitization".to_string(),
        ));
    }

    let stem_for_reserved = trimmed.split('.').next().unwrap_or(trimmed);
    if WINDOWS_RESERVED_NAMES
        .iter()
        .any(|&res| stem_for_reserved.eq_ignore_ascii_case(res))
    {
        return Err(CoreError::InvalidInput(format!(
            "filename '{trimmed}' uses a reserved Windows device name"
        )));
    }

    Ok(truncate_preserving_extension(trimmed, MAX_FILENAME_CHARS))
}

fn truncate_preserving_extension(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }

    if let Some((stem, ext)) = name.rsplit_once('.') {
        if !stem.is_empty() && !ext.is_empty() && ext.chars().count() <= 16 {
            let ext_with_dot_len = ext.chars().count() + 1;
            if max_chars > ext_with_dot_len {
                let allowed_stem = max_chars - ext_with_dot_len;
                let truncated_stem: String = stem.chars().take(allowed_stem).collect();
                return format!("{truncated_stem}.{ext}");
            }
        }
    }

    name.chars().take(max_chars).collect()
}

/// Infers an accurate image MIME type from file extension, falling back to `header_mime`.
#[must_use]
pub fn detect_image_mime(filename: &str, header_mime: Option<&str>) -> String {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    let by_ext = match ext.as_str() {
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "dng" => Some("image/x-adobe-dng"),
        "raw" => Some("image/x-raw"),
        _ => None,
    };

    if let Some(mime) = by_ext {
        return mime.to_string();
    }

    if let Some(hdr) = header_mime {
        let trimmed = hdr.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("application/octet-stream") {
            return trimmed.to_string();
        }
    }

    "application/octet-stream".to_string()
}

/// Verifies that `candidate` does not escape `root_dir` via traversal or symlinks.
pub fn ensure_path_within_root(root_dir: &Path, candidate: &Path) -> CoreResult<()> {
    if candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(CoreError::PathTraversalAttempt(
            "candidate path contains '..'".to_string(),
        ));
    }

    let canonical_root = std::fs::canonicalize(root_dir).map_err(|e| {
        CoreError::Storage(format!(
            "failed to canonicalize root directory '{}': {e}",
            root_dir.display()
        ))
    })?;

    let canonical_candidate = if candidate.exists() {
        std::fs::canonicalize(candidate).map_err(|e| {
            CoreError::Storage(format!(
                "failed to canonicalize target path '{}': {e}",
                candidate.display()
            ))
        })?
    } else {
        let Some(parent) = candidate.parent() else {
            return Err(CoreError::PathTraversalAttempt(
                "candidate path has no parent directory".to_string(),
            ));
        };
        let Some(file_name) = candidate.file_name() else {
            return Err(CoreError::PathTraversalAttempt(
                "candidate path has no file name".to_string(),
            ));
        };
        let canonical_parent = std::fs::canonicalize(parent).map_err(|e| {
            CoreError::Storage(format!(
                "failed to canonicalize target parent '{}': {e}",
                parent.display()
            ))
        })?;
        canonical_parent.join(file_name)
    };

    if !canonical_candidate.starts_with(&canonical_root) {
        return Err(CoreError::PathTraversalAttempt(
            "resolved path escapes root storage directory".to_string(),
        ));
    }

    Ok(())
}

/// Resolves the destination directory, optionally appending a `YYYY-MM-DD` subfolder.
#[must_use]
pub fn resolve_target_directory(
    base_dir: &Path,
    organize_by_date: bool,
    now: DateTime<Utc>,
) -> PathBuf {
    if organize_by_date {
        base_dir.join(now.format("%Y-%m-%d").to_string())
    } else {
        base_dir.to_path_buf()
    }
}

/// Resolves a collision-free file path inside `dir` (e.g., `IMG_1024_1.HEIC`).
pub fn resolve_unique_filepath(dir: &Path, sanitized_name: &str) -> CoreResult<PathBuf> {
    let initial = dir.join(sanitized_name);
    ensure_path_within_root(dir, &initial)?;
    if !initial.exists() {
        return Ok(initial);
    }

    let (stem, ext) = match sanitized_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (sanitized_name, None),
    };

    for index in 1_u32..=10_000 {
        let next_name = match ext {
            Some(e) => format!("{stem}_{index}.{e}"),
            None => format!("{stem}_{index}"),
        };
        let candidate = dir.join(&next_name);
        ensure_path_within_root(dir, &candidate)?;
        if !candidate.exists() {
            return Ok(candidate);
        }
    }

    Err(CoreError::Conflict(format!(
        "exhausted unique filename suffixes for '{sanitized_name}'"
    )))
}

/// Descriptor for a local file queued for PC-to-iOS download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundFileDescriptor {
    pub original_name: String,
    pub stored_path: String,
    pub mime_type: String,
    pub file_size_bytes: u64,
    pub is_temp_source: bool,
}

/// Orchestrates PC-to-iOS pending download sessions and cancellation.
#[derive(Clone)]
pub struct OutboundTransferService {
    transfers: Arc<dyn TransferRepository>,
    settings: Arc<dyn SettingsRepository>,
}

impl OutboundTransferService {
    /// Creates a new [`OutboundTransferService`].
    #[must_use]
    pub fn new(
        transfers: Arc<dyn TransferRepository>,
        settings: Arc<dyn SettingsRepository>,
    ) -> Self {
        Self {
            transfers,
            settings,
        }
    }

    /// Enqueues local files for iOS download with the configured TTL (default 30m).
    pub async fn enqueue_files(
        &self,
        device_id: Option<Uuid>,
        files: Vec<OutboundFileDescriptor>,
        now: DateTime<Utc>,
    ) -> CoreResult<(TransferSession, Vec<MediaFile>)> {
        if files.is_empty() {
            return Err(CoreError::InvalidInput(
                "cannot enqueue empty outbound file list".to_string(),
            ));
        }

        let ttl_minutes = self.read_pending_ttl_minutes().await?;
        let expires_at = Some(now + Duration::minutes(ttl_minutes));

        let session_id = Uuid::new_v4();
        let total_files = u32::try_from(files.len()).unwrap_or(u32::MAX);
        let total_bytes = files
            .iter()
            .fold(0_u64, |acc, f| acc.saturating_add(f.file_size_bytes));

        let session = TransferSession {
            session_id,
            device_id,
            direction: TransferDirection::PcToPhone,
            total_files,
            total_bytes,
            status: TransferSessionStatus::PendingDownload,
            created_at: now,
            completed_at: None,
        };
        self.transfers.create_session(&session).await?;

        let mut created_files = Vec::with_capacity(files.len());
        for desc in files {
            let media = MediaFile {
                file_id: Uuid::new_v4(),
                session_id,
                original_name: desc.original_name,
                stored_path: desc.stored_path,
                mime_type: desc.mime_type,
                file_size_bytes: desc.file_size_bytes,
                sha256_hash: None,
                status: MediaFileStatus::ReadyForDownload,
                copied_to_clipboard: false,
                is_temp_source: desc.is_temp_source,
                expires_at,
                created_at: now,
            };
            self.transfers.add_media_file(&media).await?;
            created_files.push(media);
        }

        Ok((session, created_files))
    }

    /// Cancels an active transfer session and returns temp source paths to clean up.
    pub async fn cancel_session(
        &self,
        session_id: Uuid,
        now: DateTime<Utc>,
    ) -> CoreResult<Vec<String>> {
        self.transfers.cancel_session(session_id, now).await
    }

    async fn read_pending_ttl_minutes(&self) -> CoreResult<i64> {
        let Some(setting) = self
            .settings
            .get_setting("pending_download_ttl_minutes")
            .await?
        else {
            return Ok(DEFAULT_PENDING_DOWNLOAD_TTL_MINUTES);
        };
        Ok(setting
            .setting_value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|&m| m > 0)
            .unwrap_or(DEFAULT_PENDING_DOWNLOAD_TTL_MINUTES))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tempfile::tempdir;

    #[test]
    fn sanitize_filename_blocks_traversal_and_reserved_names() {
        for bad in [
            "../evil.jpg",
            "a/b.png",
            "a\\b.png",
            "a\0b.png",
            "..",
            ".",
            "...",
        ] {
            assert!(matches!(
                sanitize_filename(bad),
                Err(CoreError::PathTraversalAttempt(_))
            ));
        }

        for reserved in ["CON", "nul.heic", "COM1.jpg", "lpt9.png", "   "] {
            assert!(matches!(
                sanitize_filename(reserved),
                Err(CoreError::InvalidInput(_))
            ));
        }

        assert_eq!(
            sanitize_filename("Ảnh_kỷ_niệm:01?.HEIC ").unwrap(),
            "Ảnh_kỷ_niệm01.HEIC"
        );

        let long_name = format!("{}.HEIC", "a".repeat(220));
        let truncated = sanitize_filename(&long_name).unwrap();
        assert_eq!(truncated.chars().count(), MAX_FILENAME_CHARS);
        assert!(truncated.ends_with(".HEIC"));
    }

    #[test]
    fn detect_image_mime_maps_extensions_and_fallbacks() {
        assert_eq!(detect_image_mime("IMG_1.HEIC", None), "image/heic");
        assert_eq!(detect_image_mime("photo.JPG", None), "image/jpeg");
        assert_eq!(detect_image_mime("clip.png", None), "image/png");
        assert_eq!(
            detect_image_mime("unknown.bin", Some("image/webp")),
            "image/webp"
        );
        assert_eq!(
            detect_image_mime("unknown.bin", Some("application/octet-stream")),
            "application/octet-stream"
        );
    }

    #[test]
    fn resolve_target_directory_and_unique_filepath_prevent_overwrites() {
        let dir = tempdir().unwrap();
        let dt = Utc.with_ymd_and_hms(2026, 12, 13, 10, 0, 0).unwrap();
        assert_eq!(
            resolve_target_directory(dir.path(), true, dt),
            dir.path().join("2026-12-13")
        );
        assert_eq!(resolve_target_directory(dir.path(), false, dt), dir.path());

        let first = resolve_unique_filepath(dir.path(), "IMG_1024.HEIC").unwrap();
        assert_eq!(first, dir.path().join("IMG_1024.HEIC"));
        std::fs::write(&first, b"one").unwrap();

        let second = resolve_unique_filepath(dir.path(), "IMG_1024.HEIC").unwrap();
        assert_eq!(second, dir.path().join("IMG_1024_1.HEIC"));
    }
}
