//! Persistence port traits implemented by the SQLite repository adapter (WBS 1.2).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::domain::entities::{
    AppSetting, Device, MediaFile, MediaFileStatus, NotificationLog, NotificationRule,
    TransferSession, TransferSessionStatus,
};
use crate::domain::error::CoreResult;

/// Persistence contract for paired mobile devices.
#[async_trait]
pub trait DeviceRepository: Send + Sync {
    async fn upsert_device(&self, device: &Device) -> CoreResult<()>;
    async fn find_by_id(&self, device_id: Uuid) -> CoreResult<Option<Device>>;
    async fn find_by_token_hash(&self, token_hash: &str) -> CoreResult<Option<Device>>;
    async fn find_by_ble_address(&self, ble_address: &str) -> CoreResult<Option<Device>>;
    async fn list_active(&self) -> CoreResult<Vec<Device>>;
    async fn update_last_seen(&self, device_id: Uuid, seen_at: DateTime<Utc>) -> CoreResult<()>;
    async fn deactivate(&self, device_id: Uuid) -> CoreResult<()>;
}

/// Persistence contract for transfer sessions and media file items.
#[async_trait]
pub trait TransferRepository: Send + Sync {
    async fn create_session(&self, session: &TransferSession) -> CoreResult<()>;
    async fn get_session(&self, session_id: Uuid) -> CoreResult<Option<TransferSession>>;
    async fn update_session_status(
        &self,
        session_id: Uuid,
        status: TransferSessionStatus,
        completed_at: Option<DateTime<Utc>>,
    ) -> CoreResult<()>;
    async fn finalize_session(
        &self,
        session_id: Uuid,
        total_files: u32,
        total_bytes: u64,
        status: TransferSessionStatus,
        completed_at: Option<DateTime<Utc>>,
    ) -> CoreResult<()>;
    async fn list_sessions(&self, limit: u32, offset: u32) -> CoreResult<Vec<TransferSession>>;
    async fn add_media_file(&self, file: &MediaFile) -> CoreResult<()>;
    async fn update_media_file_status(
        &self,
        file_id: Uuid,
        status: MediaFileStatus,
        copied_to_clipboard: bool,
    ) -> CoreResult<()>;
    async fn get_media_file(&self, file_id: Uuid) -> CoreResult<Option<MediaFile>>;
    async fn mark_media_downloaded(
        &self,
        file_id: Uuid,
        now: DateTime<Utc>,
    ) -> CoreResult<Option<TransferSession>>;
    async fn cancel_session(&self, session_id: Uuid, now: DateTime<Utc>)
        -> CoreResult<Vec<String>>;
    async fn list_files_for_session(&self, session_id: Uuid) -> CoreResult<Vec<MediaFile>>;
    async fn list_pending_downloads(&self, now: DateTime<Utc>) -> CoreResult<Vec<MediaFile>>;
    async fn mark_expired_before(&self, cutoff: DateTime<Utc>) -> CoreResult<u64>;
    async fn expire_overdue_pending_files(&self, now: DateTime<Utc>) -> CoreResult<Vec<MediaFile>>;
    async fn prune_terminal_sessions(&self, keep_limit: u32) -> CoreResult<u64>;
}

/// Persistence contract for per-app notification rules and notification history logs.
#[async_trait]
pub trait NotificationRepository: Send + Sync {
    async fn upsert_rule(&self, rule: &NotificationRule) -> CoreResult<i64>;
    async fn get_rule(
        &self,
        device_id: Uuid,
        app_bundle_id: &str,
    ) -> CoreResult<Option<NotificationRule>>;
    async fn list_rules_for_device(&self, device_id: Uuid) -> CoreResult<Vec<NotificationRule>>;
    async fn insert_log(&self, log: &NotificationLog) -> CoreResult<i64>;
    async fn mark_dismissed(&self, device_id: Uuid, ancs_uid: u32) -> CoreResult<()>;
    async fn list_recent_logs(&self, limit: u32) -> CoreResult<Vec<NotificationLog>>;
    async fn delete_logs_before(&self, cutoff: DateTime<Utc>) -> CoreResult<u64>;
}

/// Persistence contract for key-value application settings.
#[async_trait]
pub trait SettingsRepository: Send + Sync {
    async fn get_setting(&self, key: &str) -> CoreResult<Option<AppSetting>>;
    async fn set_setting(&self, setting: &AppSetting) -> CoreResult<()>;
    async fn list_settings(&self) -> CoreResult<Vec<AppSetting>>;
}
