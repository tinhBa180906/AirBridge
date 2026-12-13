//! SQLite connection manager, PRAGMA configuration, idempotent migrations,
//! and default `app_settings` seeder.

use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, ErrorCode};
use uuid::Uuid;

use crate::domain::entities::SettingDataType;
use crate::domain::error::{CoreError, CoreResult};

const INITIAL_SCHEMA_SQL: &str = include_str!("../../migrations/001_initial_schema.sql");

const DEFAULT_SETTINGS: [(&str, &str, SettingDataType); 10] = [
    ("save_directory", "", SettingDataType::String),
    ("organize_by_date", "false", SettingDataType::Boolean),
    ("auto_copy_clipboard", "true", SettingDataType::Boolean),
    ("notif_retention_hours", "24", SettingDataType::Integer),
    (
        "pending_download_ttl_minutes",
        "30",
        SettingDataType::Integer,
    ),
    ("max_file_size_mb", "100", SettingDataType::Integer),
    ("max_history_sessions", "500", SettingDataType::Integer),
    ("privacy_mode", "false", SettingDataType::Boolean),
    ("dnd_enabled", "false", SettingDataType::Boolean),
    ("filter_mode", "BLACKLIST", SettingDataType::String),
];

/// Thread-safe handle to an embedded SQLite database.
#[derive(Clone, Debug)]
pub struct SqliteDatabase {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteDatabase {
    /// Opens (or creates) a file-backed SQLite database with WAL mode and foreign keys enabled,
    /// runs idempotent migrations, and seeds default settings.
    pub fn open_file(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    CoreError::Storage(format!(
                        "failed to create database directory '{}': {e}",
                        parent.display()
                    ))
                })?;
            }
        }

        let conn = Connection::open(path).map_err(map_sqlite_err)?;
        configure_connection(&conn, true)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.run_migrations_sync()?;
        db.seed_default_settings_sync()?;
        Ok(db)
    }

    /// Opens an isolated in-memory SQLite database for deterministic tests.
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory().map_err(map_sqlite_err)?;
        configure_connection(&conn, false)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.run_migrations_sync()?;
        db.seed_default_settings_sync()?;
        Ok(db)
    }

    /// Runs a synchronous SQLite closure on Tokio's blocking thread pool.
    pub async fn run_blocking<F, T>(&self, f: F) -> CoreResult<T>
    where
        F: FnOnce(&mut Connection) -> CoreResult<T> + Send + 'static,
        T: Send + 'static,
    {
        let conn_arc = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let mut guard = conn_arc
                .lock()
                .map_err(|_| CoreError::Storage("SQLite connection mutex poisoned".into()))?;
            f(&mut guard)
        })
        .await
        .map_err(|e| CoreError::Storage(format!("SQLite blocking task failed: {e}")))?
    }

    /// Runs idempotent schema migrations inside a transaction.
    pub fn run_migrations_sync(&self) -> CoreResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| CoreError::Storage("SQLite connection mutex poisoned".into()))?;

        let tx = conn.transaction().map_err(map_sqlite_err)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    INTEGER PRIMARY KEY NOT NULL,
                applied_at TEXT NOT NULL
            );",
        )
        .map_err(map_sqlite_err)?;

        let applied: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version = 1)",
                [],
                |row| row.get(0),
            )
            .map_err(map_sqlite_err)?;

        if !applied {
            tx.execute_batch(INITIAL_SCHEMA_SQL)
                .map_err(map_sqlite_err)?;
            let now = Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                params![1_i64, now],
            )
            .map_err(map_sqlite_err)?;
        }

        tx.commit().map_err(map_sqlite_err)?;
        Ok(())
    }

    fn seed_default_settings_sync(&self) -> CoreResult<()> {
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| CoreError::Storage("SQLite connection mutex poisoned".into()))?;
        let tx = conn.transaction().map_err(map_sqlite_err)?;
        let now = Utc::now().to_rfc3339();

        for (key, value, data_type) in DEFAULT_SETTINGS {
            tx.execute(
                "INSERT OR IGNORE INTO app_settings (setting_key, setting_value, data_type, updated_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![key, value, data_type.as_db_str(), now],
            )
            .map_err(map_sqlite_err)?;
        }

        tx.commit().map_err(map_sqlite_err)?;
        Ok(())
    }
}

fn configure_connection(conn: &Connection, enable_wal: bool) -> CoreResult<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
        .map_err(map_sqlite_err)?;
    if enable_wal {
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
            .map_err(map_sqlite_err)?;
    }
    Ok(())
}

/// Maps a [`rusqlite::Error`] into a domain [`CoreError`].
#[must_use]
pub fn map_sqlite_err(err: rusqlite::Error) -> CoreError {
    match &err {
        rusqlite::Error::SqliteFailure(sqlite_err, msg)
            if sqlite_err.code == ErrorCode::ConstraintViolation =>
        {
            let detail = msg.clone().unwrap_or_else(|| err.to_string());
            if detail.to_ascii_uppercase().contains("UNIQUE") {
                CoreError::Conflict(detail)
            } else {
                CoreError::InvalidInput(detail)
            }
        }
        rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound {
            entity: "Record",
            id: "query returned no rows".to_string(),
        },
        _ => CoreError::Storage(err.to_string()),
    }
}

/// Parses an ISO-8601 / RFC 3339 UTC timestamp string.
pub fn parse_rfc3339(raw: &str) -> CoreResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| CoreError::Storage(format!("invalid RFC 3339 timestamp '{raw}': {e}")))
}

/// Parses a UUID string stored in SQLite.
pub fn parse_uuid(raw: &str) -> CoreResult<Uuid> {
    Uuid::parse_str(raw).map_err(|e| CoreError::Storage(format!("invalid UUID '{raw}': {e}")))
}
