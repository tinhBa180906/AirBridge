# AirBridge v0.1.0 Release Notes (Phase 1 — iOS-First Baseline)

**Release Date:** 2026-12-14  
**Target Platform:** Windows 10 (2004+) / Windows 11 64-bit + iPhone (iOS 16+)

---

## 1. What's New in v0.1.0

### Bi-Directional Local LAN Photo Transfer (Zero-Cloud)
- **iPhone -> Laptop (Apple Shortcuts & Safari Local Portal):** Streaming `POST /api/v1/transfer/upload` supporting single & batch `multipart/form-data` as well as raw binary uploads, with 64 KB buffered `.part` writes, atomic rename, collision-safe filenames (`_1`, `_2`), and on-the-fly SHA-256 verification.
- **Auto-Clipboard with In-RAM HEIC WIC Decoding:** Single received photos are automatically copied to the Windows Clipboard. Original `.HEIC` files are preserved untouched on disk while decoded in RAM via Windows Imaging Component (WIC).
- **Laptop -> iPhone Pending Download Queue (30-Min TTL):** Drag-and-drop images onto the Dashboard, pick files via dialog, or press `Ctrl+Shift+Alt+V` to send your current Windows Clipboard image to the iPhone queue.
- **Embedded Safari Local Web Portal:** Served directly from the desktop binary (`rust-embed`) with zero external CDNs, QR `?pin=` auto-pairing, live WebSocket updates, `visibilitychange` background resume, and `<= 320px` JPEG thumbnails.

### Real-Time iOS Notification Sync (Pure Rust WinRT BLE ANCS)
- **Live ANCS Sync & Auto-Reconnect:** Pure Rust `windows-rs` WinRT GATT Client with `EncryptionRequired`, multi-MTU Vietnamese UTF-8 & Emoji reassembly, and `<= 5s` exponential backoff recovery after range loss or Windows Sleep/Wake.
- **Smart OTP Extraction & Native Windows Toast:** Extracts 4–8 digit Vietnamese and English OTP codes while rejecting bank balances, account numbers, dates, and timestamps; renders native WinRT Toasts with **Copy OTP** and **Dismiss** buttons.
- **Two-Way Dismissal, App Filtering & DND:** Dismissing on Windows clears the notification on iPhone via ANCS Control Point (`PerformNotificationAction`). Includes `BLACKLIST`/`WHITELIST` modes, per-app privacy/sound rules, timed Do Not Disturb, and fullscreen game/presentation suppression.

### Low-RAM Desktop Shell & Setup Diagnostics
- **<= 25 MB Idle RAM Architecture:** Runs 24/7 in the Windows System Tray with `"windows": []` at boot; closing the Dashboard calls `window.destroy()` to completely free WebView2 renderer memory.
- **3-Step iPhone Setup Wizard (< 60s) & Diagnostics:** Copyable LAN/mDNS URLs, Apple Shortcut builder, offline QR code pairing (`120s` CSPRNG PIN, 5 attempts/min rate limit, 256-bit Bearer token stored as SHA-256), and live `/api/v1/health` + Firewall + BLE + WIC diagnostics.

---

## 2. System Requirements

- **PC:** Windows 10 (version 2004 / build 19041+) or Windows 11 (64-bit), Bluetooth 4.2+ (BLE), Wi-Fi or Ethernet on the same private LAN as the iPhone.
- **iPhone:** iOS 16 or newer with built-in **Safari**, **Apple Shortcuts**, and Bluetooth **Share System Notifications** enabled.
- **Optional Windows Codec:** *HEIF Image Extensions* from Microsoft Store (for copying `.HEIC` bitmaps into the Windows Clipboard; `.HEIC` files still save untouched to disk even without it).

---

## 3. Known Limitations & Operational Notes

1. **Windows Defender SmartScreen (Unsigned Personal Build):** Unpackaged or self-signed builds may trigger a SmartScreen prompt on first run (*More info -> Run anyway*).
2. **Windows Toast AUMID:** Unpackaged runs (`airbridge-desktop.exe`) use `Microsoft.Windows.Explorer` as the fallback AUMID for WinRT Toasts; MSI/NSIS packaged builds should register AirBridge's dedicated Start Menu shortcut AUMID for custom app branding.
3. **iOS Safari Background WebSocket Suspension:** iOS suspends WebSockets when Safari is backgrounded. AirBridge mitigates this with a 30-minute SQLite Pending Download Queue and automatic `visibilitychange` / `online` re-sync when Safari returns to foreground.
4. **Microsoft Phone Link Contention:** If Windows Phone Link holds an active BLE ANCS session to the same iPhone, disconnect Phone Link before pairing AirBridge BLE notifications.
