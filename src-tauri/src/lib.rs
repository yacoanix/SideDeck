//! SideDeck desktop app: tray, editor window and the local panel server.

pub mod adb;
pub mod assets;
pub mod commands;
pub mod config;
pub mod error;
pub mod security;
pub mod sensors;
pub mod server;
pub mod state;

use security::devices::DeviceStore;
use state::AppState;
use tauri::Manager;

/// Starts the Tauri application.
///
/// # Panics
/// Panics if the Tauri runtime fails to start.
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = config::data_dir();
            let config = config::load_or_create(&dir)?;
            let devices = DeviceStore::open(dir.join("devices.json"))?;
            let state = AppState::new(config, devices, sensors::spawn_sampler());
            tauri::async_runtime::spawn(server::run(state.clone()));
            tauri::async_runtime::spawn(adb::run_monitor(state.clone()));
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::new_pairing_code
        ])
        .run(tauri::generate_context!())
        .expect("error while running SideDeck");
}
