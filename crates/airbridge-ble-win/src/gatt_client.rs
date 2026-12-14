//! Production Windows WinRT BLE ANCS GATT client implementing [`NotificationProvider`].

use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use tokio::sync::{broadcast, watch, Mutex as AsyncMutex, Notify};
use tokio::task::JoinHandle;

use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::domain::events::{BleConnectionStatus, IncomingNotificationEvent};
use airbridge_core::ports::NotificationProvider;

/// Production Windows BLE ANCS client with auto-reconnect and two-way dismissal.
pub struct WindowsBleAncsProvider {
    preferred_device_filter: Option<String>,
    status_tx: watch::Sender<BleConnectionStatus>,
    events_tx: broadcast::Sender<IncomingNotificationEvent>,
    stop_notify: StdMutex<Arc<Notify>>,
    supervisor_task: AsyncMutex<Option<JoinHandle<()>>>,
    #[cfg(windows)]
    active_control_point: Arc<
        StdMutex<Option<windows::Devices::Bluetooth::GenericAttributeProfile::GattCharacteristic>>,
    >,
    #[cfg(not(windows))]
    active_control_point: Arc<StdMutex<Option<()>>>,
}

impl WindowsBleAncsProvider {
    /// Creates a new [`WindowsBleAncsProvider`].
    #[must_use]
    pub fn new(preferred_device_filter: Option<String>) -> Self {
        let (status_tx, _) = watch::channel(BleConnectionStatus::Disconnected);
        let (events_tx, _) = broadcast::channel(128);
        Self {
            preferred_device_filter: preferred_device_filter.map(|s| s.to_lowercase()),
            status_tx,
            events_tx,
            stop_notify: StdMutex::new(Arc::new(Notify::new())),
            supervisor_task: AsyncMutex::new(None),
            active_control_point: Arc::new(StdMutex::new(None)),
        }
    }

    /// Subscribes to live decoded [`IncomingNotificationEvent`] notifications.
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<IncomingNotificationEvent> {
        self.events_tx.subscribe()
    }

    /// Subscribes to [`BleConnectionStatus`] transitions.
    #[must_use]
    pub fn subscribe_status(&self) -> watch::Receiver<BleConnectionStatus> {
        self.status_tx.subscribe()
    }
}

#[async_trait]
impl NotificationProvider for WindowsBleAncsProvider {
    fn status(&self) -> BleConnectionStatus {
        self.status_tx.borrow().clone()
    }

    async fn start(&self) -> CoreResult<()> {
        let mut guard = self.supervisor_task.lock().await;
        if let Some(handle) = guard.as_ref() {
            if !handle.is_finished() {
                return Ok(());
            }
        }

        let stop_notify = Arc::new(Notify::new());
        if let Ok(mut stop_guard) = self.stop_notify.lock() {
            *stop_guard = Arc::clone(&stop_notify);
        }
        let _ = self.status_tx.send(BleConnectionStatus::Scanning);

        let filter = self.preferred_device_filter.clone();
        let status_tx = self.status_tx.clone();
        let events_tx = self.events_tx.clone();
        let cp_slot = Arc::clone(&self.active_control_point);

        let handle = tokio::spawn(async move {
            #[cfg(windows)]
            win_impl::run_supervisor(filter, status_tx, events_tx, stop_notify, cp_slot).await;
            #[cfg(not(windows))]
            {
                let _ = (filter, events_tx, cp_slot);
                let _ = status_tx.send(BleConnectionStatus::Error(
                    "WindowsBleAncsProvider requires Windows".to_string(),
                ));
                stop_notify.notified().await;
            }
        });
        *guard = Some(handle);
        Ok(())
    }

