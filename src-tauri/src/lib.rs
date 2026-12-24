mod system;
mod touchpad;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

#[tauri::command]
fn set_settings(config: touchpad::Config) {
    if let Ok(mut current) = touchpad::CONFIG.lock() {
        *current = config;
    }
}

fn open_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be first: a second launch just opens the running app.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| open_window(app)))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--hidden"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            if std::env::args().any(|a| a == "--hidden") {
                if let Some(window) = app.get_webview_window("main") {
                    window.hide()?;
                }
            }
            let open = MenuItem::with_id(app, "open", "Open GoodTouch", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("GoodTouch")
                .menu(&Menu::with_items(app, &[&open, &quit])?)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => open_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, .. } = event {
                        open_window(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            // Transparent, click-through window near the bottom of the screen.
            let mut osd = WebviewWindowBuilder::new(app, "osd", WebviewUrl::App("index.html".into()))
                .inner_size(260.0, 64.0)
                .transparent(true)
                .decorations(false)
                .shadow(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                .focused(false);
            if let Some(m) = app.primary_monitor()? {
                let size = m.size().to_logical::<f64>(m.scale_factor());
                osd = osd.position((size.width - 260.0) / 2.0, size.height - 150.0);
            }
            osd.build()?.set_ignore_cursor_events(true)?;

            let handle = app.handle().clone();
            let _ = system::ON_BRIGHTNESS.set(Box::new(move |level| {
                let _ = handle.emit("brightness", level);
            }));

            let handle = app.handle().clone();
            touchpad::start(move |fingers| {
                let _ = handle.emit("fingers", fingers);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window hides it to the tray.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![set_settings])
        .run(tauri::generate_context!())
        .expect("error while running GoodTouch");
}