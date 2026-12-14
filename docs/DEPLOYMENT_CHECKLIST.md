# AirBridge Deployment & Release Checklist (v0.1.0)

## 1. Pre-Release Build & QA Verification Checklist

- [x] `apps/ios-portal`: `npx tsc --noEmit` & `npm run build` pass (`npm` only, zero external CDNs).
- [x] `apps/desktop`: `npx tsc --noEmit` & `npm run build` pass (`npm` only, zero external CDNs).
- [x] Rust formatting: `cargo fmt --all -- --check` exits `0`.
- [x] Rust lints: `cargo clippy --workspace --all-targets -- -D warnings` exits `0` with **0 warnings**.
- [x] Automated test suite: `cargo test --workspace` exits `0` (**48 passed; 0 failed**).
- [x] Static Zero-Cloud & Low-RAM audit: `scripts/verify_nfr.ps1` passes (`windows=[]`, `window.destroy()`).
- [x] Release binary built: `cargo build --release -p airbridge-desktop` -> `target/release/airbridge-desktop.exe` (18.96 MB).
- [x] Live runtime profiling: `scripts/verify_nfr.ps1 -MeasureRuntime` passes (`Private=7.39 MB <= 25 MB`, `Idle CPU=0% < 1%`).
- [ ] Windows MSI/NSIS Installer Packaging: Run `npm run tauri build` (or `cargo tauri build`) on a release machine equipped with `@tauri-apps/cli` + WiX Toolset / NSIS (`makensis`).

---

## 2. Runtime Filesystem Layout (Windows)

| Path | Purpose |
| :--- | :--- |
| `%APPDATA%\AirBridge\airbridge.db` | Embedded SQLite database (WAL mode, `foreign_keys = ON`) |
| `%APPDATA%\AirBridge\temp_outbound\` | Temporary PNG files created by Clipboard/Tray send (`is_temp_source = 1`, auto-cleaned on TTL expiry/cancel) |
| `%USERPROFILE%\Pictures\AirBridge\` | Default destination folder for photos received from iPhone (configurable in Settings) |

### Backup & Restore
1. Quit AirBridge cleanly from System Tray (**Thoát AirBridge**) so SQLite WAL checkpoints cleanly.
2. Back up `%APPDATA%\AirBridge\airbridge.db` (and `-wal`/`-shm` if present).
3. Restore by placing `airbridge.db` back into `%APPDATA%\AirBridge\` before launching AirBridge.

### Clean Uninstall / Reset
1. Quit AirBridge from System Tray and disable Windows Autostart in Settings (or Task Manager Startup).
2. Remove the executable / uninstall via Windows *Apps & Features*.
3. To wipe all paired devices, rules, and history, delete `%APPDATA%\AirBridge\`.

---

## 3. Post-Installation Smoke Test Checklist (8 Steps)

1. **Cold Tray Launch:** Start `airbridge-desktop.exe`; confirm System Tray icon appears and no WebView2 window opens automatically (`PrivateMemorySize64 <= 25 MB`).
2. **Dashboard Lazy Open & Destroy:** Click Tray icon to open Dashboard; close Dashboard and verify `msedgewebview2.exe` child processes terminate.
3. **Diagnostics Check:** Open *Hướng dẫn & Chẩn đoán*, click *Chạy kiểm tra lại*, and verify `/api/v1/health` returns `200 OK` and a valid Private LAN IPv4 is selected.
4. **QR Pairing:** Open *Thiết bị & QR*, generate a 120s QR code, scan from iPhone Camera, and confirm device pairs and appears in Paired Devices.
5. **iPhone -> PC Upload & Auto-Clipboard:** Send 1 `.HEIC` or `.JPG` from iPhone Safari Portal or Apple Shortcut; confirm original file saves to `Pictures\AirBridge` and pastes via `Ctrl+V`.
6. **PC -> iPhone Queue & Hotkey:** Press `Ctrl+Shift+Alt+V` with an image in Windows Clipboard; confirm it appears in Safari Portal *Nhận từ PC* and saves cleanly.
7. **BLE ANCS Notification & OTP:** Send a test SMS/OTP to iPhone; confirm Windows Native Toast appears with **Copy OTP** and **Dismiss** buttons, and clicking **Dismiss** clears the notification on iPhone.
8. **Clean Exit:** Click *Thoát AirBridge* in System Tray and confirm process exits cleanly with zero orphan `.part` files.
