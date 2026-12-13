//! SQLite implementation of [`NotificationRepository`].

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use uuid::Uuid;

use crate::domain::entities::{FilterAction, NotificationLog, NotificationRule};
use crate::domain::error::CoreResult;
use crate::ports::NotificationRepository;
use crate::repository::sqlite::{map_sqlite_err, parse_rfc3339, parse_uuid, SqliteDatabase};

/// SQLite-backed repository for notification rules and history logs.
#[derive(Clone, Debug)]
pub struct SqliteNotificationRepository {
    db: SqliteDatabase,
}

impl SqliteNotificationRepository {
    /// Creates a new [`SqliteNotificationRepository`] backed by `db`.
    #[must_use]
    pub fn new(db: SqliteDatabase) -> Self {
        Self { db }
    }
}

fn row_to_rule(row: &Row<'_>) -> rusqlite::Result<CoreResult<NotificationRule>> {
    let rule_id: i64 = row.get(0)?;
    let dev_str: String = row.get(1)?;
    let app_bundle_id: String = row.get(2)?;
    let app_display_name: String = row.get(3)?;
    let action_str: String = row.get(4)?;
    let hide_int: i64 = row.get(5)?;
    let sound_int: i64 = row.get(6)?;
    let updated_str: String = row.get(7)?;

    Ok((|| {
        Ok(NotificationRule {
            rule_id: Some(rule_id),
            device_id: parse_uuid(&dev_str)?,
            app_bundle_id,
            app_display_name,
            filter_action: FilterAction::try_from(action_str.as_str())?,
            hide_content: hide_int != 0,
            sound_enabled: sound_int != 0,
            updated_at: parse_rfc3339(&updated_str)?,
        })
    })())
}

fn row_to_log(row: &Row<'_>) -> rusqlite::Result<CoreResult<NotificationLog>> {
    let log_id: i64 = row.get(0)?;
    let dev_str: String = row.get(1)?;
    let ancs_uid_i64: i64 = row.get(2)?;
    let category_i64: i64 = row.get(3)?;
    let app_bundle_id: String = row.get(4)?;
    let title: String = row.get(5)?;
    let subtitle: String = row.get(6)?;
    let message: String = row.get(7)?;
    let extracted_otp: Option<String> = row.get(8)?;
    let neg_int: i64 = row.get(9)?;
    let dismissed_int: i64 = row.get(10)?;
    let received_str: String = row.get(11)?;

    Ok((|| {
        Ok(NotificationLog {
            log_id: Some(log_id),
            device_id: parse_uuid(&dev_str)?,
            ancs_uid: u32::try_from(ancs_uid_i64).unwrap_or(0),
            category_id: u8::try_from(category_i64).unwrap_or(0),
            app_bundle_id,
            title,
            subtitle,
            message,
            extracted_otp,
            has_negative_action: neg_int != 0,
            is_dismissed: dismissed_int != 0,
            received_at: parse_rfc3339(&received_str)?,
        })
    })())
}

