//! Export, import and undo of the user's layout and appearance.
//!
//! A backup holds the pages, theme, animation, auto-page switch and the images the pages use,
//! and nothing else: tokens, devices, keys, ports and every machine-specific setting (the panel
//! brightness too: it depends on the device and its room) are left out by construction (see
//! [`BackupFile`]). An imported file is untrusted: it is size capped,
//! its images are decoded and re-encoded, and its pages go through the strict validation used on
//! save. The parsed content is held here until the user confirms it, so what is applied is what
//! was previewed.

pub mod commands;

use crate::actions::Action;
use crate::actions::macros::MacroStep;
use crate::actions::sound::AudioDevice;
use crate::config::{self, Animation, Button, Config, Page, Theme};
use crate::editor;
use crate::error::{AppError, Result};
use crate::images;
use crate::layout::{Indicator, IndicatorStyle, Load, LoadMode, Orientation};
use crate::sensors::catalog::SensorId;
use crate::state::{AppState, lock, unix_now};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Marker of a backup file.
const FORMAT: &str = "sidedeck-backup";
/// Newest format version this build reads and the one it writes.
const FORMAT_VERSION: u64 = 1;
/// Largest backup file written or read.
pub const MAX_FILE_BYTES: usize = 64 * 1024 * 1024;
/// Most images in one backup.
pub const MAX_IMAGES: usize = 512;
/// Automatic backups kept in the data folder.
const KEPT_BACKUPS: usize = 5;
const AUTO_PREFIX: &str = "auto-";
/// Longest validation detail shown to the user, in characters.
const MAX_DETAIL_CHARS: usize = 500;

/// The file as written. Only these fields ever leave the PC.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BackupFile<'a> {
    format: &'a str,
    version: u64,
    theme: Theme,
    animation: Animation,
    auto_pages: bool,
    pages: &'a [Page],
    /// Image id to base64 PNG.
    images: BTreeMap<&'a str, String>,
}

/// Why a file was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    TooLarge,
    NotBackup,
    Newer,
    Invalid,
    BadImage,
}

/// A refused file, with the validation message when there is one.
#[derive(Debug, PartialEq, Eq)]
pub struct Refusal {
    pub reason: Reason,
    pub detail: Option<String>,
}

impl From<Reason> for Refusal {
    fn from(reason: Reason) -> Self {
        Self {
            reason,
            detail: None,
        }
    }
}

fn invalid(detail: impl std::fmt::Display) -> Refusal {
    Refusal {
        reason: Reason::Invalid,
        detail: Some(detail.to_string().chars().take(MAX_DETAIL_CHARS).collect()),
    }
}

/// The content of an accepted file.
#[derive(Debug)]
pub struct Imported {
    /// Defaults everywhere but the pages and the appearance settings.
    config: Config,
    /// Re-encoded pictures the pages use.
    images: Vec<Vec<u8>>,
}

impl Imported {
    /// `current` with the pages and appearance of the backup; every other setting stays.
    fn onto(&self, current: &Config) -> Config {
        Config {
            pages: self.config.pages.clone(),
            theme: self.config.theme,
            animation: self.config.animation,
            auto_pages: self.config.auto_pages,
            ..current.clone()
        }
    }
}

/// Whether the parts a backup replaces are equal.
fn same_content(a: &Config, b: &Config) -> bool {
    a.pages == b.pages
        && a.theme == b.theme
        && a.animation == b.animation
        && a.auto_pages == b.auto_pages
}

/// Serializes the backup of `config`. A picture missing from the store is left out.
pub fn export(data_dir: &Path, config: &Config) -> Result<Vec<u8>> {
    let too_big = || AppError::Input("the backup would be too large".into());
    let mut pictures = BTreeMap::new();
    let mut size = 0;
    for id in config.image_ids() {
        if let Some(png) = images::load(data_dir, id) {
            let text = STANDARD.encode(&png);
            size += text.len();
            if pictures.len() >= MAX_IMAGES || size > MAX_FILE_BYTES {
                return Err(too_big());
            }
            pictures.insert(id, text);
        }
    }
    let bytes = serde_json::to_vec_pretty(&BackupFile {
        format: FORMAT,
        version: FORMAT_VERSION,
        theme: config.theme,
        animation: config.animation,
        auto_pages: config.auto_pages,
        pages: &config.pages,
        images: pictures,
    })?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(too_big());
    }
    Ok(bytes)
}

