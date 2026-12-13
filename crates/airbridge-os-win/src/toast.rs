//! Windows Native Toast Notifier (`ToastNotificationManager`) with interactive
//! Copy OTP and Dismiss actions, XML escaping, and tag-based removal.

use std::sync::Arc;

use async_trait::async_trait;
use tokio::sync::broadcast;

use airbridge_core::domain::error::CoreResult;
use airbridge_core::domain::events::DesktopToastPayload;
use airbridge_core::ports::{ClipboardPort, NotifierPort};

/// Fallback AUMID for unpackaged Windows development runs.
pub const DEFAULT_WINDOWS_AUMID: &str = "Microsoft.Windows.Explorer";

/// Toast notification group identifier in Windows Action Center.
pub const TOAST_GROUP: &str = "airbridge_ios";

/// User interaction emitted when a button on a Windows Toast is clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastUserAction {
    Dismiss { ancs_uid: u32 },
    CopyOtp { ancs_uid: u32, otp: String },
}

/// Escapes special XML characters in untrusted notification fields.
#[must_use]
pub fn escape_xml(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Builds a Windows Toast XML payload with optional Copy OTP and Dismiss buttons.
#[must_use]
pub fn build_toast_xml(payload: &DesktopToastPayload) -> String {
    let app = escape_xml(&payload.app_display_name);
    let title = escape_xml(&payload.title);
    let body = escape_xml(&payload.message_preview);
    let uid = payload.ancs_uid;

    let audio_xml = if payload.sound_enabled {
        ""
    } else {
        r#"<audio silent="true"/>"#
    };

    let mut actions = String::new();
    if let Some(otp) = &payload.extracted_otp {
        let esc_otp = escape_xml(otp);
        actions.push_str(&format!(
            r#"<action content="Copy OTP ({esc_otp})" arguments="action=copy_otp&amp;uid={uid}&amp;otp={esc_otp}" activationType="foreground"/>"#
        ));
    }
    if payload.can_dismiss {
        actions.push_str(&format!(
            r#"<action content="Dismiss" arguments="action=dismiss&amp;uid={uid}" activationType="foreground"/>"#
        ));
    }

    let actions_block = if actions.is_empty() {
        String::new()
    } else {
        format!("<actions>{actions}</actions>")
    };

    format!(
        r#"<toast launch="action=open&amp;uid={uid}"><visual><binding template="ToastGeneric"><text>{title}</text><text>{body}</text><text placement="attribution">{app}</text></binding></visual>{audio_xml}{actions_block}</toast>"#
    )
}

/// Parses a `ToastActivatedEventArgs::Arguments` query-style string into [`ToastUserAction`].
#[must_use]
pub fn parse_toast_arguments(args: &str) -> Option<ToastUserAction> {
    let mut action = None;
    let mut uid = None;
    let mut otp = None;

    for pair in args.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "action" => action = Some(v),
                "uid" => uid = v.parse::<u32>().ok(),
                "otp" => otp = Some(v.to_string()),
                _ => {}
            }
        }
    }

    match (action, uid) {
        (Some("dismiss"), Some(ancs_uid)) => Some(ToastUserAction::Dismiss { ancs_uid }),
        (Some("copy_otp"), Some(ancs_uid)) => otp.map(|code| ToastUserAction::CopyOtp {
            ancs_uid,
            otp: code,
        }),
        _ => None,
    }
}

/// WinRT `ToastNotificationManager` implementation of [`NotifierPort`].
pub struct WindowsToastNotifier {
    aumid: String,
    clipboard: Arc<dyn ClipboardPort>,
    actions_tx: broadcast::Sender<ToastUserAction>,
}

impl WindowsToastNotifier {
    /// Creates a new [`WindowsToastNotifier`] using `aumid` (or [`DEFAULT_WINDOWS_AUMID`]).
    #[must_use]
    pub fn new(aumid: Option<String>, clipboard: Arc<dyn ClipboardPort>) -> Self {
        let resolved = aumid
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_WINDOWS_AUMID.to_string());
        let (actions_tx, _) = broadcast::channel(64);
        Self {
            aumid: resolved,
            clipboard,
            actions_tx,
        }
    }

    /// Subscribes to interactive button clicks (`Dismiss`, `CopyOtp`) from Windows Toasts.
    #[must_use]
    pub fn subscribe_actions(&self) -> broadcast::Receiver<ToastUserAction> {
        self.actions_tx.subscribe()
    }
}

#[async_trait]
impl NotifierPort for WindowsToastNotifier {
    async fn show_notification(&self, payload: DesktopToastPayload) -> CoreResult<()> {
        #[cfg(windows)]
        {
            let aumid = self.aumid.clone();
            let clipboard = Arc::clone(&self.clipboard);
            let actions_tx = self.actions_tx.clone();
            let rt_handle = tokio::runtime::Handle::current();

            tokio::task::spawn_blocking(move || {
                win_toast::show_toast_sync(&aumid, &payload, clipboard, actions_tx, rt_handle)
            })
            .await
            .map_err(|e| {
                airbridge_core::domain::error::CoreError::OsIntegration(format!(
                    "toast spawn_blocking failed: {e}"
                ))
            })?
        }
        #[cfg(not(windows))]
        {
            let _ = (&self.aumid, &self.clipboard, &self.actions_tx, payload);
            Ok(())
        }
    }

