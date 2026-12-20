//! User configuration stored in `%APPDATA%\SideDeck\config.json`.

use crate::actions::{Action, MAX_FOLDER_DEPTH, MediaKey, is_valid_leaf};
use crate::error::{AppError, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Default TCP port of the local panel server.
pub const DEFAULT_PORT: u16 = 47130;
/// Default TCP port of the Wi-Fi (TLS) listener.
pub const DEFAULT_LAN_PORT: u16 = 47132;
/// Fixed UDP port of the Wi-Fi discovery (the Android app broadcasts to it).
pub const DISCOVERY_PORT: u16 = 47131;

/// Persistent settings. Unknown fields in the file are ignored; missing ones get defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Port of the local server (127.0.0.1).
    pub port: u16,
    /// Wi-Fi mode: also serve over TLS on the IPv4 addresses of Private networks.
    pub lan_enabled: bool,
    /// TCP port of the TLS listener used in Wi-Fi mode.
    pub lan_port: u16,
    /// Answer UDP discovery requests while Wi-Fi mode is on.
    pub discovery: bool,
    /// Run `adb reverse` automatically for new devices.
    pub adb_auto_reverse: bool,
    /// Open the panel on the device automatically after `adb reverse`.
    pub adb_auto_open: bool,
    /// Which optional sensor sources are read (the native ones are always on).
    pub sensors: SensorsConfig,
    /// Color theme of the tablet panel.
    pub theme: Theme,
    /// Deck pages shown on the panel after the sensor screen.
    pub pages: Vec<Page>,
}

/// Default port of the LibreHardwareMonitor remote web server.
pub const DEFAULT_LHM_PORT: u16 = 8085;

/// Optional third-party sensor sources. SideDeck's own readers (NVML, Windows counters) are
/// always on and need no setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SensorsConfig {
    /// Read CPU temperature/power (and fill gaps) from LibreHardwareMonitor when its remote
    /// web server is enabled. Only `127.0.0.1` is ever contacted.
    pub lhm_enabled: bool,
    /// Port of the LibreHardwareMonitor web server.
    pub lhm_port: u16,
    /// Fill remaining gaps from the MSI Afterburner shared memory.
    pub afterburner_enabled: bool,
    /// Read the FPS from the RivaTuner shared memory.
    pub rtss_enabled: bool,
}

impl Default for SensorsConfig {
    fn default() -> Self {
        Self {
            lhm_enabled: true,
            lhm_port: DEFAULT_LHM_PORT,
            afterburner_enabled: true,
            rtss_enabled: true,
        }
    }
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

/// A button. The device only ever sends the `id`; the `action` never leaves the PC.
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
    /// What pressing the button does; `None` is a no-op. An unreadable action is kept as
    /// [`Action::Invalid`] until the sanitizer drops the button.
    #[serde(
        default,
        deserialize_with = "lenient_action",
        skip_serializing_if = "Option::is_none"
    )]
    pub action: Option<Action>,
}

fn lenient_action<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Action>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.map(|v| serde_json::from_value(v).unwrap_or(Action::Invalid)))
}

/// Largest grid dimension accepted for a page.
const MAX_GRID: u8 = 12;
/// Most pages in one list (top level or inside a folder).
const MAX_PAGES: usize = 32;
/// Longest page name or button label, in characters.
const MAX_NAME_CHARS: usize = 64;
/// Longest button icon (a short text or an emoji), in characters.
const MAX_ICON_CHARS: usize = 16;

impl Default for Config {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            lan_enabled: false,
            lan_port: DEFAULT_LAN_PORT,
            discovery: true,
            adb_auto_reverse: true,
            adb_auto_open: false,
            sensors: SensorsConfig::default(),
            theme: Theme::default(),
            pages: vec![example_page()],
        }
    }
}

