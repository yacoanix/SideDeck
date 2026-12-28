//! State shared by the Tauri commands, the HTTP/WebSocket server and the background tasks.

use crate::actions::Executor;
use crate::actions::macros::MacroRuns;
use crate::config::{Config, SensorsConfig};
use crate::error::Result;
use crate::lan::LanStatus;
use crate::lan::tls::{self, TlsIdentity};
use crate::presence::Presence;
use crate::security::devices::DeviceStore;
use crate::security::pairing::Pairing;
use crate::sensors::Snapshot;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Semaphore, watch};

/// Maximum simultaneous WebSocket clients (the server is meant for one or two devices).
pub const MAX_WS_CLIENTS: usize = 8;

/// Connected Android device as seen by `adb devices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdbDevice {
    pub serial: String,
    /// `device`, `unauthorized`, `offline`, ...
    pub state: String,
    /// `adb reverse` was applied for this device.
    pub reversed: bool,
}

/// Runtime facts shown in the status window.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub server_running: bool,
    pub server_error: Option<String>,
    pub adb_available: bool,
    pub adb_devices: Vec<AdbDevice>,
    pub lan: LanStatus,
}

/// Everything the server and commands need, shared behind an `Arc`.
pub struct AppState {
    /// Folder holding `config.json` and `devices.json`.
    pub data_dir: PathBuf,
    /// The live config. The editor replaces it on save; connected panels subscribe to it.
    pub config_tx: watch::Sender<Arc<Config>>,
    /// Serializes config saves (write + publish).
    pub save_lock: Mutex<()>,
    /// Sensor source settings, followed by the sampler thread.
    pub sensors_cfg_tx: watch::Sender<SensorsConfig>,
    /// Bumped whenever a device is revoked so open connections re-check their token at once.
    pub devices_rev: watch::Sender<u64>,
    /// Id of the page the program in front asks for (see [`crate::autopage`]).
    pub auto_page: watch::Sender<Option<String>>,
    pub pairing: Mutex<Pairing>,
    pub devices: Mutex<DeviceStore>,
    /// Devices with a live connection, for the editor.
    pub presence: Presence,
    pub sensors: watch::Receiver<Option<Arc<Snapshot>>>,
    pub runtime: Mutex<RuntimeStatus>,
    pub ws_slots: Arc<Semaphore>,
    /// Runs button actions (a fake in tests).
    pub executor: Arc<dyn Executor>,
    /// Macros running right now, so one button never runs twice at once.
    pub macros: MacroRuns,
    /// `true` while the Windows session is locked (the panel screen goes off).
    pub locked: watch::Receiver<bool>,
    /// The self-signed TLS identity shared by the USB and the Wi-Fi listeners; loaded on first use.
    identity: OnceLock<TlsIdentity>,
}

impl AppState {
    /// The TLS identity when it was already loaded (never touches the disk).
    pub fn loaded_identity(&self) -> Option<TlsIdentity> {
        self.identity.get().cloned()
    }

    /// The TLS identity (certificate and fingerprint), created in the data folder when missing.
    /// Blocking file access: call it from a blocking context or at startup.
    pub fn tls_identity(&self) -> Result<TlsIdentity> {
        if let Some(identity) = self.identity.get() {
            return Ok(identity.clone());
        }
        let loaded = tls::load_or_create(&self.data_dir)?;
        Ok(self.identity.get_or_init(|| loaded).clone())
    }

    /// The config currently in force.
    pub fn config(&self) -> Arc<Config> {
        self.config_tx.borrow().clone()
    }

    /// Builds the shared state.
    pub fn new(
        data_dir: PathBuf,
        config: Config,
        sensors_cfg_tx: watch::Sender<SensorsConfig>,
        devices: DeviceStore,
        sensors: watch::Receiver<Option<Arc<Snapshot>>>,
        executor: Arc<dyn Executor>,
        locked: watch::Receiver<bool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            config_tx: watch::channel(Arc::new(config)).0,
            save_lock: Mutex::new(()),
            sensors_cfg_tx,
            devices_rev: watch::channel(0).0,
            auto_page: watch::channel(None).0,
            pairing: Mutex::new(Pairing::default()),
            devices: Mutex::new(devices),
            presence: Presence::default(),
            sensors,
            runtime: Mutex::new(RuntimeStatus::default()),
            ws_slots: Arc::new(Semaphore::new(MAX_WS_CLIENTS)),
            executor,
            macros: MacroRuns::default(),
            locked,
            identity: OnceLock::new(),
        })
    }
}

/// Locks a mutex, recovering the data if another thread panicked while holding it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Current Unix time in seconds.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
