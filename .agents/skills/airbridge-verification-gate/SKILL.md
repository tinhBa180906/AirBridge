---
name: airbridge-verification-gate
description: Defines mandatory pre-completion quality gates (cargo fmt, clippy, cargo test, npm build, tsc) and the required 8-section PM Final Report format. Use before concluding any AirBridge implementation, bugfix, or infrastructure task. Do NOT use as a replacement for domain-specific Rust, BLE, LAN, or Tauri implementation skills.
---

# AirBridge Verification Gate & Reporting Standard

## 1. Mandatory Quality Gates

Before reporting any task as complete, run all applicable checks from the workspace root and confirm **zero errors and zero warnings**:

### Rust Workspace Checks (whenever any `.rs` or `Cargo.*` file is touched)
```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

### Frontend Checks (whenever `apps/desktop` or `apps/ios-portal` is touched)
```powershell
npx tsc --noEmit
npm run build
```

### Gate Rules
- Never skip `clippy` or relax `-D warnings`.
- Never claim a test or build passed unless you executed it **after** your final edit and observed all cases pass.
- For documentation/skills/config-only tasks (e.g., WBS 0.1), run targeted validation commands for the modified files and confirm zero out-of-scope files were created.

## 2. Mandatory 8-Section PM Final Report

Every task completion summary MUST use this exact 8-section structure:

1. **Files Created** — Full relative paths + line counts.
2. **Files Modified** — Full relative paths (or `None` if none modified).
3. **Features / Skills Implemented** — Concise summary of delivered capabilities and ADR alignment.
4. **Tests & Verification Executed** — Exact commands run after the final edit.
5. **Verification Results** — Explicit Pass/Fail status per acceptance criterion.
6. **Known Issues** — Any remaining defects, skipped checks, or limitations (or `None`).
7. **Remaining Tasks** — Next WBS milestone/task readiness.
8. **Potential Risks** — Technical, environment, or integration risks observed.
