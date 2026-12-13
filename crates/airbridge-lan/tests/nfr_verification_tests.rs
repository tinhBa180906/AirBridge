use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::Value;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use uuid::Uuid;

use airbridge_core::domain::entities::{AppSetting, OsType, SettingDataType};
use airbridge_core::domain::error::CoreResult;
use airbridge_core::ports::{ClipboardPort, DiskSpacePort, SettingsRepository};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteSettingsRepository, SqliteTransferRepository,
};
use airbridge_core::services::{PairingService, MIN_REQUIRED_FREE_DISK_BYTES};
use airbridge_lan::{LanAppState, LanServer, LanServerHandle, PairRateLimiter};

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
        Ok(MIN_REQUIRED_FREE_DISK_BYTES * 8)
    }
}

struct LiveServerHarness {
    addr: SocketAddr,
    handle: LanServerHandle,
    save_dir: tempfile::TempDir,
    token: String,
    device_id: Uuid,
    pairing: Arc<PairingService>,
    settings_repo: Arc<SqliteSettingsRepository>,
}

async fn start_live_server() -> LiveServerHarness {
    let save_dir = tempdir().unwrap();
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
    let tx_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
    let settings_repo = Arc::new(SqliteSettingsRepository::new(db));
    let pairing = Arc::new(PairingService::new(dev_repo));

    let session = pairing
        .start_pairing_session(Utc::now(), "http://127.0.0.1:0".into(), "NFR-PC".into())
        .unwrap();
    let creds = pairing
        .complete_pairing(Utc::now(), &session.pin, "iPhone NFR".into(), OsType::Ios)
        .await
        .unwrap();

    let (ws_tx, _) = broadcast::channel(32);
    let state = LanAppState {
        pairing: pairing.clone(),
        rate_limiter: Arc::new(PairRateLimiter::new()),
        server_name: "AirBridge-NFR".to_string(),
        transfer_repo: tx_repo,
        settings_repo: settings_repo.clone(),
        clipboard: Arc::new(NoopClipboard),
        disk_space: Arc::new(OkDiskSpace),
        default_save_dir: save_dir.path().to_path_buf(),
        ws_tx,
    };

    let (listener, addr) = LanServer::bind_with_fallback(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, 1)
        .await
        .unwrap();
    let handle = LanServer::serve(listener, state, None).unwrap();

    LiveServerHarness {
        addr,
        handle,
        save_dir,
        token: creds.auth_token,
        device_id: creds.device.device_id,
        pairing,
        settings_repo,
    }
}

