//! Windows fullscreen / presentation / Do-Not-Disturb state detector.

use airbridge_core::domain::error::CoreResult;
use airbridge_core::ports::FullscreenDetectorPort;

/// Detects fullscreen games, presentations, or busy modes via `SHQueryUserNotificationState`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsFullscreenDetector;

impl WindowsFullscreenDetector {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(windows)]
impl FullscreenDetectorPort for WindowsFullscreenDetector {
    fn is_fullscreen_active(&self) -> CoreResult<bool> {
        use windows::Win32::UI::Shell::{
            SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
            QUNS_RUNNING_D3D_FULL_SCREEN,
        };

        // SAFETY: Win32 query with no pointer arguments; returns QUERY_USER_NOTIFICATION_STATE.
        let state = unsafe { SHQueryUserNotificationState() }.map_err(|e| {
            airbridge_core::domain::error::CoreError::OsIntegration(format!(
                "SHQueryUserNotificationState failed: {e}"
            ))
        })?;

        Ok(state == QUNS_BUSY
            || state == QUNS_RUNNING_D3D_FULL_SCREEN
            || state == QUNS_PRESENTATION_MODE)
    }
}

#[cfg(not(windows))]
impl FullscreenDetectorPort for WindowsFullscreenDetector {
    fn is_fullscreen_active(&self) -> CoreResult<bool> {
        Ok(false)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_fullscreen_detector_smoke_test() {
        let detector = WindowsFullscreenDetector::new();
        let res = detector.is_fullscreen_active();
        assert!(res.is_ok());
    }
}
