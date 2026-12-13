//! Low-RAM lazy WebView2 window creation and full destruction on close (ADR-02).

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// Lazily creates or focuses the `"main"` Dashboard WebView2 window.
///
/// Closing the window destroys the WebView2 instance (`window.destroy()`)
/// rather than hiding it, keeping idle background RAM <= 25 MB.
pub fn open_or_focus_main_window(app: &AppHandle) -> Result<(), String> {
    if let Some(existing) = app.get_webview_window("main") {
        let _ = existing.show();
        let _ = existing.unminimize();
        existing.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }

    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("AirBridge")
        .inner_size(1040.0, 720.0)
        .min_inner_size(860.0, 600.0)
        .center()
        .build()
        .map_err(|e| e.to_string())?;

    let win_clone = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = win_clone.destroy();
        }
    });

    Ok(())
}
