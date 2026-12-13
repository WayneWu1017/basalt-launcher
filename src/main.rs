// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ipc;

use std::sync::atomic::Ordering;

use basalt_launcher::app::frame_key_script;
use basalt_launcher::i18n::pick;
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
        // Must be the first plugin. A second launch (for example a double click on the shortcut while the
        // window is hidden in the tray) brings the running window back instead of starting another launcher
        // that would fight the first one for the port.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_control(app)))
        .manage(ipc::AppState::new())
        .invoke_handler(tauri::generate_handler![
            ipc::get_settings,
            ipc::save_settings,
            ipc::ui_language,
            ipc::key_status,
            ipc::generate_key,
            ipc::set_key,
            ipc::reveal_key,
            ipc::run_checks,
            ipc::detect_tailscale,
            ipc::start,
            ipc::stop,
            ipc::status,
            ipc::read_log,
            ipc::check_updates,
            ipc::start_update,
            ipc::update_status,
            ipc::dismiss_news,
            ipc::open_link,
            ipc::detect_basalt,
            ipc::pick_folder,
            ipc::list_configs,
            ipc::config_models,
            ipc::model_library,
            ipc::start_download,
            ipc::download_status,
            ipc::cancel_download,
            ipc::check_versions,
            ipc::delete_info,
            ipc::delete_model,
            ipc::model_options,
            ipc::set_model_options,
        ])
        .setup(|app| {
            // The language and the minimise switch come from the saved settings, before anything is drawn.
            let state = app.state::<ipc::AppState>();
            if let Ok(settings) = state.load_settings() {
                basalt_launcher::i18n::set_current(ipc::resolved_lang(&settings));
                state.minimize_to_tray.store(settings.minimize_to_tray, Ordering::Relaxed);
            }

            WebviewWindowBuilder::new(app, "control", WebviewUrl::App("index.html".into()))
                .title(pick("Basalt 啟動器", "Basalt Launcher"))
                .initialization_script_for_all_frames(frame_key_script())
                .disable_drag_drop_handler()
                .inner_size(1200.0, 900.0)
                .min_inner_size(520.0, 480.0)
                .build()?;

            let show = MenuItem::with_id(app, "show", pick("顯示", "Show"), true, None::<&str>)?;
            let exit = MenuItem::with_id(
                app,
                "quit",
                pick("結束（並停止 Basalt）", "Quit (and stop Basalt)"),
                true,
                None::<&str>,
            )?;
            let menu = Menu::with_items(app, &[&show, &exit])?;
            let mut tray = TrayIconBuilder::new()
                .tooltip(pick("Basalt 啟動器", "Basalt Launcher"))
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
            let icon = tray.build(app)?;
            state.set_tray(ipc::TrayParts { icon, show, quit: exit });
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "control" {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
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
                // Minimising hides the window in the tray instead of leaving a taskbar button.
                WindowEvent::Resized(_) => {
                    let state = window.state::<ipc::AppState>();
                    if state.minimize_to_tray.load(Ordering::Relaxed) && window.is_minimized().unwrap_or(false) {
                        let _ = window.hide();
                    }
                }
                _ => {}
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