#[async_trait]
impl NotificationRepository for SqliteNotificationRepository {
    async fn upsert_rule(&self, rule: &NotificationRule) -> CoreResult<i64> {
        let rule = rule.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO notification_rules (
                        device_id, app_bundle_id, app_display_name,
                        filter_action, hide_content, sound_enabled, updated_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ON CONFLICT(device_id, app_bundle_id) DO UPDATE SET
                        app_display_name = excluded.app_display_name,
                        filter_action = excluded.filter_action,
                        hide_content = excluded.hide_content,
                        sound_enabled = excluded.sound_enabled,
                        updated_at = excluded.updated_at",
                    params![
                        rule.device_id.to_string(),
                        rule.app_bundle_id,
                        rule.app_display_name,
                        rule.filter_action.as_db_str(),
                        i64::from(rule.hide_content),
                        i64::from(rule.sound_enabled),
                        rule.updated_at.to_rfc3339(),
                    ],
                )
                .map_err(map_sqlite_err)?;

                let id: i64 = conn
                    .query_row(
                        "SELECT rule_id FROM notification_rules
                         WHERE device_id = ?1 AND app_bundle_id = ?2",
                        params![rule.device_id.to_string(), rule.app_bundle_id],
                        |row| row.get(0),
                    )
                    .map_err(map_sqlite_err)?;
                Ok(id)
            })
            .await
    }

    async fn get_rule(
        &self,
        device_id: Uuid,
        app_bundle_id: &str,
    ) -> CoreResult<Option<NotificationRule>> {
        let bundle = app_bundle_id.to_string();
        self.db
            .run_blocking(move |conn| {
                let res = conn
                    .query_row(
                        "SELECT rule_id, device_id, app_bundle_id, app_display_name,
                                filter_action, hide_content, sound_enabled, updated_at
                         FROM notification_rules
                         WHERE device_id = ?1 AND app_bundle_id = ?2",
                        params![device_id.to_string(), bundle],
                        row_to_rule,
                    )
                    .optional()
                    .map_err(map_sqlite_err)?;
                res.transpose()
            })
            .await
    }

    async fn list_rules_for_device(&self, device_id: Uuid) -> CoreResult<Vec<NotificationRule>> {
        self.db
            .run_blocking(move |conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT rule_id, device_id, app_bundle_id, app_display_name,
                                filter_action, hide_content, sound_enabled, updated_at
                         FROM notification_rules
                         WHERE device_id = ?1
                         ORDER BY app_display_name ASC",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map(params![device_id.to_string()], row_to_rule)
                    .map_err(map_sqlite_err)?;
                let mut rules = Vec::new();
                for row in rows {
                    rules.push(row.map_err(map_sqlite_err)??);
                }
                Ok(rules)
            })
            .await
    }

    async fn insert_log(&self, log: &NotificationLog) -> CoreResult<i64> {
        let log = log.clone();
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "INSERT INTO notification_logs (
                        device_id, ancs_uid, category_id, app_bundle_id,
                        title, subtitle, message, extracted_otp,
                        has_negative_action, is_dismissed, received_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    params![
                        log.device_id.to_string(),
                        i64::from(log.ancs_uid),
                        i64::from(log.category_id),
                        log.app_bundle_id,
                        log.title,
                        log.subtitle,
                        log.message,
                        log.extracted_otp,
                        i64::from(log.has_negative_action),
                        i64::from(log.is_dismissed),
                        log.received_at.to_rfc3339(),
                    ],
                )
                .map_err(map_sqlite_err)?;
                Ok(conn.last_insert_rowid())
            })
            .await
    }

    async fn mark_dismissed(&self, device_id: Uuid, ancs_uid: u32) -> CoreResult<()> {
        self.db
            .run_blocking(move |conn| {
                conn.execute(
                    "UPDATE notification_logs
                     SET is_dismissed = 1
                     WHERE device_id = ?1 AND ancs_uid = ?2",
                    params![device_id.to_string(), i64::from(ancs_uid)],
                )
                .map_err(map_sqlite_err)?;
                Ok(())
            })
            .await
    }

    async fn list_recent_logs(&self, limit: u32) -> CoreResult<Vec<NotificationLog>> {
        self.db
            .run_blocking(move |conn| {
                let mut stmt = conn
                    .prepare(
                        "SELECT log_id, device_id, ancs_uid, category_id, app_bundle_id,
                                title, subtitle, message, extracted_otp,
                                has_negative_action, is_dismissed, received_at
                         FROM notification_logs
                         ORDER BY received_at DESC
                         LIMIT ?1",
                    )
                    .map_err(map_sqlite_err)?;
                let rows = stmt
                    .query_map(params![i64::from(limit)], row_to_log)
                    .map_err(map_sqlite_err)?;
                let mut logs = Vec::new();
                for row in rows {
                    logs.push(row.map_err(map_sqlite_err)??);
                }
                Ok(logs)
            })
            .await
    }

    async fn delete_logs_before(&self, cutoff: DateTime<Utc>) -> CoreResult<u64> {
        let cutoff_str = cutoff.to_rfc3339();
        self.db
            .run_blocking(move |conn| {
                let deleted = conn
                    .execute(
                        "DELETE FROM notification_logs WHERE received_at < ?1",
                        params![cutoff_str],
                    )
                    .map_err(map_sqlite_err)?;
                Ok(u64::try_from(deleted).unwrap_or(0))
            })
            .await
    }
}
