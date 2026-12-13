//! Domain entities and database-mapped enums aligned with the AirBridge SQLite schema.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::domain::error::CoreError;

/// Mobile operating system of a paired device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OsType {
    Ios,
    Android,
}

impl OsType {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::Ios => "IOS",
            Self::Android => "ANDROID",
        }
    }
}

impl TryFrom<&str> for OsType {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "IOS" => Ok(Self::Ios),
            "ANDROID" => Ok(Self::Android),
            other => Err(CoreError::InvalidInput(format!("unknown OsType: {other}"))),
        }
    }
}

/// Paired mobile device record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub device_id: Uuid,
    pub device_name: String,
    pub os_type: OsType,
    pub ble_address: Option<String>,
    pub auth_token_hash: String,
    pub is_active: bool,
    pub paired_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

/// Direction of a media or file transfer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransferDirection {
    PhoneToPc,
    PcToPhone,
}

impl TransferDirection {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::PhoneToPc => "PHONE_TO_PC",
            Self::PcToPhone => "PC_TO_PHONE",
        }
    }
}

impl TryFrom<&str> for TransferDirection {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "PHONE_TO_PC" => Ok(Self::PhoneToPc),
            "PC_TO_PHONE" => Ok(Self::PcToPhone),
            other => Err(CoreError::InvalidInput(format!(
                "unknown TransferDirection: {other}"
            ))),
        }
    }
}

/// Lifecycle state of a transfer session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum TransferSessionStatus {
    InProgress,
    PendingDownload,
    Completed,
    Partial,
    Failed,
    Cancelled,
}

impl TransferSessionStatus {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::InProgress => "IN_PROGRESS",
            Self::PendingDownload => "PENDING_DOWNLOAD",
            Self::Completed => "COMPLETED",
            Self::Partial => "PARTIAL",
            Self::Failed => "FAILED",
            Self::Cancelled => "CANCELLED",
        }
    }
}

impl TryFrom<&str> for TransferSessionStatus {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "IN_PROGRESS" => Ok(Self::InProgress),
            "PENDING_DOWNLOAD" => Ok(Self::PendingDownload),
            "COMPLETED" => Ok(Self::Completed),
            "PARTIAL" => Ok(Self::Partial),
            "FAILED" => Ok(Self::Failed),
            "CANCELLED" => Ok(Self::Cancelled),
            other => Err(CoreError::InvalidInput(format!(
                "unknown TransferSessionStatus: {other}"
            ))),
        }
    }
}

/// Batch transfer session between a paired device and the desktop host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferSession {
    pub session_id: Uuid,
    pub device_id: Option<Uuid>,
    pub direction: TransferDirection,
    pub total_files: u32,
    pub total_bytes: u64,
    pub status: TransferSessionStatus,
    pub created_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
}

/// Lifecycle state of an individual transferred media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MediaFileStatus {
    Transferring,
    ReadyForDownload,
    Saved,
    Downloaded,
    Expired,
    Failed,
}

impl MediaFileStatus {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::Transferring => "TRANSFERRING",
            Self::ReadyForDownload => "READY_FOR_DOWNLOAD",
            Self::Saved => "SAVED",
            Self::Downloaded => "DOWNLOADED",
            Self::Expired => "EXPIRED",
            Self::Failed => "FAILED",
        }
    }
}

impl TryFrom<&str> for MediaFileStatus {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "TRANSFERRING" => Ok(Self::Transferring),
            "READY_FOR_DOWNLOAD" => Ok(Self::ReadyForDownload),
            "SAVED" => Ok(Self::Saved),
            "DOWNLOADED" => Ok(Self::Downloaded),
            "EXPIRED" => Ok(Self::Expired),
            "FAILED" => Ok(Self::Failed),
            other => Err(CoreError::InvalidInput(format!(
                "unknown MediaFileStatus: {other}"
            ))),
        }
    }
}

/// Individual media or file item belonging to a [`TransferSession`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaFile {
    pub file_id: Uuid,
    pub session_id: Uuid,
    pub original_name: String,
    pub stored_path: String,
    pub mime_type: String,
    pub file_size_bytes: u64,
    pub sha256_hash: Option<String>,
    pub status: MediaFileStatus,
    pub copied_to_clipboard: bool,
    pub is_temp_source: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Per-app notification filter action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum FilterAction {
    Allow,
    Block,
}

impl FilterAction {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::Allow => "ALLOW",
            Self::Block => "BLOCK",
        }
    }
}

impl TryFrom<&str> for FilterAction {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "ALLOW" => Ok(Self::Allow),
            "BLOCK" => Ok(Self::Block),
            other => Err(CoreError::InvalidInput(format!(
                "unknown FilterAction: {other}"
            ))),
        }
    }
}

/// Per-app notification filtering and privacy rule for a paired device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationRule {
    pub rule_id: Option<i64>,
    pub device_id: Uuid,
    pub app_bundle_id: String,
    pub app_display_name: String,
    pub filter_action: FilterAction,
    pub hide_content: bool,
    pub sound_enabled: bool,
    pub updated_at: DateTime<Utc>,
}

/// Persisted ANCS notification history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationLog {
    pub log_id: Option<i64>,
    pub device_id: Uuid,
    pub ancs_uid: u32,
    pub category_id: u8,
    pub app_bundle_id: String,
    pub title: String,
    pub subtitle: String,
    pub message: String,
    pub extracted_otp: Option<String>,
    pub has_negative_action: bool,
    pub is_dismissed: bool,
    pub received_at: DateTime<Utc>,
}

/// Data type tag for persisted key-value application settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SettingDataType {
    String,
    Integer,
    Boolean,
    Json,
}

impl SettingDataType {
    /// Returns the exact uppercase SQL CHECK constraint string.
    #[must_use]
    pub const fn as_db_str(&self) -> &'static str {
        match self {
            Self::String => "STRING",
            Self::Integer => "INTEGER",
            Self::Boolean => "BOOLEAN",
            Self::Json => "JSON",
        }
    }
}

impl TryFrom<&str> for SettingDataType {
    type Error = CoreError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "STRING" => Ok(Self::String),
            "INTEGER" => Ok(Self::Integer),
            "BOOLEAN" => Ok(Self::Boolean),
            "JSON" => Ok(Self::Json),
            other => Err(CoreError::InvalidInput(format!(
                "unknown SettingDataType: {other}"
            ))),
        }
    }
}

/// Key-value configuration entry stored in SQLite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSetting {
    pub setting_key: String,
    pub setting_value: String,
    pub data_type: SettingDataType,
    pub updated_at: DateTime<Utc>,
}
