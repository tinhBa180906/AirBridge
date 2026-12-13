//! Port trait for mobile notification providers (e.g., Windows BLE ANCS).

use async_trait::async_trait;

use crate::domain::error::CoreResult;
use crate::domain::events::BleConnectionStatus;

/// Connects to a paired mobile device to receive and act on live notifications.
#[async_trait]
pub trait NotificationProvider: Send + Sync {
    /// Returns the current BLE/notification connection status.
    fn status(&self) -> BleConnectionStatus;

    /// Starts device discovery, GATT subscription, and background reconnect loop.
    async fn start(&self) -> CoreResult<()>;

    /// Gracefully stops the provider and releases active GATT/radio handles.
    async fn stop(&self) -> CoreResult<()>;

    /// Sends a negative (dismiss) action for the given ANCS notification UID.
    async fn dismiss_notification(&self, ancs_uid: u32) -> CoreResult<()>;
}
