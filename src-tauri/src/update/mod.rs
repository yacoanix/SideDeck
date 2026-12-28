//! In-app updates of the PC app: look for a newer release, download it, verify its minisign
//! signature and run its installer.
//!
//! Everything happens in Rust. The webview gets no updater permission and chooses no URL, path,
//! version or argument, and nothing here is reachable from the panel server. While the configured
//! public key is not a real one, and in development builds, no request is ever made.

pub mod commands;
mod installer;

use crate::error::{AppError, Result};
use crate::state::{AppState, lock};
use crate::tray;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Event sent to the editor when [`UpdateStatus`] changes.
pub const EVENT_UPDATE: &str = "update-changed";
/// The first check waits, so that it never competes with the startup work.
const STARTUP_DELAY: Duration = Duration::from_secs(5);
/// The app lives in the tray for days: look again once a day.
const CHECK_PERIOD: Duration = Duration::from_secs(24 * 60 * 60);
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Bytes between two progress reports.
const PROGRESS_STEP: u64 = 128 * 1024;

/// What the editor shows about updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// This build can update itself.
    pub supported: bool,
    pub current_version: String,
    /// The newer version found by the last check.
    pub version: Option<String>,
    /// The user chose "Later" for that version.
    pub dismissed: bool,
    /// A download or installer launch is running.
    pub installing: bool,
}

/// How a manual check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CheckOutcome {
    Unavailable,
    UpToDate,
    Available,
}

/// How "install the update" ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallOutcome {
    /// The installer is running; the app is closing and it will start it again.
    Restarting,
    /// The Windows permission prompt was declined. Nothing changed.
    Declined,
    UpToDate,
    Unavailable,
}

/// Download progress, in bytes.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
}

#[derive(Debug, Default)]
struct Inner {
    found: Option<String>,
    dismissed: bool,
    installing: bool,
}

/// Update state, kept in Rust so it outlives the editor window.
#[derive(Debug)]
pub struct Updates {
    supported: bool,
    inner: Mutex<Inner>,
}

/// Held while an install runs; only one runs at a time.
struct Installing<'a>(&'a Updates);

impl Drop for Installing<'_> {
    fn drop(&mut self) {
        lock(&self.0.inner).installing = false;
    }
}

impl Updates {
    fn new(supported: bool) -> Self {
        Self {
            supported,
            inner: Mutex::default(),
        }
    }

    fn status(&self, current_version: &str) -> UpdateStatus {
        let inner = lock(&self.inner);
        UpdateStatus {
            supported: self.supported,
            current_version: current_version.to_owned(),
            version: inner.found.clone(),
            dismissed: inner.dismissed,
            installing: inner.installing,
        }
    }

    /// Records the result of a check. A version not seen before is offered even after "Later".
    fn record(&self, found: Option<String>) {
        let mut inner = lock(&self.inner);
        if inner.found != found {
            inner.dismissed = false;
        }
        inner.found = found;
    }

    fn set_dismissed(&self, dismissed: bool) {
        lock(&self.inner).dismissed = dismissed;
    }

    fn begin_install(&self) -> Option<Installing<'_>> {
        let mut inner = lock(&self.inner);
        if inner.installing {
            return None;
        }
        inner.installing = true;
        drop(inner);
        Some(Installing(self))
    }
}

