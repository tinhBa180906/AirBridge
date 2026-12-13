//! Windows OS integration adapters (WinRT Native Toast, WIC HEIC clipboard,
//! disk space checks, and fullscreen detection).

pub mod clipboard;
pub mod disk;
pub mod fullscreen;
pub mod toast;

pub use clipboard::WindowsClipboard;
pub use disk::WindowsDiskSpaceChecker;
pub use fullscreen::WindowsFullscreenDetector;
pub use toast::{ToastUserAction, WindowsToastNotifier, DEFAULT_WINDOWS_AUMID};
