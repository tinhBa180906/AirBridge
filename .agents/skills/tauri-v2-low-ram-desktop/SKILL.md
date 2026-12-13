---
name: tauri-v2-low-ram-desktop
description: Enforces Tauri v2 low-RAM desktop architecture (lazy WebView2 creation and window.destroy() on close <= 25 MB), System Tray lifecycle, Global Hotkeys, React 18 TypeScript strict UI, npm-only tooling, and zero external CDNs. Use when working in apps/desktop or apps/ios-portal. Do NOT use for Rust domain logic in airbridge-core or WinRT BLE GATT code.
---

# Tauri v2 Low-RAM Desktop & Web UI Standards

## 1. Thin Composition Root (`apps/desktop/src-tauri`)

- `src-tauri` is strictly a **Composition Root**: it initializes Tokio runtime, SQLite, LAN server, BLE ANCS adapter, OS adapters, System Tray, and Tauri IPC commands.
- Keep `src-tauri` free of business logic, SQL queries, or protocol parsing; delegate to `airbridge-core`.
- Default desktop notifications MUST use **Windows Native Toast (WinRT)** via `airbridge-os-win` with `Dismiss` and `Copy OTP` actions—never spawn a WebView2 window just to show a toast.

## 2. Lazy WebView2 & `window.destroy()` Rule (ADR-02)

- **Target Background RAM:** `<= 25 MB` while minimized to System Tray.
- **Startup:** Launch directly into the System Tray with **no** WebView2 window created at boot unless explicitly requested.
- **Lazy Creation:** Create the Dashboard `WebviewWindow` only when the user opens it from the Tray menu or Global Hotkey.
- **Destroy on Close:** Intercept `CloseRequested` on the Dashboard window and call `window.destroy()` (do **NOT** use `window.hide()`). Releasing WebView2 completely frees renderer memory.
- **Global Hotkey & Tray:** Keep System Tray icon/menu and Global Hotkey registered in the Rust process so the app remains responsive 24/7.

## 3. Frontend Stack & TypeScript Conventions

- **Package Manager (ADR-06):** Use **`npm` exclusively** (`npm install`, `npm run build`, `npx tsc --noEmit`). Never use `pnpm` or `yarn`, and never commit `pnpm-lock.yaml` or `yarn.lock`.
- **Framework:** React 18 + TypeScript (`"strict": true` in `tsconfig.json`) + Tailwind CSS.
- **Centralized IPC Client:** All Tauri `invoke()` and `listen()` calls in `apps/desktop` MUST go through `src/services/tauriApi.ts` with explicit TypeScript request/response interfaces. Never scatter raw `invoke()` calls inside UI components.

## 4. Zero External CDN Assets

- Both `apps/desktop` and `apps/ios-portal` MUST be 100% self-contained offline.
- **Zero** external CDN `<script>`, `<link>`, font URLs (e.g., Google Fonts), or icon CDNs.
- Bundle all fonts, CSS, and SVG/icon assets locally via `npm` packages or static project assets.

## 5. Verification Checklist

- [ ] Closing Dashboard calls `window.destroy()` (not `window.hide()`).
- [ ] `src-tauri` contains no domain/SQL business logic.
- [ ] All Tauri IPC calls are centralized in `src/services/tauriApi.ts`.
- [ ] `tsconfig.json` has `"strict": true` and `npx tsc --noEmit` + `npm run build` pass.
- [ ] Zero external CDN URLs exist in `apps/desktop` or `apps/ios-portal`.