/// Reads at most [`MAX_FILE_BYTES`] (plus one, so that a larger file is refused by [`parse`]).
pub fn read_capped(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Checks and converts an untrusted backup file. Nothing is written.
pub fn parse(bytes: &[u8]) -> std::result::Result<Imported, Refusal> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Reason::TooLarge.into());
    }
    let Ok(Value::Object(mut file)) = serde_json::from_slice(bytes) else {
        return Err(Reason::NotBackup.into());
    };
    if file.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Reason::NotBackup.into());
    }
    match file.get("version").and_then(Value::as_u64) {
        Some(1..=FORMAT_VERSION) => {}
        Some(v) if v > FORMAT_VERSION => return Err(Reason::Newer.into()),
        _ => return Err(Reason::NotBackup.into()),
    }
    let pictures = match file.remove("images") {
        None => Map::new(),
        Some(Value::Object(map)) => map,
        Some(_) => return Err(Reason::BadImage.into()),
    };
    if pictures.len() > MAX_IMAGES {
        return Err(Reason::TooLarge.into());
    }

    let mut pages = match file.remove("pages") {
        Some(pages @ Value::Array(_)) => pages,
        _ => return Err(invalid("there is no page list")),
    };
    strip_indicator_extras(&mut pages);
    let mut settings = Map::from_iter([("pages".to_owned(), pages)]);
    for key in ["theme", "animation", "autoPages"] {
        if let Some(value) = file.remove(key) {
            settings.insert(key.to_owned(), value);
        }
    }
    let mut config: Config = serde_json::from_value(Value::Object(settings)).map_err(invalid)?;
    config.schema_version = config::SCHEMA_VERSION;

    let mut new_ids = HashMap::new();
    let mut encoded = BTreeMap::new();
    for (id, data) in &pictures {
        let (new_id, png) = picture(id, data).ok_or(Refusal::from(Reason::BadImage))?;
        new_ids.insert(id.clone(), new_id.clone());
        encoded.insert(new_id, png);
    }
    for_each_button(&mut config.pages, &mut |b| {
        if let Some(new_id) = b.image.as_ref().and_then(|id| new_ids.get(id)) {
            b.image = Some(new_id.clone());
        }
    });
    check_ids(&config.pages)?;
    let config = config.validated().map_err(invalid)?;
    let images = config
        .image_ids()
        .iter()
        .filter_map(|id| encoded.remove(*id))
        .collect();
    Ok(Imported { config, images })
}

/// One picture of a file, decoded and re-encoded like any picture the user picks.
fn picture(id: &str, data: &Value) -> Option<(String, Vec<u8>)> {
    let max = usize::try_from(images::MAX_STORED_BYTES).ok()?;
    let text = data
        .as_str()
        .filter(|t| images::valid_id(id) && t.len() <= max.div_ceil(3) * 4)?;
    let bytes = STANDARD.decode(text).ok()?;
    // Backups only carry the stored PNGs.
    if bytes.len() > max || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let png = images::process(&bytes).ok()?;
    (png.len() <= max).then(|| (images::id_of(&png), png))
}

/// Indicators refuse unknown fields; a backup ignores them, so they are removed first. The
/// sample has every field set (the compiler requires new ones to be added here).
fn strip_indicator_extras(pages: &mut Value) {
    let sample = serde_json::to_value(Indicator {
        id: String::new(),
        style: IndicatorStyle::Needle,
        x: 0,
        y: 0,
        w: 0,
        h: 0,
        sensor: SensorId::GpuTemp,
        label: String::new(),
        unit: String::new(),
        min: 0.0,
        max: 0.0,
        warn_from: Some(0.0),
        red_from: Some(0.0),
        color: Some(String::new()),
        orientation: Some(Orientation::Horizontal),
        load: Some(Load {
            mode: LoadMode::Bar,
            sensor: SensorId::GpuLoad,
        }),
        secondary: Some(SensorId::Fps),
        subtitle: Some(SensorId::GpuName),
        unreadable: false,
    });
    if let Ok(sample) = sample {
        strip_in(pages, &sample);
    }
}

