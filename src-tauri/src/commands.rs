//! Tauri commands exposed to the editor window.

use crate::actions::sound::AudioDevice;
use crate::config::{Config, Page};
use crate::editor::{self, DeviceInfo, KeyCheck};
use crate::error::{AppError, Result};
use crate::images;
use crate::lan::LanStatus;
use crate::security::pair_tag;
use crate::security::qr::{self, QrMatrix};
use crate::sensors::Sources;
use crate::sensors::catalog::SensorInfo;
use crate::sensors::setup::{self, PawnIoOutcome, PawnIoState};
use crate::state::{AdbDevice, AppState, lock};
use crate::tray::{self, TrayState};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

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
    /// CPU temperature and power are experimental on Intel.
    pub intel_cpu: bool,
    /// PawnIO as installed, compared with the bundled version.
    pub pawn_io: PawnIoState,
    /// Wi-Fi mode: switches, listening addresses and the certificate fingerprint.
    pub lan: LanStatus,
    pub lan_port: u16,
    pub discovery: bool,
}

/// A freshly issued pairing code.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCode {
    pub code: String,
    /// Four characters derived from the code and the certificate; typed on the tablet together
    /// with the code so it can authenticate this PC before sending the code.
    pub tag: String,
    pub expires_in_secs: u64,
    /// The pairing QR, for USB and, while Wi-Fi mode serves, for the network too.
    pub qr: Option<QrMatrix>,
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
        intel_cpu: crate::sensors::service::intel_cpu(),
        pawn_io: setup::pawnio_state(),
        lan: runtime.lan,
        lan_port: state.config().lan_port,
        discovery: state.config().discovery,
    })
}

/// Runs the bundled PawnIO setup through the Windows permission prompt, or opens PawnIO's site.
#[tauri::command]
pub async fn install_pawnio() -> Result<PawnIoOutcome> {
    tauri::async_runtime::spawn_blocking(setup::install_pawnio)
        .await
        .map_err(std::io::Error::other)?
        .map_err(AppError::from)
}

/// Opens the page with the latest installer, which brings the sensor service.
#[tauri::command]
pub fn open_releases_page() -> Result<()> {
    Ok(setup::open_releases_page()?)
}

/// Issues a new six-digit pairing code that expires in two minutes.
#[tauri::command]
pub fn new_pairing_code(state: State<'_, Arc<AppState>>) -> Result<PairingCode> {
    let issued = issue_pairing_code(&state)?;
    #[cfg(debug_assertions)]
    crate::devpair::announce("editor", &issued);
    let (mut code, fingerprint) = issued;
    let listening = lock(&state.runtime).lan.listening.clone();
    let config = state.config();
    code.qr = qr::for_listeners(
        &code.code,
        &fingerprint,
        config.port,
        config.lan_port,
        &listening,
        &crate::lan::discovery::pc_name(),
    );
    Ok(code)
}

/// Generates a pairing code through the one real code path (expiry and lockout included).
/// Also returns the certificate fingerprint it was tagged with.
pub(crate) fn issue_pairing_code(state: &AppState) -> Result<(PairingCode, [u8; 32])> {
    let fingerprint = state.tls_identity()?.fingerprint;
    let (code, ttl) = lock(&state.pairing).new_code(Instant::now());
    let issued = PairingCode {
        tag: pair_tag(&code, &fingerprint),
        code,
        expires_in_secs: ttl.as_secs(),
        qr: None,
    };
    Ok((issued, fingerprint))
}

/// The config currently in force.
#[tauri::command]
pub fn get_config(state: State<'_, Arc<AppState>>) -> Config {
    editor::get_config(&state)
}

/// Validates, stores and live-pushes a config edited in the window.
#[tauri::command]
pub fn save_config(state: State<'_, Arc<AppState>>, config: Config) -> Result<Config> {
    editor::save_config(&state, config)
}

/// Turns the Wi-Fi mode (TLS on Private networks) and its discovery on or off.
#[tauri::command]
pub fn set_lan(state: State<'_, Arc<AppState>>, enabled: bool, discovery: bool) -> Result<Config> {
    editor::set_lan(&state, enabled, discovery)
}

/// Paired devices: name, dates and how each is connected. Never token hashes.
#[tauri::command]
pub fn list_devices(state: State<'_, Arc<AppState>>) -> Vec<DeviceInfo> {
    editor::list_devices(&state)
}

/// Revokes a paired device and disconnects it.
#[tauri::command]
pub fn revoke_device(state: State<'_, Arc<AppState>>, id: String) -> Result<bool> {
    editor::revoke_device(&state, &id)
}

/// Renames a paired device. Only the editor window may ask.
#[tauri::command]
pub fn rename_device(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<AppState>>,
    id: String,
    name: String,
) -> Result<()> {
    if window.label() != tray::EDITOR_LABEL {
        return Err(AppError::Input("only the editor may rename devices".into()));
    }
    editor::rename_device(&state, &id, &name)
}

/// Names the key table accepts, for the combo builder.
#[tauri::command]
pub fn key_names() -> Vec<String> {
    crate::actions::keys::key_names()
}

