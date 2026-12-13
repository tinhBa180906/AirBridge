use std::sync::Arc;

use chrono::{Duration, Utc};
use tempfile::tempdir;
use uuid::Uuid;

use airbridge_core::domain::entities::{
    AppSetting, Device, FilterAction, MediaFile, MediaFileStatus, NotificationLog,
    NotificationRule, OsType, SettingDataType, TransferDirection, TransferSession,
    TransferSessionStatus,
};
use airbridge_core::domain::error::CoreError;
use airbridge_core::ports::{
    DeviceRepository, NotificationRepository, SettingsRepository, TransferRepository,
};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteNotificationRepository, SqliteSettingsRepository,
    SqliteTransferRepository,
};
use airbridge_core::services::RetentionService;

#[tokio::test]
async fn file_backed_db_enables_wal_fk_and_idempotent_migrations() {
    let dir = tempdir().unwrap();
    let db_path = dir.path().join("nested").join("airbridge.db");

    let db = SqliteDatabase::open_file(&db_path).unwrap();
    // Running migrations a second time must be idempotent.
    db.run_migrations_sync().unwrap();

    let (journal_mode, fk_enabled): (String, i64) = db
        .run_blocking(|conn| {
            let jm: String = conn
                .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
                .unwrap();
            let fk: i64 = conn
                .query_row("PRAGMA foreign_keys;", [], |r| r.get(0))
                .unwrap();
            Ok((jm, fk))
        })
        .await
        .unwrap();

    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    assert_eq!(fk_enabled, 1);
}

#[tokio::test]
async fn default_settings_seeded_and_updatable() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    let repo = SqliteSettingsRepository::new(db);

    let all = repo.list_settings().await.unwrap();
    assert_eq!(all.len(), 10);

    let ttl = repo
        .get_setting("pending_download_ttl_minutes")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ttl.setting_value, "30");
    assert_eq!(ttl.data_type, SettingDataType::Integer);

    let updated = AppSetting {
        setting_key: "pending_download_ttl_minutes".to_string(),
        setting_value: "45".to_string(),
        data_type: SettingDataType::Integer,
        updated_at: Utc::now(),
    };
    repo.set_setting(&updated).await.unwrap();

    let fetched = repo
        .get_setting("pending_download_ttl_minutes")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.setting_value, "45");
}

