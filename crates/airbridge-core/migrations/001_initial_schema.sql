-- AirBridge Phase 1 / Phase 2.3 Initial SQLite Schema
-- All timestamps stored as ISO-8601 UTC strings (RFC 3339).

CREATE TABLE IF NOT EXISTS devices (
    device_id        TEXT PRIMARY KEY NOT NULL,
    device_name      TEXT NOT NULL,
    os_type          TEXT NOT NULL CHECK (os_type IN ('IOS', 'ANDROID')),
    ble_address      TEXT UNIQUE,
    auth_token_hash  TEXT NOT NULL UNIQUE,
    is_active        INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    paired_at        TEXT NOT NULL,
    last_seen_at     TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS transfer_sessions (
    session_id    TEXT PRIMARY KEY NOT NULL,
    device_id     TEXT REFERENCES devices(device_id) ON DELETE SET NULL,
    direction     TEXT NOT NULL CHECK (direction IN ('PHONE_TO_PC', 'PC_TO_PHONE')),
    total_files   INTEGER NOT NULL DEFAULT 0,
    total_bytes   INTEGER NOT NULL DEFAULT 0,
    status        TEXT NOT NULL CHECK (status IN ('IN_PROGRESS', 'PENDING_DOWNLOAD', 'COMPLETED', 'PARTIAL', 'FAILED', 'CANCELLED')),
    created_at    TEXT NOT NULL,
    completed_at  TEXT
);

CREATE TABLE IF NOT EXISTS media_files (
    file_id             TEXT PRIMARY KEY NOT NULL,
    session_id          TEXT NOT NULL REFERENCES transfer_sessions(session_id) ON DELETE CASCADE,
    original_name       TEXT NOT NULL,
    stored_path         TEXT NOT NULL,
    mime_type           TEXT NOT NULL,
    file_size_bytes     INTEGER NOT NULL DEFAULT 0,
    sha256_hash         TEXT,
    status              TEXT NOT NULL CHECK (status IN ('TRANSFERRING', 'READY_FOR_DOWNLOAD', 'SAVED', 'DOWNLOADED', 'EXPIRED', 'FAILED')),
    copied_to_clipboard INTEGER NOT NULL DEFAULT 0 CHECK (copied_to_clipboard IN (0, 1)),
    is_temp_source      INTEGER NOT NULL DEFAULT 0 CHECK (is_temp_source IN (0, 1)),
    expires_at          TEXT,
    created_at          TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notification_rules (
    rule_id          INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id        TEXT NOT NULL REFERENCES devices(device_id) ON DELETE CASCADE,
    app_bundle_id    TEXT NOT NULL,
    app_display_name TEXT NOT NULL,
    filter_action    TEXT NOT NULL CHECK (filter_action IN ('ALLOW', 'BLOCK')),
    hide_content     INTEGER NOT NULL DEFAULT 0 CHECK (hide_content IN (0, 1)),
    sound_enabled    INTEGER NOT NULL DEFAULT 1 CHECK (sound_enabled IN (0, 1)),
    updated_at       TEXT NOT NULL,
    UNIQUE(device_id, app_bundle_id)
);

CREATE TABLE IF NOT EXISTS notification_logs (
    log_id              INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id           TEXT NOT NULL REFERENCES devices(device_id) ON DELETE CASCADE,
    ancs_uid            INTEGER NOT NULL,
    category_id         INTEGER NOT NULL,
    app_bundle_id       TEXT NOT NULL,
    title               TEXT NOT NULL,
    subtitle            TEXT NOT NULL DEFAULT '',
    message             TEXT NOT NULL,
    extracted_otp       TEXT,
    has_negative_action INTEGER NOT NULL DEFAULT 0 CHECK (has_negative_action IN (0, 1)),
    is_dismissed        INTEGER NOT NULL DEFAULT 0 CHECK (is_dismissed IN (0, 1)),
    received_at         TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS app_settings (
    setting_key   TEXT PRIMARY KEY NOT NULL,
    setting_value TEXT NOT NULL,
    data_type     TEXT NOT NULL CHECK (data_type IN ('STRING', 'INTEGER', 'BOOLEAN', 'JSON')),
    updated_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_created_at
    ON transfer_sessions(created_at DESC);

CREATE INDEX IF NOT EXISTS idx_media_session_status
    ON media_files(session_id, status);

CREATE INDEX IF NOT EXISTS idx_notif_device_uid
    ON notification_logs(device_id, ancs_uid);

CREATE INDEX IF NOT EXISTS idx_notif_received_at
    ON notification_logs(received_at DESC);
