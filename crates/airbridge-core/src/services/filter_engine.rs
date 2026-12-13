//! Pure per-app notification filtering, privacy masking, and Bundle ID display naming.

use crate::domain::entities::{FilterAction, NotificationRule};

/// Global notification filtering strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlobalFilterMode {
    #[default]
    Blacklist,
    Whitelist,
}

impl GlobalFilterMode {
    /// Parses `"BLACKLIST"` or `"WHITELIST"` (case-insensitive), defaulting to `Blacklist`.
    #[must_use]
    pub fn from_setting_str(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("WHITELIST") {
            Self::Whitelist
        } else {
            Self::Blacklist
        }
    }
}

/// Result of evaluating global and per-app notification rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterDecision {
    pub should_notify: bool,
    pub hide_content: bool,
    pub sound_enabled: bool,
    pub app_display_name: String,
}

/// Derives a clean fallback display name from an iOS reverse-DNS Bundle ID.
#[must_use]
pub fn derive_friendly_app_name(bundle_id: &str) -> String {
    let last_segment = bundle_id
        .split('.')
        .rfind(|s| !s.trim().is_empty())
        .map(str::trim)
        .unwrap_or("");

    if last_segment.is_empty() {
        return "Unknown App".to_string();
    }

    let mut chars = last_segment.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            let mut out = String::with_capacity(last_segment.len());
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
            out
        }
        Some(_) => last_segment.to_string(),
        None => "Unknown App".to_string(),
    }
}

/// Evaluates whether an incoming notification should be displayed, masked, or muted.
#[must_use]
pub fn evaluate_notification_filter(
    mode: GlobalFilterMode,
    global_privacy_mode: bool,
    bundle_id: &str,
    rule: Option<&NotificationRule>,
) -> FilterDecision {
    let should_notify = match mode {
        GlobalFilterMode::Blacklist => {
            !matches!(rule, Some(r) if r.filter_action == FilterAction::Block)
        }
        GlobalFilterMode::Whitelist => {
            matches!(rule, Some(r) if r.filter_action == FilterAction::Allow)
        }
    };

    let hide_content = global_privacy_mode || rule.is_some_and(|r| r.hide_content);
    let sound_enabled = rule.is_none_or(|r| r.sound_enabled);
    let app_display_name = rule
        .map(|r| r.app_display_name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| derive_friendly_app_name(bundle_id));

    FilterDecision {
        should_notify,
        hide_content,
        sound_enabled,
        app_display_name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use uuid::Uuid;

    fn sample_rule(action: FilterAction, hide: bool, sound: bool) -> NotificationRule {
        NotificationRule {
            rule_id: Some(1),
            device_id: Uuid::new_v4(),
            app_bundle_id: "vn.com.vng.zingalo".to_string(),
            app_display_name: "Zalo".to_string(),
            filter_action: action,
            hide_content: hide,
            sound_enabled: sound,
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn derives_friendly_names_from_bundle_ids() {
        assert_eq!(derive_friendly_app_name("vn.com.vng.zingalo"), "Zingalo");
        assert_eq!(derive_friendly_app_name("com.apple.MobileSMS"), "MobileSMS");
        assert_eq!(
            derive_friendly_app_name("com.facebook.Messenger"),
            "Messenger"
        );
        assert_eq!(derive_friendly_app_name(""), "Unknown App");
    }

    #[test]
    fn evaluates_blacklist_and_whitelist_modes_and_privacy() {
        // Blacklist allows when no rule exists
        let d1 = evaluate_notification_filter(
            GlobalFilterMode::Blacklist,
            false,
            "com.apple.MobileSMS",
            None,
        );
        assert!(d1.should_notify);
        assert!(!d1.hide_content);
        assert!(d1.sound_enabled);
        assert_eq!(d1.app_display_name, "MobileSMS");

        // Blacklist blocks explicit Block rule
        let blocked_rule = sample_rule(FilterAction::Block, false, true);
        let d2 = evaluate_notification_filter(
            GlobalFilterMode::Blacklist,
            false,
            "vn.com.vng.zingalo",
            Some(&blocked_rule),
        );
        assert!(!d2.should_notify);

        // Whitelist blocks when no rule exists
        let d3 = evaluate_notification_filter(
            GlobalFilterMode::Whitelist,
            false,
            "com.apple.MobileSMS",
            None,
        );
        assert!(!d3.should_notify);

        // Whitelist allows explicit Allow rule and honors per-app privacy/sound
        let allow_rule = sample_rule(FilterAction::Allow, true, false);
        let d4 = evaluate_notification_filter(
            GlobalFilterMode::Whitelist,
            false,
            "vn.com.vng.zingalo",
            Some(&allow_rule),
        );
        assert!(d4.should_notify);
        assert!(d4.hide_content);
        assert!(!d4.sound_enabled);
        assert_eq!(d4.app_display_name, "Zalo");

        // Global privacy mode forces hide_content even when rule.hide_content == false
        let open_rule = sample_rule(FilterAction::Allow, false, true);
        let d5 = evaluate_notification_filter(
            GlobalFilterMode::Blacklist,
            true,
            "vn.com.vng.zingalo",
            Some(&open_rule),
        );
        assert!(d5.hide_content);
    }
}
