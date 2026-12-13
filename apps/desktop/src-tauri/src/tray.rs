//! System Tray menu and Global Hotkey (`Ctrl+Shift+Alt+V`) registration.

use std::sync::Arc;

use chrono::Utc;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

use crate::lifecycle::open_or_focus_main_window;
use crate::runtime::AppRuntimeState;

const ID_OPEN_DASHBOARD: &str = "open_dashboard";
const ID_SEND_CLIPBOARD: &str = "send_clipboard";
const ID_TOGGLE_DND: &str = "toggle_dnd";
const ID_QUIT: &str = "quit";

/// Initializes the 24/7 System Tray icon/menu and registers `Ctrl+Shift+Alt+V`.
pub fn setup_tray_and_hotkeys(app: &AppHandle) -> Result<(), String> {
    let open_item = MenuItem::with_id(
        app,
        ID_OPEN_DASHBOARD,
        "Mở AirBridge Dashboard",
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let clip_item = MenuItem::with_id(
        app,
        ID_SEND_CLIPBOARD,
        "Gửi ảnh từ Clipboard sang iPhone",
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let dnd_item = MenuItem::with_id(
        app,
        ID_TOGGLE_DND,
        "Bật / Tắt Không làm phiền (DND)",
        true,
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let quit_item = MenuItem::with_id(app, ID_QUIT, "Thoát AirBridge", true, None::<&str>)
        .map_err(|e| e.to_string())?;

    let menu = Menu::with_items(app, &[&open_item, &clip_item, &dnd_item, &quit_item])
        .map_err(|e| e.to_string())?;

    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("AirBridge")
        .on_menu_event(|app_handle, event| match event.id().as_ref() {
            ID_OPEN_DASHBOARD => {
                let _ = open_or_focus_main_window(app_handle);
            }
            ID_SEND_CLIPBOARD => {
                let app_c = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app_c.state::<Arc<AppRuntimeState>>();
                    if let Err(err) = state.send_clipboard_image_to_phone(&app_c).await {
                        tracing::warn!(error = %err, "tray clipboard send failed");
                    }
                });
            }
            ID_TOGGLE_DND => {
                let app_c = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app_c.state::<Arc<AppRuntimeState>>();
                    let now = Utc::now();
                    if let Ok(active) = state.pipeline.is_dnd_active(now).await {
                        let _ = state.pipeline.set_dnd_mode(!active, None, now).await;
                    }
                });
            }
            ID_QUIT => {
                let app_c = app_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app_c.state::<Arc<AppRuntimeState>>();
                    state.shutdown().await;
                    app_c.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = open_or_focus_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        builder = builder.icon(icon);
    }

    builder.build(app).map_err(|e| e.to_string())?;

    if let Err(err) =
        app.global_shortcut()
            .on_shortcut("Ctrl+Shift+Alt+V", |app_handle, _shortcut, event| {
                if event.state() == ShortcutState::Pressed {
                    let app_c = app_handle.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_c.state::<Arc<AppRuntimeState>>();
                        if let Err(e) = state.send_clipboard_image_to_phone(&app_c).await {
                            tracing::warn!(error = %e, "hotkey clipboard send failed");
                        }
                    });
                }
            })
    {
        tracing::warn!(error = %err, "failed to register global shortcut Ctrl+Shift+Alt+V");
    }

    Ok(())
}
