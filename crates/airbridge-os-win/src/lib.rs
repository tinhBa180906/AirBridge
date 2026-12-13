//! Windows OS integration adapters (WinRT Native Toast, WIC HEIC clipboard,
//! disk space checks, and fullscreen detection).

pub mod clipboard;
pub mod disk;

pub use clipboard::WindowsClipboard;
pub use disk::WindowsDiskSpaceChecker;