fn example_page() -> Page {
    let button = |n: u8, icon: &str, label: &str, color: Option<&str>, action: Action| Button {
        id: format!("example-{n}"),
        label: label.to_owned(),
        icon: Some(icon.to_owned()),
        color: color.map(str::to_owned),
        action: Some(action),
    };
    Page {
        id: "example".to_owned(),
        name: "Example".to_owned(),
        columns: 3,
        rows: 2,
        buttons: vec![
            button(
                1,
                "\u{23EF}",
                "Play/Pause",
                None,
                Action::Media {
                    key: MediaKey::PlayPause,
                },
            ),
            button(
                2,
                "\u{1F507}",
                "Mute",
                Some("#e5484d"),
                Action::Media {
                    key: MediaKey::Mute,
                },
            ),
            button(
                3,
                "\u{2699}",
                "Task Manager",
                Some("#30a46c"),
                Action::Keys {
                    combo: ["ctrl", "shift", "esc"].map(str::to_owned).to_vec(),
                },
            ),
            button(
                4,
                "\u{1F310}",
                "GitHub",
                None,
                Action::Launch {
                    target: "https://github.com/yacoanix/SideDeck".to_owned(),
                    args: Vec::new(),
                    cwd: None,
                },
            ),
        ],
    }
}

fn valid_color(color: &str) -> bool {
    let digits = color.strip_prefix('#').unwrap_or("");
    matches!(digits.len(), 3 | 6) && digits.chars().all(|c| c.is_ascii_hexdigit())
}

/// Walks the pages and nested folder pages depth first.
fn walk_buttons<'a>(pages: &'a [Page], visit: &mut impl FnMut(&'a Button)) {
    for page in pages {
        for button in &page.buttons {
            visit(button);
            if let Some(Action::Folder { pages }) = &button.action {
                walk_buttons(pages, visit);
            }
        }
    }
}

fn collect_page_ids(pages: &[Page], ids: &mut HashSet<String>) {
    for page in pages {
        ids.insert(page.id.clone());
        for button in &page.buttons {
            if let Some(Action::Folder { pages }) = &button.action {
                collect_page_ids(pages, ids);
            }
        }
    }
}

/// Drops pages and buttons that cannot work. Ids are unique across the whole tree. Every fix
/// is recorded in `issues` so the editor can refuse a save instead of silently changing it.
#[derive(Default)]
struct Sanitizer {
    button_ids: HashSet<String>,
    page_ids: HashSet<String>,
    issues: Vec<String>,
}

fn too_long(text: &str, max: usize) -> bool {
    text.chars().count() > max
}

fn truncate(text: &mut String, max: usize) {
    if too_long(text, max) {
        *text = text.chars().take(max).collect();
    }
}

impl Sanitizer {
    fn pages(&mut self, pages: &mut Vec<Page>, depth: usize) {
        if pages.len() > MAX_PAGES {
            self.issues
                .push(format!("too many pages (the limit is {MAX_PAGES})"));
            pages.truncate(MAX_PAGES);
        }
        let mut kept = Vec::with_capacity(pages.len());
        for page in std::mem::take(pages) {
            if page.id.is_empty() || page.id.len() > 64 {
                self.issues
                    .push("a page has an empty or too long id".into());
            } else if !self.page_ids.insert(page.id.clone()) {
                self.issues
                    .push(format!("page \"{}\": duplicate id", page.id));
            } else {
                kept.push(page);
            }
        }
        *pages = kept;
        for page in pages.iter_mut() {
            self.page_fields(page);
            let buttons = std::mem::take(&mut page.buttons);
            page.buttons = buttons
                .into_iter()
                .filter_map(|b| self.button(b, depth))
                .collect();
        }
    }

    fn page_fields(&mut self, page: &mut Page) {
        if !(1..=MAX_GRID).contains(&page.columns) || !(1..=MAX_GRID).contains(&page.rows) {
            self.issues.push(format!(
                "page \"{}\": the grid must be between 1x1 and {MAX_GRID}x{MAX_GRID}",
                page.id
            ));
            page.columns = page.columns.clamp(1, MAX_GRID);
            page.rows = page.rows.clamp(1, MAX_GRID);
        }
        if too_long(&page.name, MAX_NAME_CHARS) {
            self.issues
                .push(format!("page \"{}\": the name is too long", page.id));
            truncate(&mut page.name, MAX_NAME_CHARS);
        }
    }

