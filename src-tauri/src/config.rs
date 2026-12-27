//! User configuration stored in `%APPDATA%\SideDeck\config.json`.

use crate::actions::{Action, MAX_FOLDER_DEPTH, MediaKey, is_valid_leaf};
use crate::error::{AppError, Result};
use crate::images;
use crate::layout::{
    Indicator, IndicatorStyle, Load, LoadMode, MAX_ELEMENTS_PER_PAGE, Orientation, Rect,
    lenient_indicators, valid_color,
};
use crate::sensors::catalog::SensorId;
use crate::state::unix_now;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Default TCP port of the local panel server.
pub const DEFAULT_PORT: u16 = 47130;
/// Default TCP port of the Wi-Fi (TLS) listener.
pub const DEFAULT_LAN_PORT: u16 = 47132;
/// Fixed UDP port of the Wi-Fi discovery (the Android app broadcasts to it).
pub const DISCOVERY_PORT: u16 = 47131;

/// Persistent settings. Unknown fields in the file are ignored; missing ones get defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Look for a newer SideDeck at startup and once a day.
    pub check_updates: bool,
    /// Run `adb reverse` automatically for new devices.
    pub adb_auto_reverse: bool,
    /// Wake a newly connected device and open the app on it after `adb reverse` (see `adb.rs`).
    pub adb_auto_open: bool,
    /// Which optional sensor sources are read (the native ones are always on).
    pub sensors: SensorsConfig,
    /// Color theme of the tablet panel.
    pub theme: Theme,
    /// How the panel animates value changes (display only).
    pub animation: Animation,
    /// Let the panel change page with the program in front (does nothing without page rules).
    pub auto_pages: bool,
    /// Backlight level of the device while it shows SideDeck, in percent
    /// ([`MIN_BRIGHTNESS`] to 100). Absent: the device's own brightness.
    #[serde(
        deserialize_with = "lenient_brightness",
        skip_serializing_if = "Option::is_none"
    )]
    pub panel_brightness: Option<u8>,
    /// Pages shown on the panel, in order.
    pub pages: Vec<Page>,
    /// Version of the config layout. Files written before the editable panel have none (0) and
    /// get the default sensors page once, on load; a page the user deletes later stays deleted.
    #[serde(default)]
    pub schema_version: u32,
}

/// Lowest fixed brightness: the panel must never become unreadable.
pub const MIN_BRIGHTNESS: u8 = 10;

/// Anything that is not a small whole number reads as 0, which validation refuses (on save) or
/// drops (on load), so a damaged field never costs the rest of the file.
fn lenient_brightness<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<u8>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok()).unwrap_or(0)))
}

/// Current [`Config::schema_version`].
pub const SCHEMA_VERSION: u32 = 1;
/// Id of the default sensors page.
pub const SENSORS_PAGE_ID: &str = "sensors";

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
}

impl Default for SensorsConfig {
    fn default() -> Self {
        Self {
            lhm_enabled: true,
            lhm_port: DEFAULT_LHM_PORT,
            afterburner_enabled: true,
        }
    }
}

/// Look of the tablet panel: CSS and dial faces on the device (`panel/themes.css`, `faces.js`).
/// An unknown or retired name in the file (the old "terminal") reads as the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    /// Sports car cluster.
    Sport,
    /// 1960s car, dimmed for the night.
    Classic,
    /// 1960s car with ivory dials.
    ClassicDay,
    /// Aircraft instruments.
    Aviation,
    /// Amplifier VU meters.
    Hifi,
    /// Race dashboard.
    Racing,
    /// Oscilloscope tubes.
    Scope,
    /// Colour vector monitor.
    Crt,
    /// Neutral dark with an amber accent.
    #[default]
    #[serde(other)]
    Dark,
}

/// How the tablet panel animates value changes. It only changes how the panel draws: the PC
/// sends this word and nothing else about it. An unknown value in the file reads as the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Animation {
    /// Short ease-out transitions and rolling numbers at 15 fps.
    Smooth,
    /// No transitions, numbers jump.
    Off,
    /// Linear 1 s transitions and rolling numbers (30 fps).
    #[default]
    #[serde(other)]
    Continuous,
}

/// Default grid of a page that does not say its size.
const DEFAULT_COLUMNS: u8 = 12;
const DEFAULT_ROWS: u8 = 6;

fn default_columns() -> u8 {
    DEFAULT_COLUMNS
}

fn default_rows() -> u8 {
    DEFAULT_ROWS
}

/// A grid of buttons and display-only indicators.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub id: String,
    pub name: String,
    #[serde(default = "default_columns")]
    pub columns: u8,
    #[serde(default = "default_rows")]
    pub rows: u8,
    #[serde(default)]
    pub buttons: Vec<Button>,
    /// Read-only sensor displays. Absent in files written before the editable panel.
    #[serde(default, deserialize_with = "lenient_indicators")]
    pub indicators: Vec<Indicator>,
    /// When the panel shows this page by itself. Top-level pages only; never sent to a device.
    #[serde(
        default,
        deserialize_with = "lenient_auto_show",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_show: Option<AutoShow>,
}

/// Programs that bring a page to the panel while they are in front.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AutoShow {
    /// Executable file names such as `obs64.exe`, matched ignoring case.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<String>,
    /// Any program taken for a game.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub games: bool,
}

/// An unreadable rule is no rule: it must not cost the user the rest of the file.
fn lenient_auto_show<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<AutoShow>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(d)?;
    Ok(value.and_then(|v| serde_json::from_value(v).ok()))
}

/// Most program names in one page rule.
const MAX_PROGRAMS: usize = 10;
/// Longest program name, in characters.
const MAX_PROGRAM_CHARS: usize = 128;

/// A bare executable file name: no folder, drive or wildcard.
fn valid_program(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.len() > ".exe".len()
        && lower.ends_with(".exe")
        && name.trim() == name
        && !too_long(name, MAX_PROGRAM_CHARS)
        && !name
            .chars()
            .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

/// A button. The device only ever sends the `id`; the `action` never leaves the PC.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Button {
    /// Unique across all pages.
    pub id: String,
    pub label: String,
    /// Short text or emoji drawn above the label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Id of a stored picture (see [`crate::images`]), drawn instead of the icon. Never a path.
    #[serde(
        default,
        deserialize_with = "lenient_image",
        skip_serializing_if = "Option::is_none"
    )]
    pub image: Option<String>,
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
    /// The panel asks for a second tap before sending the press.
    #[serde(
        default,
        deserialize_with = "lenient_confirm",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub confirm: bool,
    /// Grid position and size in cells. All four or none: without them the button sits in the
    /// next free cell by index, one cell big.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<u8>,
}