async fn send_http_request(addr: SocketAddr, head: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let _ = stream.write_all(head.as_bytes()).await;

    let mut raw = Vec::new();
    let mut buf = [0_u8; 8192];
    if !body.is_empty() {
        for chunk in body.chunks(64 * 1024) {
            if stream.write_all(chunk).await.is_err() {
                break;
            }
            if let Ok(n) = stream.try_read(&mut buf) {
                if n > 0 {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
    }
    let _ = stream.flush().await;

    let sep = loop {
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0, "connection closed before HTTP headers");
        raw.extend_from_slice(&buf[..n]);
    };

    let header_str = String::from_utf8_lossy(&raw[..sep]);
    let status_line = header_str.lines().next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);

    let content_length = header_str.lines().find_map(|line| {
        let (k, v) = line.split_once(':')?;
        if k.trim().eq_ignore_ascii_case("content-length") {
            v.trim().parse::<usize>().ok()
        } else {
            None
        }
    });

    if let Some(len) = content_length {
        while raw.len() < sep + 4 + len {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        return (status_code, raw[sep + 4..sep + 4 + len].to_vec());
    }

    (status_code, raw[sep + 4..].to_vec())
}

#[tokio::test]
async fn nfr_003_batch_streaming_throughput_exceeds_20_mb_per_sec() {
    let h = start_live_server().await;
    let boundary = "----AIRBRIDGENFR003BOUNDARY";
    let file_size = 1024 * 1024; // 1 MB
    let file_count = 50usize;

    let mut body = Vec::with_capacity(file_count * (file_size + 256));
    let chunk_1mb = vec![0x5A_u8; file_size];
    for idx in 1..=file_count {
        let part_hdr = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo_{idx:02}.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n"
        );
        body.extend_from_slice(part_hdr.as_bytes());
        body.extend_from_slice(&chunk_1mb);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let head = format!(
        "POST /api/v1/transfer/upload HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: multipart/form-data; boundary={boundary}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        h.addr,
        h.token,
        body.len()
    );

    let started = Instant::now();
    let (status, resp_bytes) = send_http_request(h.addr, &head, &body).await;
    let elapsed = started.elapsed();

    assert_eq!(status, 200);
    let json: Value = serde_json::from_slice(&resp_bytes).unwrap();
    assert_eq!(json["total_files"], 50);
    assert_eq!(json["total_bytes"], 50 * file_size as u64);

    let throughput_mb_s = 50.0 / elapsed.as_secs_f64().max(0.0001);
    println!(
        "NFR-003 measured throughput: {:.2} MB/s ({} ms for 50 MB)",
        throughput_mb_s,
        elapsed.as_millis()
    );
    assert!(
        throughput_mb_s >= 20.0,
        "expected >= 20.0 MB/s, got {throughput_mb_s:.2} MB/s"
    );

    let files_arr = json["files"].as_array().unwrap();
    assert_eq!(files_arr.len(), 50);
    for (idx, item) in files_arr.iter().enumerate() {
        let hash = item["sha256_hash"].as_str().unwrap();
        assert_eq!(hash.len(), 64);
        let saved = h.save_dir.path().join(format!("photo_{:02}.jpg", idx + 1));
        assert_eq!(std::fs::metadata(saved).unwrap().len(), file_size as u64);
    }

    let part_count = std::fs::read_dir(h.save_dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "part"))
        .count();
    assert_eq!(part_count, 0);

    h.handle.shutdown().await;
}

#[tokio::test]
async fn nfr_009_aborted_tcp_upload_leaves_zero_part_orphans() {
    let h = start_live_server().await;

    let mut stream = TcpStream::connect(h.addr).await.unwrap();
    let head = format!(
        "POST /api/v1/transfer/upload HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/octet-stream\r\nX-File-Name: interrupted.heic\r\nContent-Length: 5242880\r\n\r\n",
        h.addr, h.token
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    let partial = vec![0xCC_u8; 512 * 1024];
    stream.write_all(&partial).await.unwrap();
    stream.flush().await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    // Abruptly close socket mid-transfer
    drop(stream);

    tokio::time::sleep(Duration::from_millis(150)).await;

    let entries: Vec<_> = std::fs::read_dir(h.save_dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .collect();
    assert!(
        entries.is_empty(),
        "expected zero orphan .part or partial files after aborted TCP upload, found {}",
        entries.len()
    );

    h.handle.shutdown().await;
}

#[tokio::test]
async fn nfr_006_security_regression_suite() {
    let h = start_live_server().await;
    let fake_id = Uuid::new_v4();

    // 1. Missing/invalid Bearer token rejected with 401 across all protected routes
    for req_line in [
        format!("POST /api/v1/transfer/upload HTTP/1.1\r\nHost: {}\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntest", h.addr),
        format!("GET /api/v1/transfer/pending HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer wrong_tok\r\nConnection: close\r\n\r\n", h.addr),
        format!("GET /api/v1/transfer/download/{fake_id} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", h.addr),
        format!("GET /api/v1/ws?token=bad_ws_tok HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n", h.addr),
    ] {
        let (code, _) = send_http_request(h.addr, &req_line, &[]).await;
        assert_eq!(code, 401);
    }

    // 2. Path traversal and Windows reserved filenames rejected with 400
    for bad_name in ["../../pwn.png", "..\\pwn.png", "CON.png", "bad%00name.png"] {
        let req = format!(
            "POST /api/v1/transfer/upload HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/octet-stream\r\nX-File-Name: {bad_name}\r\nContent-Length: 3\r\nConnection: close\r\n\r\n",
            h.addr, h.token
        );
        let (code, _) = send_http_request(h.addr, &req, b"bad").await;
        assert_eq!(code, 400, "filename '{bad_name}' must be rejected with 400");
    }

    // 3. Oversized payload (> max_file_size_mb = 1 MB) rejected with 413 and zero .part files
    h.settings_repo
        .set_setting(&AppSetting {
            setting_key: "max_file_size_mb".to_string(),
            setting_value: "1".to_string(),
            data_type: SettingDataType::Integer,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();
    let big_len = 1024 * 1024 + 128;
    let big_head = format!(
        "POST /api/v1/transfer/upload HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nContent-Type: application/octet-stream\r\nX-File-Name: huge.jpg\r\nContent-Length: {big_len}\r\nConnection: close\r\n\r\n",
        h.addr, h.token
    );
    let (big_code, _) = send_http_request(h.addr, &big_head, &[]).await;
    assert_eq!(big_code, 413);

    // 4. Revoked device token immediately returns 401
    h.pairing.revoke_device(h.device_id).await.unwrap();
    let after_revoke = format!(
        "GET /api/v1/transfer/pending HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
        h.addr, h.token
    );
    let (revoked_code, _) = send_http_request(h.addr, &after_revoke, &[]).await;
    assert_eq!(revoked_code, 401);

    let part_count = std::fs::read_dir(h.save_dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ext| ext == "part"))
        .count();
    assert_eq!(part_count, 0);

    h.handle.shutdown().await;
}