fn strip_in(value: &mut Value, sample: &Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| strip_in(v, sample)),
        Value::Object(map) => {
            for (key, child) in map {
                if key != "indicators" {
                    strip_in(child, sample);
                } else if let Value::Array(items) = child {
                    items.iter_mut().for_each(|i| retain_known(i, sample));
                }
            }
        }
        _ => {}
    }
}

fn retain_known(value: &mut Value, sample: &Value) {
    if let (Value::Object(map), Value::Object(known)) = (value, sample) {
        map.retain(|key, child| known.get(key).inspect(|k| retain_known(child, k)).is_some());
    }
}

fn for_each_button(pages: &mut [Page], visit: &mut impl FnMut(&mut Button)) {
    for page in pages {
        for button in &mut page.buttons {
            visit(button);
            if let Some(Action::Folder { pages }) = &mut button.action {
                for_each_button(pages, visit);
            }
        }
    }
}

/// An id that could never be mistaken for a path.
fn safe_id(id: &str) -> bool {
    !matches!(id, "." | "..")
        && !id
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}

fn check_ids(pages: &[Page]) -> std::result::Result<(), Refusal> {
    let bad = || invalid("an id contains characters that are not allowed");
    for page in pages {
        if !safe_id(&page.id) || page.indicators.iter().any(|i| !safe_id(&i.id)) {
            return Err(bad());
        }
        for button in &page.buttons {
            if !safe_id(&button.id) {
                return Err(bad());
            }
            if let Some(Action::Folder { pages }) = &button.action {
                check_ids(pages)?;
            }
        }
    }
    Ok(())
}

/// Something a button of the file does on the PC, with its texts made [`visible`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Label of the button.
    pub label: String,
    /// Never a folder or a page link: those only move around the panel.
    pub action: Action,
}

/// What the user sees before confirming an import.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// One-time id to confirm this import.
    pub id: String,
    /// Pages, folder pages included.
    pub pages: usize,
    pub buttons: usize,
    pub images: usize,
    /// Everything the buttons do on the PC, in file order (folder pages included).
    pub actions: Vec<Entry>,
}

/// Marks shown for a line break and a tab in a typed text.
const NEWLINE_MARK: char = '\u{23ce}';
const TAB_MARK: char = '\u{21e5}';

/// Characters that are invisible, reorder the text around them or pass for something else.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            // Unusual spaces, soft hyphen and other blank or joining characters.
            '\u{a0}' | '\u{ad}' | '\u{34f}' | '\u{115f}' | '\u{1160}' | '\u{1680}'
            | '\u{17b4}' | '\u{17b5}' | '\u{180b}'..='\u{180f}' | '\u{2000}'..='\u{200f}'
            | '\u{2800}' | '\u{3000}' | '\u{3164}' | '\u{ffa0}'
            // Line and paragraph separators, direction controls and invisible operators.
            | '\u{61c}' | '\u{2028}'..='\u{202f}' | '\u{205f}'..='\u{206f}'
            // Other format characters.
            | '\u{600}'..='\u{605}' | '\u{6dd}' | '\u{70f}' | '\u{890}' | '\u{891}' | '\u{8e2}'
            | '\u{feff}' | '\u{fff0}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}'
            | '\u{13430}'..='\u{1345f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
            // Variation selectors (not the emoji one, U+FE0F) and tag characters.
            | '\u{fe00}'..='\u{fe0e}' | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Text from the file as shown to the user: characters that could hide or reorder it are spelt
