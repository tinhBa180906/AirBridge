use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::header::{AUTHORIZATION, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::http::{Request, StatusCode};
use chrono::{Duration, Utc};
use image::{ImageBuffer, Rgba};
use serde_json::Value;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use tower::ServiceExt;

use airbridge_core::domain::entities::{OsType, TransferSessionStatus};
use airbridge_core::domain::error::CoreResult;
use airbridge_core::ports::{ClipboardPort, DiskSpacePort, TransferRepository};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteSettingsRepository, SqliteTransferRepository,
};
use airbridge_core::services::{
    OutboundFileDescriptor, OutboundTransferService, PairingService, MIN_REQUIRED_FREE_DISK_BYTES,
};
use airbridge_lan::{build_router, LanAppState, LanServer, PairRateLimiter, WsServerEvent};

struct NoopClipboard;
#[async_trait::async_trait]
impl ClipboardPort for NoopClipboard {
    async fn copy_text(&self, _text: &str) -> CoreResult<()> {
        Ok(())
    }
    async fn copy_image_from_path(&self, _path: &Path) -> CoreResult<bool> {
        Ok(false)
    }
}

struct OkDiskSpace;
impl DiskSpacePort for OkDiskSpace {
    fn available_bytes(&self, _path: &Path) -> CoreResult<u64> {
        Ok(MIN_REQUIRED_FREE_DISK_BYTES * 2)
    }
}

struct DownloadHarness {
    state: LanAppState,
    app: axum::Router,
    dir: tempfile::TempDir,
    token: String,
    device_id: uuid::Uuid,
    tx_repo: Arc<SqliteTransferRepository>,
    outbound: OutboundTransferService,
}

async fn setup_harness() -> DownloadHarness {
    let dir = tempdir().unwrap();
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
    let tx_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
    let settings_repo = Arc::new(SqliteSettingsRepository::new(db));
    let pairing = Arc::new(PairingService::new(dev_repo));
    let outbound = OutboundTransferService::new(tx_repo.clone(), settings_repo.clone());

    let session = pairing
        .start_pairing_session(Utc::now(), "http://192.168.1.50:47832".into(), "PC".into())
        .unwrap();
    let creds = pairing
        .complete_pairing(Utc::now(), &session.pin, "iPhone".into(), OsType::Ios)
        .await
        .unwrap();

    let (ws_tx, _) = broadcast::channel(32);
    let state = LanAppState {
        pairing,
        rate_limiter: Arc::new(PairRateLimiter::new()),
        server_name: "AirBridge-PC".to_string(),
        transfer_repo: tx_repo.clone(),
        settings_repo,
        clipboard: Arc::new(NoopClipboard),
        disk_space: Arc::new(OkDiskSpace),
        default_save_dir: dir.path().to_path_buf(),
        ws_tx,
    };

    DownloadHarness {
        app: build_router(state.clone()),
        state,
        dir,
        token: creds.auth_token,
        device_id: creds.device.device_id,
        tx_repo,
        outbound,
    }
}

