//! Phase 2.4B Tauri IPC command handlers.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use airbridge_core::domain::entities::{
    AppSetting, Device, FilterAction, MediaFile, NotificationLog, NotificationRule,
    SettingDataType, TransferSession,
};
use airbridge_core::domain::events::{BleConnectionStatus, DesktopToastPayload};
use airbridge_core::ports::{
    ClipboardPort, DeviceRepository, NotificationProvider, NotificationRepository, NotifierPort,
    SettingsRepository, TransferRepository,
};
use airbridge_core::services::{detect_image_mime, OutboundFileDescriptor, PairingSessionInfo};
use airbridge_lan::WsServerEvent;

use crate::runtime::AppRuntimeState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutSetupInfo {
    pub server_url: String,
    pub mdns_url: String,
    pub health_url: String,
    pub upload_url: String,
    pub portal_url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferHistoryItem {
    pub session: TransferSession,
    pub files: Vec<MediaFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertNotificationRuleInput {
    pub device_id: Uuid,
    pub app_bundle_id: String,
    pub app_display_name: String,
    pub filter_action: FilterAction,
    pub hide_content: bool,
    pub sound_enabled: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkDiagnostics {
    pub lan_ip: String,
    pub port: u16,
    pub server_url: String,
    pub mdns_active: bool,
    pub ble_status: BleConnectionStatus,
    pub firewall_hint: String,
    pub heif_wic_available: bool,
}

/// Pure helper building Apple Shortcuts & Safari Portal URLs.
#[must_use]
pub fn build_shortcut_setup_info(lan_ip: Ipv4Addr, port: u16) -> ShortcutSetupInfo {
    let server_url = format!("http://{lan_ip}:{port}");
    let mdns_url = format!("http://airbridge.local:{port}");
    let health_url = format!("{server_url}/api/v1/health");
    let upload_url = format!("{server_url}/api/v1/transfer/upload");
    let portal_url = server_url.clone();
    ShortcutSetupInfo {
        server_url,
        mdns_url,
        health_url,
        upload_url,
        portal_url,
    }
}

#[tauri::command]
pub async fn start_pairing_session(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<PairingSessionInfo, String> {
    let info = build_shortcut_setup_info(state.lan_ip, state.bound_addr.port());
    state
        .pairing
        .start_pairing_session(
            Utc::now(),
            info.server_url,
            state.lan_state.server_name.clone(),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_paired_devices(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<Vec<Device>, String> {
    state
        .device_repo
        .list_active()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn revoke_device(
    state: State<'_, Arc<AppRuntimeState>>,
    device_id: Uuid,
) -> Result<(), String> {
    state
        .pairing
        .revoke_device(device_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_shortcut_setup_info(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<ShortcutSetupInfo, String> {
    Ok(build_shortcut_setup_info(
        state.lan_ip,
        state.bound_addr.port(),
    ))
}

#[tauri::command]
pub async fn send_files_to_phone(
    app: AppHandle,
    state: State<'_, Arc<AppRuntimeState>>,
    paths: Vec<String>,
) -> Result<TransferSession, String> {
    if paths.is_empty() {
        return Err("no files selected".to_string());
    }

    let mut descriptors = Vec::with_capacity(paths.len());
    for raw_path in paths {
        let pb = PathBuf::from(&raw_path);
        let meta = tokio::fs::metadata(&pb)
            .await
            .map_err(|e| format!("cannot read '{raw_path}': {e}"))?;
        let name = pb
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file.bin")
            .to_string();
        let mime = detect_image_mime(&name, None);
        descriptors.push(OutboundFileDescriptor {
            original_name: name,
            stored_path: raw_path,
            mime_type: mime,
            file_size_bytes: meta.len(),
            is_temp_source: false,
        });
    }

    let device_id = state
        .device_repo
        .list_active()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
        .map(|d| d.device_id);

    let (session, files) = state
        .outbound
        .enqueue_files(device_id, descriptors, Utc::now())
        .await
        .map_err(|e| e.to_string())?;

    state
        .lan_state
        .publish_ws_event(WsServerEvent::NewPendingFiles {
            session_id: session.session_id,
            file_count: files.len(),
        });
    let _ = app.emit("event://transfer-completed", &session);

    Ok(session)
}

#[tauri::command]
pub async fn send_clipboard_image_to_phone(
    app: AppHandle,
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<TransferSession, String> {
    state
        .send_clipboard_image_to_phone(&app)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn cancel_transfer(
    state: State<'_, Arc<AppRuntimeState>>,
    session_id: Uuid,
) -> Result<(), String> {
    let temp_paths = state
        .outbound
        .cancel_session(session_id, Utc::now())
        .await
        .map_err(|e| e.to_string())?;
    for path in temp_paths {
        let _ = tokio::fs::remove_file(path).await;
    }
    state
        .lan_state
        .publish_ws_event(WsServerEvent::TransferCancelled { session_id });
    Ok(())
}

#[tauri::command]
pub async fn get_transfer_history(
    state: State<'_, Arc<AppRuntimeState>>,
    limit: u32,
    offset: u32,
) -> Result<Vec<TransferHistoryItem>, String> {
    let sessions = state
        .transfer_repo
        .list_sessions(limit, offset)
        .await
        .map_err(|e| e.to_string())?;
    let mut items = Vec::with_capacity(sessions.len());
    for session in sessions {
        let files = state
            .transfer_repo
            .list_files_for_session(session.session_id)
            .await
            .map_err(|e| e.to_string())?;
        items.push(TransferHistoryItem { session, files });
    }
    Ok(items)
}

#[tauri::command]
pub async fn open_file_in_explorer(
    state: State<'_, Arc<AppRuntimeState>>,
    file_id: Uuid,
) -> Result<(), String> {
    let media = state
        .transfer_repo
        .get_media_file(file_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "file not found".to_string())?;

    #[cfg(windows)]
    {
        let arg = format!("/select,{}", media.stored_path);
        std::process::Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    {
        let _ = media;
    }
    Ok(())
}

#[tauri::command]
pub async fn copy_history_image_to_clipboard(
    state: State<'_, Arc<AppRuntimeState>>,
    file_id: Uuid,
) -> Result<bool, String> {
    let media = state
        .transfer_repo
        .get_media_file(file_id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "file not found".to_string())?;
    state
        .clipboard
        .copy_image_from_path(std::path::Path::new(&media.stored_path))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_ble_status(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<BleConnectionStatus, String> {
    Ok(state.ble_provider.status())
}

#[tauri::command]
pub async fn trigger_ble_reconnect(state: State<'_, Arc<AppRuntimeState>>) -> Result<(), String> {
    state.ble_provider.stop().await.map_err(|e| e.to_string())?;
    state.ble_provider.start().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_notification_rules(
    state: State<'_, Arc<AppRuntimeState>>,
    device_id: Option<Uuid>,
) -> Result<Vec<NotificationRule>, String> {
    let target_id = match device_id {
        Some(id) => id,
        None => match state
            .device_repo
            .list_active()
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .next()
        {
            Some(d) => d.device_id,
            None => return Ok(Vec::new()),
        },
    };
    state
        .notif_repo
        .list_rules_for_device(target_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn upsert_notification_rule(
    state: State<'_, Arc<AppRuntimeState>>,
    input: UpsertNotificationRuleInput,
) -> Result<i64, String> {
    let rule = NotificationRule {
        rule_id: None,
        device_id: input.device_id,
        app_bundle_id: input.app_bundle_id,
        app_display_name: input.app_display_name,
        filter_action: input.filter_action,
        hide_content: input.hide_content,
        sound_enabled: input.sound_enabled,
        updated_at: Utc::now(),
    };
    state
        .notif_repo
        .upsert_rule(&rule)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_recent_notifications(
    state: State<'_, Arc<AppRuntimeState>>,
    limit: u32,
) -> Result<Vec<NotificationLog>, String> {
    state
        .notif_repo
        .list_recent_logs(limit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn dismiss_notification(
    state: State<'_, Arc<AppRuntimeState>>,
    ancs_uid: u32,
) -> Result<(), String> {
    let Some(dev) = state
        .device_repo
        .list_active()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
    else {
        return Err("no active paired device".to_string());
    };
    state
        .pipeline
        .dismiss_from_desktop(dev.device_id, ancs_uid, state.ble_provider.as_ref())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_dnd_mode(
    state: State<'_, Arc<AppRuntimeState>>,
    enabled: bool,
    duration_minutes: Option<u32>,
) -> Result<(), String> {
    state
        .pipeline
        .set_dnd_mode(enabled, duration_minutes, Utc::now())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_all_settings(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<Vec<AppSetting>, String> {
    state
        .settings_repo
        .list_settings()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_setting(
    state: State<'_, Arc<AppRuntimeState>>,
    key: String,
    value: String,
) -> Result<(), String> {
    let existing = state
        .settings_repo
        .get_setting(&key)
        .await
        .map_err(|e| e.to_string())?;
    let data_type = existing
        .map(|s| s.data_type)
        .unwrap_or(SettingDataType::String);
    state
        .settings_repo
        .set_setting(&AppSetting {
            setting_key: key,
            setting_value: value,
            data_type,
            updated_at: Utc::now(),
        })
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn run_network_diagnostics(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<NetworkDiagnostics, String> {
    let info = build_shortcut_setup_info(state.lan_ip, state.bound_addr.port());
    Ok(NetworkDiagnostics {
        lan_ip: state.lan_ip.to_string(),
        port: state.bound_addr.port(),
        server_url: info.server_url,
        mdns_active: state.mdns_active,
        ble_status: state.ble_provider.status(),
        firewall_hint: format!(
            "Ensure Windows Firewall allows Private network TCP port {} and UDP 5353 (mDNS).",
            state.bound_addr.port()
        ),
        heif_wic_available: true,
    })
}

#[tauri::command]
pub async fn copy_text_to_clipboard(
    state: State<'_, Arc<AppRuntimeState>>,
    text: String,
) -> Result<(), String> {
    // Never log `text` because it may contain an OTP or Bearer token.
    state
        .clipboard
        .copy_text(&text)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn send_test_system_notification(
    state: State<'_, Arc<AppRuntimeState>>,
) -> Result<(), String> {
    let payload = DesktopToastPayload {
        log_id: None,
        ancs_uid: 999_999,
        app_display_name: "AirBridge".to_string(),
        title: "Kiểm tra thông báo hệ thống".to_string(),
        message_preview: "Thông báo từ iPhone sẽ hiển thị tại đây.".to_string(),
        extracted_otp: Some("482910".to_string()),
        can_dismiss: false,
        sound_enabled: true,
    };

    state
        .toast_notifier
        .show_notification(payload)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_setup_info_formats_urls_cleanly() {
        let info = build_shortcut_setup_info(Ipv4Addr::new(192, 168, 1, 50), 47832);
        assert_eq!(info.server_url, "http://192.168.1.50:47832");
        assert_eq!(info.mdns_url, "http://airbridge.local:47832");
        assert_eq!(info.health_url, "http://192.168.1.50:47832/api/v1/health");
        assert_eq!(
            info.upload_url,
            "http://192.168.1.50:47832/api/v1/transfer/upload"
        );
        assert_eq!(info.portal_url, "http://192.168.1.50:47832");
    }
}
