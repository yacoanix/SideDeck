//! Backup commands. Only the editor window may call them, and file paths always come from the
//! native dialogs, never from the webview.

use super::{Preview, Reason, Session, parse, read_capped};
use crate::config::Config;
use crate::error::{AppError, Result};
use crate::state::AppState;
use crate::tray;
use serde::Serialize;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use tauri::{AppHandle, State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder};

/// Result of choosing a file to import.
#[derive(Debug, Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum Choice {
    Cancelled,
    Ready {
        preview: Preview,
    },
    Refused {
        reason: Reason,
        detail: Option<String>,
    },
}

fn editor_only(window: &WebviewWindow) -> Result<()> {
    if window.label() == tray::EDITOR_LABEL {
        Ok(())
    } else {
        Err(AppError::Input("only the editor may use backups".into()))
    }
}

async fn blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|e| AppError::Input(format!("backup task failed: {e}")))?
}

fn dialog(app: &AppHandle) -> FileDialogBuilder<tauri::Wry> {
    app.dialog().file().add_filter("SideDeck backup", &["json"])
}

/// Today in local time, as `YYYY-MM-DD`.
#[cfg(windows)]
fn today() -> String {
    // SAFETY: GetLocalTime has no preconditions and returns a plain struct.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

#[cfg(not(windows))]
fn today() -> String {
    "export".to_owned()
}

/// Writes through a temporary file beside the target, so a failure never leaves half a file
/// over an older backup.
fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let mut file = std::fs::File::create_new(&tmp)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| {
            drop(file);
            std::fs::rename(&tmp, path)
        });
    Ok(written.inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?)
}

/// Saves the backup where the user says; `false` when cancelled.
#[tauri::command]
pub async fn export_backup(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<bool> {
    editor_only(&window)?;
    let state = state.inner().clone();
    blocking(move || {
        let picked = dialog(&app)
            .set_file_name(format!("sidedeck-backup-{}.json", today()))
            .blocking_save_file()
            .and_then(|p| p.into_path().ok());
        let Some(path) = picked else {
            return Ok(false);
        };
        write_file(&path, &super::export(&state.data_dir, &state.config())?)?;
        Ok(true)
    })
    .await
}

/// Lets the user pick a backup and returns what it holds. Nothing is applied.
#[tauri::command]
pub async fn choose_backup(
    window: WebviewWindow,
    app: AppHandle,
    session: State<'_, Arc<Session>>,
) -> Result<Choice> {
    editor_only(&window)?;
    let session = session.inner().clone();
    blocking(move || {
        session.cancel();
        let picked = dialog(&app)
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok());
        let Some(path) = picked else {
            return Ok(Choice::Cancelled);
        };
        Ok(match parse(&read_capped(&path)?) {
            Ok(imported) => Choice::Ready {
                preview: session.hold(imported)?,
            },
            Err(refusal) => Choice::Refused {
                reason: refusal.reason,
                detail: refusal.detail,
            },
        })
    })
    .await
}

/// Forgets the previewed backup.
#[tauri::command]
pub fn cancel_import(window: WebviewWindow, session: State<'_, Arc<Session>>) -> Result<()> {
    editor_only(&window)?;
    session.cancel();
    Ok(())
}

/// Applies the previewed backup.
#[tauri::command]
pub async fn apply_import(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    session: State<'_, Arc<Session>>,
    id: String,
) -> Result<Config> {
    editor_only(&window)?;
    let (state, session) = (state.inner().clone(), session.inner().clone());
    blocking(move || super::apply(&state, &session, &id)).await
}

#[tauri::command]
pub fn can_undo_import(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    session: State<'_, Arc<Session>>,
) -> Result<bool> {
    editor_only(&window)?;
    Ok(super::can_undo(&state, &session))
}

#[tauri::command]
pub async fn undo_import(
    window: WebviewWindow,
    state: State<'_, Arc<AppState>>,
    session: State<'_, Arc<Session>>,
) -> Result<Config> {
    editor_only(&window)?;
    let (state, session) = (state.inner().clone(), session.inner().clone());
    blocking(move || super::undo(&state, &session)).await
}