#[tokio::test]
async fn full_crud_and_referential_integrity_across_all_tables() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = SqliteDeviceRepository::new(db.clone());
    let tx_repo = SqliteTransferRepository::new(db.clone());
    let notif_repo = SqliteNotificationRepository::new(db.clone());
    let now = Utc::now();

    let device_id = Uuid::new_v4();
    let device = Device {
        device_id,
        device_name: "iPhone của Minh".to_string(),
        os_type: OsType::Ios,
        ble_address: Some("AA:BB:CC:DD:EE:01".to_string()),
        auth_token_hash: "hash_unique_1".to_string(),
        is_active: true,
        paired_at: now,
        last_seen_at: now,
    };
    dev_repo.upsert_device(&device).await.unwrap();
    assert_eq!(
        dev_repo.find_by_id(device_id).await.unwrap(),
        Some(device.clone())
    );
    assert_eq!(
        dev_repo.find_by_token_hash("hash_unique_1").await.unwrap(),
        Some(device.clone())
    );
    assert_eq!(
        dev_repo
            .find_by_ble_address("AA:BB:CC:DD:EE:01")
            .await
            .unwrap(),
        Some(device.clone())
    );

    // Duplicate auth_token_hash on a different device_id must return CoreError::Conflict.
    let dup_device = Device {
        device_id: Uuid::new_v4(),
        device_name: "Duplicate Token Device".to_string(),
        os_type: OsType::Ios,
        ble_address: Some("AA:BB:CC:DD:EE:02".to_string()),
        auth_token_hash: "hash_unique_1".to_string(),
        is_active: true,
        paired_at: now,
        last_seen_at: now,
    };
    assert!(matches!(
        dev_repo.upsert_device(&dup_device).await,
        Err(CoreError::Conflict(_))
    ));

    // Create session & media file.
    let session_id = Uuid::new_v4();
    let session = TransferSession {
        session_id,
        device_id: Some(device_id),
        direction: TransferDirection::PhoneToPc,
        total_files: 1,
        total_bytes: 2048,
        status: TransferSessionStatus::InProgress,
        created_at: now,
        completed_at: None,
    };
    tx_repo.create_session(&session).await.unwrap();

    let file_id = Uuid::new_v4();
    let media = MediaFile {
        file_id,
        session_id,
        original_name: "Ảnh_kỷ_niệm.HEIC".to_string(),
        stored_path: "D:\\Pictures\\AirBridge\\Ảnh_kỷ_niệm.HEIC".to_string(),
        mime_type: "image/heic".to_string(),
        file_size_bytes: 2048,
        sha256_hash: Some("deadbeef".to_string()),
        status: MediaFileStatus::Transferring,
        copied_to_clipboard: false,
        is_temp_source: false,
        expires_at: None,
        created_at: now,
    };
    tx_repo.add_media_file(&media).await.unwrap();
    tx_repo
        .update_media_file_status(file_id, MediaFileStatus::Saved, true)
        .await
        .unwrap();
    let files = tx_repo.list_files_for_session(session_id).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].status, MediaFileStatus::Saved);
    assert!(files[0].copied_to_clipboard);

    // Notification rule upsert on (device_id, app_bundle_id).
    let rule = NotificationRule {
        rule_id: None,
        device_id,
        app_bundle_id: "com.apple.MobileSMS".to_string(),
        app_display_name: "Messages".to_string(),
        filter_action: FilterAction::Allow,
        hide_content: false,
        sound_enabled: true,
        updated_at: now,
    };
    let rule_id_1 = notif_repo.upsert_rule(&rule).await.unwrap();
    let mut updated_rule = rule.clone();
    updated_rule.filter_action = FilterAction::Block;
    let rule_id_2 = notif_repo.upsert_rule(&updated_rule).await.unwrap();
    assert_eq!(rule_id_1, rule_id_2);
    assert_eq!(
        notif_repo
            .get_rule(device_id, "com.apple.MobileSMS")
            .await
            .unwrap()
            .unwrap()
            .filter_action,
        FilterAction::Block
    );

    // Notification log insert & dismiss.
    let log = NotificationLog {
        log_id: None,
        device_id,
        ancs_uid: 777,
        category_id: 4,
        app_bundle_id: "com.apple.MobileSMS".to_string(),
        title: "Ngân hàng ACB".to_string(),
        subtitle: "Thông báo".to_string(),
        message: "Mã xác thực OTP của bạn là 482910".to_string(),
        extracted_otp: Some("482910".to_string()),
        has_negative_action: true,
        is_dismissed: false,
        received_at: now,
    };
    notif_repo.insert_log(&log).await.unwrap();
    notif_repo.mark_dismissed(device_id, 777).await.unwrap();
    let recent = notif_repo.list_recent_logs(10).await.unwrap();
    assert_eq!(recent.len(), 1);
    assert!(recent[0].is_dismissed);
    assert_eq!(recent[0].message, "Mã xác thực OTP của bạn là 482910");

    // Deleting device sets transfer_sessions.device_id = NULL, cascades rules & logs.
    db.run_blocking(move |conn| {
        conn.execute(
            "DELETE FROM devices WHERE device_id = ?1",
            rusqlite::params![device_id.to_string()],
        )
        .unwrap();
        Ok(())
    })
    .await
    .unwrap();

    let orphaned_session = tx_repo.get_session(session_id).await.unwrap().unwrap();
    assert_eq!(orphaned_session.device_id, None);
    assert!(notif_repo
        .list_rules_for_device(device_id)
        .await
        .unwrap()
        .is_empty());
    assert!(notif_repo.list_recent_logs(10).await.unwrap().is_empty());

    // Deleting transfer_session cascades to media_files.
    db.run_blocking(move |conn| {
        conn.execute(
            "DELETE FROM transfer_sessions WHERE session_id = ?1",
            rusqlite::params![session_id.to_string()],
        )
        .unwrap();
        Ok(())
    })
    .await
    .unwrap();
    assert!(tx_repo
        .list_files_for_session(session_id)
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn retention_service_cleans_logs_expires_pending_and_prunes_terminal_sessions() {
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
    let tx_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
    let notif_repo = Arc::new(SqliteNotificationRepository::new(db.clone()));
    let settings_repo = Arc::new(SqliteSettingsRepository::new(db.clone()));

    let now = Utc::now();
    let dev_id = Uuid::new_v4();
    dev_repo
        .upsert_device(&Device {
            device_id: dev_id,
            device_name: "Test iPhone".to_string(),
            os_type: OsType::Ios,
            ble_address: None,
            auth_token_hash: "tok_ret".to_string(),
            is_active: true,
            paired_at: now,
            last_seen_at: now,
        })
        .await
        .unwrap();

    // Configure max_history_sessions = 2 for test.
    settings_repo
        .set_setting(&AppSetting {
            setting_key: "max_history_sessions".to_string(),
            setting_value: "2".to_string(),
            data_type: SettingDataType::Integer,
            updated_at: now,
        })
        .await
        .unwrap();

    // Insert 1 old notification (30h ago) and 1 recent notification (1h ago).
    notif_repo
        .insert_log(&NotificationLog {
            log_id: None,
            device_id: dev_id,
            ancs_uid: 1,
            category_id: 0,
            app_bundle_id: "com.test".to_string(),
            title: "Old".to_string(),
            subtitle: String::new(),
            message: "Old".to_string(),
            extracted_otp: None,
            has_negative_action: false,
            is_dismissed: false,
            received_at: now - Duration::hours(30),
        })
        .await
        .unwrap();
    notif_repo
        .insert_log(&NotificationLog {
            log_id: None,
            device_id: dev_id,
            ancs_uid: 2,
            category_id: 0,
            app_bundle_id: "com.test".to_string(),
            title: "Recent".to_string(),
            subtitle: String::new(),
            message: "Recent".to_string(),
            extracted_otp: None,
            has_negative_action: false,
            is_dismissed: false,
            received_at: now - Duration::hours(1),
        })
        .await
        .unwrap();

    // Create 1 PENDING_DOWNLOAD session with 2 overdue files (1 temp source, 1 non-temp).
    let pending_sid = Uuid::new_v4();
    tx_repo
        .create_session(&TransferSession {
            session_id: pending_sid,
            device_id: Some(dev_id),
            direction: TransferDirection::PcToPhone,
            total_files: 2,
            total_bytes: 100,
            status: TransferSessionStatus::PendingDownload,
            created_at: now - Duration::minutes(40),
            completed_at: None,
        })
        .await
        .unwrap();
    tx_repo
        .add_media_file(&MediaFile {
            file_id: Uuid::new_v4(),
            session_id: pending_sid,
            original_name: "temp.png".to_string(),
            stored_path: "C:\\Temp\\temp.png".to_string(),
            mime_type: "image/png".to_string(),
            file_size_bytes: 50,
            sha256_hash: None,
            status: MediaFileStatus::ReadyForDownload,
            copied_to_clipboard: false,
            is_temp_source: true,
            expires_at: Some(now - Duration::minutes(5)),
            created_at: now - Duration::minutes(40),
        })
        .await
        .unwrap();
    tx_repo
        .add_media_file(&MediaFile {
            file_id: Uuid::new_v4(),
            session_id: pending_sid,
            original_name: "user_photo.jpg".to_string(),
            stored_path: "C:\\Users\\Photo\\user_photo.jpg".to_string(),
            mime_type: "image/jpeg".to_string(),
            file_size_bytes: 50,
            sha256_hash: None,
            status: MediaFileStatus::ReadyForDownload,
            copied_to_clipboard: false,
            is_temp_source: false,
            expires_at: Some(now - Duration::minutes(5)),
            created_at: now - Duration::minutes(40),
        })
        .await
        .unwrap();

    // Create 1 active IN_PROGRESS session + 3 terminal COMPLETED sessions.
    let active_sid = Uuid::new_v4();
    tx_repo
        .create_session(&TransferSession {
            session_id: active_sid,
            device_id: Some(dev_id),
            direction: TransferDirection::PhoneToPc,
            total_files: 1,
            total_bytes: 10,
            status: TransferSessionStatus::InProgress,
            created_at: now - Duration::days(10),
            completed_at: None,
        })
        .await
        .unwrap();

    for i in 1..=3 {
        tx_repo
            .create_session(&TransferSession {
                session_id: Uuid::new_v4(),
                device_id: Some(dev_id),
                direction: TransferDirection::PhoneToPc,
                total_files: 1,
                total_bytes: 10,
                status: TransferSessionStatus::Completed,
                created_at: now - Duration::minutes(i * 10),
                completed_at: Some(now - Duration::minutes(i * 10)),
            })
            .await
            .unwrap();
    }

    let svc = RetentionService::new(tx_repo.clone(), notif_repo.clone(), settings_repo);
    let report = svc.run_cleanup_once(now).await.unwrap();

    assert_eq!(report.deleted_notifications, 1);
    assert_eq!(report.expired_media_files, 2);
    assert_eq!(
        report.expired_temp_paths,
        vec!["C:\\Temp\\temp.png".to_string()]
    );
    // 3 COMPLETED + 1 CANCELLED (from expired pending_sid) = 4 terminal sessions -> keep 2, prune 2.
    assert_eq!(report.pruned_sessions, 2);

    // Recent notification preserved.
    assert_eq!(notif_repo.list_recent_logs(10).await.unwrap().len(), 1);
    // Active IN_PROGRESS session must never be pruned.
    assert!(tx_repo.get_session(active_sid).await.unwrap().is_some());
}
