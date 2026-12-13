//! SQLite persistence adapter implementing the repository port traits.

pub mod device_repo;
pub mod notification_repo;
pub mod settings_repo;
pub mod sqlite;
pub mod transfer_repo;

pub use device_repo::SqliteDeviceRepository;
pub use notification_repo::SqliteNotificationRepository;
pub use settings_repo::SqliteSettingsRepository;
pub use sqlite::SqliteDatabase;
pub use transfer_repo::SqliteTransferRepository;