/// Checks a combo against the executor's key table.
#[tauri::command]
pub fn validate_keys(combo: Vec<String>) -> KeyCheck {
    editor::validate_keys(&combo)
}

/// Every sensor an indicator may use, with unit, range and whether it is delivered yet.
#[tauri::command]
pub fn sensor_catalog() -> &'static [SensorInfo] {
    crate::sensors::catalog::SENSORS
}

/// A fresh default "Sensors" page. Nothing is saved: the editor swaps it into its draft, so the
/// user can still discard the change.
#[tauri::command]
pub fn reset_default_page() -> Page {
    crate::config::sensors_page()
}

/// Closes the editor window once its page has stored what was pending (see `tray`).
#[tauri::command]
pub fn close_editor(window: tauri::WebviewWindow) {
    if window.label() == tray::EDITOR_LABEL {
        tray::editor_stored(&window);
    }
}

/// Whether SideDeck starts with Windows.
#[tauri::command]
pub fn get_autostart(app: AppHandle) -> bool {
    tray::autostart_enabled(&app)
}

/// Turns the start-with-Windows entry (`HKCU\...\Run`) on or off.
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool> {
    tray::set_autostart(&app, enabled)
}

/// Whether the tray asked for a pairing code while the editor was closed (read once).
#[tauri::command]
pub fn take_pairing_request(tray: State<'_, TrayState>) -> bool {
    tray.take_pending_pairing()
}

/// Lets the user pick a file or folder with the native dialog and returns only its path.
/// The path is just text for the form; nothing is read or executed here.
#[tauri::command]
pub async fn pick_path(app: AppHandle, folder: bool) -> Result<Option<String>> {
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file();
        if folder {
            dialog.blocking_pick_folder()
        } else {
            dialog.blocking_pick_file()
        }
    })
    .await
    .map_err(|e| AppError::Input(format!("dialog failed: {e}")))?;
    Ok(picked
        .and_then(|p| p.into_path().ok())
        .map(|p| p.to_string_lossy().into_owned()))
}

/// Executable names (no paths, titles or ids) of the programs with a visible window, to pick
/// the programs of a page rule. Only the editor window may ask.
#[tauri::command]
pub async fn list_programs(window: tauri::WebviewWindow) -> Result<Vec<String>> {
    if window.label() != tray::EDITOR_LABEL {
        return Err(AppError::Input("only the editor may list programs".into()));
    }
    tauri::async_runtime::spawn_blocking(crate::autopage::open_programs)
        .await
        .map_err(|e| AppError::Input(format!("listing programs failed: {e}")))
}

/// The output devices connected now (id and name), to set up a sound button. Only the editor
/// window may ask.
#[tauri::command]
pub async fn list_audio_outputs(window: tauri::WebviewWindow) -> Result<Vec<AudioDevice>> {
    if window.label() != tray::EDITOR_LABEL {
        return Err(AppError::Input(
            "only the editor may list audio devices".into(),
        ));
    }
    tauri::async_runtime::spawn_blocking(crate::actions::win::list_audio_outputs)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| AppError::Input("the audio devices cannot be listed".into()))
}

/// Runs blocking image work away from the async runtime.
async fn image_task<T: Send + 'static>(
    task: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| AppError::Input(format!("image task failed: {e}")))?
}

/// Lets the user pick a picture with the native dialog, converts and stores it, and returns its
/// id (`None` when cancelled). The path never comes from the webview.
#[tauri::command]
pub async fn import_image_file(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<String>> {
    let dir = state.data_dir.clone();
    image_task(move || {
        let picked = app
            .dialog()
            .file()
            .add_filter(
                "PNG, JPG, WebP, GIF, SVG",
                &["png", "jpg", "jpeg", "webp", "gif", "svg"],
            )
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok());
        let Some(path) = picked else {
            return Ok(None);
        };
        let png = images::process(&images::read_input(&path)?)?;
        images::store(&dir, &png).map(Some)
    })
    .await
}

/// Stores the icon of a local `.exe` and returns its id.
#[tauri::command]
pub async fn import_exe_icon(state: State<'_, Arc<AppState>>, path: String) -> Result<String> {
    let dir = state.data_dir.clone();
    image_task(move || images::store(&dir, &images::exe::icon_png(&path)?)).await
}

/// Stores a bundled pack icon drawn in `color` and returns its id.
#[tauri::command]
pub async fn import_pack_icon(
    state: State<'_, Arc<AppState>>,
    name: String,
    color: String,
) -> Result<String> {
    let dir = state.data_dir.clone();
    image_task(move || images::store(&dir, &images::pack::render(&name, &color)?)).await
}

/// The bundled icon pack, for the picker.
#[tauri::command]
pub fn icon_pack() -> &'static [images::pack::PackIcon] {
    images::pack::icons()
}

/// A stored picture as base64 PNG, for the editor previews.
#[tauri::command]
pub async fn get_image(state: State<'_, Arc<AppState>>, id: String) -> Result<Option<String>> {
    let dir = state.data_dir.clone();
    image_task(move || Ok(images::load(&dir, &id).map(|png| STANDARD.encode(&png)))).await
}
