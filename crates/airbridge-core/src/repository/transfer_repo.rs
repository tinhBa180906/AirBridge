//! SQLite implementation of [`TransferRepository`].

use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::domain::entities::{
    MediaFile, MediaFileStatus, TransferDirection, TransferSession, TransferSessionStatus,
};
use crate::domain::error::CoreResult;
use crate::ports::TransferRepository;
use crate::repository::sqlite::{map_sqlite_err, parse_rfc3339, parse_uuid, SqliteDatabase};

/// SQLite-backed repository for transfer sessions and media files.
#[derive(Clone, Debug)]
pub struct SqliteTransferRepository {
    db: SqliteDatabase,
}

impl SqliteTransferRepository {
    /// Creates a new [`SqliteTransferRepository`] backed by `db`.
    #[must_use]
    pub fn new(db: SqliteDatabase) -> Self {
        Self { db }
    }
}

fn row_to_session(row: &Row<'_>) -> rusqlite::Result<CoreResult<TransferSession>> {
    let id_str: String = row.get(0)?;
    let dev_str: Option<String> = row.get(1)?;
    let dir_str: String = row.get(2)?;
    let total_files_i64: i64 = row.get(3)?;
    let total_bytes_i64: i64 = row.get(4)?;
    let status_str: String = row.get(5)?;
    let created_str: String = row.get(6)?;
    let completed_str: Option<String> = row.get(7)?;

    Ok((|| {
        let device_id = dev_str.as_deref().map(parse_uuid).transpose()?;
        let completed_at = completed_str.as_deref().map(parse_rfc3339).transpose()?;
        Ok(TransferSession {
            session_id: parse_uuid(&id_str)?,
            device_id,
            direction: TransferDirection::try_from(dir_str.as_str())?,
            total_files: u32::try_from(total_files_i64).unwrap_or(0),
            total_bytes: u64::try_from(total_bytes_i64).unwrap_or(0),
            status: TransferSessionStatus::try_from(status_str.as_str())?,
            created_at: parse_rfc3339(&created_str)?,
            completed_at,
        })
    })())
}

fn row_to_media_file(row: &Row<'_>) -> rusqlite::Result<CoreResult<MediaFile>> {
    let file_id_str: String = row.get(0)?;
    let session_id_str: String = row.get(1)?;
    let original_name: String = row.get(2)?;
    let stored_path: String = row.get(3)?;
    let mime_type: String = row.get(4)?;
    let file_size_i64: i64 = row.get(5)?;
    let sha256_hash: Option<String> = row.get(6)?;
    let status_str: String = row.get(7)?;
    let copied_int: i64 = row.get(8)?;
    let temp_int: i64 = row.get(9)?;
    let expires_str: Option<String> = row.get(10)?;
    let created_str: String = row.get(11)?;

    Ok((|| {
        let expires_at = expires_str.as_deref().map(parse_rfc3339).transpose()?;
        Ok(MediaFile {
            file_id: parse_uuid(&file_id_str)?,
            session_id: parse_uuid(&session_id_str)?,
            original_name,
            stored_path,
            mime_type,
            file_size_bytes: u64::try_from(file_size_i64).unwrap_or(0),
            sha256_hash,
            status: MediaFileStatus::try_from(status_str.as_str())?,
            copied_to_clipboard: copied_int != 0,
            is_temp_source: temp_int != 0,
            expires_at,
            created_at: parse_rfc3339(&created_str)?,
        })
    })())
}

