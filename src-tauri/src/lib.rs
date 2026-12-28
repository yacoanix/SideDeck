//! SideDeck desktop app: tray, editor window and the local panel server.

pub mod actions;
pub mod adb;
pub mod assets;
pub mod autopage;
pub mod backup;
pub mod commands;
pub mod config;
#[cfg(debug_assertions)]
mod devpair;
pub mod editor;
pub mod error;
pub mod images;
pub mod lan;
pub mod layout;
pub mod presence;
pub mod security;
pub mod sensors;
pub mod server;
pub mod session;
pub mod state;
pub mod tray;
pub mod update;

use security::devices::DeviceStore;
use state::AppState;
use std::sync::Arc;
use tauri::Manager;

/// Starts the Tauri application.
///
/// # Panics
/// Panics if the Tauri runtime fails to start.
pub fn run() {
    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch focuses the running instance.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let app = app.clone();
            tauri::async_runtime::spawn_blocking(move || tray::open_editor(&app, false));
        }))
        .plugin(tauri_plugin_dialog::init())
        // Driven from Rust only: the webview gets no updater permission.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![tray::MINIMIZED_ARG]),
        ))
        .setup(|app| {
            let dir = config::data_dir();
            let config = config::load_or_create(&dir)?;
            let devices = DeviceStore::open(dir.join("devices.json"))?;
            let (sensors_cfg_tx, sensors_cfg_rx) =
                tokio::sync::watch::channel(config.sensors.clone());
            let (foreground_tx, foreground_rx) = tokio::sync::watch::channel(None);
            let sensors = sensors::spawn_sampler(sensors_cfg_rx, foreground_tx);
            let state = AppState::new(
                dir,
                config,
                sensors_cfg_tx,
                devices,
                sensors,
                Arc::new(actions::win::WinExecutor::default()),
                session::spawn_lock_monitor(),
            );
            editor::collect_images(&state);
            // Create the certificate once, before both listeners need it; a failure is reported
            // by the server task (it retries) and shown in the status.
            let _ = state.tls_identity();
            tauri::async_runtime::spawn(server::run(state.clone()));
            tauri::async_runtime::spawn(autopage::run(state.clone(), foreground_rx));
            tauri::async_runtime::spawn(lan::run(state.clone()));
            tauri::async_runtime::spawn(adb::run_monitor(state.clone()));
            #[cfg(debug_assertions)]
            devpair::run_from_env(&state);
            app.manage(state);
            app.manage(Arc::new(backup::Session::default()));
            tray::setup(app.handle())?;
            update::setup(app.handle());
            if !tray::started_minimized() {
                tray::open_editor(app.handle(), false);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::install_pawnio,
            commands::open_releases_page,
            commands::new_pairing_code,
            commands::get_config,
            commands::save_config,
            commands::set_lan,
            commands::list_devices,
            commands::revoke_device,
            commands::rename_device,
            commands::key_names,
            commands::validate_keys,
            commands::sensor_catalog,
            commands::reset_default_page,
            commands::close_editor,
            commands::get_autostart,
            commands::set_autostart,
            commands::take_pairing_request,
            commands::pick_path,
            commands::import_image_file,
            commands::import_exe_icon,
            commands::import_pack_icon,
            commands::icon_pack,
            commands::get_image,
            commands::list_programs,
            commands::list_audio_outputs,
            update::commands::update_status,
            update::commands::check_for_update,
            update::commands::dismiss_update,
            update::commands::install_update,
            backup::commands::export_backup,
            backup::commands::choose_backup,
            backup::commands::cancel_import,
            backup::commands::apply_import,
            backup::commands::can_undo_import,
            backup::commands::undo_import,
        ])
        .build(tauri::generate_context!())
        .expect("error while building SideDeck");
    app.run(|_app, event| {
        // Closing the editor destroys its window; the tray keeps the app alive. Only an
        // explicit `app.exit()` (the tray's Quit) carries an exit code.
        if let tauri::RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}
