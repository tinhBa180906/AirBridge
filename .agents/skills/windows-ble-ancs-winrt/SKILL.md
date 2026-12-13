---
name: windows-ble-ancs-winrt
description: Playbook for implementing Apple ANCS over Bluetooth Low Energy on Windows using windows-rs WinRT GATT Client APIs. Use when building or debugging BLE discovery, GATT subscriptions, Control Point writes, UTF-8 fragment reassembly, or sleep/wake reconnect in crates/airbridge-ble-win. Do NOT use for LAN HTTP/WebSocket transport, Tauri UI, or SQLite storage.
---

# Windows BLE ANCS (WinRT GATT Client)

Implement Apple Notification Center Service (ANCS) in `crates/airbridge-ble-win` using pure Rust `windows-rs` WinRT APIs (ADR-03). Refer to [ancs-spec.md](references/ancs-spec.md) for exact UUIDs and binary packet layouts.

## 1. Bonded Device Discovery & GATT Session

- Enumerate paired/bonded Bluetooth LE devices (`BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)`) rather than unauthenticated scanning.
- Filter for devices advertising or exposing the ANCS Primary Service UUID (`7905F431-B5CE-4E99-A40F-4B1E122D00D0`).
- Set `GattSession::MaintainConnection` where appropriate and configure `GattProtectionLevel::EncryptionRequired` on all characteristic operations.
- Handle `BluetoothLEDevice::ConnectionStatusChanged` events to detect disconnects immediately.

## 2. Subscription & Control Point Order

Follow Apple ANCS initialization order strictly to avoid missed or rejected notifications:

1. Discover the ANCS service and resolve all three characteristics: Notification Source, Data Source, and Control Point.
2. Subscribe to **Data Source** (`22EAC6E9-24D6-4BB5-BE44-B36ACE7C7BFB`) first (`ClientCharacteristicConfigurationDescriptorValue::Notify`).
3. Subscribe to **Notification Source** (`9FBF120D-6301-42D9-8C58-25E699A21DBD`) second (`Notify`).
4. When `EventID == Added` (and not `PreExisting` unless syncing), issue `GetNotificationAttributes` (`CommandID = 0`) to **Control Point** (`69D1D8F3-45E1-49A8-9821-9BBDFDAAD9D9`).
5. Always write to Control Point using **`GattWriteOption::WriteWithResponse`**.

## 3. UTF-8 Multi-MTU Fragment Reassembly

- Data Source responses frequently span multiple BLE MTU packets.
- Accumulate raw `Vec<u8>` bytes in a per-request reassembly buffer until every requested attribute's `[AttributeID (1B)][Length (2B LE)][Payload (Length B)]` is complete.
- **Never** decode partial MTU chunks with `String::from_utf8_lossy` mid-packet; multi-byte UTF-8 characters (e.g., Vietnamese, emoji) split across MTU boundaries will corrupt.
- Decode UTF-8 only after the full byte length of an attribute has arrived.

## 4. Resilience: Sleep/Wake, Reconnect & Phone Link

- **Auto-Reconnect <= 5s:** On disconnect or Windows Sleep/Wake (`PBT_APMRESUMEAUTOMATIC`), run an exponential backoff reconnect loop (e.g., 250ms, 500ms, 1s, 2s, capped to stay within `<= 5s` initial recovery).
- **Avoid Microsoft Phone Link Contention:** Do not hold exclusive GATT locks unnecessarily; dispose/re-acquire `GattDeviceService` and `BluetoothLEDevice` handles cleanly on error/disconnect so Windows GATT caching does not wedge.
- Re-subscribe CCCD descriptors cleanly after every reconnect.

## 5. Privacy & Logging

- **NEVER** log plaintext notification titles, subtitles, messages, sender names, or extracted OTP codes—even at `DEBUG` or `TRACE` level.
- Log only non-sensitive metadata: `NotificationUID`, `CategoryID`, `EventID`, byte lengths, and GATT/WinRT `HRESULT` error codes.

## 6. Verification Checklist

- [ ] Exact ANCS UUIDs and little-endian layouts match [ancs-spec.md](references/ancs-spec.md).
- [ ] `GattProtectionLevel::EncryptionRequired` and `WriteWithResponse` are enforced.
- [ ] Data Source reassembles raw bytes before UTF-8 decoding.
- [ ] Reconnect loop recovers within `<= 5s` after sleep/wake or drop.
- [ ] Zero plaintext notification content or OTPs appear in logs.