impl Button {
    /// Whether the panel must ask for a second tap before sending the press.
    fn needs_confirm(&self) -> bool {
        match &self.action {
            Some(action) if action.is_navigation() => false,
            Some(action) => self.confirm || action.always_confirms(),
            None => self.confirm,
        }
    }

    /// The explicit placement, when all four values are given.
    fn placement(&self) -> Option<Rect> {
        Some(Rect {
            x: self.x?,
            y: self.y?,
            w: self.w?,
            h: self.h?,
        })
    }

    fn partly_placed(&self) -> bool {
        let set = [self.x, self.y, self.w, self.h].map(|v| v.is_some());
        set.contains(&true) && set.contains(&false)
    }
}

/// Anything that is not a string reads as an invalid id, so a damaged field never loses the
/// button (the sanitizer removes it).
fn lenient_image<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    Ok(match Option::<serde_json::Value>::deserialize(d)? {
        None => None,
        Some(serde_json::Value::String(id)) => Some(id),
        Some(_) => Some(String::new()),
    })
}

/// A damaged value asks for confirmation: the cautious reading.
fn lenient_confirm<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(true))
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
            check_updates: true,
            adb_auto_reverse: true,
            adb_auto_open: false,
            sensors: SensorsConfig::default(),
            theme: Theme::default(),
            animation: Animation::default(),
            auto_pages: true,
            panel_brightness: None,
            pages: vec![sensors_page(), example_page()],
            schema_version: SCHEMA_VERSION,
        }
    }
}

fn example_page() -> Page {
    let button = |n: u8, icon: &str, label: &str, color: Option<&str>, action: Action| Button {
        id: format!("example-{n}"),
        label: label.to_owned(),
        icon: Some(icon.to_owned()),
        image: None,
        color: color.map(str::to_owned),
        action: Some(action),
        confirm: false,
        x: None,
        y: None,
        w: None,
        h: None,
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
        indicators: Vec::new(),
        auto_show: None,
    }
}

