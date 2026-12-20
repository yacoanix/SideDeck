//! Tauri commands exposed to the editor window.

use crate::error::Result;
use crate::sensors::Sources;
use crate::state::{AdbDevice, AppState, lock};
use serde::Serialize;
use std::sync::Arc;
use std::time::Instant;
use tauri::State;

/// Overview shown in the provisional status window.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub port: u16,
    pub server_running: bool,
    pub server_error: Option<String>,
    pub adb_available: bool,
    pub adb_devices: Vec<AdbDevice>,
    pub paired_devices: usize,
    pub pairing_code_active: bool,
    pub sources: Sources,
}

/// A freshly issued pairing code.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    pub expires_in_secs: u64,
}

/// Returns the current server, adb, pairing and sensor-source status.
#[tauri::command]
pub fn get_status(state: State<'_, Arc<AppState>>) -> Result<Status> {
    let runtime = lock(&state.runtime).clone();
    let sources = state
        .sensors
        .borrow()
        .as_ref()
        .map(|s| s.sources.clone())
        .unwrap_or_default();
    Ok(Status {
        port: state.config().port,
        server_running: runtime.server_running,
        server_error: runtime.server_error,
        adb_available: runtime.adb_available,
        adb_devices: runtime.adb_devices,
        paired_devices: lock(&state.devices).list().len(),
        pairing_code_active: lock(&state.pairing).has_active_code(Instant::now()),
        sources,
    })
}

/// Issues a new six-digit pairing code that expires in two minutes.
#[tauri::command]
pub fn new_pairing_code(state: State<'_, Arc<AppState>>) -> Result<PairingCode> {
    let (code, ttl) = lock(&state.pairing).new_code(Instant::now());
    Ok(PairingCode {
        code,
        expires_in_secs: ttl.as_secs(),
    })
}
