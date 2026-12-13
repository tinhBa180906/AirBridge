//! SQLite implementation of [`SettingsRepository`].

use async_trait::async_trait;
use rusqlite::{params, OptionalExtension, Row};

use crate::domain::entities::{AppSetting, SettingDataType};
use crate::domain::error::CoreResult;
use crate::ports::SettingsRepository;
use crate::repository::sqlite::{map_sqlite_err, parse_rfc3339, SqliteDatabase};

/// SQLite-backed repository for key-value application settings.
#[derive(Clone, Debug)]
pub struct SqliteSettingsRepository {
    db: SqliteDatabase,
}

impl SqliteSettingsRepository {
    /// Creates a new [`SqliteSettingsRepository`] backed by `db`.
    #[must_use]
    pub fn new(db: SqliteDatabase) -> Self {
        Self { db }
    }
}

fn row_to_setting(row: &Row<'_>) -> rusqlite::Result<CoreResult<AppSetting>> {
    let key: String = row.get(0)?;
    let value: String = row.get(1)?;
    let data_type_str: String = row.get(2)?;
    let updated_str: String = row.get(3)?;

    Ok((|| {
        Ok(AppSetting {
            setting_key: key,
            setting_value: value,
            data_type: SettingDataType::try_from(data_type_str.as_str())?,
            updated_at: parse_rfc3339(&updated_str)?,
        })
    })())
}

#[async_trait]
impl SettingsRepository for SqliteSettingsRepository {
    async fn get_setting(&self, key: &str) -> CoreResult<Option<AppSetting>> {
        let key = key.to_string();
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT setting_key, setting_value, data_type, updated_at
                         FROM app_settings WHERE setting_key = ?1",
                        params![key],
                        row_to_setting,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn set_setting(&self, setting: &AppSetting) -> CoreResult<()> {
        let setting = setting.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO app_settings (setting_key, setting_value, data_type, updated_at)
                     VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT(setting_key) DO UPDATE SET
                         setting_value = excluded.setting_value,
                         data_type = excluded.data_type,
                         updated_at = excluded.updated_at",
                    params![
                        setting.setting_key,
                        setting.setting_value,
                        setting.data_type.as_db_str(),
                        setting.updated_at.to_rfc3339(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn list_settings(&self) -> CoreResult<Vec<AppSetting>> {
        self.db
            .run_blocking(|conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT setting_key, setting_value, data_type, updated_at
                         FROM app_settings ORDER BY setting_key ASC",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt.query_map([], row_to_setting).map_err(map_sqlite_err)?;
                let mut settings = Vec::new();
                for row in rows {
                    settings.push(row.map_err(map_sqlite_err)??);
                }
                Ok(settings)
            })
            .await
    }
}