async fn read_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn pending_thumbnail_download_ack_and_cancel_flow() {
    let h = setup_harness().await;

    // Create a real 600x400 PNG and a fake HEIC on disk.
    let png_path = h.dir.path().join("diagram.png");
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_pixel(600, 400, Rgba([10, 120, 220, 255]));
    img.save(&png_path).unwrap();
    let png_bytes = std::fs::read(&png_path).unwrap();

    let heic_path = h.dir.path().join("photo.heic");
    let heic_bytes = b"RAW_HEIC_BYTES_PAYLOAD";
    std::fs::write(&heic_path, heic_bytes).unwrap();

    let now = Utc::now();
    let (session, files) = h
        .outbound
        .enqueue_files(
            Some(h.device_id),
            vec![
                OutboundFileDescriptor {
                    original_name: "diagram.png".to_string(),
                    stored_path: png_path.to_string_lossy().into_owned(),
                    mime_type: "image/png".to_string(),
                    file_size_bytes: png_bytes.len() as u64,
                    is_temp_source: false,
                },
                OutboundFileDescriptor {
                    original_name: "photo.heic".to_string(),
                    stored_path: heic_path.to_string_lossy().into_owned(),
                    mime_type: "image/heic".to_string(),
                    file_size_bytes: heic_bytes.len() as u64,
                    is_temp_source: true,
                },
            ],
            now,
        )
        .await
        .unwrap();

    // 1. /pending requires Bearer auth.
    let unauth = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/transfer/pending")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // 2. /pending returns both files.
    let pending_resp = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/v1/transfer/pending")
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(pending_resp.status(), StatusCode::OK);
    let pending_json = read_json(pending_resp).await;
    assert_eq!(pending_json["files"].as_array().unwrap().len(), 2);

    // 3. Thumbnail for PNG returns <= 320px JPEG; thumbnail for HEIC returns SVG placeholder.
    let png_thumb = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/transfer/thumbnail/{}", files[0].file_id))
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(png_thumb.status(), StatusCode::OK);
    assert_eq!(png_thumb.headers()[CONTENT_TYPE], "image/jpeg");
    let thumb_bytes = axum::body::to_bytes(png_thumb.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let decoded_thumb = image::load_from_memory(&thumb_bytes).unwrap();
    assert!(decoded_thumb.width() <= 320 && decoded_thumb.height() <= 320);

    let heic_thumb = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/transfer/thumbnail/{}", files[1].file_id))
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(heic_thumb.status(), StatusCode::OK);
    assert_eq!(heic_thumb.headers()[CONTENT_TYPE], "image/svg+xml");

    // 4. /download/{file_id} streams untouched original bytes & marks downloaded.
    let dl_resp = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/transfer/download/{}", files[0].file_id))
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_resp.status(), StatusCode::OK);
    assert_eq!(dl_resp.headers()[CONTENT_TYPE], "image/png");
    assert!(dl_resp.headers()[CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .contains("diagram.png"));
    let dl_bytes = axum::body::to_bytes(dl_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert_eq!(&dl_bytes[..], &png_bytes[..]);

    // 5. /ack/{file_id} marks remaining file DOWNLOADED and completes session.
    let ack_resp = h
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/api/v1/transfer/ack/{}", files[1].file_id))
                .header(AUTHORIZATION, format!("Bearer {}", h.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ack_resp.status(), StatusCode::OK);
    assert_eq!(read_json(ack_resp).await["status"], "DOWNLOADED");

    let completed_session = h
        .tx_repo
        .get_session(session.session_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed_session.status, TransferSessionStatus::Completed);

    // 6. Enqueue another session and verify cancel_session returns only is_temp_source=true paths.
    let (s2, _) = h
        .outbound
        .enqueue_files(
            Some(h.device_id),
            vec![
                OutboundFileDescriptor {
                    original_name: "keep.png".to_string(),
                    stored_path: png_path.to_string_lossy().into_owned(),
                    mime_type: "image/png".to_string(),
                    file_size_bytes: 10,
                    is_temp_source: false,
                },
                OutboundFileDescriptor {
                    original_name: "temp.heic".to_string(),
                    stored_path: heic_path.to_string_lossy().into_owned(),
                    mime_type: "image/heic".to_string(),
                    file_size_bytes: 10,
                    is_temp_source: true,
                },
            ],
            now + Duration::seconds(5),
        )
        .await
        .unwrap();
    let temp_paths = h
        .outbound
        .cancel_session(s2.session_id, now + Duration::seconds(6))
        .await
        .unwrap();
    assert_eq!(temp_paths, vec![heic_path.to_string_lossy().into_owned()]);
    let cancelled = h.tx_repo.get_session(s2.session_id).await.unwrap().unwrap();
    assert_eq!(cancelled.status, TransferSessionStatus::Cancelled);
}

#[tokio::test]
async fn websocket_enforces_auth_and_broadcasts_events() {
    let h = setup_harness().await;
    let (listener, addr) = LanServer::bind_with_fallback(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, 1)
        .await
        .unwrap();
    let handle = LanServer::serve(listener, h.state.clone(), None).unwrap();

    // 1. Unauthorized WS upgrade returns 401.
    let mut bad_stream = TcpStream::connect(addr).await.unwrap();
    let bad_req = format!(
        "GET /api/v1/ws?token=invalid HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    bad_stream.write_all(bad_req.as_bytes()).await.unwrap();
    let mut bad_buf = [0u8; 512];
    let n = bad_stream.read(&mut bad_buf).await.unwrap();
    let bad_head = String::from_utf8_lossy(&bad_buf[..n]);
    assert!(bad_head.starts_with("HTTP/1.1 401"));

    // 2. Authorized WS upgrade returns 101 and receives published JSON event.
    let mut ok_stream = TcpStream::connect(addr).await.unwrap();
    let ok_req = format!(
        "GET /api/v1/ws?token={} HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
        h.token
    );
    ok_stream.write_all(ok_req.as_bytes()).await.unwrap();
    let mut ok_buf = [0u8; 1024];
    let n_ok = ok_stream.read(&mut ok_buf).await.unwrap();
    let ok_head = String::from_utf8_lossy(&ok_buf[..n_ok]);
    assert!(ok_head.starts_with("HTTP/1.1 101"));

    let sid = uuid::Uuid::new_v4();
    h.state.publish_ws_event(WsServerEvent::NewPendingFiles {
        session_id: sid,
        file_count: 3,
    });

    let mut frame_buf = [0u8; 512];
    let n_frame = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        ok_stream.read(&mut frame_buf),
    )
    .await
    .unwrap()
    .unwrap();
    let frame_str = String::from_utf8_lossy(&frame_buf[..n_frame]);
    assert!(frame_str.contains("NEW_PENDING_FILES"));
    assert!(frame_str.contains(&sid.to_string()));

    drop(ok_stream);
    handle.shutdown().await;
}

#[tokio::test]
async fn embedded_portal_serves_index_and_api_404_returns_json() {
    let h = setup_harness().await;

    let root_resp = h
        .app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root_resp.status(), StatusCode::OK);
    assert!(root_resp.headers()[CONTENT_TYPE]
        .to_str()
        .unwrap()
        .contains("text/html"));

    let api_404 = h
        .app
        .oneshot(
            Request::builder()
                .uri("/api/v1/nonexistent")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(api_404.status(), StatusCode::NOT_FOUND);
    let body = read_json(api_404).await;
    assert_eq!(body["error"]["code"], "NOT_FOUND");
}