/// out, and so are the marks of [`visible_typed`], which therefore cannot be faked.
fn visible(text: &str) -> String {
    text.chars()
        .map(|c| {
            if hidden(c) || matches!(c, NEWLINE_MARK | TAB_MARK) {
                c.escape_unicode().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// [`visible`] for a typed text: line breaks are marked and kept, tabs are marked.
fn visible_typed(text: &str) -> String {
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let parts: Vec<String> = line.split('\t').map(visible).collect();
            parts.join(&TAB_MARK.to_string())
        })
        .collect();
    lines.join(&format!("{NEWLINE_MARK}\n"))
}

fn visible_all(texts: &[String]) -> Vec<String> {
    texts.iter().map(|t| visible(t)).collect()
}

fn visible_devices(devices: &[AudioDevice]) -> Vec<AudioDevice> {
    devices
        .iter()
        .map(|d| AudioDevice {
            id: visible(&d.id),
            name: visible(&d.name),
        })
        .collect()
}

/// The action as it is listed, or `None` when it does nothing on the PC. The matches name every
/// kind and field, so that a new one cannot be left out of the preview by accident.
fn shown(action: &Action) -> Option<Action> {
    Some(match action {
        Action::Launch { target, args, cwd } => Action::Launch {
            target: visible(target),
            args: visible_all(args),
            cwd: cwd.as_deref().map(visible),
        },
        Action::Keys { combo } => Action::Keys {
            combo: visible_all(combo),
        },
        Action::Text { text } => Action::Text {
            text: visible_typed(text),
        },
        Action::Macro { steps } => Action::Macro {
            steps: steps.iter().map(shown_step).collect(),
        },
        Action::Media { key } => Action::Media { key: *key },
        Action::MicMute { mode } => Action::MicMute { mode: *mode },
        Action::Volume { level } => Action::Volume { level: *level },
        Action::AudioOutput { devices } => Action::AudioOutput {
            devices: visible_devices(devices),
        },
        Action::System { command } => Action::System { command: *command },
        // Navigation stays on the panel; `Invalid` never passes validation.
        Action::Folder { .. } | Action::OpenPage { .. } | Action::Invalid => return None,
    })
}

fn shown_step(step: &MacroStep) -> MacroStep {
    match step {
        MacroStep::Launch { target, args, cwd } => MacroStep::Launch {
            target: visible(target),
            args: visible_all(args),
            cwd: cwd.as_deref().map(visible),
        },
        MacroStep::Keys { combo } => MacroStep::Keys {
            combo: visible_all(combo),
        },
        MacroStep::Text { text } => MacroStep::Text {
            text: visible_typed(text),
        },
        MacroStep::Media { key } => MacroStep::Media { key: *key },
        MacroStep::MicMute { mode } => MacroStep::MicMute { mode: *mode },
        MacroStep::Volume { level } => MacroStep::Volume { level: *level },
        MacroStep::AudioOutput { devices } => MacroStep::AudioOutput {
            devices: visible_devices(devices),
        },
        MacroStep::Delay { ms } => MacroStep::Delay { ms: *ms },
    }
}

fn describe(pages: &[Page], preview: &mut Preview) {
    for page in pages {
        preview.pages += 1;
        for button in &page.buttons {
            preview.buttons += 1;
            let Some(action) = &button.action else {
                continue;
            };
            if let Some(action) = shown(action) {
                preview.actions.push(Entry {
                    label: visible(&button.label),
                    action,
                });
            }
            if let Action::Folder { pages } = action {
                describe(pages, preview);
            }
        }
    }
}

fn preview(id: String, imported: &Imported) -> Preview {
    let mut preview = Preview {
        id,
        pages: 0,
        buttons: 0,
        images: imported.images.len(),
        actions: Vec::new(),
    };
    describe(&imported.config.pages, &mut preview);
    preview
}

/// The last applied import.
struct Undo {
    /// Automatic backup of the state before it.
    backup: PathBuf,
    /// The config it produced; undo is only offered while the content is still this.
    applied: Config,
}

/// What the import flow remembers between commands.
#[derive(Default)]
pub struct Session {
    pending: Mutex<Option<(String, Imported)>>,
    undo: Mutex<Option<Undo>>,
}

impl Session {
    /// Keeps an accepted file until it is confirmed (replacing any earlier one).
    pub fn hold(&self, imported: Imported) -> Result<Preview> {
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(std::io::Error::other)?;
        let id: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let shown = preview(id.clone(), &imported);
        *lock(&self.pending) = Some((id, imported));
        Ok(shown)
    }

    pub fn cancel(&self) {
        *lock(&self.pending) = None;
    }

    fn take(&self, id: &str) -> Result<Imported> {
        lock(&self.pending)
            .take_if(|(pending, _)| pending == id)
            .map(|(_, imported)| imported)
            .ok_or_else(|| AppError::Input("this import is no longer pending".into()))
    }
}

fn backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Writes a new automatic backup, never over an existing one.
fn write_auto(data_dir: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let dir = backups_dir(data_dir);
    std::fs::create_dir_all(&dir)?;
    let time = unix_now();
    // Numbers follow the highest one of this second, so names keep sorting by age.
    let prefix = format!("{AUTO_PREFIX}{time:012}-");
    let mut n = auto_backups(data_dir)
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            name.strip_prefix(&prefix)?
                .strip_suffix(".json")?
                .parse::<u32>()
                .ok()
        })
        .max()
        .map_or(0, |n| n + 1);
    loop {
        let path = dir.join(format!("{prefix}{n:04}.json"));
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(bytes)
                    .and_then(|()| file.sync_all())
                    .inspect_err(|_| {
                        let _ = std::fs::remove_file(&path);
                    })?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 9999 => n += 1,
            Err(e) => return Err(e.into()),
        }
    }
}

