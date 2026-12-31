pub mod activity;
pub mod app;
pub mod archive;
pub mod archive_ring;
pub mod audio_stream;
pub mod capture;
pub mod commands;
pub mod config;
pub mod dedup;
pub mod hotkey;
pub mod hotkey_logic;
pub mod injection;
pub mod logger;
pub mod permissions;
pub mod platform_mac;
pub mod resampler;
pub mod state;
pub mod strategy;
pub mod tray;
pub mod ws;

use std::sync::Arc;

use tauri::{Manager, RunEvent, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as AutostartExt};

use crate::app::{spawn_background_tasks, AppState};
use crate::config::ClientConfig;

pub fn run() -> tauri::Result<()> {
    let cfg_path = crate::config::config_path();
    let outcome = crate::config::load_or_create(&cfg_path);
    let _ = crate::logger::init(&crate::config::log_dir(), &outcome.config.logging.level);
    if let Some(warning) = &outcome.warning {
        crate::logger::warn("config.warning", warning.clone());
    }
    let cfg: ClientConfig = outcome.config.clone();
    let created = outcome.created;
    let warning = outcome.warning.clone();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("settings") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            crate::commands::get_ui_state,
            crate::commands::get_config,
            crate::commands::save_config,
            crate::commands::select_self,
            crate::commands::select_auto,
            crate::commands::set_language,
            crate::commands::set_voice_commands,
            crate::commands::check_server,
            crate::commands::list_capture_devices,
            crate::commands::test_microphone,
            crate::commands::begin_hotkey_capture,
            crate::commands::get_permission_status,
            crate::commands::request_permission,
            crate::commands::open_permission_settings,
            crate::commands::get_recent_events,
            crate::commands::open_logs,
            crate::commands::quit_app,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            app.set_activation_policy(if cfg.ui.show_in_dock {
                tauri::ActivationPolicy::Regular
            } else {
                tauri::ActivationPolicy::Accessory
            });
            let autolaunch = app.autolaunch();
            match autolaunch.is_enabled() {
                Ok(current) if current != cfg.ui.launch_at_login => {
                    let result = if cfg.ui.launch_at_login {
                        autolaunch.enable()
                    } else {
                        autolaunch.disable()
                    };
                    if let Err(err) = result {
                        crate::logger::warn("autostart.sync", format!("error={err}"));
                    }
                }
                Err(err) => crate::logger::warn("autostart.check", format!("error={err}")),
                _ => {}
            }
            let tray = match crate::tray::build_tray(&handle, &cfg) {
                Ok(handles) => Some(handles),
                Err(err) => {
                    crate::logger::warn("tray.build", format!("error={err}"));
                    None
                }
            };
            let (state, receivers) =
                AppState::new(handle.clone(), cfg_path.clone(), cfg.clone(), tray);
            app.manage(state.clone());
            spawn_background_tasks(state.clone(), receivers);
            state.emit_state_now();
            if created || warning.is_some() {
                if let Some(window) = app.get_webview_window("settings") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            if let Some(warning) = warning {
                let state_clone = state.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    state_clone.emit_toast(&warning);
                });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "settings" || window.label() == "hud" {
                    api.prevent_close();
                    let _ = window.hide();
                    if window.label() == "settings" {
                        if let Some(state) = window.app_handle().try_state::<Arc<AppState>>() {
                            let cfg = state.config_snapshot();
                            if !cfg.ui.show_in_dock {
                                let _ = window
                                    .app_handle()
                                    .set_activation_policy(tauri::ActivationPolicy::Accessory);
                            }
                        }
                    }
                }
            }
        })
        .build(tauri::generate_context!())?;

    app.run(|app, event| match event {
        RunEvent::Reopen { .. } => crate::app::handle_reopen(app),
        RunEvent::ExitRequested { api, code, .. } => {
            if code.is_none() {
                api.prevent_exit();
                let handle = app.clone();
                let state = app.try_state::<Arc<AppState>>().map(|s| s.inner().clone());
                tauri::async_runtime::spawn(async move {
                    if let Some(state) = state {
                        state.shutdown().await;
                    }
                    handle.exit(0);
                });
            }
        }
        RunEvent::Exit => crate::logger::info("app.exit", "процесс завершён"),
        _ => {}
    });
    Ok(())
}
