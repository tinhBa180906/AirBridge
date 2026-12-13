//! Windows disk free space checker implementing [`DiskSpacePort`].

use std::path::Path;

use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::ports::DiskSpacePort;

/// Queries available free disk space on Windows volumes via `GetDiskFreeSpaceExW`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsDiskSpaceChecker;

impl WindowsDiskSpaceChecker {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

fn nearest_existing_ancestor(path: &Path) -> &Path {
    let mut cur = path;
    while !cur.exists() {
        match cur.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => cur = parent,
            _ => break,
        }
    }
    cur
}

#[cfg(windows)]
impl DiskSpacePort for WindowsDiskSpaceChecker {
    fn available_bytes(&self, path: &Path) -> CoreResult<u64> {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

        let target = nearest_existing_ancestor(path);
        let wide: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let mut free_bytes_available: u64 = 0;
        // SAFETY: `wide` is null-terminated UTF-16 and `free_bytes_available` is a valid out-pointer.
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(wide.as_ptr()),
                Some(&mut free_bytes_available),
                None,
                None,
            )
        }
        .map_err(|e| CoreError::OsIntegration(format!("GetDiskFreeSpaceExW failed: {e}")))?;

        Ok(free_bytes_available)
    }
}

#[cfg(not(windows))]
impl DiskSpacePort for WindowsDiskSpaceChecker {
    fn available_bytes(&self, _path: &Path) -> CoreResult<u64> {
        Err(CoreError::OsIntegration(
            "WindowsDiskSpaceChecker is only supported on Windows".to_string(),
        ))
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn windows_disk_space_checker_returns_nonzero_for_temp_dir() {
        let checker = WindowsDiskSpaceChecker::new();
        let temp = std::env::temp_dir();
        let bytes = checker.available_bytes(&temp).unwrap();
        assert!(bytes > 0);
    }
}
