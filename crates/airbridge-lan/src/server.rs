//! Axum LAN HTTP server setup, port fallback binding, and graceful shutdown.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tower_http::trace::TraceLayer;

use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::ports::{ClipboardPort, DiskSpacePort, SettingsRepository, TransferRepository};
use airbridge_core::services::PairingService;

use crate::auth::PairRateLimiter;
use crate::mdns::MdnsAdvertiser;
use crate::routes::{health::health_handler, pair::pair_handler, upload::upload_handler};

/// Default preferred TCP port for the AirBridge LAN server.
pub const DEFAULT_LAN_PORT: u16 = 47832;

/// Shared state injected into Axum handlers and extractors.
#[derive(Clone)]
pub struct LanAppState {
    pub pairing: Arc<PairingService>,
    pub rate_limiter: Arc<PairRateLimiter>,
    pub server_name: String,
    pub transfer_repo: Arc<dyn TransferRepository>,
    pub settings_repo: Arc<dyn SettingsRepository>,
    pub clipboard: Arc<dyn ClipboardPort>,
    pub disk_space: Arc<dyn DiskSpacePort>,
    pub default_save_dir: PathBuf,
}

/// Builds the Axum [`Router`] for AirBridge LAN endpoints.
pub fn build_router(state: LanAppState) -> Router {
    Router::new()
        .route("/api/v1/health", get(health_handler))
        .route("/api/v1/pair", post(pair_handler))
        .route(
            "/api/v1/transfer/upload",
            post(upload_handler).layer(DefaultBodyLimit::disable()),
        )
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// LAN HTTP server lifecycle helper.
pub struct LanServer;

impl LanServer {
    /// Binds `preferred_port`, trying up to `max_attempts` sequential ports on `AddrInUse`
    /// and falling back to OS-assigned port `0` if needed.
    pub async fn bind_with_fallback(
        bind_ip: IpAddr,
        preferred_port: u16,
        max_attempts: u16,
    ) -> CoreResult<(TcpListener, SocketAddr)> {
        let attempts = max_attempts.max(1);
        for offset in 0..attempts {
            let Some(port) = preferred_port.checked_add(offset) else {
                break;
            };
            if port == 0 {
                continue;
            }
            let addr = SocketAddr::new(bind_ip, port);
            match TcpListener::bind(addr).await {
                Ok(listener) => {
                    let bound = listener.local_addr().map_err(|e| {
                        CoreError::Transport(format!("failed to read local_addr: {e}"))
                    })?;
                    return Ok((listener, bound));
                }
                Err(err) if err.kind() == ErrorKind::AddrInUse => continue,
                Err(err) => {
                    return Err(CoreError::Transport(format!(
                        "failed to bind LAN server on {addr}: {err}"
                    )));
                }
            }
        }

        let fallback_addr = SocketAddr::new(bind_ip, 0);
        let listener = TcpListener::bind(fallback_addr).await.map_err(|e| {
            CoreError::Transport(format!("failed to bind fallback port on {bind_ip}: {e}"))
        })?;
        let bound = listener.local_addr().map_err(|e| {
            CoreError::Transport(format!("failed to read fallback local_addr: {e}"))
        })?;
        Ok((listener, bound))
    }

    /// Starts the Axum HTTP server on `listener` and optionally attaches an [`MdnsAdvertiser`].
    pub fn serve(
        listener: TcpListener,
        state: LanAppState,
        mdns: Option<MdnsAdvertiser>,
    ) -> CoreResult<LanServerHandle> {
        let local_addr = listener
            .local_addr()
            .map_err(|e| CoreError::Transport(format!("failed to read listener addr: {e}")))?;
        let router = build_router(state).into_make_service_with_connect_info::<SocketAddr>();
        let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();

        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = shutdown_rx.await;
                })
                .await;
        });

        Ok(LanServerHandle {
            local_addr,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
            mdns,
        })
    }
}

/// Handle to a running LAN HTTP server and optional mDNS advertiser.
pub struct LanServerHandle {
    local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
    mdns: Option<MdnsAdvertiser>,
}

impl LanServerHandle {
    /// Returns the actual bound socket address.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Gracefully stops the HTTP server and shuts down mDNS advertising.
    pub async fn shutdown(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        if let Some(mdns) = self.mdns.take() {
            mdns.shutdown();
        }
    }
}
