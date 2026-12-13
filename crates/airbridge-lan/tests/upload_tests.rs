use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{Request, StatusCode};
use chrono::Utc;
use serde_json::Value;
use tempfile::tempdir;
use tower::ServiceExt;

use airbridge_core::domain::entities::{AppSetting, OsType, SettingDataType};
use airbridge_core::domain::error::CoreResult;
use airbridge_core::ports::{ClipboardPort, DiskSpacePort, SettingsRepository, TransferRepository};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteSettingsRepository, SqliteTransferRepository,
};
use airbridge_core::services::{PairingService, MIN_REQUIRED_FREE_DISK_BYTES};
use airbridge_lan::{build_router, LanAppState, PairRateLimiter};

struct MockClipboard {
    result: AtomicBool,
}

#[async_trait::async_trait]
impl ClipboardPort for MockClipboard {
    async fn copy_text(&self, _text: &str) -> CoreResult<()> {
        Ok(())
    }

    async fn copy_image_from_path(&self, _path: &Path) -> CoreResult<bool> {
        Ok(self.result.load(Ordering::Relaxed))
    }
}

struct MockDiskSpace {
    bytes: AtomicU64,
}

impl DiskSpacePort for MockDiskSpace {
    fn available_bytes(&self, _path: &Path) -> CoreResult<u64> {
        Ok(self.bytes.load(Ordering::Relaxed))
    }
}

struct TestHarness {
    app: axum::Router,
    save_dir: tempfile::TempDir,
    token: String,
    tx_repo: Arc<SqliteTransferRepository>,
    settings_repo: Arc<SqliteSettingsRepository>,
    clipboard: Arc<MockClipboard>,
    disk_space: Arc<MockDiskSpace>,
}

async fn setup_upload_harness() -> TestHarness {
    let save_dir = tempdir().unwrap();
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
    let tx_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
    let settings_repo = Arc::new(SqliteSettingsRepository::new(db));
    let pairing = Arc::new(PairingService::new(dev_repo));
    let clipboard = Arc::new(MockClipboard {
        result: AtomicBool::new(true),
    });
    let disk_space = Arc::new(MockDiskSpace {
        bytes: AtomicU64::new(MIN_REQUIRED_FREE_DISK_BYTES * 4),
    });

    let session = pairing
        .start_pairing_session(Utc::now(), "http://192.168.1.50:47832".into(), "PC".into())
        .unwrap();
    let creds = pairing
        .complete_pairing(Utc::now(), &session.pin, "iPhone 15".into(), OsType::Ios)
        .await
        .unwrap();

    let state = LanAppState {
        pairing,
        rate_limiter: Arc::new(PairRateLimiter::new()),
        server_name: "AirBridge-PC".to_string(),
        transfer_repo: tx_repo.clone(),
        settings_repo: settings_repo.clone(),
        clipboard: clipboard.clone(),
        disk_space: disk_space.clone(),
        default_save_dir: save_dir.path().to_path_buf(),
        ws_tx: tokio::sync::broadcast::channel(16).0,
    };

    TestHarness {
        app: build_router(state),
        save_dir,
        token: creds.auth_token,
        tx_repo,
        settings_repo,
        clipboard,
        disk_space,
    }
}

async fn json_body(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn unauthenticated_upload_returns_401() {
    let h = setup_upload_harness().await;
    let resp = h
        .app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .body(Body::from("hello"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn raw_heic_upload_saves_untouched_copies_clipboard_and_handles_collisions() {
    let h = setup_upload_harness().await;
    let payload = b"FAKE_HEIC_BINARY_BYTES_UNTOUCHED";

    // First upload
    let r1 = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(CONTENT_TYPE, "image/heic")
                .header("x-file-name", "IMG_1024.HEIC")
                .body(Body::from(&payload[..]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r1.status(), StatusCode::OK);
    let b1 = json_body(r1).await;
    assert_eq!(b1["status"], "COMPLETED");
    assert_eq!(b1["total_files"], 1);
    assert_eq!(b1["files"][0]["saved_name"], "IMG_1024.HEIC");
    assert_eq!(b1["files"][0]["copied_to_clipboard"], true);

    assert_eq!(
        std::fs::read(h.save_dir.path().join("IMG_1024.HEIC")).unwrap(),
        payload
    );

    // Second upload with same filename -> IMG_1024_1.HEIC, with graceful clipboard fallback
    h.clipboard.result.store(false, Ordering::Relaxed);
    let r2 = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(CONTENT_TYPE, "image/heic")
                .header("x-file-name", "IMG_1024.HEIC")
                .body(Body::from(&payload[..]))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r2.status(), StatusCode::OK);
    let b2 = json_body(r2).await;
    assert_eq!(b2["files"][0]["saved_name"], "IMG_1024_1.HEIC");
    assert_eq!(b2["files"][0]["copied_to_clipboard"], false);

    // Zero .part files remain
    let part_count = std::fs::read_dir(h.save_dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "part"))
        .count();
    assert_eq!(part_count, 0);
    assert_eq!(h.tx_repo.list_sessions(10, 0).await.unwrap().len(), 2);
}

#[tokio::test]
async fn multipart_batch_upload_saves_all_files_without_single_clipboard() {
    let h = setup_upload_harness().await;
    let boundary = "----AIRBRIDGEBOUNDARY";
    let body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file1\"; filename=\"one.jpg\"\r\nContent-Type: image/jpeg\r\n\r\nJPG_ONE\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file2\"; filename=\"two.png\"\r\nContent-Type: image/png\r\n\r\nPNG_TWO\r\n--{boundary}--\r\n"
    );

    let resp = h
        .app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(
                    CONTENT_TYPE,
                    format!("multipart/form-data; boundary={boundary}"),
                )
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let b = json_body(resp).await;
    assert_eq!(b["total_files"], 2);
    assert_eq!(b["files"][0]["copied_to_clipboard"], false);
    assert_eq!(b["files"][1]["copied_to_clipboard"], false);
    assert!(h.save_dir.path().join("one.jpg").exists());
    assert!(h.save_dir.path().join("two.png").exists());
}

#[tokio::test]
async fn upload_blocks_path_traversal_oversize_and_low_disk_space() {
    let h = setup_upload_harness().await;

    // 1. Path traversal blocked (400)
    let r_trav = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(CONTENT_TYPE, "application/octet-stream")
                .header("x-file-name", "../evil.png")
                .body(Body::from("bad"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_trav.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        json_body(r_trav).await["error"]["code"],
        "PATH_TRAVERSAL_BLOCKED"
    );

    // 2. Oversized file (> max_file_size_mb = 1 MB) -> 413 and .part cleaned up
    h.settings_repo
        .set_setting(&AppSetting {
            setting_key: "max_file_size_mb".to_string(),
            setting_value: "1".to_string(),
            data_type: SettingDataType::Integer,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();
    let big_body = vec![0xAB_u8; 1024 * 1024 + 64];
    let r_big = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(CONTENT_TYPE, "application/octet-stream")
                .header("x-file-name", "too_big.jpg")
                .body(Body::from(big_body))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_big.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let part_count = std::fs::read_dir(h.save_dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "part"))
        .count();
    assert_eq!(part_count, 0);

    // 3. Insufficient disk space (< 500 MB) -> 507
    h.disk_space
        .bytes
        .store(100 * 1024 * 1024, Ordering::Relaxed);
    let r_disk = h
        .app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/transfer/upload")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .header(CONTENT_TYPE, "application/octet-stream")
                .header("x-file-name", "ok.jpg")
                .body(Body::from("ok"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_disk.status(), StatusCode::INSUFFICIENT_STORAGE);
}
