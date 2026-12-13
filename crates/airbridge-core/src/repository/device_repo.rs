//! SQLite implementation of [`DeviceRepository`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::domain::entities::{Device, OsType};
use crate::domain::error::CoreResult;
use crate::ports::DeviceRepository;
use crate::repository::sqlite::{map_sqlite_err, parse_rfc3339, parse_uuid, SqliteDatabase};

/// SQLite-backed repository for paired mobile devices.
#[derive(Clone, Debug)]
pub struct SqliteDeviceRepository {
    db: SqliteDatabase,
}

impl SqliteDeviceRepository {
    /// Creates a new [`SqliteDeviceRepository`] backed by `db`.
    #[must_use]
    pub fn new(db: SqliteDatabase) -> Self {
        Self { db }
    }
}

fn row_to_device(row: &Row<'_>) -> rusqlite::Result<CoreResult<Device>> {
    let id_str: String = row.get(0)?;
    let device_name: String = row.get(1)?;
    let os_str: String = row.get(2)?;
    let ble_address: Option<String> = row.get(3)?;
    let auth_token_hash: String = row.get(4)?;
    let is_active_int: i64 = row.get(5)?;
    let paired_str: String = row.get(6)?;
    let last_seen_str: String = row.get(7)?;

    Ok((|| {
        Ok(Device {
            device_id: parse_uuid(&id_str)?,
            device_name,
            os_type: OsType::try_from(os_str.as_str())?,
            ble_address,
            auth_token_hash,
            is_active: is_active_int != 0,
            paired_at: parse_rfc3339(&paired_str)?,
            last_seen_at: parse_rfc3339(&last_seen_str)?,
        })
    })())
}

#[async_trait]
impl DeviceRepository for SqliteDeviceRepository {
    async fn upsert_device(&self, device: &Device) -> CoreResult<()> {
        let device = device.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO devices (
                        device_id, device_name, os_type, ble_address,
                        auth_token_hash, is_active, paired_at, last_seen_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                    ON CONFLICT(device_id) DO UPDATE SET
                        device_name = excluded.device_name,
                        os_type = excluded.os_type,
                        ble_address = excluded.ble_address,
                        auth_token_hash = excluded.auth_token_hash,
                        is_active = excluded.is_active,
                        last_seen_at = excluded.last_seen_at",
                    params![
                        device.device_id.to_string(),
                        device.device_name,
                        device.os_type.as_db_str(),
                        device.ble_address,
                        device.auth_token_hash,
                        i64::from(device.is_active),
                        device.paired_at.to_rfc3339(),
                        device.last_seen_at.to_rfc3339(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn find_by_id(&self, device_id: Uuid) -> CoreResult<Option<Device>> {
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT device_id, device_name, os_type, ble_address,
                                auth_token_hash, is_active, paired_at, last_seen_at
                         FROM devices WHERE device_id = ?1",
                        params![device_id.to_string()],
                        row_to_device,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn find_by_token_hash(&self, token_hash: &str) -> CoreResult<Option<Device>> {
        let hash = token_hash.to_string();
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT device_id, device_name, os_type, ble_address,
                                auth_token_hash, is_active, paired_at, last_seen_at
                         FROM devices WHERE auth_token_hash = ?1 AND is_active = 1",
                        params![hash],
                        row_to_device,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn find_by_ble_address(&self, ble_address: &str) -> CoreResult<Option<Device>> {
        let addr = ble_address.to_string();
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT device_id, device_name, os_type, ble_address,
                                auth_token_hash, is_active, paired_at, last_seen_at
                         FROM devices WHERE ble_address = ?1",
                        params![addr],
                        row_to_device,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn list_active(&self) -> CoreResult<Vec<Device>> {
        self.db
            .run_blocking(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT device_id, device_name, os_type, ble_address,
                                auth_token_hash, is_active, paired_at, last_seen_at
                         FROM devices WHERE is_active = 1
                         ORDER BY last_seen_at DESC",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt.query_map([], row_to_device).map_err(map_sqlite_err)?;
                let mut devices = Vec::new();
                for row in rows {
                    devices.push(row.map_err(map_sqlite_err)??);
                }
                Ok(devices)
            })
            .await
    }

    async fn update_last_seen(&self, device_id: Uuid, seen_at: DateTime<Utc>) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE devices SET last_seen_at = ?1 WHERE device_id = ?2",
                    params![seen_at.to_rfc3339(), device_id.to_string()],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn deactivate(&self, device_id: Uuid) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE devices SET is_active = 0 WHERE device_id = ?1",
                    params![device_id.to_string()],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }
}