/// The default "Sensors" page (12x6): GPU and CPU dials with the FPS counter between them, the
/// GPU limit badges, per-thread CPU load, six readouts, and the RAM and VRAM bars.
pub fn sensors_page() -> Page {
    use IndicatorStyle::{Bar, Cores, Limits, Needle, Number, Text};
    let info = |s: SensorId| s.info();
    let base = |id: &str, style, sensor: SensorId, (x, y, w, h): (u8, u8, u8, u8), label: &str| {
        let i = info(sensor);
        Indicator {
            id: format!("sensors-{id}"),
            style,
            x,
            y,
            w,
            h,
            sensor,
            label: label.to_owned(),
            unit: i.unit.to_owned(),
            min: i.min,
            max: i.max,
            warn_from: None,
            red_from: None,
            color: None,
            orientation: None,
            load: None,
            secondary: None,
            subtitle: None,
            unreadable: false,
        }
    };
    let dial = |id: &str, sensor, x, load, name, red: f64, label: &str| Indicator {
        red_from: Some(red),
        load: Some(Load {
            mode: LoadMode::Bar,
            sensor: load,
        }),
        subtitle: Some(name),
        ..base(id, Needle, sensor, (x, 0, 4, 3), label)
    };
    let readout = |id: &str, sensor, x, label: &str, secondary| Indicator {
        secondary,
        ..base(id, Text, sensor, (x, 4, 2, 1), label)
    };
    let bar = |id: &str, sensor, x, label: &str| Indicator {
        orientation: Some(Orientation::Horizontal),
        ..base(id, Bar, sensor, (x, 5, 6, 1), label)
    };
    Page {
        id: SENSORS_PAGE_ID.to_owned(),
        name: "Sensors".to_owned(),
        columns: DEFAULT_COLUMNS,
        rows: DEFAULT_ROWS,
        buttons: Vec::new(),
        indicators: vec![
            dial(
                "gpu",
                SensorId::GpuTemp,
                0,
                SensorId::GpuLoad,
                SensorId::GpuName,
                85.0,
                "GPU",
            ),
            Indicator {
                secondary: Some(SensorId::FpsLow),
                subtitle: Some(SensorId::FpsApp),
                ..base("fps", Number, SensorId::Fps, (4, 0, 4, 2), "FPS")
            },
            base(
                "limits",
                Limits,
                SensorId::GpuLimits,
                (4, 2, 4, 1),
                "GPU limits",
            ),
            dial(
                "cpu",
                SensorId::CpuTemp,
                8,
                SensorId::CpuLoad,
                SensorId::CpuName,
                90.0,
                "CPU",
            ),
            Indicator {
                warn_from: Some(70.0),
                red_from: Some(90.0),
                ..base(
                    "cores",
                    Cores,
                    SensorId::CpuCores,
                    (0, 3, 12, 1),
                    "CPU cores",
                )
            },
            readout("gpu-clock", SensorId::GpuClock, 0, "GPU MHz", None),
            readout("gpu-memclock", SensorId::GpuMemClock, 2, "MEM MHz", None),
            readout("gpu-power", SensorId::GpuPower, 4, "GPU W", None),
            readout(
                "gpu-fan",
                SensorId::GpuFan,
                6,
                "FAN",
                Some(SensorId::GpuFanRpm),
            ),
            readout("cpu-clock", SensorId::CpuClock, 8, "CPU MHz", None),
            readout("cpu-power", SensorId::CpuPower, 10, "CPU W", None),
            bar("ram", SensorId::Ram, 0, "RAM"),
            bar("vram", SensorId::GpuVram, 6, "VRAM"),
        ],
        auto_show: None,
    }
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
            self.auto_show(page, depth);
            let buttons = std::mem::take(&mut page.buttons);
            page.buttons = buttons
                .into_iter()
                .filter_map(|b| self.button(b, depth))
                .collect();
            let indicators = std::mem::take(&mut page.indicators);
            page.indicators = indicators
                .into_iter()
                .filter_map(|i| self.indicator(i))
                .collect();
            self.layout(page);
        }
    }

    /// Checks one indicator on its own; its place in the grid is checked by [`Self::layout`].
    fn indicator(&mut self, mut indicator: Indicator) -> Option<Indicator> {
        if indicator.unreadable {
            self.issues.push(format!(
                "indicator \"{}\": unreadable entry (unknown style or sensor, or a missing field)",
                indicator.id
            ));
            return None;
        }
        if indicator.id.is_empty() || indicator.id.len() > 64 {
            self.issues
                .push("an indicator has an empty or too long id".into());
            return None;
        }
        if !self.button_ids.insert(indicator.id.clone()) {
            self.issues
                .push(format!("indicator \"{}\": duplicate id", indicator.id));
            return None;
        }
        indicator.sanitize(&mut self.issues).then_some(indicator)
    }

    /// Caps the element count (laid-out pages only) and drops every button or indicator that falls outside the grid
    /// or overlaps an earlier one. Pages that never used the editable layout (no indicators, no
    /// button placement) keep the plain index-based button grid untouched.
    fn layout(&mut self, page: &mut Page) {
        let placed = page.buttons.iter().any(|b| b.placement().is_some());
        if !placed && page.indicators.is_empty() {
            return;
        }
        let mut over =
            (page.buttons.len() + page.indicators.len()).saturating_sub(MAX_ELEMENTS_PER_PAGE);
        if over > 0 {
            self.issues.push(format!(
                "page \"{}\": too many elements (the limit is {MAX_ELEMENTS_PER_PAGE})",
                page.id
            ));
            let from_indicators = over.min(page.indicators.len());
            page.indicators
                .truncate(page.indicators.len() - from_indicators);
            over -= from_indicators;
            page.buttons.truncate(page.buttons.len() - over);
        }
        let (columns, rows) = (page.columns, page.rows);
        let mut taken: Vec<Rect> = Vec::new();
        let mut claim = |rect: Rect, issues: &mut Vec<String>, what: String| -> bool {
            if !rect.fits(columns, rows) {
                issues.push(format!("{what}: does not fit in the {columns}x{rows} grid"));
                false
            } else if taken.iter().any(|t| t.overlaps(rect)) {
                issues.push(format!("{what}: overlaps another element"));
                false
            } else {
                taken.push(rect);
                true
            }
        };
        let issues = &mut self.issues;
        let mut index = 0usize;
        page.buttons.retain(|b| {
            let rect = b.placement().unwrap_or(Rect {
                x: (index % usize::from(columns)) as u8,
                y: (index / usize::from(columns)).min(255) as u8,
                w: 1,
                h: 1,
            });
            index += 1;
            claim(rect, issues, format!("button \"{}\"", b.id))
        });
        page.indicators
            .retain(|i| claim(i.rect(), issues, format!("indicator \"{}\"", i.id)));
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

    /// Keeps the valid names of a page rule; a rule left empty is removed.
    fn auto_show(&mut self, page: &mut Page, depth: usize) {
        let Some(mut rule) = page.auto_show.take() else {
            return;
        };
        if depth > 0 {
            self.issues.push(format!(
                "page \"{}\": only top-level pages can be shown automatically",
                page.id
            ));
            return;
        }
        let mut seen = HashSet::new();
        let count = rule.programs.len();
        rule.programs
            .retain(|p| valid_program(p) && seen.insert(p.to_lowercase()));
        if rule.programs.len() != count {
            self.issues.push(format!(
                "page \"{}\": program names must be distinct file names ending in .exe",
                page.id
            ));
        }
        if rule.programs.len() > MAX_PROGRAMS {
            self.issues.push(format!(
                "page \"{}\": too many programs (the limit is {MAX_PROGRAMS})",
                page.id
            ));
            rule.programs.truncate(MAX_PROGRAMS);
        }
        page.auto_show = Some(rule).filter(|r| r.games || !r.programs.is_empty());
    }

    fn button(&mut self, mut button: Button, depth: usize) -> Option<Button> {
        if button.id.is_empty() || button.id.len() > 64 {
            return self.reject(&button.id, "empty or too long id");
        }
        if !self.button_ids.insert(button.id.clone()) {
            return self.reject(&button.id, "duplicate id");
        }
        if button.partly_placed() {
            return self.reject(&button.id, "x, y, w and h must be given together");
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
        if button
            .image
            .as_deref()
            .is_some_and(|i| !images::valid_id(i))
        {
            self.issues
                .push(format!("button \"{}\": the image id is invalid", button.id));
            button.image = None;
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
    /// Brings an older file up to [`SCHEMA_VERSION`]. Before the editable panel the sensor
    /// screen was always the first page of the panel, so the default sensors page is inserted
    /// at position 0 (once: the version is bumped, and a page deleted later is not brought
    /// back). Only the load path calls this, never the editor's save.
    fn migrated(mut self) -> Self {
        if self.schema_version < SCHEMA_VERSION {
            let has_it = self.pages.iter().any(|p| p.id == SENSORS_PAGE_ID);
            if !has_it && self.pages.len() < MAX_PAGES {
                self.pages.insert(0, sensors_page());
            }
            self.schema_version = SCHEMA_VERSION;
        }
        self
    }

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
        if let Some(level) = self.panel_brightness
            && !(MIN_BRIGHTNESS..=100).contains(&level)
        {
            issues.push(format!(
                "the panel brightness must be between {MIN_BRIGHTNESS} and 100"
            ));
            self.panel_brightness = None;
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

    /// The ids of the images the buttons refer to, without duplicates, in page order.
    pub fn image_ids(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        walk_buttons(&self.pages, &mut |b| {
            if let Some(id) = b.image.as_deref()
                && seen.insert(id)
            {
                ids.push(id);
            }
        });
        ids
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
                "indicators": p.indicators,
            })
        })
        .collect()
}

fn panel_button(b: &Button) -> serde_json::Value {
    let mut v = serde_json::json!({ "id": b.id, "label": b.label });
    if let Some(rect) = b.placement() {
        v["x"] = rect.x.into();
        v["y"] = rect.y.into();
        v["w"] = rect.w.into();
        v["h"] = rect.h.into();
    }
    if let Some(icon) = &b.icon {
        v["icon"] = icon.clone().into();
    }
    if let Some(image) = &b.image {
        v["image"] = image.clone().into();
    }
    if let Some(color) = &b.color {
        v["color"] = color.clone().into();
    }
    if b.needs_confirm() {
        v["confirm"] = true.into();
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
            .migrated()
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

/// Name prefix of the copies kept of unreadable config files.
const CORRUPT_PREFIX: &str = "config.corrupt-";

/// Copies a `config.json` that does not parse to `config.corrupt-<unix time>.json` before it is
/// replaced. An earlier copy is never overwritten.
fn keep_unreadable(dir: &Path) -> Result<()> {
    let bytes = match std::fs::read(dir.join("config.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if serde_json::from_slice::<Config>(&bytes).is_ok() {
        return Ok(());
    }
    let time = unix_now();
    let mut n = 0u32;
    loop {
        let name = format!("{CORRUPT_PREFIX}{time}-{n}.json");
        let path = dir.join(name);
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(&bytes)
                    .and_then(|()| file.sync_all())
                    .inspect_err(|_| {
                        let _ = std::fs::remove_file(&path);
                    })?;
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
            Err(e) => return Err(e.into()),
        }
    }
}

/// Whether a copy of an unreadable config is kept in `dir` (also `true` when that cannot be
/// told). The images it refers to must then not be collected.
pub fn has_corrupt_copy(dir: &Path) -> bool {
    let Ok(mut entries) = std::fs::read_dir(dir) else {
        return true;
    };
    entries.any(|entry| {
        entry.map_or(true, |e| {
            e.file_name().to_string_lossy().starts_with(CORRUPT_PREFIX)
        })
    })
}

/// Writes `config.json` atomically (temp file in the same folder, then rename), so a crash
/// never leaves a half-written config. An existing file that does not parse is copied first; if
/// that fails nothing is written.
pub fn save(dir: &Path, config: &Config) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    keep_unreadable(dir)?;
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
        assert_eq!(config.pages.len(), 2);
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
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!((config.pages[1].columns, config.pages[1].rows), (1, 12));
        assert_eq!(config.pages[1].buttons.len(), 2);
        assert_eq!(config.pages[1].buttons[0].color, None);
        assert_eq!(config.pages[1].buttons[1].color.as_deref(), Some("#abc"));
        assert!(config.pages[2].buttons.is_empty());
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
            r#"{"sensors":{"lhmEnabled":false,"lhmPort":0}}"#,
        );
        assert!(!custom.sensors.lhm_enabled);
        assert!(custom.sensors.afterburner_enabled);
        // A zero port cannot work and falls back to the LibreHardwareMonitor default.
        assert_eq!(custom.sensors.lhm_port, DEFAULT_LHM_PORT);
    }

    #[test]
    fn a_leftover_rtss_setting_is_ignored_and_the_rest_is_kept() {
        let dir = temp_dir("config-leftover-rtss");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("config.json"),
            r#"{"schemaVersion":1,"port":50000,"theme":"hifi",
                "sensors":{"lhmEnabled":false,"lhmPort":9000,"afterburnerEnabled":false,
                           "rtssEnabled":false},
                "pages":[{"id":"p","name":"P"}]}"#,
        )
        .unwrap();
        let config = load_or_create(&dir).unwrap();
        assert_eq!(config.port, 50000);
        assert_eq!(config.theme, Theme::Hifi);
        assert_eq!(
            config.sensors,
            SensorsConfig {
                lhm_enabled: false,
                lhm_port: 9000,
                afterburner_enabled: false,
            }
        );
        assert_eq!(config.pages.len(), 1);
        assert_eq!(config.pages[0].id, "p");
        // The next save drops the key.
        save(&dir, &config).unwrap();
        let saved = std::fs::read_to_string(dir.join("config.json")).unwrap();
        assert!(!saved.contains("rtss"), "{saved}");
        assert_eq!(load_or_create(&dir).unwrap(), config);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn ids(config: &Config) -> Vec<String> {
        config.pages[1]
            .buttons
            .iter()
            .map(|b| b.id.clone())
            .collect()
    }

    #[test]
    fn default_examples_use_every_demo_action() {
        let config = Config::default();
        let kinds: Vec<_> = config.pages[1]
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
              {"id":"loud","label":"x","action":{"kind":"volume","level":101}},
              {"id":"huge","label":"x","action":{"kind":"volume","level":3000}},
              {"id":"negative","label":"x","action":{"kind":"volume","level":-1}},
              {"id":"nodevice","label":"x","action":{"kind":"audioOutput","devices":[]}},
              {"id":"twice","label":"x","action":{"kind":"audioOutput","devices":[
                {"id":"a","name":"A"},{"id":"a","name":"A"}]}},
              {"id":"noname","label":"x","action":{"kind":"audioOutput","devices":[{"id":"a"}]}},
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
    fn a_bad_image_field_only_loses_the_image() {
        let good = "ab".repeat(32);
        let button = |id: &str, image: &str| {
            format!(r#"{{"id":"{id}","label":"L","icon":"E","image":{image}}}"#)
        };
        let buttons = [
            button("good", &format!("\"{good}\"")),
            button("traversal", r#""../../devices.json""#),
            button("absolute", r#""C:\\x.png""#),
            button("upper", &format!("\"{}\"", "AB".repeat(32))),
            button("number", "5"),
            button("object", "{}"),
            button("null", "null"),
        ]
        .join(",");
        let json = format!(
            r#"{{"schemaVersion":1,"pages":[{{"id":"p","name":"P","columns":4,"rows":4,
               "buttons":[{buttons}]}}]}}"#
        );
        let config = load_json("config-image", &json);
        let kept = &config.pages[0].buttons;
        assert_eq!(kept.len(), 7);
        assert_eq!(kept[0].image.as_deref(), Some(good.as_str()));
        assert!(kept[1..].iter().all(|b| b.image.is_none()));
        assert!(kept.iter().all(|b| b.icon.as_deref() == Some("E")));
        assert_eq!(config.image_ids(), [good.as_str()]);
        assert_eq!(
            config.panel_pages()[0]["buttons"][0]["image"],
            good.as_str()
        );
        // The editor is strict about it.
        let raw: Config = serde_json::from_str(&json).unwrap();
        let err = raw.validated().unwrap_err().to_string();
        assert!(
            err.contains("image id") && !err.contains("devices"),
            "{err}"
        );
    }

    #[test]
    fn configs_without_images_still_load() {
        let config = load_json(
            "config-no-image",
            r#"{"schemaVersion":1,"pages":[{"id":"p","name":"P","buttons":[{"id":"a","label":"L"}]}]}"#,
        );
        assert!(config.pages[0].buttons[0].image.is_none());
        assert!(config.image_ids().is_empty());
        assert!(!config.panel_pages().to_string().contains("image"));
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
              {"id":"v","label":"V","action":{"kind":"volume","level":73}},
              {"id":"o","label":"O","action":{"kind":"audioOutput","devices":[
                {"id":"{0.0.0.00000000}.{endpoint-secret}","name":"Device secret"}]}},
              {"id":"s","label":"S","action":{"kind":"macro","steps":[{"kind":"audioOutput",
                "devices":[{"id":"step-endpoint","name":"Step speakers"}]}]}},
              {"id":"f","label":"F","action":{"kind":"folder","pages":[
                {"id":"fp","name":"FP","columns":1,"rows":1,"buttons":[
                  {"id":"m","label":"M","action":{"kind":"media","key":"mute"}}]}]}}]}]}"#,
        );
        let text = config.panel_pages().to_string();
        for secret in [
            "secret.exe",
            "--token",
            "ctrl",
            "toggle",
            "mute\"",
            "volume",
            "level",
            "73",
            "audioOutput",
            "endpoint",
            "Device secret",
            "Step speakers",
        ] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        assert!(text.contains(r#""kind":"micMute""#));
        assert!(text.contains(r#""kind":"folder""#));
        assert!(text.contains(r#""id":"m""#));
    }

    #[test]
    fn panel_layout_only_says_that_a_button_needs_confirmation() {
        let config = load_json(
            "config-panel-confirm",
            r#"{"schemaVersion":1,"pages":[{"id":"p","name":"P","columns":4,"rows":2,"buttons":[
              {"id":"t","label":"T","confirm":true,"action":{"kind":"text","text":"hunter2"}},
              {"id":"m","label":"M","action":{"kind":"macro","steps":[
                {"kind":"text","text":"macro-secret"},{"kind":"delay","ms":1234},
                {"kind":"launch","target":"steps.exe"},{"kind":"keys","combo":["ctrl","v"]}]}},
              {"id":"r","label":"R","action":{"kind":"system","command":"restart"}},
              {"id":"s","label":"S","confirm":false,"action":{"kind":"system","command":"shutdown"}},
              {"id":"l","label":"L","action":{"kind":"system","command":"lock"}},
              {"id":"o","label":"O","confirm":true,"action":{"kind":"openPage","pageId":"p"}}]}]}"#,
        );
        let view = config.panel_pages();
        let text = view.to_string();
        for secret in [
            "hunter2",
            "macro-secret",
            "1234",
            "steps.exe",
            "ctrl",
            "restart",
            "shutdown",
            "lock",
            "system",
            "steps",
        ] {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
        }
        let flags: Vec<bool> = view[0]["buttons"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["confirm"] == true)
            .collect();
        assert_eq!(flags, [true, false, true, true, false, false]);
    }

    #[test]
    fn confirm_is_omitted_when_false_and_cautious_when_damaged() {
        let button = |extra: &str| -> Button {
            serde_json::from_str(&format!(r#"{{"id":"a","label":"A"{extra}}}"#)).unwrap()
        };
        let plain = button("");
        assert!(!plain.confirm);
        assert!(!serde_json::to_string(&plain).unwrap().contains("confirm"));
        assert!(button(r#","confirm":true"#).confirm);
        assert!(button(r#","confirm":"yes""#).confirm);
    }

    #[test]
    fn oversized_text_and_bad_macros_drop_only_their_button() {
        let long = "a".repeat(1001);
        let config = load_json(
            "config-bad-macro",
            &format!(
                r#"{{"schemaVersion":1,"pages":[{{"id":"p","name":"P","columns":4,"rows":1,"buttons":[
                  {{"id":"long","label":"a","action":{{"kind":"text","text":"{long}"}}}},
                  {{"id":"nested","label":"b","action":{{"kind":"macro","steps":[
                    {{"kind":"macro","steps":[]}}]}}}},
                  {{"id":"empty","label":"c","action":{{"kind":"macro","steps":[]}}}},
                  {{"id":"good","label":"d","action":{{"kind":"macro","steps":[
                    {{"kind":"delay","ms":10}}]}}}}]}}]}}"#
            ),
        );
        let kept: Vec<&str> = config.pages[0]
            .buttons
            .iter()
            .map(|b| b.id.as_str())
            .collect();
        assert_eq!(kept, ["good"]);
    }

    // ---- editable panel: schema, migration and layout validation ----

    const LEGACY_FIXTURE: &str = include_str!("testdata/config-v0.json");

    #[test]
    fn page_rules_take_bare_executable_names_only() {
        for name in ["obs64.exe", "My Game.EXE", "a.exe"] {
            assert!(valid_program(name), "{name}");
        }
        let long = format!("{}.exe", "a".repeat(MAX_PROGRAM_CHARS));
        for name in [
            "",
            ".exe",
            "obs64",
            " obs64.exe",
            r"C:\obs64.exe",
            r"..\obs64.exe",
            "bin/obs64.exe",
            "c:obs64.exe",
            "*.exe",
            "a\n.exe",
            long.as_str(),
        ] {
            assert!(!valid_program(name), "{name}");
        }
    }

    fn with_rule(rule: &str) -> Config {
        serde_json::from_str(&format!(
            r#"{{"schemaVersion":1,"pages":[{{"id":"p","name":"P","autoShow":{rule}}}]}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_page_rule_is_validated_and_omitted_when_empty() {
        let good = with_rule(r#"{"programs":["obs64.exe"],"games":true}"#);
        assert_eq!(good.clone().validated().unwrap(), good);
        for empty in [r#"{}"#, r#"{"programs":[],"games":false}"#] {
            let config = with_rule(empty).validated().unwrap();
            assert_eq!(config.pages[0].auto_show, None, "{empty}");
            assert!(!serde_json::to_string(&config).unwrap().contains("autoShow"));
        }
        for bad in [
            r#"{"programs":["C:\\x.exe"]}"#,
            r#"{"programs":["a.exe","A.EXE"]}"#,
        ] {
            assert!(with_rule(bad).validated().is_err(), "{bad}");
        }
        let many: Vec<String> = (0..=MAX_PROGRAMS).map(|n| format!("p{n}.exe")).collect();
        let many = with_rule(&serde_json::json!({ "programs": many }).to_string());
        assert!(many.clone().validated().is_err());
        let kept = many.sanitized().pages[0].auto_show.clone().unwrap();
        assert_eq!(kept.programs.len(), MAX_PROGRAMS);
        // Garbage costs the rule, not the file.
        let damaged = with_rule(r#"{"programs":"obs64.exe"}"#);
        assert_eq!(damaged.pages.len(), 1);
        assert_eq!(damaged.pages[0].auto_show, None);
        assert!(Config::default().auto_pages);
    }

    #[test]
    fn folder_pages_cannot_be_shown_automatically() {
        let config: Config = serde_json::from_str(
            r#"{"pages":[{"id":"p","name":"P","buttons":[{"id":"d","label":"d","action":
              {"kind":"folder","pages":[{"id":"s","name":"S","autoShow":{"games":true}}]}}]}]}"#,
        )
        .unwrap();
        assert!(config.validated().is_err());
    }

    #[test]
    fn the_panel_never_learns_the_rules() {
        let config = with_rule(r#"{"programs":["secret-tool.exe"],"games":true}"#);
        let sent = config.panel_pages().to_string();
        assert!(!sent.contains("secret-tool"), "{sent}");
        assert!(!sent.contains("autoShow"), "{sent}");
    }

    fn page_by_id<'a>(config: &'a Config, id: &str) -> &'a Page {
        config.pages.iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn legacy_config_loads_unchanged_and_gains_the_sensors_page() {
        let original: Config = serde_json::from_str(LEGACY_FIXTURE).unwrap();
        assert_eq!(original.schema_version, 0);
        // The fixture still has the retired `rtssEnabled` key.
        assert!(LEGACY_FIXTURE.contains("rtssEnabled"));
        assert_eq!(original.sensors, SensorsConfig::default());
        let config = load_json("config-legacy", LEGACY_FIXTURE);
        assert_eq!(config.theme, Theme::Dark);
        assert_eq!(config.schema_version, SCHEMA_VERSION);
        // The sensors page goes first (it was the hardcoded first screen); the rest is as it was.
        assert_eq!(config.pages[0].id, SENSORS_PAGE_ID);
        assert_eq!(config.pages[1..], original.pages[..]);
        let example = page_by_id(&config, "example");
        assert_eq!((example.columns, example.rows), (3, 2));
        assert!(example.buttons.iter().all(|b| b.placement().is_none()));
        assert!(example.indicators.is_empty());
        // Unplaced buttons are written back without placement keys.
        let text = serde_json::to_string(example).unwrap();
        assert!(!text.contains("\"x\"") && !text.contains("\"w\""));
        assert!(config.has_button("back") && config.uses_mic());
    }

    #[test]
    fn migration_runs_once_and_never_duplicates_the_page() {
        let dir = temp_dir("config-migrate");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.json"), LEGACY_FIXTURE).unwrap();
        let mut config = load_or_create(&dir).unwrap();
        // The user deletes the sensors page and saves: it must stay deleted.
        config.pages.retain(|p| p.id != SENSORS_PAGE_ID);
        save(&dir, &config).unwrap();
        let again = load_or_create(&dir).unwrap();
        assert!(again.pages.iter().all(|p| p.id != SENSORS_PAGE_ID));
        assert_eq!(again.schema_version, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(dir);

        let own = load_json(
            "config-migrate-own",
            r#"{"pages":[{"id":"x","name":"X","columns":2,"rows":2,"buttons":[]},
                         {"id":"sensors","name":"Mine","columns":4,"rows":2,"buttons":[]}]}"#,
        );
        assert_eq!(own.pages.len(), 2);
        assert_eq!(own.pages[0].id, "x");
        assert_eq!(page_by_id(&own, SENSORS_PAGE_ID).name, "Mine");

        let empty = load_json("config-migrate-empty", r#"{"pages":[]}"#);
        assert_eq!(empty.pages.len(), 1);
        assert_eq!(empty.pages[0].id, SENSORS_PAGE_ID);
    }

    #[test]
    fn missing_grid_and_indicators_take_defaults() {
        let config = load_json(
            "config-defaults",
            r#"{"schemaVersion":1,"pages":[{"id":"p","name":"P"}]}"#,
        );
        let page = &config.pages[0];
        assert_eq!((page.columns, page.rows), (12, 6));
        assert!(page.buttons.is_empty() && page.indicators.is_empty());
    }

    #[test]
    fn default_sensors_page_is_layout_c() {
        let page = sensors_page();
        let find = |id: &str| {
            let i = page
                .indicators
                .iter()
                .find(|i| i.id == format!("sensors-{id}"))
                .unwrap();
            (i.style, i.x, i.y, i.w, i.h)
        };
        assert_eq!((page.columns, page.rows), (12, 6));
        assert_eq!(find("gpu"), (IndicatorStyle::Needle, 0, 0, 4, 3));
        assert_eq!(find("fps"), (IndicatorStyle::Number, 4, 0, 4, 2));
        assert_eq!(find("limits"), (IndicatorStyle::Limits, 4, 2, 4, 1));
        assert_eq!(find("cpu"), (IndicatorStyle::Needle, 8, 0, 4, 3));
        assert_eq!(find("cores"), (IndicatorStyle::Cores, 0, 3, 12, 1));
        assert_eq!(find("ram"), (IndicatorStyle::Bar, 0, 5, 6, 1));
        assert_eq!(find("vram"), (IndicatorStyle::Bar, 6, 5, 6, 1));
        let readouts = page
            .indicators
            .iter()
            .filter(|i| i.style == IndicatorStyle::Text)
            .count();
        assert_eq!((readouts, page.indicators.len()), (6, 13));
        let gpu = &page.indicators[0];
        assert_eq!(gpu.sensor, SensorId::GpuTemp);
        assert_eq!(gpu.red_from, Some(85.0));
        assert_eq!(
            gpu.load,
            Some(Load {
                mode: LoadMode::Bar,
                sensor: SensorId::GpuLoad
            })
        );
        // It passes the strict validator untouched, so "reset" can always be saved.
        let config = Config {
            pages: vec![page.clone()],
            ..Config::default()
        };
        assert_eq!(config.clone().validated().unwrap(), config);
    }

    fn page_json(buttons: &str, indicators: &str) -> Config {
        serde_json::from_str(&format!(
            r#"{{"schemaVersion":1,"pages":[{{"id":"p","name":"P","columns":4,"rows":3,
               "buttons":[{buttons}],"indicators":[{indicators}]}}]}}"#
        ))
        .unwrap()
    }

    fn ind(id: &str, x: u8, y: u8, w: u8, h: u8) -> String {
        format!(
            r#"{{"id":"{id}","style":"ring","x":{x},"y":{y},"w":{w},"h":{h},"sensor":"gpu.temp"}}"#
        )
    }

    fn btn(id: &str, x: u8, y: u8, w: u8, h: u8) -> String {
        format!(r#"{{"id":"{id}","label":"B","x":{x},"y":{y},"w":{w},"h":{h}}}"#)
    }

    fn strict_error(config: Config) -> String {
        config.validated().unwrap_err().to_string()
    }

    #[test]
    fn placed_buttons_and_indicators_share_the_grid() {
        let config = page_json(&btn("b", 0, 0, 2, 1), &ind("i", 2, 0, 2, 2));
        let ok = config.clone().validated().unwrap();
        assert_eq!(ok, config);
        assert!(ok.has_button("b") && !ok.has_button("i"));
    }

    #[test]
    fn overlaps_and_out_of_grid_elements_are_refused() {
        let msg = strict_error(page_json(&btn("b", 0, 0, 2, 2), &ind("i", 1, 1, 2, 2)));
        assert!(
            msg.contains("indicator \"i\"") && msg.contains("overlaps"),
            "{msg}"
        );
        let msg = strict_error(page_json(
            "",
            &format!("{},{}", ind("a", 0, 0, 2, 2), ind("b", 1, 0, 1, 1)),
        ));
        assert!(
            msg.contains("indicator \"b\"") && msg.contains("overlaps"),
            "{msg}"
        );
        let msg = strict_error(page_json("", &ind("i", 3, 0, 2, 1)));
        assert!(msg.contains("does not fit"), "{msg}");
        let msg = strict_error(page_json(&btn("b", 0, 2, 1, 2), ""));
        assert!(msg.contains("does not fit"), "{msg}");
        let msg = strict_error(page_json(&btn("b", 0, 0, 0, 1), ""));
        assert!(msg.contains("does not fit"), "{msg}");
        // u8 arithmetic cannot wrap around.
        let msg = strict_error(page_json(&btn("b", 250, 0, 250, 1), ""));
        assert!(msg.contains("does not fit"), "{msg}");
    }

    #[test]
    fn partial_placement_and_duplicate_ids_are_refused() {
        let msg = strict_error(page_json(r#"{"id":"b","label":"B","x":1,"y":1}"#, ""));
        assert!(msg.contains("given together"), "{msg}");
        // Buttons and indicators share one id space.
        let msg = strict_error(page_json(
            &btn("same", 0, 0, 1, 1),
            &ind("same", 2, 0, 1, 1),
        ));
        assert!(msg.contains("duplicate id"), "{msg}");
        let msg = strict_error(page_json("", &ind("", 0, 0, 1, 1)));
        assert!(msg.contains("empty or too long id"), "{msg}");
    }

    #[test]
    fn unreadable_or_unsafe_indicators_never_reset_the_config() {
        let bad_sensor = ind("x", 0, 0, 1, 1).replace("gpu.temp", "gpu.nuke");
        let with_action = ind("y", 1, 0, 1, 1)
            .replace("}", r#","action":{"kind":"launch","target":"calc.exe"}}"#);
        let config = page_json(
            &btn("keep", 3, 2, 1, 1),
            &format!("{bad_sensor},{with_action},{}", ind("z", 2, 0, 1, 1)),
        );
        assert_eq!(config.pages[0].indicators.len(), 3);
        let msg = strict_error(config.clone());
        assert!(msg.contains("unreadable"), "{msg}");
        assert!(!msg.contains("calc.exe"), "{msg}");
        // Loading from disk keeps everything that is valid and drops the bad entries.
        let loaded = load_json(
            "config-bad-indicators",
            &serde_json::to_string(&serde_json::json!({
                "schemaVersion": 1,
                "theme": "terminal",
                "pages": [{"id":"p","name":"P","columns":4,"rows":3,
                  "buttons":[{"id":"keep","label":"B","x":3,"y":2,"w":1,"h":1}],
                  "indicators":[{"id":"x","style":"ring","x":0,"y":0,"w":1,"h":1,"sensor":"gpu.nuke"},
                                {"id":"z","style":"ring","x":2,"y":0,"w":1,"h":1,"sensor":"gpu.temp"}]}]
            }))
            .unwrap(),
        );
        assert_eq!(loaded.theme, Theme::Dark);
        assert!(loaded.has_button("keep"));
        assert_eq!(loaded.pages[0].indicators.len(), 1);
        assert_eq!(loaded.pages[0].indicators[0].id, "z");
    }

    #[test]
    fn style_minimums_ranges_and_sensor_kinds_are_enforced() {
        let msg = strict_error(page_json(
            "",
            r#"{"id":"n","style":"needle","x":0,"y":0,"w":1,"h":1,"sensor":"gpu.temp"}"#,
        ));
        assert!(msg.contains("too small"), "{msg}");
        let msg = strict_error(page_json(
            "",
            r#"{"id":"n","style":"bar","x":0,"y":0,"w":1,"h":1,"sensor":"gpu.temp","min":5,"max":5}"#,
        ));
        assert!(msg.contains("minimum must be lower"), "{msg}");
        let msg = strict_error(page_json(
            "",
            r#"{"id":"n","style":"cores","x":0,"y":0,"w":2,"h":1,"sensor":"gpu.temp"}"#,
        ));
        assert!(msg.contains("cannot be drawn"), "{msg}");
        let msg = strict_error(page_json(
            "",
            r#"{"id":"n","style":"ring","x":0,"y":0,"w":1,"h":1,"sensor":"gpu.temp","redFrom":500,"color":"red"}"#,
        ));
        assert!(msg.contains("red zone") && msg.contains("#rgb"), "{msg}");
    }

    #[test]
    fn elements_per_page_are_capped() {
        let mut config = page_json("", "");
        config.pages[0].columns = 12;
        config.pages[0].rows = 12;
        config.pages[0].indicators = (0..MAX_ELEMENTS_PER_PAGE as u8 + 1)
            .map(|n| serde_json::from_str(&ind(&format!("i{n}"), n % 12, n / 12, 1, 1)).unwrap())
            .collect();
        let msg = strict_error(config.clone());
        assert!(msg.contains("too many elements"), "{msg}");
        let loaded = config.sanitized();
        assert_eq!(loaded.pages[0].indicators.len(), MAX_ELEMENTS_PER_PAGE);
    }

    #[test]
    fn legacy_pages_keep_their_index_grid_without_layout_checks() {
        // Three buttons in a 1x1 grid is odd but it is how old configs behave; nothing is dropped.
        let config = load_json(
            "config-legacy-grid",
            r#"{"schemaVersion":1,"pages":[{"id":"p","name":"P","columns":1,"rows":1,
               "buttons":[{"id":"a","label":"a"},{"id":"b","label":"b"},{"id":"c","label":"c"}]}]}"#,
        );
        assert_eq!(config.pages[0].buttons.len(), 3);
    }

    #[test]
    fn unplaced_buttons_on_a_laid_out_page_use_their_index_cell() {
        // Index 0 -> (0,0), 1 -> (1,0), 2 -> (2,0) on a 4x3 grid.
        let buttons = r#"{"id":"a","label":"a"},{"id":"b","label":"b"},{"id":"c","label":"c"}"#;
        let ok = page_json(buttons, &ind("i", 3, 0, 1, 3));
        assert!(ok.validated().is_ok());
        let msg = strict_error(page_json(buttons, &ind("i", 1, 0, 1, 1)));
        assert!(
            msg.contains("indicator \"i\"") && msg.contains("overlaps"),
            "{msg}"
        );
    }

    #[test]
    fn indicators_never_resolve_as_buttons() {
        let config = Config::default();
        assert!(!config.pages[0].indicators.is_empty());
        for indicator in &config.pages[0].indicators {
            assert!(!config.has_button(&indicator.id), "{}", indicator.id);
            assert!(config.find_button(&indicator.id).is_none());
        }
        assert!(config.has_button("example-1"));
    }

    #[test]
    fn panel_layout_carries_indicators_and_placement_but_nothing_executable() {
        let config = Config::default();
        let view = config.panel_pages();
        let sensors = &view[0];
        assert_eq!(sensors["id"], SENSORS_PAGE_ID);
        assert_eq!(sensors["indicators"].as_array().unwrap().len(), 13);
        assert_eq!(sensors["indicators"][0]["sensor"], "gpu.temp");
        assert_eq!(sensors["indicators"][0]["load"]["sensor"], "gpu.load");
        assert!(view[1]["indicators"].as_array().unwrap().is_empty());
        assert!(view[1]["buttons"][0].get("x").is_none());

        let placed = page_json(&btn("b", 1, 1, 2, 1), "");
        let button = &placed.panel_pages()[0]["buttons"][0];
        assert_eq!(
            (button["x"].clone(), button["w"].clone()),
            (1.into(), 2.into())
        );
        let text = view.to_string();
        for forbidden in ["\"action\":{\"kind\":\"launch\"", "target", "combo", "args"] {
            assert!(!text.contains(forbidden), "{forbidden} leaked");
        }
    }

    #[test]
    fn the_element_cap_never_touches_legacy_pages() {
        let buttons = (0..70)
            .map(|n| format!(r#"{{"id":"b{n}","label":"b"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let json = format!(
            r#"{{"schemaVersion":1,"pages":[{{"id":"p","name":"P","columns":12,"rows":12,"buttons":[{buttons}]}}]}}"#
        );
        let loaded = load_json("config-legacy-70", &json);
        assert_eq!(loaded.pages[0].buttons.len(), 70);
        // Once the page uses the layout the cap applies.
        let mut laid_out: Config = serde_json::from_str(&json).unwrap();
        laid_out.pages[0].indicators = vec![serde_json::from_str(&ind("i", 11, 11, 1, 1)).unwrap()];
        assert!(strict_error(laid_out).contains("too many elements"));
    }

    #[test]
    fn absurd_ranges_are_refused() {
        let wide = ind("w", 0, 0, 1, 1).replace(r#""sensor""#, r#""min":-2e9,"max":5,"sensor""#);
        let huge = ind("h", 0, 0, 1, 1).replace(
            r#""sensor""#,
            r#""min":1e16,"max":10000000000000004,"sensor""#,
        );
        for bad in [wide, huge] {
            let msg = strict_error(page_json("", &bad));
            assert!(msg.contains("range is too large"), "{msg}");
        }
        let fine = ind("f", 0, 0, 1, 1).replace(r#""sensor""#, r#""min":-1e9,"max":1e9,"sensor""#);
        assert!(page_json("", &fine).validated().is_ok());
    }

    #[test]
    fn theme_names_load_and_retired_or_unknown_ones_fall_back_to_dark() {
        for (word, want) in [
            ("sport", Theme::Sport),
            ("classic", Theme::Classic),
            ("classicDay", Theme::ClassicDay),
            ("aviation", Theme::Aviation),
            ("hifi", Theme::Hifi),
            ("racing", Theme::Racing),
            ("scope", Theme::Scope),
            ("crt", Theme::Crt),
            ("dark", Theme::Dark),
        ] {
            let c: Config =
                serde_json::from_str(&format!(r#"{{"theme":"{word}","pages":[]}}"#)).unwrap();
            assert_eq!(c.theme, want, "{word}");
            assert_eq!(serde_json::to_value(want).unwrap(), word);
        }
        for word in ["terminal", "bogus"] {
            let c: Config = serde_json::from_str(&format!(
                r#"{{"theme":"{word}","port":50000,"animation":"off","pages":[]}}"#
            ))
            .unwrap();
            assert_eq!(c.theme, Theme::Dark, "{word}");
            // Nothing else in the file is lost.
            assert_eq!((c.port, c.animation), (50000, Animation::Off), "{word}");
        }
    }

    #[test]
    fn panel_brightness_is_optional_and_checked() {
        assert_eq!(Config::default().panel_brightness, None);
        let json = serde_json::to_value(Config::default()).unwrap();
        assert!(json.get("panelBrightness").is_none());
        let old: Config = serde_json::from_str(r#"{"pages":[]}"#).unwrap();
        assert_eq!(old.panel_brightness, None);
        let none: Config = serde_json::from_str(r#"{"panelBrightness":null}"#).unwrap();
        assert_eq!(none.panel_brightness, None);

        for level in [10, 55, 100] {
            let c = Config {
                panel_brightness: Some(level),
                ..Config::default()
            };
            let c = c.validated().unwrap();
            let back: Config = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
            assert_eq!(back.panel_brightness, Some(level));
        }
    }

    #[test]
    fn a_bad_panel_brightness_is_refused_on_save_and_dropped_on_load() {
        for bad in [
            "0", "9", "101", "300", "-5", "50.5", r#""50""#, "true", "{}",
        ] {
            let json = format!(r#"{{"port":50000,"panelBrightness":{bad},"pages":[]}}"#);
            let c: Config = serde_json::from_str(&json).unwrap();
            assert!(c.clone().validated().is_err(), "{bad}");
            let loaded = c.sanitized();
            assert_eq!(
                (loaded.panel_brightness, loaded.port),
                (None, 50000),
                "{bad}"
            );
        }
    }

    #[test]
    fn animation_defaults_to_continuous_and_old_files_still_load() {
        assert_eq!(Config::default().animation, Animation::Continuous);
        // A file written before the setting existed.
        let old: Config = serde_json::from_str(r#"{"theme":"terminal","pages":[]}"#).unwrap();
        assert_eq!(old.animation, Animation::Continuous);
        assert_eq!(old.theme, Theme::Dark);
        for (word, want) in [
            ("continuous", Animation::Continuous),
            ("smooth", Animation::Smooth),
            ("off", Animation::Off),
            ("bogus", Animation::Continuous),
        ] {
            let json = format!(r#"{{"animation":"{word}","pages":[]}}"#);
            let c: Config = serde_json::from_str(&json).unwrap();
            assert_eq!(c.animation, want, "{word}");
        }
        assert_eq!(
            serde_json::to_value(Animation::Smooth).unwrap(),
            serde_json::json!("smooth")
        );
        // It survives a save and load, and the strict validator accepts it.
        let c = Config {
            animation: Animation::Off,
            ..Config::default()
        };
        assert_eq!(c.clone().validated().unwrap().animation, Animation::Off);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.animation, Animation::Off);
    }

    #[test]
    fn a_broken_indicators_value_does_not_reset_the_config() {
        for bad in ["null", "5", r#""x""#, "{}"] {
            let json = format!(
                r#"{{"schemaVersion":1,"theme":"terminal","pages":[{{"id":"p","name":"P","columns":3,"rows":2,
                   "buttons":[{{"id":"keep","label":"K"}}],"indicators":{bad}}}]}}"#
            );
            let config: Config = serde_json::from_str(&json).unwrap();
            assert!(strict_error(config).contains("unreadable"), "{bad}");
            let loaded = load_json("config-bad-list", &json);
            assert_eq!(loaded.theme, Theme::Dark, "{bad}");
            assert!(loaded.has_button("keep"), "{bad}");
        }
    }
}
