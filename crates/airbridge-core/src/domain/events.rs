//! Domain event models for BLE ANCS connectivity and desktop notifications.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Current Bluetooth Low Energy ANCS connection state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", content = "detail", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BleConnectionStatus {
    Disconnected,
    Scanning,
    Connecting,
    Connected {
        device_name: String,
        ble_address: String,
    },
    MissingShareNotificationsPermission,
    Error(String),
}

/// Raw notification payload decoded from Apple ANCS Data Source attributes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawNotificationPayload {
    pub device_ble_address: String,
    pub ancs_uid: u32,
    pub category_id: u8,
    pub app_bundle_id: String,
    pub title: String,
    pub subtitle: String,
    pub message: String,
    pub has_positive_action: bool,
    pub has_negative_action: bool,
    pub received_at: DateTime<Utc>,
}

/// Incoming notification lifecycle event emitted by a [`crate::ports::NotificationProvider`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncomingNotificationEvent {
    Added(RawNotificationPayload),
    Modified(RawNotificationPayload),
    Removed {
        device_ble_address: String,
        ancs_uid: u32,
    },
}

/// Sanitized payload passed to [`crate::ports::NotifierPort`] for Windows Toast display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopToastPayload {
    pub log_id: Option<i64>,
    pub ancs_uid: u32,
    pub app_display_name: String,
    pub title: String,
    pub message_preview: String,
    pub extracted_otp: Option<String>,
    pub can_dismiss: bool,
    pub sound_enabled: bool,
}
