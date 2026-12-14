//! Thin Composition Root wiring all AirBridge crates and background orchestrators.

use std::io::Cursor;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use image::{ImageBuffer, Rgba};
use tauri::{AppHandle, Emitter};
use tokio::sync::{broadcast, Mutex as AsyncMutex};
use tokio::task::JoinHandle;
use uuid::Uuid;

use airbridge_ble_win::WindowsBleAncsProvider;
use airbridge_core::domain::entities::{Device, OsType, TransferSession};
use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::ports::{DeviceRepository, NotificationProvider};
use airbridge_core::repository::{
    SqliteDatabase, SqliteDeviceRepository, SqliteNotificationRepository, SqliteSettingsRepository,
    SqliteTransferRepository,
};
use airbridge_core::services::{
    NotificationPipelineService, OutboundFileDescriptor, OutboundTransferService, PairingService,
    PipelineOutcome, RetentionService,
};
use airbridge_lan::{
    select_primary_lan_ipv4, LanAppState, LanServer, LanServerHandle, MdnsAdvertiser,
    PairRateLimiter, WsServerEvent, DEFAULT_LAN_PORT,
};
use airbridge_os_win::{
    ToastUserAction, WindowsClipboard, WindowsDiskSpaceChecker, WindowsFullscreenDetector,
    WindowsToastNotifier,
};

/// Central runtime state managed by Tauri.
pub struct AppRuntimeState {
    pub device_repo: Arc<SqliteDeviceRepository>,
    pub transfer_repo: Arc<SqliteTransferRepository>,
    pub notif_repo: Arc<SqliteNotificationRepository>,
    pub settings_repo: Arc<SqliteSettingsRepository>,
    pub pairing: Arc<PairingService>,
    pub outbound: Arc<OutboundTransferService>,
    pub retention: Arc<RetentionService>,
    pub pipeline: Arc<NotificationPipelineService>,
    pub clipboard: Arc<WindowsClipboard>,
    pub disk_space: Arc<WindowsDiskSpaceChecker>,
    pub toast_notifier: Arc<WindowsToastNotifier>,
    pub ble_provider: Arc<WindowsBleAncsProvider>,
    pub lan_state: LanAppState,
    lan_handle: AsyncMutex<Option<LanServerHandle>>,
    pub bound_addr: SocketAddr,
    pub lan_ip: Ipv4Addr,
    pub mdns_active: bool,
    pub app_data_dir: PathBuf,
    pub default_save_dir: PathBuf,
    bg_tasks: AsyncMutex<Vec<JoinHandle<()>>>,
}

impl AppRuntimeState {
    /// Initializes SQLite, domain services, OS/BLE adapters, mDNS, and LAN server.
    pub async fn initialize() -> CoreResult<Arc<Self>> {
        let app_data_dir = resolve_app_data_dir();
        let default_save_dir = resolve_default_save_dir();

        tokio::fs::create_dir_all(&app_data_dir)
            .await
            .map_err(|e| CoreError::Storage(format!("create app_data_dir failed: {e}")))?;
        tokio::fs::create_dir_all(&default_save_dir)
            .await
            .map_err(|e| CoreError::Storage(format!("create default_save_dir failed: {e}")))?;

        let db = SqliteDatabase::open_file(&app_data_dir.join("airbridge.db"))?;
        let device_repo = Arc::new(SqliteDeviceRepository::new(db.clone()));
        let transfer_repo = Arc::new(SqliteTransferRepository::new(db.clone()));
        let notif_repo = Arc::new(SqliteNotificationRepository::new(db.clone()));
        let settings_repo = Arc::new(SqliteSettingsRepository::new(db));

        let pairing = Arc::new(PairingService::new(device_repo.clone()));
        let outbound = Arc::new(OutboundTransferService::new(
            transfer_repo.clone(),
            settings_repo.clone(),
        ));
        let retention = Arc::new(RetentionService::new(
            transfer_repo.clone(),
            notif_repo.clone(),
            settings_repo.clone(),
        ));

        let clipboard = Arc::new(WindowsClipboard::new());
        let disk_space = Arc::new(WindowsDiskSpaceChecker::new());
        let fullscreen = Arc::new(WindowsFullscreenDetector::new());
        let toast_notifier = Arc::new(WindowsToastNotifier::new(None, clipboard.clone()));

        let pipeline = Arc::new(NotificationPipelineService::new(
            notif_repo.clone(),
            settings_repo.clone(),
            toast_notifier.clone(),
            fullscreen,
        ));
        let ble_provider = Arc::new(WindowsBleAncsProvider::new(None));

        let lan_ip = select_primary_lan_ipv4().unwrap_or(Ipv4Addr::UNSPECIFIED);
        let (ws_tx, _) = broadcast::channel(64);
        let server_name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "AirBridge PC".into());

