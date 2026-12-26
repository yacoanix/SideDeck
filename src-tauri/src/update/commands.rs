//! Commands of the updater. None takes a URL, path, version or argument.

use super::{CheckOutcome, InstallOutcome, Progress, UpdateStatus, Updates};
use crate::error::Result;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

/// Whether this build can update and what the last check found.
#[tauri::command]
pub fn update_status(app: AppHandle) -> UpdateStatus {
    super::status(&app)
}

/// Looks for a newer release now; a found one is offered again even after "Later".
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<CheckOutcome> {
    app.state::<Updates>().set_dismissed(false);
    super::check(&app).await
}

/// Hides the offer until a newer version shows up or the app starts again.
#[tauri::command]
pub fn dismiss_update(app: AppHandle) {
    app.state::<Updates>().set_dismissed(true);
}

/// Downloads, verifies and runs the installer of the newest release (Windows asks for
/// permission), then closes the app; the installer starts it again.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    on_progress: Channel<Progress>,
) -> Result<InstallOutcome> {
    super::install(&app, on_progress).await
}