/// Whether `pubkey`, the value in `tauri.conf.json` (base64 of a minisign `.pub` file), is a real
/// key and not the placeholder.
fn usable_key(pubkey: &str) -> bool {
    STANDARD
        .decode(pubkey.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .is_some_and(|text| minisign_verify::PublicKey::decode(&text).is_ok())
}

fn build_can_update(development: bool, pubkey: Option<&str>) -> bool {
    !development && pubkey.is_some_and(usable_key)
}

fn failed(e: impl std::fmt::Display) -> AppError {
    AppError::Update(e.to_string())
}

fn status(app: &AppHandle) -> UpdateStatus {
    let version = app.package_info().version.to_string();
    app.state::<Updates>().status(&version)
}

fn publish(app: &AppHandle) {
    let _ = app.emit(EVENT_UPDATE, status(app));
}

/// Asks the feed for a release newer than this one. The request carries nothing about the user.
async fn find(app: &AppHandle) -> Result<Option<Update>> {
    app.updater_builder()
        .timeout(CHECK_TIMEOUT)
        // Also for the download and every redirect.
        .configure_client(|client| client.https_only(true))
        .build()
        .map_err(failed)?
        .check()
        .await
        .map_err(failed)
}

/// Stores what a check found and offers it in the tray and in an open editor.
fn record(app: &AppHandle, found: Option<String>) {
    tray::set_update(app, found.as_deref());
    app.state::<Updates>().record(found);
    publish(app);
}

async fn check(app: &AppHandle) -> Result<CheckOutcome> {
    if !app.state::<Updates>().supported {
        return Ok(CheckOutcome::Unavailable);
    }
    let found = find(app).await?.map(|update| update.version);
    let outcome = if found.is_some() {
        CheckOutcome::Available
    } else {
        CheckOutcome::UpToDate
    };
    record(app, found);
    Ok(outcome)
}

async fn install(app: &AppHandle, progress: Channel<Progress>) -> Result<InstallOutcome> {
    let updates = app.state::<Updates>();
    if !updates.supported {
        return Ok(InstallOutcome::Unavailable);
    }
    let guard = updates
        .begin_install()
        .ok_or_else(|| failed("an update is already being installed"))?;
    publish(app);
    let outcome = download_and_launch(app, progress).await;
    drop(guard);
    publish(app);
    if matches!(outcome, Ok(InstallOutcome::Restarting)) {
        // The installer replaces our files: leave so they are not locked. Edits made while it
        // downloaded are stored first.
        crate::tray::quit(app);
    }
    outcome
}

async fn download_and_launch(
    app: &AppHandle,
    progress: Channel<Progress>,
) -> Result<InstallOutcome> {
    let Some(mut update) = find(app).await? else {
        record(app, None);
        return Ok(InstallOutcome::UpToDate);
    };
    update.timeout = Some(DOWNLOAD_TIMEOUT);
    let mut downloaded = 0;
    let mut reported = 0;
    // `download` verifies the minisign signature before it returns the bytes.
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                if downloaded - reported >= PROGRESS_STEP || Some(downloaded) == total {
                    reported = downloaded;
                    let _ = progress.send(Progress { downloaded, total });
                }
            },
            || {},
        )
        .await
        .map_err(failed)?;
    tauri::async_runtime::spawn_blocking(move || {
        // Verified again, this time what is on disk, behind the lock that protects it.
        let staged = installer::Staged::new(&std::env::temp_dir(), &bytes, |on_disk| {
            update.verify(on_disk).map_err(failed)
        })?;
        Ok(match staged.run(installer::launch)? {
            installer::Launch::Started => InstallOutcome::Restarting,
            installer::Launch::Declined => InstallOutcome::Declined,
        })
    })
    .await
    .map_err(failed)?
}

/// Sets up the state and, in builds that can update, the periodic check.
pub fn setup(app: &AppHandle) {
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(|key| key.as_str());
    let supported = build_can_update(cfg!(debug_assertions) || tauri::is_dev(), pubkey);
    app.manage(Updates::new(supported));
    if !supported {
        return;
    }
    installer::remove_leftovers(&std::env::temp_dir());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_DELAY).await;
        loop {
            if app.state::<Arc<AppState>>().config().check_updates
                && let Err(e) = check(&app).await
            {
                eprintln!("sidedeck: {e}");
            }
            tokio::time::sleep(CHECK_PERIOD).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// The public key of the `minisign-verify` documentation, wrapped as Tauri configures it.
    fn published_key() -> String {
        STANDARD.encode(
            "untrusted comment: minisign public key\n\
             RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3\n",
        )
    }

    fn config(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn only_a_real_public_key_turns_the_updater_on() {
        assert!(build_can_update(false, Some(&published_key())));
        assert!(!build_can_update(true, Some(&published_key())));
        assert!(!build_can_update(false, None));
        for key in [
            "",
            "REPLACE_WITH_MINISIGN_PUBLIC_KEY_BEFORE_ENABLING_THE_UPDATER",
            "bm90IGEga2V5",
        ] {
            assert!(!build_can_update(false, Some(key)), "{key}");
        }
    }

    #[test]
    fn the_configuration_keeps_every_updater_guard() {
        let tauri = config(include_str!("../../tauri.conf.json"));
        let updater = tauri["plugins"]["updater"].as_object().unwrap();
        assert_eq!(updater["requireSignedVersion"], true);
        for key in updater.keys() {
            assert!(
                !key.starts_with("dangerous") && key != "allowDowngrades",
                "{key}"
            );
        }
        for endpoint in updater["endpoints"].as_array().unwrap() {
            assert!(endpoint.as_str().unwrap().starts_with("https://"));
        }
    }

    #[test]
    fn the_webview_has_no_updater_permission() {
        let capability = config(include_str!("../../capabilities/default.json"));
        assert_eq!(
            capability["permissions"],
            serde_json::json!(["core:default"])
        );
    }

    #[test]
    fn later_hides_a_version_until_a_newer_one_shows_up() {
        let updates = Updates::new(true);
        updates.record(Some("1.0.0".into()));
        updates.set_dismissed(true);
        updates.record(Some("1.0.0".into()));
        assert!(updates.status("0.9.0").dismissed);
        updates.record(Some("1.1.0".into()));
        let status = updates.status("0.9.0");
        assert!(!status.dismissed);
        assert_eq!(status.version.as_deref(), Some("1.1.0"));
    }

    #[test]
    fn only_one_install_runs_at_a_time() {
        let updates = Updates::new(true);
        let first = updates.begin_install().unwrap();
        assert!(updates.status("0").installing);
        assert!(updates.begin_install().is_none());
        drop(first);
        assert!(!updates.status("0").installing);
        assert!(updates.begin_install().is_some());
    }
}
