//! Orchestrates incoming ANCS notification events through app discovery,
//! filtering, OTP extraction, DND/fullscreen suppression, SQLite logging,
//! Windows Toast dispatch, and two-way desktop-to-iOS dismissal.

use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use crate::domain::entities::{
    AppSetting, FilterAction, NotificationLog, NotificationRule, SettingDataType,
};
use crate::domain::error::{CoreError, CoreResult};
use crate::domain::events::{DesktopToastPayload, IncomingNotificationEvent};
use crate::ports::{
    FullscreenDetectorPort, NotificationProvider, NotificationRepository, NotifierPort,
    SettingsRepository,
};
use crate::services::filter_engine::{
    derive_friendly_app_name, evaluate_notification_filter, GlobalFilterMode,
};
use crate::services::otp_parser::extract_otp;

const PRIVACY_MASKED_PREVIEW: &str = "Nội dung tin nhắn đã ẩn (Privacy Mode)";

/// Outcome of processing a single [`IncomingNotificationEvent`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineOutcome {
    Shown {
        log_id: Option<i64>,
        extracted_otp: Option<String>,
    },
    SuppressedDnd {
        log_id: Option<i64>,
    },
    Blocked,
    DismissedFromPhone {
        ancs_uid: u32,
    },
}

/// Coordinates the end-to-end iOS-to-Desktop notification pipeline.
pub struct NotificationPipelineService {
    notif_repo: Arc<dyn NotificationRepository>,
    settings_repo: Arc<dyn SettingsRepository>,
    notifier: Arc<dyn NotifierPort>,
    fullscreen_detector: Arc<dyn FullscreenDetectorPort>,
    dnd_until: Mutex<Option<DateTime<Utc>>>,
}

impl NotificationPipelineService {
    /// Creates a new [`NotificationPipelineService`].
    #[must_use]
    pub fn new(
        notif_repo: Arc<dyn NotificationRepository>,
        settings_repo: Arc<dyn SettingsRepository>,
        notifier: Arc<dyn NotifierPort>,
        fullscreen_detector: Arc<dyn FullscreenDetectorPort>,
    ) -> Self {
        Self {
            notif_repo,
            settings_repo,
            notifier,
            fullscreen_detector,
            dnd_until: Mutex::new(None),
        }
    }

    /// Enables or disables Do Not Disturb mode, optionally with a timed duration in minutes.
    pub async fn set_dnd_mode(
        &self,
        enabled: bool,
        duration_minutes: Option<u32>,
        now: DateTime<Utc>,
    ) -> CoreResult<()> {
        self.settings_repo
            .set_setting(&AppSetting {
                setting_key: "dnd_enabled".to_string(),
                setting_value: if enabled { "true" } else { "false" }.to_string(),
                data_type: SettingDataType::Boolean,
                updated_at: now,
            })
            .await?;

        let mut guard = self
            .dnd_until
            .lock()
            .map_err(|_| CoreError::Storage("DND mutex poisoned".into()))?;
        *guard = if enabled {
            duration_minutes.map(|mins| now + Duration::minutes(i64::from(mins)))
        } else {
            None
        };
        Ok(())
    }

