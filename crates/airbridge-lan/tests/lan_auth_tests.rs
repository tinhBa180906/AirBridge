use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header::AUTHORIZATION, Request, StatusCode};
use axum::routing::get;
use axum::Json;
use chrono::Utc;
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::net::TcpListener;
use tower::ServiceExt;

use airbridge_core::domain::error::CoreResult;
use airbridge_core::ports::{ClipboardPort, DeviceRepository, DiskSpacePort};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteSettingsRepository, SqliteTransferRepository,
};
use airbridge_core::services::{hash_token, PairingService, MIN_REQUIRED_FREE_DISK_BYTES};
use airbridge_lan::{
    build_router, select_best_ipv4_from_interfaces, AuthenticatedDevice, LanAppState, LanServer,
    PairRateLimiter,
};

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

fn setup_test_state() -> (
    LanAppState,
    Arc<SqliteDeviceRepository>,
    Arc<PairingService>,
) {
    let db = SqliteDatabase::open_in_memory().unwrap();
    let dev_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
    let tx_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
    let settings_repo = Arc::new(SqliteSettingsRepository::new(db));
    let pairing = Arc::new(PairingService::new(dev_repo.clone()));
    let dir = tempdir().unwrap();
    let state = LanAppState {
        pairing: pairing.clone(),
        rate_limiter: Arc::new(PairRateLimiter::new()),
        server_name: "AirBridge-Test-PC".to_string(),
        transfer_repo: tx_repo,
        settings_repo,
        clipboard: Arc::new(NoopClipboard),
        disk_space: Arc::new(OkDiskSpace),
        default_save_dir: dir.keep(),
        ws_tx: tokio::sync::broadcast::channel(16).0,
    };
    (state, dev_repo, pairing)
}

async fn read_json_body(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn health_endpoint_returns_200_without_auth() {
    let (state, _, _) = setup_test_state();
    let app = build_router(state);

    let resp = app
        .oneshot(
            Request::builder()
                .uri("/api/v1/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(body["app_name"], "AirBridge");
}

#[tokio::test]
async fn pair_endpoint_issues_token_enforces_single_use_and_rate_limits() {
    let (state, dev_repo, pairing) = setup_test_state();
    let app = build_router(state);

    let session = pairing
        .start_pairing_session(
            Utc::now(),
            "http://192.168.1.50:47832".into(),
            "AirBridge-Test-PC".into(),
        )
        .unwrap();

    // 1. Valid pairing succeeds and stores only SHA-256 hash in SQLite.
    let pair_payload = json!({
        "pin": session.pin,
        "device_name": "iPhone 15 Pro",
        "os_type": "IOS"
    });
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/v1/pair")
                .header("content-type", "application/json")
                .body(Body::from(pair_payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body = read_json_body(resp).await;
    let raw_token = body["auth_token"].as_str().unwrap().to_string();
    assert_eq!(raw_token.len(), 43);
    assert_eq!(body["server_name"], "AirBridge-Test-PC");

    let stored = dev_repo
        .find_by_token_hash(&hash_token(&raw_token))
        .await
        .unwrap()
        .unwrap();
    assert_ne!(stored.auth_token_hash, raw_token);

    // 2. Reusing the same PIN fails with 401 (failure #1).
    let mut last_status = StatusCode::OK;
    for attempt in 1..=6 {
        let bad_payload = json!({
            "pin": session.pin,
            "device_name": "Attacker",
            "os_type": "IOS"
        });
        let r = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/pair")
                    .header("content-type", "application/json")
                    .body(Body::from(bad_payload.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        last_status = r.status();
        if attempt <= 5 {
            assert_eq!(last_status, StatusCode::UNAUTHORIZED);
        } else {
            // 6th attempt after 5 failures triggers 429 RATE_LIMITED.
            assert_eq!(last_status, StatusCode::TOO_MANY_REQUESTS);
            let err_body = read_json_body(r).await;
            assert_eq!(err_body["error"]["code"], "RATE_LIMITED");
        }
    }
    assert_eq!(last_status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn bearer_auth_middleware_validates_and_respects_revocation() {
    let (state, _, pairing) = setup_test_state();

    async fn protected_test_route(AuthenticatedDevice(dev): AuthenticatedDevice) -> Json<Value> {
        Json(json!({ "device_id": dev.device_id }))
    }

    let app = build_router(state.clone()).merge(
        axum::Router::new()
            .route("/test/protected", get(protected_test_route))
            .with_state(state),
    );

    // Missing header -> 401 INVALID_TOKEN.
    let r_missing = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/test/protected")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_missing.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        read_json_body(r_missing).await["error"]["code"],
        "INVALID_TOKEN"
    );

    // Malformed header -> 401 INVALID_TOKEN.
    let r_bad = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/test/protected")
                .header(AUTHORIZATION, "Basic dXNlcjpwYXNz")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_bad.status(), StatusCode::UNAUTHORIZED);

    // Pair a real device and verify valid Bearer token works.
    let session = pairing
        .start_pairing_session(Utc::now(), "http://192.168.1.50:47832".into(), "PC".into())
        .unwrap();
    let creds = pairing
        .complete_pairing(
            Utc::now(),
            &session.pin,
            "iPhone".into(),
            airbridge_core::domain::entities::OsType::Ios,
        )
        .await
        .unwrap();

    let r_ok = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/test/protected")
                .header(AUTHORIZATION, format!("Bearer {}", creds.auth_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_ok.status(), StatusCode::OK);
    let ok_body = read_json_body(r_ok).await;
    assert_eq!(ok_body["device_id"], creds.device.device_id.to_string());

    // Revoke device -> immediately 401.
    pairing.revoke_device(creds.device.device_id).await.unwrap();
    let r_revoked = app
        .oneshot(
            Request::builder()
                .uri("/test/protected")
                .header(AUTHORIZATION, format!("Bearer {}", creds.auth_token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_revoked.status(), StatusCode::UNAUTHORIZED);
}

#[test]
fn select_best_ipv4_filters_virtual_adapters_and_prefers_wifi() {
    let interfaces = vec![
        (
            "Loopback".to_string(),
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        ),
        (
            "vEthernet (WSL)".to_string(),
            IpAddr::V4(Ipv4Addr::new(172, 24, 112, 1)),
        ),
        (
            "Docker0".to_string(),
            IpAddr::V4(Ipv4Addr::new(172, 17, 0, 1)),
        ),
        (
            "Tailscale".to_string(),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        ),
        (
            "Ethernet Link-Local".to_string(),
            IpAddr::V4(Ipv4Addr::new(169, 254, 10, 20)),
        ),
        (
            "Wi-Fi".to_string(),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 42)),
        ),
    ];

    assert_eq!(
        select_best_ipv4_from_interfaces(&interfaces),
        Some(Ipv4Addr::new(192, 168, 1, 42))
    );
}

#[tokio::test]
async fn bind_with_fallback_moves_to_next_port_when_occupied() {
    let occupier = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let occupied_port = occupier.local_addr().unwrap().port();

    let (listener, bound_addr) =
        LanServer::bind_with_fallback(IpAddr::V4(Ipv4Addr::LOCALHOST), occupied_port, 10)
            .await
            .unwrap();
    assert_ne!(bound_addr.port(), occupied_port);
    drop(listener);
    drop(occupier);
}
