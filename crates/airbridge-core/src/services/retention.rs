//! Background retention cleanup service for notification history, expired
//! PC-to-iOS pending downloads, and terminal transfer session pruning.

use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::domain::error::CoreResult;
use crate::ports::{NotificationRepository, SettingsRepository, TransferRepository};

const DEFAULT_NOTIF_RETENTION_HOURS: i64 = 24;
const DEFAULT_MAX_HISTORY_SESSIONS: u32 = 500;

/// Summary of actions performed during a single [`RetentionService`] pass.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RetentionReport {
    pub deleted_notifications: usize,
    pub expired_media_files: usize,
    pub expired_temp_paths: Vec<String>,
    pub pruned_sessions: usize,
}

/// Coordinates periodic cleanup of expired records in SQLite.
#[derive(Clone)]
pub struct RetentionService {
    transfers: Arc<dyn TransferRepository>,
    notifications: Arc<dyn NotificationRepository>,
    settings: Arc<dyn SettingsRepository>,
}

impl RetentionService {
    /// Creates a new [`RetentionService`] using the supplied repository ports.
    #[must_use]
    pub fn new(
        transfers: Arc<dyn TransferRepository>,
        notifications: Arc<dyn NotificationRepository>,
        settings: Arc<dyn SettingsRepository>,
    ) -> Self {
        Self {
            transfers,
            notifications,
            settings,
        }
    }

    /// Executes one deterministic retention cleanup pass relative to `now`.
    pub async fn run_cleanup_once(&self, now: DateTime<Utc>) -> CoreResult<RetentionReport> {
        let retention_hours = self.read_notif_retention_hours().await?;
        let notif_cutoff = now - Duration::hours(retention_hours);
        let deleted_notifs = self.notifications.delete_logs_before(notif_cutoff).await?;

        let expired_files = self.transfers.expire_overdue_pending_files(now).await?;
        let expired_temp_paths = expired_files
            .iter()
            .filter(|f| f.is_temp_source)
            .map(|f| f.stored_path.clone())
            .collect();

        let max_sessions = self.read_max_history_sessions().await?;
        let pruned_sessions = self.transfers.prune_terminal_sessions(max_sessions).await?;

        Ok(RetentionReport {
            deleted_notifications: usize::try_from(deleted_notifs).unwrap_or(usize::MAX),
            expired_media_files: expired_files.len(),
            expired_temp_paths,
            pruned_sessions: usize::try_from(pruned_sessions).unwrap_or(usize::MAX),
        })
    }

    async fn read_notif_retention_hours(&self) -> CoreResult<i64> {
        let Some(setting) = self.settings.get_setting("notif_retention_hours").await? else {
            return Ok(DEFAULT_NOTIF_RETENTION_HOURS);
        };
        Ok(setting
            .setting_value
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|&h| h > 0)
            .unwrap_or(DEFAULT_NOTIF_RETENTION_HOURS))
    }

    async fn read_max_history_sessions(&self) -> CoreResult<u32> {
        let Some(setting) = self.settings.get_setting("max_history_sessions").await? else {
            return Ok(DEFAULT_MAX_HISTORY_SESSIONS);
        };
        Ok(setting
            .setting_value
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&cap| cap > 0)
            .unwrap_or(DEFAULT_MAX_HISTORY_SESSIONS))
    }
}