    /// Returns `true` if DND is currently active, auto-expiring timed DND when past deadline.
    pub async fn is_dnd_active(&self, now: DateTime<Utc>) -> CoreResult<bool> {
        let enabled = self.read_bool_setting("dnd_enabled", false).await?;
        if !enabled {
            return Ok(false);
        }

        let expired = {
            let mut guard = self
                .dnd_until
                .lock()
                .map_err(|_| CoreError::Storage("DND mutex poisoned".into()))?;
            if let Some(deadline) = *guard {
                if now >= deadline {
                    *guard = None;
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };

        if expired {
            self.settings_repo
                .set_setting(&AppSetting {
                    setting_key: "dnd_enabled".to_string(),
                    setting_value: "false".to_string(),
                    data_type: SettingDataType::Boolean,
                    updated_at: now,
                })
                .await?;
            return Ok(false);
        }

        Ok(true)
    }

    /// Processes an incoming ANCS `Added`, `Modified`, or `Removed` event.
    pub async fn handle_incoming_event(
        &self,
        device_id: Uuid,
        event: IncomingNotificationEvent,
    ) -> CoreResult<PipelineOutcome> {
        let payload = match event {
            IncomingNotificationEvent::Removed { ancs_uid, .. } => {
                self.notif_repo.mark_dismissed(device_id, ancs_uid).await?;
                self.notifier.close_notification(ancs_uid).await?;
                return Ok(PipelineOutcome::DismissedFromPhone { ancs_uid });
            }
            IncomingNotificationEvent::Added(p) | IncomingNotificationEvent::Modified(p) => p,
        };

        let existing_rule = self
            .notif_repo
            .get_rule(device_id, &payload.app_bundle_id)
            .await?;

        let rule = match existing_rule {
            Some(r) => r,
            None => {
                let mut default_rule = NotificationRule {
                    rule_id: None,
                    device_id,
                    app_bundle_id: payload.app_bundle_id.clone(),
                    app_display_name: derive_friendly_app_name(&payload.app_bundle_id),
                    filter_action: FilterAction::Allow,
                    hide_content: false,
                    sound_enabled: true,
                    updated_at: payload.received_at,
                };
                let rule_id = self.notif_repo.upsert_rule(&default_rule).await?;
                default_rule.rule_id = Some(rule_id);
                default_rule
            }
        };

        let filter_mode = self.read_filter_mode().await?;
        let global_privacy = self.read_bool_setting("privacy_mode", false).await?;
        let decision = evaluate_notification_filter(
            filter_mode,
            global_privacy,
            &payload.app_bundle_id,
            Some(&rule),
        );

        if !decision.should_notify {
            return Ok(PipelineOutcome::Blocked);
        }

        let extracted_otp = extract_otp(&payload.title, &payload.subtitle, &payload.message);

        let log = NotificationLog {
            log_id: None,
            device_id,
            ancs_uid: payload.ancs_uid,
            category_id: payload.category_id,
            app_bundle_id: payload.app_bundle_id,
            title: payload.title.clone(),
            subtitle: payload.subtitle.clone(),
            message: payload.message.clone(),
            extracted_otp: extracted_otp.clone(),
            has_negative_action: payload.has_negative_action,
            is_dismissed: false,
            received_at: payload.received_at,
        };
        let log_id = self.notif_repo.insert_log(&log).await?;

        let dnd_active = self.is_dnd_active(payload.received_at).await?;
        let auto_dnd_fullscreen = self.read_bool_setting("auto_dnd_fullscreen", true).await?;
        let fullscreen_active = auto_dnd_fullscreen
            && self
                .fullscreen_detector
                .is_fullscreen_active()
                .unwrap_or(false);

        if dnd_active || fullscreen_active {
            return Ok(PipelineOutcome::SuppressedDnd {
                log_id: Some(log_id),
            });
        }

        let (message_preview, toast_otp) = if decision.hide_content {
            (PRIVACY_MASKED_PREVIEW.to_string(), None)
        } else {
            let preview = format_message_preview(&payload.subtitle, &payload.message);
            (preview, extracted_otp.clone())
        };

        let toast = DesktopToastPayload {
            log_id: Some(log_id),
            ancs_uid: payload.ancs_uid,
            app_display_name: decision.app_display_name,
            title: payload.title,
            message_preview,
            extracted_otp: toast_otp,
            can_dismiss: payload.has_negative_action,
            sound_enabled: decision.sound_enabled,
        };

        self.notifier.show_notification(toast).await?;

        Ok(PipelineOutcome::Shown {
            log_id: Some(log_id),
            extracted_otp,
        })
    }

    /// Dismisses a notification from the desktop UI/Toast and propagates dismissal back to iPhone.
    pub async fn dismiss_from_desktop(
        &self,
        device_id: Uuid,
        ancs_uid: u32,
        provider: &dyn NotificationProvider,
    ) -> CoreResult<()> {
        self.notif_repo.mark_dismissed(device_id, ancs_uid).await?;
        self.notifier.close_notification(ancs_uid).await?;
        provider.dismiss_notification(ancs_uid).await
    }

    async fn read_filter_mode(&self) -> CoreResult<GlobalFilterMode> {
        let Some(setting) = self.settings_repo.get_setting("filter_mode").await? else {
            return Ok(GlobalFilterMode::Blacklist);
        };
        Ok(GlobalFilterMode::from_setting_str(&setting.setting_value))
    }

    async fn read_bool_setting(&self, key: &str, default: bool) -> CoreResult<bool> {
        let Some(setting) = self.settings_repo.get_setting(key).await? else {
            return Ok(default);
        };
        if setting.setting_value.eq_ignore_ascii_case("true") {
            Ok(true)
        } else if setting.setting_value.eq_ignore_ascii_case("false") {
            Ok(false)
        } else {
            Ok(default)
        }
    }
}

fn format_message_preview(subtitle: &str, message: &str) -> String {
    let sub = subtitle.trim();
    let msg = message.trim();
    if sub.is_empty() {
        msg.to_string()
    } else if msg.is_empty() {
        sub.to_string()
    } else {
        format!("{sub} — {msg}")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use async_trait::async_trait;
    use tokio::sync::Mutex as AsyncMutex;

    use super::*;
    use crate::domain::entities::{Device, OsType};
    use crate::domain::events::{BleConnectionStatus, RawNotificationPayload};
    use crate::ports::DeviceRepository;
    use crate::repository::{
        SqliteDatabase, SqliteDeviceRepository, SqliteNotificationRepository,
        SqliteSettingsRepository,
    };

    struct MockNotifier {
        shown: AsyncMutex<Vec<DesktopToastPayload>>,
        closed: AsyncMutex<Vec<u32>>,
    }

    impl MockNotifier {
        fn new() -> Self {
            Self {
                shown: AsyncMutex::new(Vec::new()),
                closed: AsyncMutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl NotifierPort for MockNotifier {
        async fn show_notification(&self, payload: DesktopToastPayload) -> CoreResult<()> {
            self.shown.lock().await.push(payload);
            Ok(())
        }
        async fn close_notification(&self, ancs_uid: u32) -> CoreResult<()> {
            self.closed.lock().await.push(ancs_uid);
            Ok(())
        }
    }

    struct MockFullscreen(AtomicBool);

    impl FullscreenDetectorPort for MockFullscreen {
        fn is_fullscreen_active(&self) -> CoreResult<bool> {
            Ok(self.0.load(Ordering::Relaxed))
        }
    }

    struct MockProvider {
        dismissed: AsyncMutex<Vec<u32>>,
    }

    impl MockProvider {
        fn new() -> Self {
            Self {
                dismissed: AsyncMutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl NotificationProvider for MockProvider {
        fn status(&self) -> BleConnectionStatus {
            BleConnectionStatus::Disconnected
        }
        async fn start(&self) -> CoreResult<()> {
            Ok(())
        }
        async fn stop(&self) -> CoreResult<()> {
            Ok(())
        }
        async fn dismiss_notification(&self, ancs_uid: u32) -> CoreResult<()> {
            self.dismissed.lock().await.push(ancs_uid);
            Ok(())
        }
    }

    async fn setup_pipeline() -> (
        Uuid,
        NotificationPipelineService,
        Arc<SqliteNotificationRepository>,
        Arc<SqliteSettingsRepository>,
        Arc<MockNotifier>,
        Arc<MockFullscreen>,
    ) {
        let db = SqliteDatabase::open_in_memory().unwrap();
        let dev_repo = SqliteDeviceRepository::new(db.clone());
        let notif_repo = Arc::new(SqliteNotificationRepository::new(db.clone()));
        let settings_repo = Arc::new(SqliteSettingsRepository::new(db));
        let notifier = Arc::new(MockNotifier::new());
        let fullscreen = Arc::new(MockFullscreen(AtomicBool::new(false)));

        let dev_id = Uuid::new_v4();
        let now = Utc::now();
        dev_repo
            .upsert_device(&Device {
                device_id: dev_id,
                device_name: "iPhone".to_string(),
                os_type: OsType::Ios,
                ble_address: Some("AA:BB:CC:DD:EE:FF".to_string()),
                auth_token_hash: "hash_pipe".to_string(),
                is_active: true,
                paired_at: now,
                last_seen_at: now,
            })
            .await
            .unwrap();

        let svc = NotificationPipelineService::new(
            notif_repo.clone(),
            settings_repo.clone(),
            notifier.clone(),
            fullscreen.clone(),
        );
        (dev_id, svc, notif_repo, settings_repo, notifier, fullscreen)
    }

    fn sample_payload(
        ancs_uid: u32,
        bundle_id: &str,
        message: &str,
        received_at: DateTime<Utc>,
    ) -> RawNotificationPayload {
        RawNotificationPayload {
            device_ble_address: "AA:BB:CC:DD:EE:FF".to_string(),
            ancs_uid,
            category_id: 4,
            app_bundle_id: bundle_id.to_string(),
            title: "Vietcombank".to_string(),
            subtitle: String::new(),
            message: message.to_string(),
            has_positive_action: false,
            has_negative_action: true,
            received_at,
        }
    }

    #[tokio::test]
    async fn added_event_discovers_app_extracts_otp_persists_and_shows_toast() {
        let (dev_id, svc, notif_repo, _, notifier, _) = setup_pipeline().await;
        let now = Utc::now();
        let ev = IncomingNotificationEvent::Added(sample_payload(
            101,
            "vn.com.vng.zingalo",
            "Mã xác thực OTP của bạn là 482910",
            now,
        ));

        let outcome = svc.handle_incoming_event(dev_id, ev).await.unwrap();
        assert_eq!(
            outcome,
            PipelineOutcome::Shown {
                log_id: Some(1),
                extracted_otp: Some("482910".to_string())
            }
        );

        let rule = notif_repo
            .get_rule(dev_id, "vn.com.vng.zingalo")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rule.app_display_name, "Zingalo");
        assert_eq!(rule.filter_action, FilterAction::Allow);

        let logs = notif_repo.list_recent_logs(10).await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].extracted_otp.as_deref(), Some("482910"));

        let shown = notifier.shown.lock().await;
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].extracted_otp.as_deref(), Some("482910"));
    }

    #[tokio::test]
    async fn blocked_and_whitelist_rules_drop_without_logging_or_toast() {
        let (dev_id, svc, notif_repo, settings_repo, notifier, _) = setup_pipeline().await;
        let now = Utc::now();

        notif_repo
            .upsert_rule(&NotificationRule {
                rule_id: None,
                device_id: dev_id,
                app_bundle_id: "com.spam.app".to_string(),
                app_display_name: "Spam".to_string(),
                filter_action: FilterAction::Block,
                hide_content: false,
                sound_enabled: true,
                updated_at: now,
            })
            .await
            .unwrap();

        let res1 = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Added(sample_payload(201, "com.spam.app", "Promo", now)),
            )
            .await
            .unwrap();
        assert_eq!(res1, PipelineOutcome::Blocked);

        // Switch to WHITELIST: newly discovered app is auto-inserted as Allow? Wait:
        // If no rule exists, auto-inserted rule is Allow, unless an explicit Block/Whitelist rule
        // is evaluated. In Whitelist mode, if we have a rule with Block or if we test Block:
        settings_repo
            .set_setting(&AppSetting {
                setting_key: "filter_mode".to_string(),
                setting_value: "WHITELIST".to_string(),
                data_type: SettingDataType::String,
                updated_at: now,
            })
            .await
            .unwrap();
        let res2 = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Added(sample_payload(202, "com.spam.app", "Promo", now)),
            )
            .await
            .unwrap();
        assert_eq!(res2, PipelineOutcome::Blocked);
        assert!(notif_repo.list_recent_logs(10).await.unwrap().is_empty());
        assert!(notifier.shown.lock().await.is_empty());
    }

    #[tokio::test]
    async fn timed_dnd_fullscreen_privacy_and_two_way_dismissal() {
        let (dev_id, svc, notif_repo, settings_repo, notifier, fullscreen) = setup_pipeline().await;
        let t0 = Utc::now();

        // 1. Timed DND (30 minutes) suppresses toast while saving log
        svc.set_dnd_mode(true, Some(30), t0).await.unwrap();
        let r_dnd = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Added(sample_payload(
                    301,
                    "com.apple.MobileSMS",
                    "Hello during DND",
                    t0 + Duration::minutes(10),
                )),
            )
            .await
            .unwrap();
        assert!(matches!(r_dnd, PipelineOutcome::SuppressedDnd { .. }));
        assert!(notifier.shown.lock().await.is_empty());
        assert_eq!(notif_repo.list_recent_logs(10).await.unwrap().len(), 1);

        // 2. After 31 minutes, timed DND auto-expires; fullscreen still suppresses
        fullscreen.0.store(true, Ordering::Relaxed);
        let r_fs = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Added(sample_payload(
                    302,
                    "com.apple.MobileSMS",
                    "During fullscreen",
                    t0 + Duration::minutes(31),
                )),
            )
            .await
            .unwrap();
        assert!(matches!(r_fs, PipelineOutcome::SuppressedDnd { .. }));
        fullscreen.0.store(false, Ordering::Relaxed);

        // 3. Privacy mode masks preview & hides OTP on toast
        settings_repo
            .set_setting(&AppSetting {
                setting_key: "privacy_mode".to_string(),
                setting_value: "true".to_string(),
                data_type: SettingDataType::Boolean,
                updated_at: t0,
            })
            .await
            .unwrap();
        let r_priv = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Added(sample_payload(
                    303,
                    "com.apple.MobileSMS",
                    "Your OTP is 654321",
                    t0 + Duration::minutes(32),
                )),
            )
            .await
            .unwrap();
        assert_eq!(
            r_priv,
            PipelineOutcome::Shown {
                log_id: Some(3),
                extracted_otp: Some("654321".to_string())
            }
        );
        {
            let shown = notifier.shown.lock().await;
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].message_preview, PRIVACY_MASKED_PREVIEW);
            assert_eq!(shown[0].extracted_otp, None);
        }

        // 4. Removed event from iPhone marks log dismissed & closes toast
        let r_rem = svc
            .handle_incoming_event(
                dev_id,
                IncomingNotificationEvent::Removed {
                    device_ble_address: "AA:BB:CC:DD:EE:FF".to_string(),
                    ancs_uid: 303,
                },
            )
            .await
            .unwrap();
        assert_eq!(r_rem, PipelineOutcome::DismissedFromPhone { ancs_uid: 303 });
        assert_eq!(*notifier.closed.lock().await, vec![303]);

        // 5. Two-way dismiss_from_desktop marks log dismissed, closes toast, & calls BLE provider
        let provider = MockProvider::new();
        svc.dismiss_from_desktop(dev_id, 301, &provider)
            .await
            .unwrap();
        assert_eq!(*notifier.closed.lock().await, vec![303, 301]);
        assert_eq!(*provider.dismissed.lock().await, vec![301]);
        let logs = notif_repo.list_recent_logs(10).await.unwrap();
        assert!(
            logs.iter()
                .find(|l| l.ancs_uid == 301)
                .unwrap()
                .is_dismissed
        );
    }
}