/// The automatic backups, oldest first.
fn auto_backups(data_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(backups_dir(data_dir)) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.starts_with(AUTO_PREFIX) && name.ends_with(".json")
        })
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

/// Keeps the newest [`KEPT_BACKUPS`], `latest` always among them.
fn rotate(data_dir: &Path, latest: &Path) {
    let older: Vec<PathBuf> = auto_backups(data_dir)
        .into_iter()
        .filter(|p| p != latest)
        .collect();
    let excess = older.len().saturating_sub(KEPT_BACKUPS - 1);
    for path in &older[..excess] {
        let _ = std::fs::remove_file(path);
    }
}

/// Stores the pictures and saves the config; the caller holds the save lock. A failure leaves
/// the config as it was (pictures already stored are collected later).
fn replace(state: &AppState, imported: &Imported) -> Result<Config> {
    for png in &imported.images {
        images::store(&state.data_dir, png)?;
    }
    editor::commit(state, imported.onto(&state.config()))
}

/// Applies the held import `id`, after saving the current state as an automatic backup.
pub fn apply(state: &AppState, session: &Session, id: &str) -> Result<Config> {
    let imported = session.take(id)?;
    let _guard = lock(&state.save_lock);
    let current = export(&state.data_dir, &state.config())?;
    // Never replace something that could not be restored.
    parse(&current)
        .map_err(|_| AppError::Config("the current configuration cannot be backed up".into()))?;
    let backup = write_auto(&state.data_dir, &current)?;
    let applied = replace(state, &imported).inspect_err(|_| {
        let _ = std::fs::remove_file(&backup);
    })?;
    rotate(&state.data_dir, &backup);
    *lock(&session.undo) = Some(Undo {
        backup,
        applied: applied.clone(),
    });
    Ok(applied)
}

/// Whether the last import can still be undone: nothing it replaced has changed since.
pub fn can_undo(state: &AppState, session: &Session) -> bool {
    lock(&session.undo)
        .as_ref()
        .is_some_and(|u| u.backup.is_file() && same_content(&u.applied, &state.config()))
}

/// Restores the state saved before the last import.
pub fn undo(state: &AppState, session: &Session) -> Result<Config> {
    let _guard = lock(&state.save_lock);
    let mut slot = lock(&session.undo);
    let last = slot
        .as_ref()
        .filter(|u| same_content(&u.applied, &state.config()))
        .ok_or_else(|| AppError::Input("there is no import to undo".into()))?;
    let before = parse(&read_capped(&last.backup)?)
        .map_err(|_| AppError::Config("the automatic backup cannot be read".into()))?;
    let restored = replace(state, &before)?;
    *slot = None;
    Ok(restored)
}

#[cfg(test)]
mod tests;
