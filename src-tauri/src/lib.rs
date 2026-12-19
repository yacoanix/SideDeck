//! SideDeck desktop app: tray, editor window and (later) the panel server.

/// Starts the Tauri application.
///
/// # Panics
/// Panics if the Tauri runtime fails to start.
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("error while running SideDeck");
}