    async fn close_notification(&self, ancs_uid: u32) -> CoreResult<()> {
        #[cfg(windows)]
        {
            let aumid = self.aumid.clone();
            tokio::task::spawn_blocking(move || win_toast::remove_toast_sync(&aumid, ancs_uid))
                .await
                .map_err(|e| {
                    airbridge_core::domain::error::CoreError::OsIntegration(format!(
                        "toast remove task failed: {e}"
                    ))
                })?
        }
        #[cfg(not(windows))]
        {
            let _ = ancs_uid;
            Ok(())
        }
    }
}

#[cfg(windows)]
mod win_toast {
    use std::sync::Arc;

    use tokio::sync::broadcast;
    use windows::core::{IInspectable, Interface, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{
        ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
    };

    use airbridge_core::domain::error::{CoreError, CoreResult};
    use airbridge_core::domain::events::DesktopToastPayload;
    use airbridge_core::ports::ClipboardPort;

    use super::{build_toast_xml, parse_toast_arguments, ToastUserAction, TOAST_GROUP};

    pub fn show_toast_sync(
        aumid: &str,
        payload: &DesktopToastPayload,
        clipboard: Arc<dyn ClipboardPort>,
        actions_tx: broadcast::Sender<ToastUserAction>,
        rt_handle: tokio::runtime::Handle,
    ) -> CoreResult<()> {
        let xml_str = build_toast_xml(payload);
        let doc = XmlDocument::new()
            .map_err(|e| CoreError::OsIntegration(format!("XmlDocument::new failed: {e}")))?;
        doc.LoadXml(&HSTRING::from(xml_str))
            .map_err(|e| CoreError::OsIntegration(format!("XmlDocument::LoadXml failed: {e}")))?;

        let toast = ToastNotification::CreateToastNotification(&doc).map_err(|e| {
            CoreError::OsIntegration(format!("CreateToastNotification failed: {e}"))
        })?;
        let _ = toast.SetTag(&HSTRING::from(format!("ancs_{}", payload.ancs_uid)));
        let _ = toast.SetGroup(&HSTRING::from(TOAST_GROUP));

        let handler =
            TypedEventHandler::<ToastNotification, IInspectable>::new(move |_sender, args| {
                if let Some(insp) = args.as_ref() {
                    if let Ok(activated) = insp.cast::<ToastActivatedEventArgs>() {
                        if let Ok(raw_args) = activated.Arguments() {
                            if let Some(action) = parse_toast_arguments(&raw_args.to_string_lossy())
                            {
                                if let ToastUserAction::CopyOtp { ref otp, .. } = action {
                                    let cb = Arc::clone(&clipboard);
                                    let code = otp.clone();
                                    rt_handle.spawn(async move {
                                        let _ = cb.copy_text(&code).await;
                                    });
                                }
                                let _ = actions_tx.send(action);
                            }
                        }
                    }
                }
                Ok(())
            });
        let _ = toast.Activated(&handler);

        let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(aumid))
            .map_err(|e| {
            CoreError::OsIntegration(format!("CreateToastNotifierWithId failed: {e}"))
        })?;
        notifier
            .Show(&toast)
            .map_err(|e| CoreError::OsIntegration(format!("ToastNotifier::Show failed: {e}")))?;

        Ok(())
    }

    pub fn remove_toast_sync(aumid: &str, ancs_uid: u32) -> CoreResult<()> {
        let Ok(history) = ToastNotificationManager::History() else {
            return Ok(());
        };
        let _ = history.RemoveGroupedTagWithId(
            &HSTRING::from(TOAST_GROUP),
            &HSTRING::from(format!("ancs_{ancs_uid}")),
            &HSTRING::from(aumid),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_toast_xml_escapes_special_chars_and_handles_actions() {
        let payload = DesktopToastPayload {
            log_id: Some(1),
            ancs_uid: 42,
            app_display_name: "A & B <App>".to_string(),
            title: "Bank \"ACB\"".to_string(),
            message_preview: "OTP's <482910> & more".to_string(),
            extracted_otp: Some("482910".to_string()),
            can_dismiss: true,
            sound_enabled: false,
        };

        let xml = build_toast_xml(&payload);
        assert!(xml.contains("A &amp; B &lt;App&gt;"));
        assert!(xml.contains("Bank &quot;ACB&quot;"));
        assert!(xml.contains("OTP&apos;s &lt;482910&gt; &amp; more"));
        assert!(xml.contains(r#"<audio silent="true"/>"#));
        assert!(xml.contains(r#"content="Copy OTP (482910)""#));
        assert!(xml.contains(r#"content="Dismiss""#));

        let no_actions = DesktopToastPayload {
            log_id: None,
            ancs_uid: 99,
            app_display_name: "Mail".to_string(),
            title: "Hello".to_string(),
            message_preview: "World".to_string(),
            extracted_otp: None,
            can_dismiss: false,
            sound_enabled: true,
        };
        let xml2 = build_toast_xml(&no_actions);
        assert!(!xml2.contains("<audio silent"));
        assert!(!xml2.contains("<actions>"));
    }

    #[test]
    fn parse_toast_arguments_parses_copy_otp_and_dismiss() {
        assert_eq!(
            parse_toast_arguments("action=copy_otp&uid=42&otp=482910"),
            Some(ToastUserAction::CopyOtp {
                ancs_uid: 42,
                otp: "482910".to_string()
            })
        );
        assert_eq!(
            parse_toast_arguments("action=dismiss&uid=42"),
            Some(ToastUserAction::Dismiss { ancs_uid: 42 })
        );
        assert_eq!(parse_toast_arguments("action=open&uid=42"), None);
    }
}
