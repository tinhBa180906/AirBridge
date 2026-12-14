//! AirBridge Tauri v2 Desktop Composition Root.

pub mod commands;
pub mod lifecycle;
pub mod runtime;
pub mod tray;

use std::sync::Arc;

use tauri::{Manager, RunEvent};

use crate::runtime::AppRuntimeState;

/// Initializes and runs the AirBridge Tauri v2 application.
pub fn run() {
    let runtime_state = match tauri::async_runtime::block_on(AppRuntimeState::initialize()) {
        Ok(state) => state,
        Err(err) => {
            eprintln!("AirBridge failed to initialize runtime: {err}");
            std::process::exit(1);
        }
    };

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(runtime_state)
        .setup(|app| {
            let handle = app.handle().clone();
            tray::setup_tray_and_hotkeys(&handle)?;
            let state = app.state::<Arc<AppRuntimeState>>().inner().clone();
            tauri::async_runtime::spawn(async move {
                state.start_background_orchestrators(handle).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::start_pairing_session,
            commands::get_paired_devices,
            commands::revoke_device,
            commands::get_shortcut_setup_info,
            commands::send_files_to_phone,
            commands::send_clipboard_image_to_phone,
            commands::cancel_transfer,
            commands::get_transfer_history,
            commands::open_file_in_explorer,
            commands::copy_history_image_to_clipboard,
            commands::get_ble_status,
            commands::trigger_ble_reconnect,
            commands::get_notification_rules,
            commands::upsert_notification_rule,
            commands::get_recent_notifications,
            commands::dismiss_notification,
            commands::set_dnd_mode,
            commands::get_all_settings,
            commands::update_setting,
            commands::run_network_diagnostics,
            commands::copy_text_to_clipboard,
            commands::send_test_system_notification,
        ])
        .build(tauri::generate_context!());

    let app = match app {
        Ok(a) => a,
        Err(err) => {
            eprintln!("AirBridge Tauri build error: {err}");
            std::process::exit(1);
        }
    };

    app.run(|_app_handle, event| {
        if let RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                // Keep 24/7 Rust daemon & System Tray alive when the last WebView2 window is destroyed.
                api.prevent_exit();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn tauri_config_starts_with_zero_windows_and_icons_exist() {
        let conf_str = include_str!("../tauri.conf.json");
        let conf: serde_json::Value = serde_json::from_str(conf_str).unwrap();
        let windows = conf["app"]["windows"].as_array().unwrap();
        assert!(
            windows.is_empty(),
            "tauri.conf.json must start with app.windows = [] for <= 25 MB idle RAM"
        );

        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        for rel in [
            "icons/32x32.png",
            "icons/128x128.png",
            "icons/icon.png",
            "icons/icon.ico",
        ] {
            assert!(manifest_dir.join(rel).exists(), "missing icon {rel}");
        }
    }
}