    fn button(&mut self, mut button: Button, depth: usize) -> Option<Button> {
        if button.id.is_empty() || button.id.len() > 64 {
            return self.reject(&button.id, "empty or too long id");
        }
        if !self.button_ids.insert(button.id.clone()) {
            return self.reject(&button.id, "duplicate id");
        }
        if button.color.as_deref().is_some_and(|c| !valid_color(c)) {
            self.issues.push(format!(
                "button \"{}\": the color must look like #rgb or #rrggbb",
                button.id
            ));
            button.color = None;
        }
        if too_long(&button.label, MAX_NAME_CHARS) {
            self.issues
                .push(format!("button \"{}\": the label is too long", button.id));
            truncate(&mut button.label, MAX_NAME_CHARS);
        }
        if let Some(icon) = &mut button.icon
            && too_long(icon, MAX_ICON_CHARS)
        {
            self.issues
                .push(format!("button \"{}\": the icon is too long", button.id));
            truncate(icon, MAX_ICON_CHARS);
        }
        if let Some(action) = &mut button.action {
            if let Action::Folder { pages } = action {
                if depth >= MAX_FOLDER_DEPTH {
                    return self.reject(&button.id, "folders are nested too deeply");
                }
                self.pages(pages, depth + 1);
                if pages.is_empty() {
                    return self.reject(&button.id, "a folder needs at least one valid page");
                }
            } else if !is_valid_leaf(action) {
                return self.reject(&button.id, "invalid action");
            }
        }
        Some(button)
    }

    /// Records one bad button (the id only, never targets or arguments) and drops it.
    fn reject(&mut self, id: &str, reason: &str) -> Option<Button> {
        eprintln!("sidedeck: button \"{id}\" was ignored: {reason}");
        self.issues.push(format!("button \"{id}\": {reason}"));
        None
    }
}

/// Removes `openPage` buttons whose target page does not exist, noting each in `issues`.
fn drop_dangling_links(pages: &mut [Page], ids: &HashSet<String>, issues: &mut Vec<String>) {
    for page in pages {
        page.buttons.retain_mut(|b| match &mut b.action {
            Some(Action::OpenPage { page_id }) if !ids.contains(page_id.as_str()) => {
                eprintln!(
                    "sidedeck: button \"{}\" links to a missing page and was ignored",
                    b.id
                );
                issues.push(format!("button \"{}\": links to a missing page", b.id));
                false
            }
            Some(Action::Folder { pages }) => {
                drop_dangling_links(pages, ids, issues);
                true
            }
            _ => true,
        });
    }
}

impl Config {
    /// Replaces values that cannot work (privileged or zero port) with the defaults and drops
    /// invalid pages, buttons and actions.
    fn sanitized(self) -> Self {
        self.sanitize().0
    }

    /// Like [`Self::sanitized`], also returning a description of every fix that was needed.
    fn sanitize(mut self) -> (Self, Vec<String>) {
        let mut issues = Vec::new();
        if self.port < 1024 {
            issues.push("the port must be 1024 or higher".to_owned());
            self.port = DEFAULT_PORT;
        }
        if self.lan_port < 1024 || self.lan_port == self.port || self.lan_port == DISCOVERY_PORT {
            issues.push("the Wi-Fi port must be 1024 or higher and unused by SideDeck".to_owned());
            self.lan_port = DEFAULT_LAN_PORT;
        }
        if self.sensors.lhm_port == 0 {
            issues.push("the LibreHardwareMonitor port must be between 1 and 65535".to_owned());
            self.sensors.lhm_port = DEFAULT_LHM_PORT;
        }
        let mut sanitizer = Sanitizer::default();
        sanitizer.pages(&mut self.pages, 0);
        issues.append(&mut sanitizer.issues);
        let mut ids = HashSet::new();
        collect_page_ids(&self.pages, &mut ids);
        drop_dangling_links(&mut self.pages, &ids, &mut issues);
        (self, issues)
    }

    /// Strict validation for configs submitted by the editor: nothing is dropped silently, any
    /// invalid page or button is reported and the config is refused.
    pub fn validated(self) -> Result<Self> {
        let (config, issues) = self.sanitize();
        if issues.is_empty() {
            Ok(config)
        } else {
            Err(AppError::Config(format!(
                "invalid configuration: {}",
                issues.join("; ")
            )))
        }
    }