    async fn stop(&self) -> CoreResult<()> {
        if let Ok(stop_guard) = self.stop_notify.lock() {
            stop_guard.notify_waiters();
        }
        let handle = self.supervisor_task.lock().await.take();
        if let Some(h) = handle {
            let _ = h.await;
        }
        if let Ok(mut guard) = self.active_control_point.lock() {
            *guard = None;
        }
        let _ = self.status_tx.send(BleConnectionStatus::Disconnected);
        Ok(())
    }

    async fn dismiss_notification(&self, ancs_uid: u32) -> CoreResult<()> {
        #[cfg(windows)]
        {
            let cp = {
                let guard = self.active_control_point.lock().map_err(|_| {
                    CoreError::BleUnavailable("Control Point mutex poisoned".into())
                })?;
                guard.clone().ok_or_else(|| {
                    CoreError::BleUnavailable("iPhone BLE ANCS is not connected".to_string())
                })?
            };
            let cmd = crate::protocol::build_perform_notification_action_command(
                ancs_uid,
                crate::protocol::ActionId::Negative,
            );
            tokio::task::spawn_blocking(move || win_impl::write_control_point(&cp, &cmd))
                .await
                .map_err(|e| CoreError::BleUnavailable(format!("dismiss task failed: {e}")))?
        }
        #[cfg(not(windows))]
        {
            let _ = ancs_uid;
            Err(CoreError::BleUnavailable(
                "WindowsBleAncsProvider requires Windows".to_string(),
            ))
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::{Duration, Instant};

    use chrono::Utc;
    use tokio::sync::{broadcast, mpsc, watch, Notify};
    use windows::core::GUID;
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
        GattCommunicationStatus, GattDeviceService, GattProtectionLevel, GattValueChangedEventArgs,
        GattWriteOption,
    };
    use windows::Devices::Bluetooth::{
        BluetoothCacheMode, BluetoothConnectionStatus, BluetoothLEDevice,
    };
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
    use windows::Storage::Streams::{DataReader, DataWriter};

    use airbridge_core::domain::error::{CoreError, CoreResult};
    use airbridge_core::domain::events::{BleConnectionStatus, IncomingNotificationEvent};

    use crate::protocol::{
        build_get_notification_attributes_command, AncsEventId, DataSourceAssembler,
        NotificationSourceEvent, ANCS_CONTROL_POINT_GUID_U128, ANCS_DATA_SOURCE_GUID_U128,
        ANCS_NOTIFICATION_SOURCE_GUID_U128, ANCS_SERVICE_GUID_U128,
    };
    use crate::reconnect::ReconnectBackoff;

    const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

    struct ActiveGattHandles {
        device: BluetoothLEDevice,
        _service: GattDeviceService,
        notification_source: GattCharacteristic,
        data_source: GattCharacteristic,
        control_point: GattCharacteristic,
        notif_token: EventRegistrationToken,
        data_token: EventRegistrationToken,
        conn_token: EventRegistrationToken,
        ble_address: String,
        device_name: String,
    }

    pub async fn run_supervisor(
        filter: Option<String>,
        status_tx: watch::Sender<BleConnectionStatus>,
        events_tx: broadcast::Sender<IncomingNotificationEvent>,
        stop_notify: Arc<Notify>,
        cp_slot: Arc<StdMutex<Option<GattCharacteristic>>>,
    ) {
        let mut backoff = ReconnectBackoff::default();

        loop {
            let _ = status_tx.send(BleConnectionStatus::Scanning);

            let (notif_tx, mut notif_rx) = mpsc::channel::<Vec<u8>>(128);
            let (data_tx, mut data_rx) = mpsc::channel::<Vec<u8>>(256);
            let disconnect_notify = Arc::new(Notify::new());
            let disconnect_flag = Arc::new(AtomicBool::new(false));

            let filter_clone = filter.clone();
            let status_tx_clone = status_tx.clone();
            let disc_clone = Arc::clone(&disconnect_notify);
            let disc_flag_clone = Arc::clone(&disconnect_flag);
            let connect_res = tokio::select! {
                _ = stop_notify.notified() => break,
                res = tokio::task::spawn_blocking(move || {
                    discover_and_connect(
                        filter_clone.as_deref(),
                        &status_tx_clone,
                        notif_tx,
                        data_tx,
                        disc_clone,
                        disc_flag_clone,
                    )
                }) => res,
            };

            let handles = match connect_res {
                Ok(Ok(h)) => {
                    backoff.reset();
                    if let Ok(mut guard) = cp_slot.lock() {
                        *guard = Some(h.control_point.clone());
                    }
                    let _ = status_tx.send(BleConnectionStatus::Connected {
                        device_name: h.device_name.clone(),
                        ble_address: h.ble_address.clone(),
                    });
                    tracing::info!(
                        ble_address = %h.ble_address,
                        "ANCS BLE GATT connected"
                    );
                    h
                }
                Ok(Err(status_err)) => {
                    let _ = status_tx.send(status_err);
                    let delay = backoff.next_delay();
                    tokio::select! {
                        _ = stop_notify.notified() => break,
                        _ = tokio::time::sleep(delay) => continue,
                    }
                }
                Err(join_err) => {
                    let _ = status_tx.send(BleConnectionStatus::Error(format!(
                        "BLE connect task error: {join_err}"
                    )));
                    let delay = backoff.next_delay();
                    tokio::select! {
                        _ = stop_notify.notified() => break,
                        _ = tokio::time::sleep(delay) => continue,
                    }
                }
            };

            let should_stop = run_session_loop(
                &handles,
                &mut notif_rx,
                &mut data_rx,
                &events_tx,
                &disconnect_notify,
                &disconnect_flag,
                &stop_notify,
            )
            .await;

            if let Ok(mut guard) = cp_slot.lock() {
                *guard = None;
            }
            let _ = tokio::task::spawn_blocking(move || cleanup_handles(handles)).await;

            if should_stop {
                break;
            }

            tracing::info!("ANCS BLE link dropped; reconnecting with backoff");
            let delay = backoff.next_delay();
            tokio::select! {
                _ = stop_notify.notified() => break,
                _ = tokio::time::sleep(delay) => {}
            }
        }
    }

    async fn run_session_loop(
        handles: &ActiveGattHandles,
        notif_rx: &mut mpsc::Receiver<Vec<u8>>,
        data_rx: &mut mpsc::Receiver<Vec<u8>>,
        events_tx: &broadcast::Sender<IncomingNotificationEvent>,
        disconnect_notify: &Arc<Notify>,
        disconnect_flag: &Arc<AtomicBool>,
        stop_notify: &Arc<Notify>,
    ) -> bool {
        if disconnect_flag.load(Ordering::Acquire) {
            return false;
        }
        let mut assembler = DataSourceAssembler::new();
        let mut pending_queue: VecDeque<NotificationSourceEvent> = VecDeque::new();
        let mut in_flight: Option<(NotificationSourceEvent, Instant)> = None;

        loop {
            if disconnect_flag.load(Ordering::Acquire) {
                return false;
            }
            let timeout_tick = tokio::time::sleep(Duration::from_millis(250));
            tokio::pin!(timeout_tick);

            tokio::select! {
                _ = stop_notify.notified() => return true,
                _ = disconnect_notify.notified() => return false,
                maybe_raw = notif_rx.recv() => {
                    let Some(raw) = maybe_raw else {
                        return false;
                    };
                    match NotificationSourceEvent::parse(&raw) {
                        Ok(ev) => {
                            tracing::debug!(
                                ancs_uid = ev.notification_uid,
                                category_id = ev.category_id,
                                event_id = ?ev.event_id,
                                "ANCS NotificationSource event"
                            );
                            if ev.event_id == AncsEventId::Removed {
                                let _ = events_tx.send(IncomingNotificationEvent::Removed {
                                    device_ble_address: handles.ble_address.clone(),
                                    ancs_uid: ev.notification_uid,
                                });
                                continue;
                            }
                            if ev.event_flags.is_pre_existing() {
                                continue;
                            }
                            pending_queue.push_back(ev);
                            if !dispatch_next(&handles.control_point, &mut pending_queue, &mut in_flight).await {
                                return false;
                            }
                        }
                        Err(e) => {
                            tracing::warn!(error = %e, "failed to parse ANCS NotificationSource packet");
                        }
                    }
                }
                maybe_chunk = data_rx.recv() => {
                    let Some(chunk) = maybe_chunk else {
                        return false;
                    };
                    match assembler.push_chunk(&chunk) {
                        Ok(Some(attrs)) => {
                            if let Some((source_ev, _)) = in_flight.take() {
                                let payload = attrs.into_raw_payload(
                                    handles.ble_address.clone(),
                                    &source_ev,
                                    Utc::now(),
                                );
                                let event = match source_ev.event_id {
                                    AncsEventId::Added => IncomingNotificationEvent::Added(payload),
                                    AncsEventId::Modified => IncomingNotificationEvent::Modified(payload),
                                    AncsEventId::Removed => IncomingNotificationEvent::Removed {
                                        device_ble_address: handles.ble_address.clone(),
                                        ancs_uid: source_ev.notification_uid,
                                    },
                                };
                                let _ = events_tx.send(event);
                            }
                            if !dispatch_next(&handles.control_point, &mut pending_queue, &mut in_flight).await {
                                return false;
                            }
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::warn!(error = %e, "ANCS DataSourceAssembler error");
                            assembler.reset();
                            in_flight = None;
                            if !dispatch_next(&handles.control_point, &mut pending_queue, &mut in_flight).await {
                                return false;
                            }
                        }
                    }
                }
                _ = &mut timeout_tick => {
                    if let Some((ev, started)) = &in_flight {
                        if started.elapsed() >= REQUEST_TIMEOUT {
                            tracing::warn!(ancs_uid = ev.notification_uid, "ANCS Data Source request timed out");
                            assembler.reset();
                            in_flight = None;
                            if !dispatch_next(&handles.control_point, &mut pending_queue, &mut in_flight).await {
                                return false;
                            }
                        }
                    }
                }
            }
        }
    }

    async fn dispatch_next(
        cp: &GattCharacteristic,
        pending_queue: &mut VecDeque<NotificationSourceEvent>,
        in_flight: &mut Option<(NotificationSourceEvent, Instant)>,
    ) -> bool {
        if in_flight.is_some() {
            return true;
        }
        if let Some(ev) = pending_queue.pop_front() {
            let cmd = build_get_notification_attributes_command(ev.notification_uid, 64, 64, 512);
            let cp_clone = cp.clone();
            let started = Instant::now();
            let res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                tokio::task::spawn_blocking(move || write_control_point(&cp_clone, &cmd)),
            )
            .await;

            match res {
                Ok(Ok(Ok(()))) => {
                    *in_flight = Some((ev, started));
                    return true;
                }
                Ok(Ok(Err(e))) => {
                    tracing::warn!(ancs_uid = ev.notification_uid, error = %e, "ControlPoint write failed");
                    return false;
                }
                Ok(Err(_)) | Err(_) => {
                    tracing::warn!(
                        ancs_uid = ev.notification_uid,
                        "ControlPoint write timed out"
                    );
                    return false;
                }
            }
        }
        true
    }

