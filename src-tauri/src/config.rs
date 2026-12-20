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
    /// Color theme of the tablet panel.
    pub theme: Theme,
    /// Deck pages shown on the panel after the sensor screen.
    pub pages: Vec<Page>,
}

/// Color theme of the panel (CSS variables on the device).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    /// Phosphor green on black.
    Terminal,
    /// Neutral dark with an amber accent.
    #[default]
    Dark,
}

/// A grid of buttons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub name: String,
    pub columns: u8,
    pub rows: u8,
    pub buttons: Vec<Button>,
}

/// A button as shown on the panel. Actions arrive in a later phase; the device only ever sends
/// the `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Button {
    /// Unique across all pages.
    pub id: String,
    pub label: String,
    /// Short text or emoji drawn above the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// `#rgb` or `#rrggbb` accent color of the button.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Largest grid dimension accepted for a page.
const MAX_GRID: u8 = 12;

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            lan_enabled: false,
            adb_auto_reverse: true,
            adb_auto_open: false,
            theme: Theme::default(),
            pages: vec![example_page()],
        }
    }
}

fn example_page() -> Page {
    let button = |n: u8, icon: &str, color: Option<&str>| Button {
        id: format!("example-{n}"),
        label: format!("Button {n}"),
        icon: Some(icon.to_owned()),
        color: color.map(str::to_owned),
    };
    Page {
        id: "example".to_owned(),
        name: "Example".to_owned(),
        columns: 3,
        rows: 2,
        buttons: vec![
            button(1, "1", None),
            button(2, "2", Some("#e5484d")),
            button(3, "3", Some("#30a46c")),
            button(4, "4", None),
        ],
    }
}

fn valid_color(color: &str) -> bool {
    let digits = color.strip_prefix('#').unwrap_or("");
    matches!(digits.len(), 3 | 6) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

impl Config {
    /// Replaces values that cannot work (privileged or zero port) with the defaults.
    fn sanitized(mut self) -> Self {
        if self.port < 1024 {
            self.port = DEFAULT_PORT;
        }
        let mut seen = std::collections::HashSet::new();
        for page in &mut self.pages {
            page.columns = page.columns.clamp(1, MAX_GRID);
            page.rows = page.rows.clamp(1, MAX_GRID);
            // Button ids must be unique across pages: drop duplicates and empty ids.
            page.buttons
                .retain(|b| !b.id.is_empty() && b.id.len() <= 64 && seen.insert(b.id.clone()));
            for button in &mut page.buttons {
                if button.color.as_deref().is_some_and(|c| !valid_color(c)) {
                    button.color = None;
                }
            }
        }
        self
    }

    /// Whether a button with this id exists in any page. The only thing a device may refer to.
    pub fn has_button(&self, id: &str) -> bool {
        self.pages
            .iter()
            .any(|p| p.buttons.iter().any(|b| b.id == id))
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
    fn default_has_example_page_and_dark_theme() {
        let config = Config::default();
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.pages.len(), 1);
        assert!(config.has_button("example-1"));
        assert!(!config.has_button("nope"));
    }

    #[test]
    fn pages_are_sanitized() {
        let dir = temp_dir("config-pages");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.json"),
            r##"{"theme":"terminal","pages":[
              {"id":"a","name":"A","columns":0,"rows":99,"buttons":[
                {"id":"x","label":"X","color":"red"},
                {"id":"y","label":"Y","color":"#abc"},
                {"id":"","label":"empty"}]},
              {"id":"b","name":"B","columns":2,"rows":2,"buttons":[{"id":"x","label":"dup"}]}]}"##,
        )
        .unwrap();
        let config = load_or_create(&dir).unwrap();
        assert_eq!(config.theme, Theme::Terminal);
        assert_eq!((config.pages[0].columns, config.pages[0].rows), (1, 12));
        assert_eq!(config.pages[0].buttons.len(), 2);
        assert_eq!(config.pages[0].buttons[0].color, None);
        assert_eq!(config.pages[0].buttons[1].color.as_deref(), Some("#abc"));
        assert!(config.pages[1].buttons.is_empty());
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