    /// The button with this id in any page, nested folders included. The only thing a device
    /// may refer to.
    pub fn find_button(&self, id: &str) -> Option<&Button> {
        let mut found = None;
        walk_buttons(&self.pages, &mut |b| {
            if found.is_none() && b.id == id {
                found = Some(b);
            }
        });
        found
    }

    /// Whether a button with this id exists in any page.
    pub fn has_button(&self, id: &str) -> bool {
        self.find_button(id).is_some()
    }

    /// Whether any button controls the microphone (the panel then shows its state).
    pub fn uses_mic(&self) -> bool {
        let mut any = false;
        walk_buttons(&self.pages, &mut |b| {
            any |= matches!(b.action, Some(Action::MicMute { .. }));
        });
        any
    }

    /// The pages as the device sees them: no targets, arguments or key combos, only what is
    /// needed to draw buttons and navigate folders.
    pub fn panel_pages(&self) -> serde_json::Value {
        panel_pages(&self.pages)
    }
}

fn panel_pages(pages: &[Page]) -> serde_json::Value {
    pages
        .iter()
        .map(|p| {
            serde_json::json!({
                "id": p.id,
                "name": p.name,
                "columns": p.columns,
                "rows": p.rows,
                "buttons": p.buttons.iter().map(panel_button).collect::<Vec<_>>(),
            })
        })
        .collect()
}

