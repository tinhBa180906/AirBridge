//! Hardware verification spike for Apple ANCS over Windows WinRT BLE GATT.
//!
//! Run on Windows with a paired iPhone ("Share System Notifications" enabled):
//! `cargo run -p airbridge-ble-win --example ancs_spike -- --skip-preexisting`

#[cfg(not(windows))]
fn main() {
    eprintln!("ancs_spike is only supported on Windows.");
}

#[cfg(windows)]
mod win_spike {
    use std::collections::VecDeque;
    use std::time::{Duration, Instant};

    use airbridge_ble_win::protocol::{
        build_get_notification_attributes_command, category_label, AncsEventId,
        DataSourceAssembler, NotificationSourceEvent, ANCS_CONTROL_POINT_GUID_U128,
        ANCS_DATA_SOURCE_GUID_U128, ANCS_NOTIFICATION_SOURCE_GUID_U128, ANCS_SERVICE_GUID_U128,
    };
    use airbridge_core::domain::error::{CoreError, CoreResult};
    use chrono::Local;
    use tokio::sync::mpsc;
    use windows::core::GUID;
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattCharacteristic, GattClientCharacteristicConfigurationDescriptorValue,
        GattCommunicationStatus, GattDeviceService, GattProtectionLevel, GattValueChangedEventArgs,
        GattWriteOption,
    };
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Foundation::{EventRegistrationToken, TypedEventHandler};
    use windows::Storage::Streams::{DataReader, DataWriter};

    const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);

    #[derive(Debug, Default)]
    struct CliOptions {
        skip_preexisting: bool,
        redact: bool,
        device_filter: Option<String>,
    }

    fn parse_cli_args() -> CoreResult<CliOptions> {
        let mut opts = CliOptions::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--skip-preexisting" => opts.skip_preexisting = true,
                "--redact" => opts.redact = true,
                "--device" => {
                    let Some(val) = args.next() else {
                        return Err(CoreError::InvalidInput(
                            "--device requires a substring argument".into(),
                        ));
                    };
                    opts.device_filter = Some(val.to_lowercase());
                }
                "--help" | "-h" => {
                    println!(
                        "Usage: ancs_spike [--skip-preexisting] [--redact] [--device <substring>]"
                    );
                    std::process::exit(0);
                }
                other => {
                    return Err(CoreError::InvalidInput(format!("unknown flag: {other}")));
                }
            }
        }
        Ok(opts)
    }

    fn win_err(context: &str, err: windows::core::Error) -> CoreError {
        CoreError::BleUnavailable(format!("{context}: {err}"))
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

    struct AncsConnection {
        _device: BluetoothLEDevice,
        _service: GattDeviceService,
        notification_source: GattCharacteristic,
        data_source: GattCharacteristic,
        control_point: GattCharacteristic,
        notif_token: EventRegistrationToken,
        data_token: EventRegistrationToken,
    }

    fn discover_and_connect(
        device_filter: Option<&str>,
        notif_tx: mpsc::Sender<Vec<u8>>,
        data_tx: mpsc::Sender<Vec<u8>>,
    ) -> CoreResult<AncsConnection> {
        let selector = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)
            .map_err(|e| win_err("Bluetooth radio unavailable or pairing selector failed", e))?;
        let devices = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .map_err(|e| win_err("FindAllAsyncAqsFilter failed", e))?
            .get()
            .map_err(|e| {
                win_err(
                    "failed to enumerate paired BLE devices (is Bluetooth ON?)",
                    e,
                )
            })?;

        let count = devices
            .Size()
            .map_err(|e| win_err("DeviceInformation::Size", e))?;
        if count == 0 {
            return Err(CoreError::BleUnavailable(
                "No paired Bluetooth LE devices found. Pair your iPhone in Windows Settings first."
                    .into(),
            ));
        }

        println!("Found {count} paired BLE device(s):");
        let ancs_guid = GUID::from_u128(ANCS_SERVICE_GUID_U128);

        for idx in 0..count {
            let info = devices
                .GetAt(idx)
                .map_err(|e| win_err("DeviceInformationCollection::GetAt", e))?;
            let id = info.Id().map_err(|e| win_err("DeviceInformation::Id", e))?;
            let name = info
                .Name()
                .map(|s| s.to_string_lossy())
                .unwrap_or_else(|_| "<unknown>".to_string());

            if let Some(filter) = device_filter {
                if !name.to_lowercase().contains(filter) {
                    continue;
                }
            }

            let Ok(device) = BluetoothLEDevice::FromIdAsync(&id).and_then(|op| op.get()) else {
                println!("  - {name}: failed to open BluetoothLEDevice handle");
                continue;
            };

            let addr_str = device
                .BluetoothAddress()
                .map(format_ble_address)
                .unwrap_or_else(|_| "00:00:00:00:00:00".to_string());
            println!("  - {name} [{addr_str}]: probing ANCS service (Uncached)...");

            let svc_res = match device
                .GetGattServicesForUuidWithCacheModeAsync(ancs_guid, BluetoothCacheMode::Uncached)
                .and_then(|op| op.get())
            {
                Ok(res) => res,
                Err(e) => {
                    println!("    -> probe error: {e}");
                    continue;
                }
            };

            let status = svc_res
                .Status()
                .map_err(|e| win_err("GattDeviceServicesResult::Status", e))?;
            if status != GattCommunicationStatus::Success {
                println!(
                    "    -> ANCS probe status={status:?}. If this is your iPhone: enable 'Share System Notifications' in iOS Bluetooth settings and disconnect Microsoft Phone Link if active."
                );
                continue;
            }

            let services = svc_res
                .Services()
                .map_err(|e| win_err("GattDeviceServicesResult::Services", e))?;
            if services.Size().unwrap_or(0) == 0 {
                println!("    -> ANCS service not present on this device.");
                continue;
            }

            let service = services
                .GetAt(0)
                .map_err(|e| win_err("Services::GetAt(0)", e))?;

            let notif_char = resolve_char(
                &service,
                ANCS_NOTIFICATION_SOURCE_GUID_U128,
                "Notification Source",
            )?;
            let data_char = resolve_char(&service, ANCS_DATA_SOURCE_GUID_U128, "Data Source")?;
            let ctrl_char = resolve_char(&service, ANCS_CONTROL_POINT_GUID_U128, "Control Point")?;

            // Enforce EncryptionRequired on all ANCS characteristics.
            for (label, ch) in [
                ("Notification Source", &notif_char),
                ("Data Source", &data_char),
                ("Control Point", &ctrl_char),
            ] {
                ch.SetProtectionLevel(GattProtectionLevel::EncryptionRequired)
                    .map_err(|e| win_err(&format!("SetProtectionLevel({label})"), e))?;
            }

            // CRITICAL ORDER: Subscribe Data Source FIRST, then Notification Source SECOND.
            let data_handler =
                TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                    move |_sender, args| {
                        if let Some(args) = args.as_ref() {
                            if let Ok(bytes) = read_characteristic_bytes(args) {
                                let _ = data_tx.try_send(bytes);
                            }
                        }
                        Ok(())
                    },
                );
            let data_token = data_char
                .ValueChanged(&data_handler)
                .map_err(|e| win_err("Data Source ValueChanged", e))?;
            subscribe_notify(&data_char, "Data Source")?;

            let notif_handler =
                TypedEventHandler::<GattCharacteristic, GattValueChangedEventArgs>::new(
                    move |_sender, args| {
                        if let Some(args) = args.as_ref() {
                            if let Ok(bytes) = read_characteristic_bytes(args) {
                                let _ = notif_tx.try_send(bytes);
                            }
                        }
                        Ok(())
                    },
                );
            let notif_token = notif_char
                .ValueChanged(&notif_handler)
                .map_err(|e| win_err("Notification Source ValueChanged", e))?;
            subscribe_notify(&notif_char, "Notification Source")?;

            println!("Connected and subscribed to ANCS on {name} [{addr_str}]!");
            return Ok(AncsConnection {
                _device: device,
                _service: service,
                notification_source: notif_char,
                data_source: data_char,
                control_point: ctrl_char,
                notif_token,
                data_token,
            });
        }

        Err(CoreError::BleUnavailable(
            "No paired device exposed the Apple ANCS service. Ensure iPhone is nearby, Bluetooth is ON, 'Share System Notifications' is enabled in iOS Bluetooth settings, and Microsoft Phone Link is disconnected.".into(),
        ))
    }

    fn resolve_char(
        service: &GattDeviceService,
        guid_u128: u128,
        label: &str,
    ) -> CoreResult<GattCharacteristic> {
        let res = service
            .GetCharacteristicsForUuidWithCacheModeAsync(
                GUID::from_u128(guid_u128),
                BluetoothCacheMode::Uncached,
            )
            .map_err(|e| win_err(&format!("GetCharacteristics({label})"), e))?
            .get()
            .map_err(|e| win_err(&format!("GetCharacteristics({label})::get"), e))?;

        let status = res
            .Status()
            .map_err(|e| win_err(&format!("{label} Status"), e))?;
        if status != GattCommunicationStatus::Success {
            return Err(CoreError::BleUnavailable(format!(
                "failed to resolve {label}: status={status:?} (check iOS 'Share System Notifications' and encryption)"
            )));
        }

        let chars = res
            .Characteristics()
            .map_err(|e| win_err(&format!("{label} Characteristics"), e))?;
        if chars.Size().unwrap_or(0) == 0 {
            return Err(CoreError::BleUnavailable(format!(
                "{label} characteristic not found"
            )));
        }
        chars
            .GetAt(0)
            .map_err(|e| win_err(&format!("{label} GetAt(0)"), e))
    }

    fn subscribe_notify(ch: &GattCharacteristic, label: &str) -> CoreResult<()> {
        let status = ch
            .WriteClientCharacteristicConfigurationDescriptorAsync(
                GattClientCharacteristicConfigurationDescriptorValue::Notify,
            )
            .map_err(|e| win_err(&format!("subscribe {label}"), e))?
            .get()
            .map_err(|e| win_err(&format!("subscribe {label}::get"), e))?;
        if status != GattCommunicationStatus::Success {
            return Err(CoreError::BleUnavailable(format!(
                "CCCD Notify failed for {label}: status={status:?} (AccessDenied usually means iOS 'Share System Notifications' is OFF)"
            )));
        }
        Ok(())
    }

    fn write_control_point(cp: &GattCharacteristic, payload: &[u8]) -> CoreResult<()> {
        let writer = DataWriter::new().map_err(|e| win_err("DataWriter::new", e))?;
        writer
            .WriteBytes(payload)
            .map_err(|e| win_err("DataWriter::WriteBytes", e))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| win_err("DataWriter::DetachBuffer", e))?;
        let result = cp
            .WriteValueWithResultAndOptionAsync(&buffer, GattWriteOption::WriteWithResponse)
            .map_err(|e| win_err("ControlPoint WriteValueWithResultAndOptionAsync", e))?
            .get()
            .map_err(|e| win_err("ControlPoint write::get", e))?;
        let status = result
            .Status()
            .map_err(|e| win_err("ControlPoint write Status", e))?;
        if status != GattCommunicationStatus::Success {
            return Err(CoreError::Transport(format!(
                "ControlPoint write failed with status={status:?}"
            )));
        }
        Ok(())
    }

    async fn dispatch_next_request(
        cp: GattCharacteristic,
        pending_queue: &mut VecDeque<NotificationSourceEvent>,
        in_flight: &mut Option<(NotificationSourceEvent, Instant)>,
    ) {
        if in_flight.is_some() {
            return;
        }
        while let Some(ev) = pending_queue.pop_front() {
            let cmd = build_get_notification_attributes_command(ev.notification_uid, 64, 64, 512);
            let cp_clone = cp.clone();
            let started = Instant::now();
            let write_res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                tokio::task::spawn_blocking(move || write_control_point(&cp_clone, &cmd)),
            )
            .await;

            match write_res {
                Ok(Ok(Ok(()))) => {
                    *in_flight = Some((ev, started));
                    return;
                }
                Ok(Ok(Err(e))) => {
                    eprintln!(
                        "[{}] Control Point write error for uid={}: {e}",
                        Local::now().format("%H:%M:%S%.3f"),
                        ev.notification_uid
                    );
                }
                Ok(Err(join_err)) => {
                    eprintln!("Control Point task join error: {join_err}");
                }
                Err(_) => {
                    eprintln!(
                        "[{}] Control Point write timed out for uid={}",
                        Local::now().format("%H:%M:%S%.3f"),
                        ev.notification_uid
                    );
                }
            }
        }
    }

    pub async fn run() -> CoreResult<()> {
        let opts = parse_cli_args()?;
        let (notif_tx, mut notif_rx) = mpsc::channel::<Vec<u8>>(128);
        let (data_tx, mut data_rx) = mpsc::channel::<Vec<u8>>(256);

        let filter_clone = opts.device_filter.clone();
        let conn = tokio::task::spawn_blocking(move || {
            discover_and_connect(filter_clone.as_deref(), notif_tx, data_tx)
        })
        .await
        .map_err(|e| CoreError::BleUnavailable(format!("connect task panicked: {e}")))??;

        println!("Listening for iOS ANCS notifications... Press Ctrl+C to exit.");

        let mut assembler = DataSourceAssembler::new();
        let mut pending_queue: VecDeque<NotificationSourceEvent> = VecDeque::new();
        let mut in_flight: Option<(NotificationSourceEvent, Instant)> = None;

        let ctrl_c = tokio::signal::ctrl_c();
        tokio::pin!(ctrl_c);

        loop {
            let timeout_sleep = tokio::time::sleep(Duration::from_millis(250));
            tokio::pin!(timeout_sleep);

            tokio::select! {
                _ = &mut ctrl_c => {
                    println!("\nCtrl+C received. Cleaning up GATT subscriptions...");
                    break;
                }
                Some(raw) = notif_rx.recv() => {
                    let ts = Local::now().format("%H:%M:%S%.3f");
                    match NotificationSourceEvent::parse(&raw) {
                        Ok(ev) => {
                            let is_backlog = ev.event_flags.is_pre_existing();
                            println!(
                                "[{ts}] NotificationSource {:?} uid={} cat={} ({}) flags=0x{:02X} backlog={is_backlog}",
                                ev.event_id,
                                ev.notification_uid,
                                ev.category_id,
                                category_label(ev.category_id),
                                ev.event_flags.0
                            );
                            if ev.event_id == AncsEventId::Removed {
                                continue;
                            }
                            if opts.skip_preexisting && is_backlog {
                                continue;
                            }
                            pending_queue.push_back(ev);
                            dispatch_next_request(
                                conn.control_point.clone(),
                                &mut pending_queue,
                                &mut in_flight,
                            ).await;
                        }
                        Err(e) => eprintln!("[{ts}] Failed to parse NotificationSource: {e}"),
                    }
                }
                Some(chunk) = data_rx.recv() => {
                    match assembler.push_chunk(&chunk) {
                        Ok(Some(attrs)) => {
                            let latency_ms = in_flight
                                .as_ref()
                                .map(|(_, t)| t.elapsed().as_millis())
                                .unwrap_or(0);
                            let is_backlog = in_flight
                                .as_ref()
                                .is_some_and(|(ev, _)| ev.event_flags.is_pre_existing());
                            let cat = in_flight
                                .as_ref()
                                .map_or("Unknown", |(ev, _)| category_label(ev.category_id));
                            let tag = if is_backlog { "BACKLOG" } else { "LIVE" };

                            if opts.redact {
                                println!(
                                    "[{tag}] {} | {cat} | <REDACTED> | Latency: {latency_ms} ms",
                                    attrs.app_identifier
                                );
                            } else {
                                println!(
                                    "[{tag}] {} | {cat} | {} | {} | {} | Latency: {latency_ms} ms",
                                    attrs.app_identifier,
                                    attrs.title,
                                    attrs.subtitle,
                                    attrs.message
                                );
                            }

                            in_flight = None;
                            dispatch_next_request(
                                conn.control_point.clone(),
                                &mut pending_queue,
                                &mut in_flight,
                            ).await;
                        }
                        Ok(None) => {}
                        Err(e) => {
                            eprintln!("DataSourceAssembler error: {e}");
                            assembler.reset();
                            in_flight = None;
                            dispatch_next_request(
                                conn.control_point.clone(),
                                &mut pending_queue,
                                &mut in_flight,
                            ).await;
                        }
                    }
                }
                _ = &mut timeout_sleep => {
                    if let Some((ev, started)) = &in_flight {
                        if started.elapsed() >= REQUEST_TIMEOUT {
                            eprintln!(
                                "[{}] Timed out waiting for Data Source attributes (uid={})",
                                Local::now().format("%H:%M:%S%.3f"),
                                ev.notification_uid
                            );
                            assembler.reset();
                            in_flight = None;
                            dispatch_next_request(
                                conn.control_point.clone(),
                                &mut pending_queue,
                                &mut in_flight,
                            ).await;
                        }
                    }
                }
            }
        }

        // Unsubscribe and drop WinRT handles cleanly.
        let _ = tokio::task::spawn_blocking(move || {
            let _ = conn
                .notification_source
                .RemoveValueChanged(conn.notif_token);
            let _ = conn.data_source.RemoveValueChanged(conn.data_token);
            let _ = conn
                .notification_source
                .WriteClientCharacteristicConfigurationDescriptorAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::None,
                )
                .and_then(|op| op.get());
            let _ = conn
                .data_source
                .WriteClientCharacteristicConfigurationDescriptorAsync(
                    GattClientCharacteristicConfigurationDescriptorValue::None,
                )
                .and_then(|op| op.get());
        })
        .await;

        println!("Shutdown complete.");
        Ok(())
    }
}

#[cfg(windows)]
#[tokio::main]
async fn main() {
    if let Err(err) = win_spike::run().await {
        eprintln!("ANCS spike exited with error: {err}");
        std::process::exit(1);
    }
}
