// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ipc;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

fn show_control(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("control") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn quit(app: &tauri::AppHandle) {
    // Ending Basalt first matters more than the window closing smoothly; stop() is bounded to a few seconds.
    app.state::<ipc::AppState>().supervisor.stop();
    app.exit(0);
}

fn main() {
    let app = tauri::Builder::default()
        .manage(ipc::AppState::new())
        .invoke_handler(tauri::generate_handler![
            ipc::get_settings,
            ipc::save_settings,
            ipc::key_status,
            ipc::generate_key,
            ipc::set_key,
            ipc::reveal_key,
            ipc::run_checks,
            ipc::detect_tailscale,
            ipc::start,
            ipc::stop,
            ipc::status,
            ipc::open_status,
            ipc::detect_basalt,
            ipc::pick_folder,
            ipc::list_configs,
        ])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "control", WebviewUrl::App("index.html".into()))
                .title("Basalt 啟動器")
                .inner_size(800.0, 920.0)
                .min_inner_size(520.0, 480.0)
                .build()?;

            let show = MenuItem::with_id(app, "show", "顯示", true, None::<&str>)?;
            let exit = MenuItem::with_id(app, "quit", "結束（並停止 Basalt）", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &exit])?;
            let mut tray = TrayIconBuilder::new()
                .tooltip("Basalt 啟動器")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_control(app),
                    "quit" => quit(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                        show_control(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "control" {
                return;
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<ipc::AppState>();
                // Default is to stop Basalt and quit; the setting can keep it running in the tray.
                let stops = state.load_settings().map(|s| s.close_stops_basalt).unwrap_or(true);
                if stops {
                    quit(window.app_handle());
                } else {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building the application");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Whatever way the app ends, do not leave basalt.exe behind.
            app.state::<ipc::AppState>().supervisor.stop();
        }
    });
}