fn panel_button(b: &Button) -> serde_json::Value {
    let mut v = serde_json::json!({ "id": b.id, "label": b.label });
    if let Some(icon) = &b.icon {
        v["icon"] = icon.clone().into();
    }
    if let Some(color) = &b.color {
        v["color"] = color.clone().into();
    }
    match &b.action {
        Some(Action::Folder { pages }) => {
            v["action"] = serde_json::json!({ "kind": "folder", "pages": panel_pages(pages) });
        }
        Some(Action::OpenPage { page_id }) => {
            v["action"] = serde_json::json!({ "kind": "openPage", "pageId": page_id });
        }
        Some(Action::MicMute { .. }) => v["action"] = serde_json::json!({ "kind": "micMute" }),
        _ => {}
    }
    v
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

/// Writes `config.json` atomically (temp file in the same folder, then rename), so a crash
/// never leaves a half-written config.
pub fn save(dir: &Path, config: &Config) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join("config.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(config)?)?;
    std::fs::rename(&tmp, dir.join("config.json")).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })?;
    Ok(())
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
    fn wifi_defaults_are_off_and_ports_are_checked() {
        let defaults = Config::default();
        assert!(!defaults.lan_enabled && defaults.discovery);
        assert_eq!(defaults.lan_port, DEFAULT_LAN_PORT);
        let dir = temp_dir("config-lan-port");
        std::fs::create_dir_all(&dir).unwrap();
        for bad in [
            r#"{"lanPort": 80}"#,
            r#"{"lanPort": 47130}"#,
            r#"{"lanPort": 47131}"#,
        ] {
            std::fs::write(dir.join("config.json"), bad).unwrap();
            assert_eq!(
                load_or_create(&dir).unwrap().lan_port,
                DEFAULT_LAN_PORT,
                "{bad}"
            );
        }
        std::fs::write(dir.join("config.json"), r#"{"lanPort": 50001}"#).unwrap();
        assert_eq!(load_or_create(&dir).unwrap().lan_port, 50001);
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

    fn load_json(name: &str, json: &str) -> Config {
        let dir = temp_dir(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), json).unwrap();
        let config = load_or_create(&dir).unwrap();
        let _ = std::fs::remove_dir_all(dir);
        config
    }

    #[test]
    fn sensors_default_and_partial_settings() {
        let defaults = load_json("config-sensors-default", "{}");
        assert_eq!(defaults.sensors, SensorsConfig::default());
        assert!(defaults.sensors.lhm_enabled && defaults.sensors.lhm_port == 8085);

        let custom = load_json(
            "config-sensors-custom",
            r#"{"sensors":{"lhmEnabled":false,"lhmPort":0,"rtssEnabled":false}}"#,
        );
        assert!(!custom.sensors.lhm_enabled && !custom.sensors.rtss_enabled);
        assert!(custom.sensors.afterburner_enabled);
        // A zero port cannot work and falls back to the LibreHardwareMonitor default.
        assert_eq!(custom.sensors.lhm_port, DEFAULT_LHM_PORT);
    }

    fn ids(config: &Config) -> Vec<String> {
        config.pages[0]
            .buttons
            .iter()
            .map(|b| b.id.clone())
            .collect()
    }

    #[test]
    fn default_examples_use_every_demo_action() {
        let config = Config::default();
        let kinds: Vec<_> = config.pages[0]
            .buttons
            .iter()
            .map(|b| b.action.clone().unwrap())
            .collect();
        assert!(matches!(
            kinds[0],
            Action::Media {
                key: MediaKey::PlayPause
            }
        ));
        assert!(matches!(
            kinds[1],
            Action::Media {
                key: MediaKey::Mute
            }
        ));
        assert!(matches!(&kinds[2], Action::Keys { combo } if combo == &["ctrl", "shift", "esc"]));
        assert!(
            matches!(&kinds[3], Action::Launch { target, .. } if target.starts_with("https://"))
        );
        // The example config survives its own sanitizer.
        assert_eq!(config.clone().sanitized(), config);
    }

    #[test]
    fn parses_every_action_kind() {
        let config = load_json(
            "config-kinds",
            r#"{"pages":[{"id":"p","name":"P","columns":3,"rows":3,"buttons":[
              {"id":"l","label":"L","action":{"kind":"launch","target":"notepad.exe","args":["a b"],"cwd":"C:\\"}},
              {"id":"k","label":"K","action":{"kind":"keys","combo":["ctrl","alt","delete"]}},
              {"id":"m","label":"M","action":{"kind":"media","key":"next"}},
              {"id":"c","label":"C","action":{"kind":"micMute","mode":"mute"}},
              {"id":"f","label":"F","action":{"kind":"folder","pages":[
                {"id":"fp","name":"FP","columns":2,"rows":2,"buttons":[
                  {"id":"inner","label":"I","action":{"kind":"openPage","pageId":"p"}}]}]}},
              {"id":"o","label":"O","action":{"kind":"openPage","pageId":"fp"}},
              {"id":"n","label":"no action"}]}]}"#,
        );
        assert_eq!(ids(&config), ["l", "k", "m", "c", "f", "o", "n"]);
        assert!(config.has_button("inner"));
        assert!(config.uses_mic());
        assert!(matches!(
            config.find_button("l").unwrap().action,
            Some(Action::Launch { ref args, ref cwd, .. }) if args == &["a b"] && cwd.as_deref() == Some("C:\\")
        ));
        assert!(config.find_button("n").unwrap().action.is_none());
    }

    #[test]
    fn invalid_actions_drop_the_button_only() {
        let config = load_json(
            "config-invalid",
            r#"{"pages":[{"id":"p","name":"P","columns":3,"rows":3,"buttons":[
              {"id":"ok","label":"ok","action":{"kind":"keys","combo":["ctrl","c"]}},
              {"id":"badkey","label":"x","action":{"kind":"keys","combo":["ctrl","nope"]}},
              {"id":"nokeys","label":"x","action":{"kind":"keys","combo":[]}},
              {"id":"file","label":"x","action":{"kind":"launch","target":"file:///C:/x.exe"}},
              {"id":"js","label":"x","action":{"kind":"launch","target":"javascript:alert(1)"}},
              {"id":"urlargs","label":"x","action":{"kind":"launch","target":"https://a.org/","args":["x"]}},
              {"id":"badmedia","label":"x","action":{"kind":"media","key":"explode"}},
              {"id":"badkind","label":"x","action":{"kind":"format","drive":"C"}},
              {"id":"badmode","label":"x","action":{"kind":"micMute","mode":"maybe"}},
              {"id":"dangling","label":"x","action":{"kind":"openPage","pageId":"ghost"}},
              {"id":"emptyfolder","label":"x","action":{"kind":"folder","pages":[]}},
              {"id":"after","label":"after"}]}]}"#,
        );
        assert_eq!(ids(&config), ["ok", "after"]);
    }

    #[test]
    fn ids_are_unique_across_nested_folders() {
        let config = load_json(
            "config-nested-dups",
            r#"{"pages":[
              {"id":"p","name":"P","columns":2,"rows":2,"buttons":[
                {"id":"x","label":"x"},
                {"id":"f","label":"f","action":{"kind":"folder","pages":[
                  {"id":"p","name":"dup page","columns":1,"rows":1,"buttons":[{"id":"y","label":"y"}]},
                  {"id":"q","name":"Q","columns":1,"rows":1,"buttons":[
                    {"id":"x","label":"dup button"},{"id":"z","label":"z"}]}]}}]}]}"#,
        );
        assert!(config.has_button("z"));
        assert!(!config.has_button("y"));
        let Some(Action::Folder { pages }) = &config.find_button("f").unwrap().action else {
            panic!("folder expected");
        };
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].id, "q");
        assert_eq!(pages[0].buttons.len(), 1);
    }

    #[test]
    fn folders_nest_to_a_limited_depth() {
        let mut json = String::from(r#"{"id":"leaf","label":"leaf"}"#);
        for n in (0..6).rev() {
            json = format!(
                r#"{{"id":"f{n}","label":"f","action":{{"kind":"folder","pages":[{{"id":"pg{n}","name":"n","columns":1,"rows":1,"buttons":[{json}]}}]}}}}"#
            );
        }
        let config = load_json(
            "config-depth",
            &format!(
                r#"{{"pages":[{{"id":"root","name":"r","columns":1,"rows":1,"buttons":[{json}]}}]}}"#
            ),
        );
        assert!(config.has_button("f0"));
        assert!(config.has_button("f2"));
        // The folder at depth 3 would exceed the limit, so it and everything inside it go.
        assert!(!config.has_button("f3"));
        assert!(!config.has_button("leaf"));
    }

    #[test]
    fn strict_validation_accepts_the_default_config_unchanged() {
        let config = Config::default();
        assert_eq!(config.clone().validated().unwrap(), config);
    }

    #[test]
    fn strict_validation_reports_every_fix() {
        let config: Config = serde_json::from_str(
            r##"{"port":80,"pages":[
              {"id":"a","name":"A","columns":0,"rows":2,"buttons":[
                {"id":"c","label":"C","color":"red"},
                {"id":"c","label":"dup"}]},
              {"id":"a","name":"dup page","columns":1,"rows":1,"buttons":[]}]}"##,
        )
        .unwrap();
        let message = config.validated().unwrap_err().to_string();
        for needle in [
            "port",
            "grid must be",
            "the color must look like",
            "duplicate id",
        ] {
            assert!(message.contains(needle), "{needle}: {message}");
        }
    }

    #[test]
    fn save_replaces_the_file_and_leaves_no_temp_file() {
        let dir = temp_dir("config-save");
        let mut config = load_or_create(&dir).unwrap();
        config.adb_auto_open = true;
        save(&dir, &config).unwrap();
        assert!(load_or_create(&dir).unwrap().adb_auto_open);
        assert!(!dir.join("config.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn panel_layout_hides_everything_executable() {
        let config = load_json(
            "config-panel-view",
            r#"{"pages":[{"id":"p","name":"P","columns":2,"rows":2,"buttons":[
              {"id":"l","label":"L","action":{"kind":"launch","target":"secret.exe","args":["--token"]}},
              {"id":"k","label":"K","action":{"kind":"keys","combo":["ctrl","c"]}},
              {"id":"c","label":"C","action":{"kind":"micMute","mode":"toggle"}},
              {"id":"f","label":"F","action":{"kind":"folder","pages":[
                {"id":"fp","name":"FP","columns":1,"rows":1,"buttons":[
                  {"id":"m","label":"M","action":{"kind":"media","key":"mute"}}]}]}}]}]}"#,
        );
        let text = config.panel_pages().to_string();
        for secret in ["secret.exe", "--token", "ctrl", "toggle", "mute\""] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert!(text.contains(r#""kind":"micMute""#));
        assert!(text.contains(r#""kind":"folder""#));
        assert!(text.contains(r#""id":"m""#));
    }
}
