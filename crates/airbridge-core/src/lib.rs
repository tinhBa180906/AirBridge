//! Pure, platform-independent domain models, errors, events, and hexagonal
//! port traits for AirBridge.

pub mod domain;
pub mod ports;
pub mod repository;
pub mod services;

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use uuid::Uuid;

    use crate::domain::entities::{
        Device, FilterAction, MediaFile, MediaFileStatus, NotificationLog, OsType, SettingDataType,
        TransferDirection, TransferSession, TransferSessionStatus,
    };
    use crate::domain::error::CoreError;
    use crate::domain::events::BleConnectionStatus;
    use crate::ports::{
        ClipboardPort, DeviceRepository, FullscreenDetectorPort, NotificationProvider,
        NotificationRepository, NotifierPort, SettingsRepository, TransferRepository,
    };

    #[test]
    fn db_enum_roundtrips_and_invalid_rejection() {
        for os in [OsType::Ios, OsType::Android] {
            assert_eq!(OsType::try_from(os.as_db_str()).unwrap(), os);
        }
        assert!(matches!(
            OsType::try_from("WINDOWS"),
            Err(CoreError::InvalidInput(_))
        ));

        for dir in [TransferDirection::PhoneToPc, TransferDirection::PcToPhone] {
            assert_eq!(TransferDirection::try_from(dir.as_db_str()).unwrap(), dir);
        }
        assert!(matches!(
            TransferDirection::try_from("INVALID"),
            Err(CoreError::InvalidInput(_))
        ));

        for status in [
            TransferSessionStatus::InProgress,
            TransferSessionStatus::PendingDownload,
            TransferSessionStatus::Completed,
            TransferSessionStatus::Partial,
            TransferSessionStatus::Failed,
            TransferSessionStatus::Cancelled,
        ] {
            assert_eq!(
                TransferSessionStatus::try_from(status.as_db_str()).unwrap(),
                status
            );
        }
        assert!(matches!(
            TransferSessionStatus::try_from("UNKNOWN"),
            Err(CoreError::InvalidInput(_))
        ));

        for status in [
            MediaFileStatus::Transferring,
            MediaFileStatus::ReadyForDownload,
            MediaFileStatus::Saved,
            MediaFileStatus::Downloaded,
            MediaFileStatus::Expired,
            MediaFileStatus::Failed,
        ] {
            assert_eq!(
                MediaFileStatus::try_from(status.as_db_str()).unwrap(),
                status
            );
        }
        assert!(matches!(
            MediaFileStatus::try_from("DELETED"),
            Err(CoreError::InvalidInput(_))
        ));

        for action in [FilterAction::Allow, FilterAction::Block] {
            assert_eq!(FilterAction::try_from(action.as_db_str()).unwrap(), action);
        }
        assert!(matches!(
            FilterAction::try_from("MUTE"),
            Err(CoreError::InvalidInput(_))
        ));

        for dtype in [
            SettingDataType::String,
            SettingDataType::Integer,
            SettingDataType::Boolean,
            SettingDataType::Json,
        ] {
            assert_eq!(SettingDataType::try_from(dtype.as_db_str()).unwrap(), dtype);
        }
        assert!(matches!(
            SettingDataType::try_from("FLOAT"),
            Err(CoreError::InvalidInput(_))
        ));
    }

    #[test]
    fn json_roundtrip_entities_and_ble_status() {
        let now = Utc::now();
        let device = Device {
            device_id: Uuid::new_v4(),
            device_name: "iPhone 15 Pro".to_string(),
            os_type: OsType::Ios,
            ble_address: Some("AA:BB:CC:DD:EE:FF".to_string()),
            auth_token_hash: "sha256_deadbeef".to_string(),
            is_active: true,
            paired_at: now,
            last_seen_at: now,
        };
        let device_json = serde_json::to_string(&device).unwrap();
        assert_eq!(
            serde_json::from_str::<Device>(&device_json).unwrap(),
            device
        );

        let session = TransferSession {
            session_id: Uuid::new_v4(),
            device_id: Some(device.device_id),
            direction: TransferDirection::PhoneToPc,
            total_files: 3,
            total_bytes: 1_048_576,
            status: TransferSessionStatus::Completed,
            created_at: now,
            completed_at: Some(now),
        };
        let session_json = serde_json::to_string(&session).unwrap();
        assert_eq!(
            serde_json::from_str::<TransferSession>(&session_json).unwrap(),
            session
        );

        let media = MediaFile {
            file_id: Uuid::new_v4(),
            session_id: session.session_id,
            original_name: "IMG_0001.HEIC".to_string(),
            stored_path: "D:\\AirBridge\\IMG_0001.HEIC".to_string(),
            mime_type: "image/heic".to_string(),
            file_size_bytes: 512_000,
            sha256_hash: Some("abc123".to_string()),
            status: MediaFileStatus::Saved,
            copied_to_clipboard: true,
            is_temp_source: false,
            expires_at: None,
            created_at: now,
        };
        let media_json = serde_json::to_string(&media).unwrap();
        assert_eq!(
            serde_json::from_str::<MediaFile>(&media_json).unwrap(),
            media
        );

        let log = NotificationLog {
            log_id: Some(42),
            device_id: device.device_id,
            ancs_uid: 1001,
            category_id: 4,
            app_bundle_id: "com.apple.MobileSMS".to_string(),
            title: "Bank".to_string(),
            subtitle: String::new(),
            message: "Your OTP is 123456".to_string(),
            extracted_otp: Some("123456".to_string()),
            has_negative_action: true,
            is_dismissed: false,
            received_at: now,
        };
        let log_json = serde_json::to_string(&log).unwrap();
        assert_eq!(
            serde_json::from_str::<NotificationLog>(&log_json).unwrap(),
            log
        );

        let status = BleConnectionStatus::Connected {
            device_name: "iPhone 15 Pro".to_string(),
            ble_address: "AA:BB:CC:DD:EE:FF".to_string(),
        };
        let status_json = serde_json::to_string(&status).unwrap();
        assert_eq!(
            serde_json::from_str::<BleConnectionStatus>(&status_json).unwrap(),
            status
        );
    }

    #[test]
    fn core_error_display_formatting() {
        let err = CoreError::FileTooLarge {
            size_bytes: 200,
            max_bytes: 100,
        };
        assert_eq!(
            err.to_string(),
            "file size 200 bytes exceeds maximum allowed 100 bytes"
        );

        let err_not_found = CoreError::NotFound {
            entity: "Device",
            id: "dev-1".to_string(),
        };
        assert_eq!(err_not_found.to_string(), "Device not found: dev-1");
    }

    #[test]
    fn port_traits_are_object_safe() {
        fn _assert_notification_provider(_: &dyn NotificationProvider) {}
        fn _assert_notifier_port(_: &dyn NotifierPort) {}
        fn _assert_clipboard_port(_: &dyn ClipboardPort) {}
        fn _assert_fullscreen_detector(_: &dyn FullscreenDetectorPort) {}
        fn _assert_device_repo(_: &dyn DeviceRepository) {}
        fn _assert_transfer_repo(_: &dyn TransferRepository) {}
        fn _assert_notification_repo(_: &dyn NotificationRepository) {}
        fn _assert_settings_repo(_: &dyn SettingsRepository) {}
    }
}
