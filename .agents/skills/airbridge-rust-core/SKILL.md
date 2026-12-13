---
name: airbridge-rust-core
description: Enforces AirBridge Rust workspace architecture, hexagonal crate boundaries, error handling, async streaming I/O, SQLite WAL/FK rules, and unit testing conventions. Use when creating or modifying Rust crates under crates/ or workspace Cargo files. Do NOT use for Tauri WebView/React UI code, Windows WinRT BLE GATT details, or LAN HTTP/auth security policies.
---

# AirBridge Rust Core Standards

## 1. Cargo Workspace & Hexagonal Boundaries (ADR-06)

Organize Rust code strictly within the approved Cargo workspace layout:

- `crates/airbridge-core`: Pure domain models, ports (traits), use-case services, and SQLite repository logic.
- `crates/airbridge-lan`: Local LAN HTTP + WebSocket transport (`axum` + `mdns-sd`) implementing core ports.
- `crates/airbridge-ble-win`: Windows WinRT BLE ANCS GATT client adapter (`windows-rs`).
- `crates/airbridge-os-win`: Windows OS adapters (Native WinRT Toast, WIC HEIC clipboard decode, disk space, sleep/wake).
- `apps/desktop/src-tauri`: Thin Tauri v2 Composition Root wiring adapters into `airbridge-core`.

**Strict Dependency Rule:**
- `airbridge-core` MUST have **zero** dependencies on `tauri`, `windows`, `winrt`, or UI/OS crates.
- All cross-layer interactions pass through traits defined in `airbridge-core`.
- Never place domain rules or SQL queries inside `apps/desktop/src-tauri`.

## 2. Error Handling & Panic Prevention

- Model all domain and adapter errors with `thiserror` enums (`#[derive(Debug, thiserror::Error)]`).
- **Ban `.unwrap()` and `.expect()` in production code.** Return `Result<T, E>` and propagate with `?` or explicit error mapping.
- `.unwrap()` / `.expect()` are permitted **only** inside `#[cfg(test)]` modules or `tests/` integration tests.
- Avoid `panic!()`, `unreachable!()`, and unchecked slice indexing (`slice[i]`); prefer `.get(i)` and fallible conversions (`TryFrom`).

## 3. Async Streaming File Writes

Every incoming file transfer written to disk MUST follow this atomic streaming pipeline:

1. Stream chunks asynchronously using a **64 KB buffer** (`65_536` bytes) into a temporary `<filename>.part` file.
2. Enforce maximum file size limits mid-stream; abort and remove `.part` immediately if exceeded.
3. Flush and call `file.sync_all().await` before closing the `.part` handle.
4. Atomically rename `<filename>.part` to the final destination path.
5. Never expose `.part` files in completed transfer listings or UI events.

## 4. SQLite Persistence Rules

- Execute `PRAGMA foreign_keys = ON;` on every SQLite connection initialization.
- Enable `PRAGMA journal_mode = WAL;` for concurrent read/write performance without blocking UI queries.
- Store all timestamps as **ISO-8601 UTC** strings (`YYYY-MM-DDTHH:MM:SSZ` or RFC 3339 with `Z` suffix).
- Keep schema migrations idempotent and versioned; never store raw plaintext secrets or Bearer tokens in SQLite (store SHA-256 hashes only).

## 5. Unit Testing Conventions

- Co-locate unit tests in `#[cfg(test)] mod tests` within each module; place cross-crate tests in `tests/`.
- Use temporary directories (`tempfile::tempdir()`) and in-memory SQLite (`:memory:`) for deterministic tests.
- Mock OS/BLE/LAN ports via `airbridge-core` traits so unit tests never require physical Bluetooth hardware or network sockets.
- Test both happy paths and failure boundaries (corrupt input, size overflow, missing `.part` cleanup, constraint violations).

## 6. Checklist Before Finishing Rust Changes

- [ ] `airbridge-core` has zero `tauri` or `windows` dependencies.
- [ ] Zero `.unwrap()` or `.expect()` calls outside `#[cfg(test)]`.
- [ ] File writes use 64 KB streaming -> `.part` -> `sync_all()` -> atomic rename.
- [ ] SQLite connections enable `foreign_keys = ON`, `journal_mode = WAL`, and ISO-8601 UTC timestamps.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` pass.
