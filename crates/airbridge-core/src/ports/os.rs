//! Port traits for desktop OS integrations (Toast notifications, Clipboard, Fullscreen).

use std::path::Path;

use async_trait::async_trait;

use crate::domain::error::CoreResult;
use crate::domain::events::DesktopToastPayload;

/// Displays and closes native desktop toast notifications.
#[async_trait]
pub trait NotifierPort: Send + Sync {
    /// Displays a native desktop notification for an incoming mobile event.
    async fn show_notification(&self, payload: DesktopToastPayload) -> CoreResult<()>;

    /// Closes an active desktop notification matching the given ANCS UID.
    async fn close_notification(&self, ancs_uid: u32) -> CoreResult<()>;
}

/// Copies text or decoded image bitmaps into the desktop OS clipboard.
#[async_trait]
pub trait ClipboardPort: Send + Sync {
    /// Copies plain UTF-8 text (such as an extracted OTP) to the clipboard.
    async fn copy_text(&self, text: &str) -> CoreResult<()>;

    /// Decodes an image file in RAM and writes it to the clipboard.
    ///
    /// Returns `Ok(true)` if the bitmap was copied, or `Ok(false)` if a
    /// graceful fallback occurred (e.g., missing system HEIF codec).
    async fn copy_image_from_path(&self, path: &Path) -> CoreResult<bool>;
}

/// Detects whether a fullscreen application (e.g., game or presentation) is active.
pub trait FullscreenDetectorPort: Send + Sync {
    /// Returns `true` when the foreground window is running in fullscreen mode.
    fn is_fullscreen_active(&self) -> CoreResult<bool>;
}

/// Queries available free disk space on the volume containing a target path.
pub trait DiskSpacePort: Send + Sync {
    /// Returns available free bytes for `path` (or its nearest existing ancestor).
    fn available_bytes(&self, path: &Path) -> CoreResult<u64>;
}
