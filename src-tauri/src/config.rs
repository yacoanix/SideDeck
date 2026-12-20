//! User configuration stored in `%APPDATA%\SideDeck\config.json`.

use crate::error::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Default TCP port of the local panel server.
pub const DEFAULT_PORT: u16 = 47130;

/// Persistent settings. Unknown fields in the file are ignored; missing ones get defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Port of the local server (127.0.0.1).
    pub port: u16,
    /// Reserved for the Wi-Fi mode; the server stays on localhost until TLS pinning lands.
    pub lan_enabled: bool,
    /// Run `adb reverse` automatically for new devices.
    pub adb_auto_reverse: bool,
    /// Open the panel on the device automatically after `adb reverse`.
    pub adb_auto_open: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            lan_enabled: false,
            adb_auto_reverse: true,
            adb_auto_open: false,
        }
    }
}

impl Config {
    /// Replaces values that cannot work (privileged or zero port) with the defaults.
    fn sanitized(mut self) -> Self {
        if self.port < 1024 {
            self.port = DEFAULT_PORT;
        }
        self
    }
}

/// Returns `%APPDATA%\SideDeck`, falling back to a local `SideDeck` folder when unset.
pub fn data_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("SideDeck"))
        .unwrap_or_else(|| PathBuf::from("SideDeck"))
}

/// Loads `config.json` from `dir`, creating it with defaults when missing.
///
/// A corrupt file is left untouched on disk and defaults are used for this run.
pub fn load_or_create(dir: &Path) -> Result<Config> {
    let path = dir.join("config.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(serde_json::from_str::<Config>(&text)
            .unwrap_or_default()
            .sanitized()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir)?;
            let config = Config::default();
            std::fs::write(&path, serde_json::to_string_pretty(&config)?)?;
            Ok(config)
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sidedeck-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn creates_defaults_when_missing() {
        let dir = temp_dir("config-create");
        let config = load_or_create(&dir).unwrap();
        assert_eq!(config, Config::default());
        assert!(dir.join("config.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn tolerates_unknown_and_missing_fields() {
        let dir = temp_dir("config-unknown");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.json"),
            r#"{"port": 50000, "futureOption": true}"#,
        )
        .unwrap();
        let config = load_or_create(&dir).unwrap();
        assert_eq!(config.port, 50000);
        assert!(config.adb_auto_reverse);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_falls_back_without_overwriting() {
        let dir = temp_dir("config-corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), "not json").unwrap();
        assert_eq!(load_or_create(&dir).unwrap(), Config::default());
        assert_eq!(
            std::fs::read_to_string(dir.join("config.json")).unwrap(),
            "not json"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn privileged_port_is_replaced() {
        let dir = temp_dir("config-port");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), r#"{"port": 80}"#).unwrap();
        assert_eq!(load_or_create(&dir).unwrap().port, DEFAULT_PORT);
        let _ = std::fs::remove_dir_all(dir);
    }
}