        let lan_state = LanAppState {
            pairing: pairing.clone(),
            rate_limiter: Arc::new(PairRateLimiter::new()),
            server_name,
            transfer_repo: transfer_repo.clone(),
            settings_repo: settings_repo.clone(),
            clipboard: clipboard.clone(),
            disk_space: disk_space.clone(),
            default_save_dir: default_save_dir.clone(),
            ws_tx,
        };

        let (listener, bound_addr) =
            LanServer::bind_with_fallback(IpAddr::V4(lan_ip), DEFAULT_LAN_PORT, 16).await?;
        let mdns = MdnsAdvertiser::start("AirBridge", lan_ip, bound_addr.port()).ok();
        let mdns_active = mdns.is_some();
        let lan_handle = LanServer::serve(listener, lan_state.clone(), mdns)?;

        if let Err(err) = ble_provider.start().await {
            tracing::warn!(error = %err, "BLE ANCS provider start returned error");
        }

        Ok(Arc::new(Self {
            device_repo,
            transfer_repo,
            notif_repo,
            settings_repo,
            pairing,
            outbound,
            retention,
            pipeline,
            clipboard,
            disk_space,
            toast_notifier,
            ble_provider,
            lan_state,
            lan_handle: AsyncMutex::new(Some(lan_handle)),
            bound_addr,
            lan_ip,
            mdns_active,
            app_data_dir,
            default_save_dir,
            bg_tasks: AsyncMutex::new(Vec::new()),
        }))
    }

    /// Spawns the 3 background orchestrator loops (BLE -> Pipeline, Toast -> Dismiss, 15m Retention).
    pub async fn start_background_orchestrators(self: &Arc<Self>, app: AppHandle) {
        let mut tasks = self.bg_tasks.lock().await;

        // 1. BLE ANCS -> NotificationPipeline -> WinRT Toast & UI events
        let st1 = Arc::clone(self);
        let app1 = app.clone();
        tasks.push(tokio::spawn(async move {
            let mut events_rx = st1.ble_provider.subscribe_events();
            let mut status_rx = st1.ble_provider.subscribe_status();
            loop {
                tokio::select! {
                    Ok(()) = status_rx.changed() => {
                        let status = status_rx.borrow().clone();
                        if let airbridge_core::domain::events::BleConnectionStatus::Connected {
                            ref ble_address,
                            ..
                        } = status
                        {
                            let _ = resolve_ios_device(&st1, ble_address).await;
                        }
                        let _ = app1.emit("event://ble-status-changed", status);
                    }
                    Ok(ev) = events_rx.recv() => {
                        let ble_addr = match &ev {
                            airbridge_core::domain::events::IncomingNotificationEvent::Added(p)
                            | airbridge_core::domain::events::IncomingNotificationEvent::Modified(p) => {
                                p.device_ble_address.clone()
                            }
                            airbridge_core::domain::events::IncomingNotificationEvent::Removed {
                                device_ble_address,
                                ..
                            } => device_ble_address.clone(),
                        };
                        match resolve_ios_device(&st1, &ble_addr).await {
                            Ok(Some(dev)) => {
                                match st1.pipeline.handle_incoming_event(dev.device_id, ev).await {
                                    Ok(outcome) => match outcome {
                                        PipelineOutcome::Shown { log_id, extracted_otp } => {
                                            let _ = app1.emit(
                                                "event://notification-received",
                                                serde_json::json!({
                                                    "log_id": log_id,
                                                    "extracted_otp": extracted_otp,
                                                }),
                                            );
                                        }
                                        PipelineOutcome::SuppressedDnd { log_id } => {
                                            let _ = app1.emit(
                                                "event://notification-received",
                                                serde_json::json!({
                                                    "log_id": log_id,
                                                    "extracted_otp": Option::<String>::None,
                                                }),
                                            );
                                        }
                                        _ => {}
                                    },
                                    Err(err) => {
                                        tracing::warn!(
                                            device_id = %dev.device_id,
                                            error = %err,
                                            "failed to process incoming ANCS notification"
                                        );
                                    }
                                }
                            }
                            Ok(None) => {
                                tracing::debug!(
                                    ble_addr = %ble_addr,
                                    "ignoring ANCS event: no active paired iOS device found"
                                );
                            }
                            Err(err) => {
                                tracing::warn!(
                                    ble_addr = %ble_addr,
                                    error = %err,
                                    "failed to resolve iOS device for incoming ANCS event"
                                );
                            }
                        }
                    }
                }
            }
        }));

        // 2. Windows Toast Action -> Two-Way iOS ANCS Dismiss
        let st2 = Arc::clone(self);
        tasks.push(tokio::spawn(async move {
            let mut actions_rx = st2.toast_notifier.subscribe_actions();
            while let Ok(action) = actions_rx.recv().await {
                if let ToastUserAction::Dismiss { ancs_uid } = action {
                    if let Ok(Some(dev)) = resolve_any_active_ios_device(&st2).await {
                        let _ = st2
                            .pipeline
                            .dismiss_from_desktop(
                                dev.device_id,
                                ancs_uid,
                                st2.ble_provider.as_ref(),
                            )
                            .await;
                    }
                }
            }
        }));

        // 3. 15-Minute Retention Cleanup & Expired Temp Disk File Deletion
        let st3 = Arc::clone(self);
        tasks.push(tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(15 * 60));
            loop {
                ticker.tick().await;
                if let Ok(report) = st3.retention.run_cleanup_once(Utc::now()).await {
                    for path in report.expired_temp_paths {
                        let _ = tokio::fs::remove_file(path).await;
                    }
                }
            }
        }));
    }

    /// Captures an image from the Windows Clipboard, writes a temp PNG, and queues it for iPhone.
    pub async fn send_clipboard_image_to_phone(
        &self,
        app: &AppHandle,
    ) -> CoreResult<TransferSession> {
        let temp_dir = self.app_data_dir.join("temp_outbound");
        tokio::fs::create_dir_all(&temp_dir)
            .await
            .map_err(|e| CoreError::Storage(format!("create temp_outbound failed: {e}")))?;

        let file_id = Uuid::new_v4();
        let file_name = format!("clipboard_{file_id}.png");
        let dest_path = temp_dir.join(&file_name);
        let dest_clone = dest_path.clone();

        let size_bytes = tokio::task::spawn_blocking(move || -> CoreResult<u64> {
            let mut cb = arboard::Clipboard::new()
                .map_err(|e| CoreError::OsIntegration(format!("clipboard init failed: {e}")))?;
            let img = cb
                .get_image()
                .map_err(|e| CoreError::InvalidInput(format!("no image in clipboard: {e}")))?;
            let w = u32::try_from(img.width)
                .map_err(|_| CoreError::InvalidInput("clipboard image width overflow".into()))?;
            let h = u32::try_from(img.height)
                .map_err(|_| CoreError::InvalidInput("clipboard image height overflow".into()))?;
            let rgba: ImageBuffer<Rgba<u8>, Vec<u8>> =
                ImageBuffer::from_raw(w, h, img.bytes.into_owned()).ok_or_else(|| {
                    CoreError::OsIntegration("invalid RGBA clipboard buffer".into())
                })?;

            let mut png_bytes = Cursor::new(Vec::new());
            rgba.write_to(&mut png_bytes, image::ImageFormat::Png)
                .map_err(|e| CoreError::OsIntegration(format!("encode PNG failed: {e}")))?;
            let raw = png_bytes.into_inner();
            std::fs::write(&dest_clone, &raw)
                .map_err(|e| CoreError::Storage(format!("write temp PNG failed: {e}")))?;
            Ok(raw.len() as u64)
        })
        .await
        .map_err(|e| CoreError::OsIntegration(format!("clipboard task failed: {e}")))??;

        let active_dev = resolve_any_active_ios_device(self).await?;
        let (session, files) = self
            .outbound
            .enqueue_files(
                active_dev.map(|d| d.device_id),
                vec![OutboundFileDescriptor {
                    original_name: file_name,
                    stored_path: dest_path.to_string_lossy().into_owned(),
                    mime_type: "image/png".to_string(),
                    file_size_bytes: size_bytes,
                    is_temp_source: true,
                }],
                Utc::now(),
            )
            .await?;

        self.lan_state
            .publish_ws_event(WsServerEvent::NewPendingFiles {
                session_id: session.session_id,
                file_count: files.len(),
            });
        let _ = app.emit("event://transfer-completed", &session);

        Ok(session)
    }

    /// Gracefully stops background tasks, BLE provider, and LAN/mDNS server.
    pub async fn shutdown(&self) {
        let mut tasks = self.bg_tasks.lock().await;
        for handle in tasks.drain(..) {
            handle.abort();
        }
        let _ = self.ble_provider.stop().await;
        if let Some(lan) = self.lan_handle.lock().await.take() {
            lan.shutdown().await;
        }
    }
}

async fn resolve_ios_device(
    state: &AppRuntimeState,
    ble_address: &str,
) -> CoreResult<Option<Device>> {
    if let Some(dev) = state.device_repo.find_by_ble_address(ble_address).await? {
        return Ok(Some(dev));
    }
    if let Some(mut dev) = resolve_any_active_ios_device(state).await? {
        if dev.ble_address.is_none() && !ble_address.is_empty() {
            dev.ble_address = Some(ble_address.to_string());
            let _ = state.device_repo.upsert_device(&dev).await;
        }
        return Ok(Some(dev));
    }
    Ok(None)
}

async fn resolve_any_active_ios_device(state: &AppRuntimeState) -> CoreResult<Option<Device>> {
    let active = state.device_repo.list_active().await?;
    Ok(active.into_iter().find(|d| d.os_type == OsType::Ios))
}

fn resolve_app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("AirBridge")
    } else {
        std::env::temp_dir().join("AirBridge")
    }
}

fn resolve_default_save_dir() -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        PathBuf::from(profile).join("Pictures").join("AirBridge")
    } else {
        std::env::temp_dir().join("AirBridge").join("Pictures")
    }
}
