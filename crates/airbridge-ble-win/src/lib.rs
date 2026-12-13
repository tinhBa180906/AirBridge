//! Windows WinRT Bluetooth Low Energy ANCS GATT client adapter (`windows-rs`).

pub mod gatt_client;
pub mod protocol;
pub mod reconnect;

pub use gatt_client::WindowsBleAncsProvider;
pub use reconnect::ReconnectBackoff;