#[async_trait]
impl TransferRepository for SqliteTransferRepository {
    async fn create_session(&self, session: &TransferSession) -> CoreResult<()> {
        let session = session.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO transfer_sessions (
                        session_id, device_id, direction, total_files,
                        total_bytes, status, created_at, completed_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        session.session_id.to_string(),
                        session.device_id.map(|id| id.to_string()),
                        session.direction.as_db_str(),
                        i64::from(session.total_files),
                        i64::try_from(session.total_bytes).unwrap_or(i64::MAX),
                        session.status.as_db_str(),
                        session.created_at.to_rfc3339(),
                        session.completed_at.map(|dt| dt.to_rfc3339()),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn get_session(&self, session_id: Uuid) -> CoreResult<Option<TransferSession>> {
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT session_id, device_id, direction, total_files,
                                total_bytes, status, created_at, completed_at
                         FROM transfer_sessions WHERE session_id = ?1",
                        params![session_id.to_string()],
                        row_to_session,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn update_session_status(
        &self,
        session_id: Uuid,
        status: TransferSessionStatus,
        completed_at: Option<DateTime<Utc>>,
    ) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE transfer_sessions
                     SET status = ?1, completed_at = ?2
                     WHERE session_id = ?3",
                    params![
                        status.as_db_str(),
                        completed_at.map(|dt| dt.to_rfc3339()),
                        session_id.to_string(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn finalize_session(
        &self,
        session_id: Uuid,
        total_files: u32,
        total_bytes: u64,
        status: TransferSessionStatus,
        completed_at: Option<DateTime<Utc>>,
    ) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE transfer_sessions
                     SET total_files = ?1, total_bytes = ?2, status = ?3, completed_at = ?4
                     WHERE session_id = ?5",
                    params![
                        i64::from(total_files),
                        i64::try_from(total_bytes).unwrap_or(i64::MAX),
                        status.as_db_str(),
                        completed_at.map(|dt| dt.to_rfc3339()),
                        session_id.to_string(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn list_sessions(&self, limit: u32, offset: u32) -> CoreResult<Vec<TransferSession>> {
        self.db
            .run_blocking(move |conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT session_id, device_id, direction, total_files,
                                total_bytes, status, created_at, completed_at
                         FROM transfer_sessions
                         ORDER BY created_at DESC
                         LIMIT ?1 OFFSET ?2",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map(params![i64::from(limit), i64::from(offset)], row_to_session)
                    .map_err(map_sqlite_err)?;
                let mut items = Vec::new();
                for row in rows {
                    items.push(row.map_err(map_sqlite_err)??);
                }
                Ok(items)
            })
            .await
    }

    async fn add_media_file(&self, file: &MediaFile) -> CoreResult<()> {
        let file = file.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO media_files (
                        file_id, session_id, original_name, stored_path, mime_type,
                        file_size_bytes, sha256_hash, status, copied_to_clipboard,
                        is_temp_source, expires_at, created_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                    params![
                        file.file_id.to_string(),
                        file.session_id.to_string(),
                        file.original_name,
                        file.stored_path,
                        file.mime_type,
                        i64::try_from(file.file_size_bytes).unwrap_or(i64::MAX),
                        file.sha256_hash,
                        file.status.as_db_str(),
                        i64::from(file.copied_to_clipboard),
                        i64::from(file.is_temp_source),
                        file.expires_at.map(|dt| dt.to_rfc3339()),
                        file.created_at.to_rfc3339(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn update_media_file_status(
        &self,
        file_id: Uuid,
        status: MediaFileStatus,
        copied_to_clipboard: bool,
    ) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE media_files
                     SET status = ?1, copied_to_clipboard = ?2
                     WHERE file_id = ?3",
                    params![
                        status.as_db_str(),
                        i64::from(copied_to_clipboard),
                        file_id.to_string(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn get_media_file(&self, file_id: Uuid) -> CoreResult<Option<MediaFile>> {
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT file_id, session_id, original_name, stored_path, mime_type,
                                file_size_bytes, sha256_hash, status, copied_to_clipboard,
                                is_temp_source, expires_at, created_at
                         FROM media_files WHERE file_id = ?1",
                        params![file_id.to_string()],
                        row_to_media_file,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn mark_media_downloaded(
        &self,
        file_id: Uuid,
        now: DateTime<Utc>,
    ) -> CoreResult<Option<TransferSession>> {
        let now_str = now.to_rfc3339();
        let file_id_str = file_id.to_string();
        self.db
            .run_blocking(move |conn| {
                let tx = conn.transaction().map_err(map_sqlite_err)?;
                let session_id_str: Option<String> = tx
                    .query_row(
                        "SELECT session_id FROM media_files WHERE file_id = ?1",
                        params![file_id_str],
                        |row| row.get(0),
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;

                let Some(sid_str) = session_id_str else {
                    return Ok(None);
                };

                tx.execute(
                    "UPDATE media_files SET status = 'DOWNLOADED' WHERE file_id = ?1",
                    params![file_id_str],
                )
                .map_err(map_sqlite_err)?;

                let remaining_ready: i64 = tx
                    .query_row(
                        "SELECT COUNT(*) FROM media_files
                         WHERE session_id = ?1 AND status = 'READY_FOR_DOWNLOAD'",
                        params![sid_str],
                        |row| row.get(0),
                    )
                    .map_err(map_sqlite_err)?;

                if remaining_ready == 0 {
                    tx.execute(
                        "UPDATE transfer_sessions
                         SET status = 'COMPLETED', completed_at = ?1
                         WHERE session_id = ?2 AND status = 'PENDING_DOWNLOAD'",
                        params![now_str, sid_str],
                    )
                    .map_err(map_sqlite_err)?;
                }

                let session = tx
                    .query_row(
                        "SELECT session_id, device_id, direction, total_files,
                                total_bytes, status, created_at, completed_at
                         FROM transfer_sessions WHERE session_id = ?1",
                        params![sid_str],
                        row_to_session,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?
                    .transpose()?;

                tx.commit().map_err(map_sqlite_err)?;
                Ok(session)
            })
            .await
    }

    async fn cancel_session(
        &self,
        session_id: Uuid,
        now: DateTime<Utc>,
    ) -> CoreResult<Vec<String>> {
        let sid_str = session_id.to_string();
        let now_str = now.to_rfc3339();
        self.db
            .run_blocking(move |conn| {
                let tx = conn.transaction().map_err(map_sqlite_err)?;

                let mut temp_paths = Vec::new();
                {
                    let mut stmt = tx
                        .prepare(
                            "SELECT stored_path FROM media_files
                             WHERE session_id = ?1
                               AND status IN ('TRANSFERRING', 'READY_FOR_DOWNLOAD')
                               AND is_temp_source = 1",
                        )
                        .map_err(map_sqlite_err)?;
                    let rows = stmt
                        .query_map(params![sid_str], |row| row.get::<_, String>(0))
                        .map_err(map_sqlite_err)?;
                    for row in rows {
                        temp_paths.push(row.map_err(map_sqlite_err)?);
                    }
                }

                tx.execute(
                    "UPDATE media_files
                     SET status = 'EXPIRED'
                     WHERE session_id = ?1
                       AND status IN ('TRANSFERRING', 'READY_FOR_DOWNLOAD')",
                    params![sid_str],
                )
                .map_err(map_sqlite_err)?;

                tx.execute(
                    "UPDATE transfer_sessions
                     SET status = 'CANCELLED', completed_at = ?1
                     WHERE session_id = ?2
                       AND status IN ('IN_PROGRESS', 'PENDING_DOWNLOAD')",
                    params![now_str, sid_str],
                )
                .map_err(map_sqlite_err)?;

                tx.commit().map_err(map_sqlite_err)?;
                Ok(temp_paths)
            })
            .await
    }

    async fn list_files_for_session(&self, session_id: Uuid) -> CoreResult<Vec<MediaFile>> {
        self.db
            .run_blocking(move |conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT file_id, session_id, original_name, stored_path, mime_type,
                                file_size_bytes, sha256_hash, status, copied_to_clipboard,
                                is_temp_source, expires_at, created_at
                         FROM media_files
                         WHERE session_id = ?1
                         ORDER BY created_at ASC",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map(params![session_id.to_string()], row_to_media_file)
                    .map_err(map_sqlite_err)?;
                let mut files = Vec::new();
                for row in rows {
                    files.push(row.map_err(map_sqlite_err)??);
                }
                Ok(files)
            })
            .await
    }

    async fn list_pending_downloads(&self, now: DateTime<Utc>) -> CoreResult<Vec<MediaFile>> {
        let now_str = now.to_rfc3339();
        self.db
            .run_blocking(move |conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT file_id, session_id, original_name, stored_path, mime_type,
                                file_size_bytes, sha256_hash, status, copied_to_clipboard,
                                is_temp_source, expires_at, created_at
                         FROM media_files
                         WHERE status = 'READY_FOR_DOWNLOAD'
                           AND (expires_at IS NULL OR expires_at > ?1)
                         ORDER BY created_at DESC",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map(params![now_str], row_to_media_file)
                    .map_err(map_sqlite_err)?;
                let mut files = Vec::new();
                for row in rows {
                    files.push(row.map_err(map_sqlite_err)??);
                }
                Ok(files)
            })
            .await
    }

    async fn mark_expired_before(&self, cutoff: DateTime<Utc>) -> CoreResult<u64> {
        let expired = self.expire_overdue_pending_files(cutoff).await?;
        Ok(u64::try_from(expired.len()).unwrap_or(0))
    }

    async fn expire_overdue_pending_files(&self, now: DateTime<Utc>) -> CoreResult<Vec<MediaFile>> {
        let now_str = now.to_rfc3339();
        self.db
            .run_blocking(move |conn| {
                let tx = conn.transaction().map_err(map_sqlite_err)?;
                let mut expired_files = Vec::new();
                {
                    let mut stmt = tx
                        .prepare(
                            "SELECT file_id, session_id, original_name, stored_path, mime_type,
                                    file_size_bytes, sha256_hash, status, copied_to_clipboard,
                                    is_temp_source, expires_at, created_at
                             FROM media_files
                             WHERE status = 'READY_FOR_DOWNLOAD'
                               AND expires_at IS NOT NULL
                               AND expires_at <= ?1",
                        )
                        .map_err(map_sqlite_err)?;
                    let rows = stmt
                        .query_map(params![now_str], row_to_media_file)
                        .map_err(map_sqlite_err)?;
                    for row in rows {
                        let mut file = row.map_err(map_sqlite_err)??;
                        file.status = MediaFileStatus::Expired;
                        expired_files.push(file);
                    }
                }

                if !expired_files.is_empty() {
                    tx.execute(
                        "UPDATE media_files
                         SET status = 'EXPIRED'
                         WHERE status = 'READY_FOR_DOWNLOAD'
                           AND expires_at IS NOT NULL
                           AND expires_at <= ?1",
                        params![now_str],
                    )
                    .map_err(map_sqlite_err)?;

                    let mut session_ids: HashSet<Uuid> = HashSet::new();
                    for file in &expired_files {
                        session_ids.insert(file.session_id);
                    }

                    for sid in session_ids {
                        let sid_str = sid.to_string();
                        let ready_count: i64 = tx
                            .query_row(
                                "SELECT COUNT(*) FROM media_files
                                 WHERE session_id = ?1 AND status = 'READY_FOR_DOWNLOAD'",
                                params![sid_str],
                                |row| row.get(0),
                            )
                            .map_err(map_sqlite_err)?;

                        if ready_count == 0 {
                            let downloaded_count: i64 = tx
                                .query_row(
                                    "SELECT COUNT(*) FROM media_files
                                     WHERE session_id = ?1 AND status = 'DOWNLOADED'",
                                    params![sid_str],
                                    |row| row.get(0),
                                )
                                .map_err(map_sqlite_err)?;
                            let next_status = if downloaded_count > 0 {
                                TransferSessionStatus::Partial
                            } else {
                                TransferSessionStatus::Cancelled
                            };
                            tx.execute(
                                "UPDATE transfer_sessions
                                 SET status = ?1, completed_at = ?2
                                 WHERE session_id = ?3 AND status = 'PENDING_DOWNLOAD'",
                                params![next_status.as_db_str(), now_str, sid_str],
                            )
                            .map_err(map_sqlite_err)?;
                        }
                    }
                }

                tx.commit().map_err(map_sqlite_err)?;
                Ok(expired_files)
            })
            .await
    }

    async fn prune_terminal_sessions(&self, keep_limit: u32) -> CoreResult<u64> {
        self.db
            .run_blocking(move |conn| {
                let deleted = conn
                    .execute(
                        "DELETE FROM transfer_sessions
                         WHERE status IN ('COMPLETED', 'PARTIAL', 'FAILED', 'CANCELLED')
                           AND session_id NOT IN (
                               SELECT session_id FROM transfer_sessions
                               WHERE status IN ('COMPLETED', 'PARTIAL', 'FAILED', 'CANCELLED')
                               ORDER BY created_at DESC
                               LIMIT ?1
                           )",
                        params![i64::from(keep_limit)],
                    )
                    .map_err(map_sqlite_err)?;
                Ok(u64::try_from(deleted).unwrap_or(0))
            })
            .await
    }
}
