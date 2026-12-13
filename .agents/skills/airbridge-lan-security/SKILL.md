---
name: airbridge-lan-security
description: Enforces AirBridge Zero-Cloud policy, LAN pairing PIN and Bearer token auth, path traversal sanitization, disk-space and file-size guards, and log redaction. Use when implementing or reviewing HTTP/WebSocket endpoints, pairing, file upload/download, or logging in crates/airbridge-lan or airbridge-core. Do NOT use for BLE GATT WinRT internals or Tauri WebView lifecycle.
---

# AirBridge LAN Security & Zero-Cloud Standards

## 1. Zero-Cloud Enforcement (ADR-01)

- AirBridge Phase 1 is strictly **Local Private LAN only** (`axum` + `mdns-sd`).
- **Zero outbound internet calls:** No telemetry, analytics, crash-reporting endpoints, update checks, or external cloud relays.
- **Zero external CDNs** in `apps/ios-portal` or `apps/desktop`.

## 2. Pairing & Bearer Authentication (ADR-01)

- **One-Time Pairing PIN:** Generate using a cryptographically secure RNG (`rand::rngs::OsRng` / `getrandom`), valid for **120 seconds**, single-use only.
- **Rate Limiting:** Enforce a strict **5 requests/minute** rate limit on the pairing/PIN verification endpoint per client IP.
- **256-bit Bearer Token:** Issue a CSPRNG 256-bit token on successful pairing. Store **only its SHA-256 hash** on disk/SQLite—never plaintext.
- **Constant-Time Comparison:** Verify incoming Bearer token hashes using constant-time equality (e.g., `subtle::ConstantTimeEq`) to prevent timing attacks.

## 3. Path Traversal & Filename Sanitization

Every uploaded or requested filename MUST pass strict validation before touching the filesystem:

1. Reject empty names, null bytes (`\0`), path separators (`/` and `\`), and traversal segments (`..`, `.`).
2. Reject Windows reserved device names (case-insensitive, with or without extension): `CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`.
3. Strip or reject trailing dots/spaces and control characters (`< 0x20`).
4. Canonicalize the target parent directory and verify the resolved output path strictly starts with the canonicalized base storage directory.

## 4. Storage Guards & Queue Policies

- **Disk-Space Pre-Check:** Verify `>= 500 MB` free disk space on the target volume before accepting any upload; return `507 Insufficient Storage` otherwise.
- **Max File Size During Streaming:** Enforce maximum upload size (default `100 MB`) while reading the stream—never buffer the full body in RAM. Abort and delete `.part` immediately if exceeded.
- **PC -> iOS Pending Queue (ADR-04):** Assign a **30-minute TTL** to pending downloads so files survive iOS Safari backgrounding, and clean up expired items automatically.
- **HEIC Handling (ADR-05):** Save original `.HEIC` bytes untouched to disk; never transcode on disk.

## 5. Secret & PII Redaction in Logs

- **NEVER** log Bearer tokens, Pairing PINs, SHA-256 token digests, notification titles/messages, or OTP codes.
- Redact `Authorization` headers in HTTP tracing/middleware layers.

## 6. Verification Checklist

- [ ] Pairing PIN uses CSPRNG, 120s TTL, single-use, and 5 req/min rate limit.
- [ ] Bearer token is 256-bit, stored as SHA-256, and verified in constant time.
- [ ] Filename validation blocks `..`, `/`, `\`, `\0`, and Windows reserved names.
- [ ] Disk-space (`>= 500 MB`) and streaming max-size (`100 MB` default) guards are active.
- [ ] Logs redact `Authorization` headers, PINs, tokens, and notification content.