    fn discover_and_connect(
        filter: Option<&str>,
        status_tx: &watch::Sender<BleConnectionStatus>,
        notif_tx: mpsc::Sender<Vec<u8>>,
        data_tx: mpsc::Sender<Vec<u8>>,
        disconnect_notify: Arc<Notify>,
        disconnect_flag: Arc<AtomicBool>,
    ) -> Result<ActiveGattHandles, BleConnectionStatus> {
        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)
            .map_err(|e| BleConnectionStatus::Error(format!("BLE selector failed: {e}")))?;
        let devices = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .map_err(|e| BleConnectionStatus::Error(format!("FindAllAsync failed: {e}")))?
            .get()
            .map_err(|e| BleConnectionStatus::Error(format!("BLE enumeration failed: {e}")))?;

        let count = devices.Size().unwrap_or(0);
        tracing::info!(paired_ble_count = count, "enumerated paired BLE devices");
        if count == 0 {
            return Err(BleConnectionStatus::Error(
                "Chưa có thiết bị BLE nào ghép đôi trong Windows Settings".to_string(),
            ));
        }

        // Collect all paired devices, using `filter` only as a priority tie-breaker.
        let mut candidates = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let Ok(info) = devices.GetAt(idx) else {
                continue;
            };
            let Ok(id) = info.Id() else {
                continue;
            };
            let name = info
                .Name()
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|_| "iPhone".to_string());
            let priority = filter
                .map(|f| !name.to_lowercase().contains(f))
                .unwrap_or(false);
            candidates.push((priority, id, name));
        }
        candidates.sort_by_key(|(non_match, _, _)| *non_match);

        let ancs_guid = GUID::from_u128(ANCS_SERVICE_GUID_U128);
        let mut saw_missing_permission = false;
        let mut last_probe_error: Option<String> = None;

        for (_, id, name) in candidates {
            let device = match BluetoothLEDevice::FromIdAsync(&id).and_then(|op| op.get()) {
                Ok(dev) => dev,
                Err(err) => {
                    tracing::debug!(device_name = %name, error = %err, "FromIdAsync failed");
                    last_probe_error = Some(format!("{name}: FromIdAsync ({err})"));
                    continue;
                }
            };
            let ble_address = device
                .BluetoothAddress()
                .map(format_ble_address)
                .unwrap_or_else(|_| "00:00:00:00:00:00".to_string());

            tracing::info!(
                device_name = %name,
                ble_address = %ble_address,
                "probing ANCS service (Uncached)"
            );

            let svc_res = match device
                .GetGattServicesForUuidWithCacheModeAsync(ancs_guid, BluetoothCacheMode::Uncached)
                .and_then(|op| op.get())
            {
                Ok(res) => res,
                Err(err) => {
                    tracing::warn!(
                        device_name = %name,
                        ble_address = %ble_address,
                        error = %err,
                        "GetGattServicesForUuidWithCacheModeAsync failed"
                    );
                    last_probe_error = Some(format!("{name}: ANCS probe ({err})"));
                    continue;
                }
            };

            let status = svc_res
                .Status()
                .unwrap_or(GattCommunicationStatus::Unreachable);
            if status == GattCommunicationStatus::AccessDenied {
                tracing::warn!(
                    device_name = %name,
                    ble_address = %ble_address,
                    "ANCS AccessDenied: Share System Notifications may be disabled"
                );
                saw_missing_permission = true;
                continue;
            }
            if status != GattCommunicationStatus::Success {
                tracing::debug!(
                    device_name = %name,
                    ble_address = %ble_address,
                    status = ?status,
                    "ANCS service probe returned non-success status"
                );
                last_probe_error = Some(format!("{name}: ANCS status {status:?}"));
                continue;
            }

            let Ok(services) = svc_res.Services() else {
                continue;
            };
            if services.Size().unwrap_or(0) == 0 {
                tracing::debug!(
                    device_name = %name,
                    ble_address = %ble_address,
                    "ANCS service not present on device"
                );
                continue;
            }
            let Ok(service) = services.GetAt(0) else {
                continue;
            };

            let _ = status_tx.send(BleConnectionStatus::Connecting);
            tracing::info!(
                device_name = %name,
                ble_address = %ble_address,
                "found ANCS service; resolving characteristics"
            );

            let notif_char = match resolve_char(&service, ANCS_NOTIFICATION_SOURCE_GUID_U128) {
                Ok(c) => c,
                Err(err) => {
                    tracing::warn!(device_name = %name, error = %err, "failed to resolve Notification Source");
                    last_probe_error = Some(format!("{name}: {err}"));
                    continue;
                }
            };
            let data_char = match resolve_char(&service, ANCS_DATA_SOURCE_GUID_U128) {
                Ok(c) => c,
                Err(err) => {
                    tracing::warn!(device_name = %name, error = %err, "failed to resolve Data Source");
                    last_probe_error = Some(format!("{name}: {err}"));
                    continue;
                }
            };
            let ctrl_char = match resolve_char(&service, ANCS_CONTROL_POINT_GUID_U128) {
                Ok(c) => c,
                Err(err) => {
                    tracing::warn!(device_name = %name, error = %err, "failed to resolve Control Point");
                    last_probe_error = Some(format!("{name}: {err}"));
                    continue;
                }
            };

            for ch in [&notif_char, &data_char, &ctrl_char] {
                if let Err(err) = ch.SetProtectionLevel(GattProtectionLevel::EncryptionRequired) {
                    tracing::warn!(device_name = %name, error = %err, "SetProtectionLevel(EncryptionRequired) failed");
                    saw_missing_permission = true;
                }
            }

            // CRITICAL ORDER: Data Source FIRST, Notification Source SECOND.
            let data_tx_c = data_tx.clone();
            let data_handler =
                TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                    move |_, args| {
                        if let Some(args) = args.as_ref() {
                            if let Ok(bytes) = read_characteristic_bytes(args) {
                                let _ = data_tx_c.try_send(bytes);
                            }
                        }
                        Ok(())
                    },
                );
            let Ok(data_token) = data_char.ValueChanged(&data_handler) else {
                last_probe_error = Some(format!("{name}: Data Source ValueChanged hook failed"));
                continue;
            };
            if let Err(err) = subscribe_notify(&data_char) {
                let _ = data_char.RemoveValueChanged(data_token);
                tracing::warn!(device_name = %name, error = %err, "Data Source CCCD Notify failed");
                saw_missing_permission = true;
                last_probe_error = Some(format!("{name}: Data Source Notify ({err})"));
                continue;
            }

            let notif_tx_c = notif_tx.clone();
            let notif_handler =
                TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                    move |_, args| {
                        if let Some(args) = args.as_ref() {
                            if let Ok(bytes) = read_characteristic_bytes(args) {
                                let _ = notif_tx_c.try_send(bytes);
                            }
                        }
                        Ok(())
                    },
                );
            let Ok(notif_token) = notif_char.ValueChanged(&notif_handler) else {
                let _ = data_char.RemoveValueChanged(data_token);
                last_probe_error = Some(format!(
                    "{name}: Notification Source ValueChanged hook failed"
                ));
                continue;
            };
            if let Err(err) = subscribe_notify(&notif_char) {
                let _ = notif_char.RemoveValueChanged(notif_token);
                let _ = data_char.RemoveValueChanged(data_token);
                tracing::warn!(device_name = %name, error = %err, "Notification Source CCCD Notify failed");
                saw_missing_permission = true;
                last_probe_error = Some(format!("{name}: Notification Source Notify ({err})"));
                continue;
            }

            let disc_c = Arc::clone(&disconnect_notify);
            let disc_flag_c = Arc::clone(&disconnect_flag);
            let conn_handler =
                TypedEventHandler::<BluetoothLEDevice, windows::core::IInspectable>::new(
                    move |sender, _| {
                        if let Some(dev) = sender.as_ref() {
                            if dev.ConnectionStatus() == Ok(BluetoothConnectionStatus::Disconnected)
                            {
                                disc_flag_c.store(true, Ordering::Release);
                                disc_c.notify_one();
                            }
                        }
                        Ok(())
                    },
                );
            let Ok(conn_token) = device.ConnectionStatusChanged(&conn_handler) else {
                let _ = notif_char.RemoveValueChanged(notif_token);
                let _ = data_char.RemoveValueChanged(data_token);
                last_probe_error = Some(format!("{name}: ConnectionStatusChanged hook failed"));
                continue;
            };

            return Ok(ActiveGattHandles {
                device,
                _service: service,
                notification_source: notif_char,
                data_source: data_char,
                control_point: ctrl_char,
                notif_token,
                data_token,
                conn_token,
                ble_address,
                device_name: name,
            });
        }

        if saw_missing_permission {
            Err(BleConnectionStatus::MissingShareNotificationsPermission)
        } else if let Some(detail) = last_probe_error {
            Err(BleConnectionStatus::Error(detail))
        } else {
            Err(BleConnectionStatus::Error(format!(
                "Không tìm thấy dịch vụ Apple ANCS trên {count} thiết bị BLE đã ghép đôi"
            )))
        }
    }

    fn cleanup_handles(handles: ActiveGattHandles) {
        let _ = handles
            .device
            .RemoveConnectionStatusChanged(handles.conn_token);
        let _ = handles
            .notification_source
            .RemoveValueChanged(handles.notif_token);
        let _ = handles.data_source.RemoveValueChanged(handles.data_token);
        let _ = handles
            .notification_source
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::None,
            )
            .and_then(|op| op.get());
        let _ = handles
            .data_source
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::None,
            )
            .and_then(|op| op.get());
    }

    fn resolve_char(
        service: &GattDeviceService,
        guid_u128: u128,
    ) -> CoreResult<GattCharacteristic> {
        let res = service
            .GetCharacteristicsForUuidWithCacheModeAsync(
                GUID::from_u128(guid_u128),
                BluetoothCacheMode::Uncached,
            )
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?
            .get()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;

        if res.Status().unwrap_or(GattCommunicationStatus::Unreachable)
            != GattCommunicationStatus::Success
        {
            return Err(CoreError::BleUnavailable(
                "GATT characteristic unreachable".into(),
            ));
        }
        let chars = res
            .Characteristics()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        chars
            .GetAt(0)
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))
    }

    fn subscribe_notify(ch: &GattCharacteristic) -> CoreResult<()> {
        let status = ch
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::Notify,
            )
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?
            .get()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        if status != GattCommunicationStatus::Success {
            return Err(CoreError::BleUnavailable(format!(
                "CCCD Notify failed: {status:?}"
            )));
        }
        Ok(())
    }

    pub fn write_control_point(cp: &GattCharacteristic, payload: &[u8]) -> CoreResult<()> {
        let writer = DataWriter::new().map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        writer
            .WriteBytes(payload)
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        let result = cp
            .WriteValueWithResultAndOptionAsync(&buffer, GattWriteOption::WriteWithResponse)
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?
            .get()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        let status = result
            .Status()
            .map_err(|e| CoreError::BleUnavailable(e.to_string()))?;
        if status != GattCommunicationStatus::Success {
            return Err(CoreError::Transport(format!(
                "ControlPoint write failed: {status:?}"
            )));
        }
        Ok(())
    }

    fn read_characteristic_bytes(
        args: &GattValueChangedEventArgs,
    ) -> windows::core::Result<Vec<u8>> {
        let buf = args.CharacteristicValue()?;
        let len = usize::try_from(buf.Length()?).unwrap_or(0);
        let mut bytes = vec![0u8; len];
        if len > 0 {
            let reader = DataReader::FromBuffer(&buf)?;
            reader.ReadBytes(&mut bytes)?;
        }
        Ok(bytes)
    }

    fn format_ble_address(addr: u64) -> String {
        format!(
            "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
            (addr >> 40) & 0xFF,
            (addr >> 32) & 0xFF,
            (addr >> 24) & 0xFF,
            (addr >> 16) & 0xFF,
            (addr >> 8) & 0xFF,
            addr & 0xFF
        )
    }
}
