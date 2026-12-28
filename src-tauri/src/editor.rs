//! Logic behind the editor commands, kept free of Tauri types so it can be tested.
//!
//! The editor runs in the PC's own webview, but every input is still validated here: configs go
//! through the strict sanitizer, ids are checked before they touch the device store, and saving
//! is atomic and published to the connected panels.

use crate::actions::keys;
use crate::config::{self, Config};
use crate::error::{AppError, Result};
use crate::images;
use crate::presence::{Connection, Transport};
use crate::security::devices::typed_name;
use crate::state::{AppState, lock};
use serde::Serialize;

/// A paired device as the editor lists it (never the token hash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub created_at: u64,
    pub last_seen: u64,
    pub last_transport: Option<Transport>,
    /// Set while the device is connected.
    pub connection: Option<Connection>,
}

/// Outcome of checking a key combo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyCheck {
    pub valid: bool,
    /// Names the key table does not know (or a note when the combo is empty or too long).
    pub invalid: Vec<String>,
}

/// The config currently in force.
pub fn get_config(state: &AppState) -> Config {
    (*state.config()).clone()
}

/// Validates strictly, writes `config.json` atomically and pushes the result to every
/// connected panel. Returns the config as stored.
///
/// The ports and the Wi-Fi settings are not editable from here (see [`set_lan`]): they keep their
/// current values.
pub fn save_config(state: &AppState, mut incoming: Config) -> Result<Config> {
    let _guard = lock(&state.save_lock);
    let current = state.config();
    incoming.port = current.port;
    incoming.lan_enabled = current.lan_enabled;
    incoming.lan_port = current.lan_port;
    incoming.discovery = current.discovery;
    commit(state, incoming)
}

/// The second half of [`save_config`]: validates, writes and publishes. The caller holds the
/// save lock and has set the settings that must not change.
pub(crate) fn commit(state: &AppState, mut incoming: Config) -> Result<Config> {
    incoming.schema_version = config::SCHEMA_VERSION;
    let config = incoming.validated()?;
    config::save(&state.data_dir, &config)?;
    state.sensors_cfg_tx.send_replace(config.sensors.clone());
    state
        .config_tx
        .send_replace(std::sync::Arc::new(config.clone()));
    Ok(config)
}

/// Deletes the stored pictures no button uses. Run once at startup, never after a save: the editor
/// saves by itself and can undo, which may bring back a button and its picture at any time while
/// the app runs.
pub fn collect_images(state: &AppState) {
    let _guard = lock(&state.save_lock);
    // A kept copy of an unreadable config may still refer to images: collect nothing then.
    if !config::has_corrupt_copy(&state.data_dir) {
        let config = state.config();
        let referenced = config.image_ids().into_iter().collect();
        images::collect_garbage(&state.data_dir, &referenced, images::GC_MIN_AGE);
    }
}

/// Turns the Wi-Fi mode and its UDP discovery on or off. Only these two switches change; the
/// Wi-Fi supervisor picks the new config up at once and starts or stops the TLS listener.
pub fn set_lan(state: &AppState, enabled: bool, discovery: bool) -> Result<Config> {
    let _guard = lock(&state.save_lock);
    let mut config = (*state.config()).clone();
    config.lan_enabled = enabled;
    config.discovery = discovery;
    config::save(&state.data_dir, &config)?;
    state
        .config_tx
        .send_replace(std::sync::Arc::new(config.clone()));
    Ok(config)
}

/// Paired devices, newest pairing last.
pub fn list_devices(state: &AppState) -> Vec<DeviceInfo> {
    lock(&state.devices)
        .list()
        .iter()
        .map(|d| DeviceInfo {
            id: d.id.clone(),
            name: d.name.clone(),
            created_at: d.created_at,
            last_seen: d.last_seen,
            last_transport: d.last_transport,
            connection: state.presence.of(&d.id),
        })
        .collect()
}

/// Whether a device id has the shape the store generates (URL-safe base64).
fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Gives a paired device the name the user typed. Devices cannot do this.
pub fn rename_device(state: &AppState, id: &str, name: &str) -> Result<()> {
    if !valid_device_id(id) {
        return Err(AppError::Input("invalid device id".into()));
    }
    let name = typed_name(name).ok_or_else(|| AppError::Input("invalid device name".into()))?;
    if !lock(&state.devices).rename(id, name)? {
        return Err(AppError::Input("the device is not paired".into()));
    }
    Ok(())
}

/// Revokes a device: its token stops working at once and its open connections are closed.
pub fn revoke_device(state: &AppState, id: &str) -> Result<bool> {
    if !valid_device_id(id) {
        return Err(AppError::Input("invalid device id".into()));
    }
    let removed = lock(&state.devices).revoke(id)?;
    if removed {
        state.devices_rev.send_modify(|rev| *rev += 1);
    }
    Ok(removed)
}

/// Checks a key combo against the same table the executor uses.
pub fn validate_keys(combo: &[String]) -> KeyCheck {
    let invalid = keys::invalid_in_combo(combo);
    KeyCheck {
        valid: invalid.is_empty(),
        invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::tests::Fake;
    use crate::config::{Button, Page};
    use crate::security::devices::DeviceStore;
    use crate::sensors::Snapshot;
    use crate::server::layout_message;
    use std::path::PathBuf;
    use std::sync::Arc;
    use tokio::sync::watch;

    fn state(name: &str) -> (Arc<AppState>, PathBuf) {
        let dir = std::env::temp_dir().join(format!("sidedeck-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let devices = DeviceStore::open(dir.join("devices.json")).unwrap();
        let (_tx, rx) = watch::channel(Some(Arc::new(Snapshot::default())));
        let (_ltx, lrx) = watch::channel(false);
        let state = AppState::new(
            dir.clone(),
            Config::default(),
            watch::channel(Default::default()).0,
            devices,
            rx,
            Arc::new(Fake::default()),
            lrx,
        );
        (state, dir)
    }

    fn button(id: &str, action: Option<&str>) -> Button {
        let action = action
            .map(|a| format!(r#","action":{a}"#))
            .unwrap_or_default();
        serde_json::from_str(&format!(r#"{{"id":"{id}","label":"L"{action}}}"#)).unwrap()
    }

    fn with_buttons(buttons: Vec<Button>) -> Config {
        Config {
            pages: vec![Page {
                id: "p".into(),
                name: "P".into(),
                columns: 3,
                rows: 3,
                buttons,
                indicators: Vec::new(),
                auto_show: None,
            }],
            ..Config::default()
        }
    }

    #[test]
    fn save_writes_atomically_and_publishes() {
        let (state, dir) = state("editor-save");
        let rx = state.config_tx.subscribe();
        let config = with_buttons(vec![button("a", Some(r#"{"kind":"media","key":"next"}"#))]);
        let saved = save_config(&state, config.clone()).unwrap();
        assert_eq!(saved, config);
        assert_eq!(*state.config(), config);
        assert!(rx.has_changed().unwrap());
        assert!(!dir.join("config.json.tmp").exists());
        let on_disk: Config =
            serde_json::from_str(&std::fs::read_to_string(dir.join("config.json")).unwrap())
                .unwrap();
        assert_eq!(on_disk, config);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A stored image that is old enough to be collected.
    fn old_image(dir: &std::path::Path, content: &[u8]) -> PathBuf {
        let id = images::store(dir, content).unwrap();
        let path = images::images_dir(dir).join(format!("{id}.png"));
        let then = std::time::SystemTime::now() - images::GC_MIN_AGE * 2;
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(then)
            .unwrap();
        path
    }

    fn corrupt_copies(dir: &std::path::Path) -> Vec<Vec<u8>> {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("config.corrupt-")
            })
            .map(|e| std::fs::read(e.path()).unwrap())
            .collect()
    }

    #[test]
    fn old_unreferenced_images_are_collected_at_startup_only() {
        let (state, dir) = state("editor-gc");
        let image = old_image(&dir, b"unused");
        save_config(&state, Config::default()).unwrap();
        // A save keeps them: undo may bring the button back.
        assert!(image.exists());
        collect_images(&state);
        assert!(!image.exists());
        assert!(corrupt_copies(&dir).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_config_is_copied_and_its_images_are_never_collected() {
        let (state, dir) = state("editor-corrupt");
        let image = old_image(&dir, b"referenced by the broken file");
        let broken: &[u8] = b"{\"pages\": [ \xff truncated";
        std::fs::write(dir.join("config.json"), broken).unwrap();

        save_config(&state, Config::default()).unwrap();
        collect_images(&state);
        assert_eq!(corrupt_copies(&dir), [broken.to_vec()]);
        assert!(image.exists());
        save_config(&state, Config::default()).unwrap();
        set_lan(&state, true, false).unwrap();
        assert_eq!(corrupt_copies(&dir).len(), 1);
        assert!(image.exists());

        // A second broken file gets its own copy, even within the same second.
        std::fs::write(dir.join("config.json"), "not json").unwrap();
        set_lan(&state, false, true).unwrap();
        let copies = corrupt_copies(&dir);
        assert_eq!(copies.len(), 2);
        assert!(copies.contains(&broken.to_vec()) && copies.contains(&b"not json".to_vec()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_theme_the_editor_offers_is_saved_and_reaches_the_panel() {
        let (state, dir) = state("editor-themes");
        let listed = include_str!("../../src/lib/api/config.ts")
            .split_once("export const THEMES = [")
            .and_then(|(_, rest)| rest.split_once(']'))
            .unwrap()
            .0;
        let themes: Vec<&str> = listed.split('"').skip(1).step_by(2).collect();
        assert!(
            themes.contains(&"scope") && themes.contains(&"crt"),
            "{themes:?}"
        );
        for theme in themes {
            // As the editor sends it: the whole config as JSON.
            let mut json = serde_json::to_value(get_config(&state)).unwrap();
            json["theme"] = theme.into();
            let saved = save_config(&state, serde_json::from_value(json).unwrap()).unwrap();
            assert_eq!(layout_message(&saved)["theme"], theme);
            assert_eq!(config::load_or_create(&dir).unwrap().theme, saved.theme);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_buttons_are_listed_and_nothing_changes() {
        let (state, dir) = state("editor-invalid");
        let before = get_config(&state);
        let config = with_buttons(vec![
            button("ok", None),
            button(
                "badkeys",
                Some(r#"{"kind":"keys","combo":["ctrl","nope"]}"#),
            ),
            button(
                "badurl",
                Some(r#"{"kind":"launch","target":"javascript:1"}"#),
            ),
            button("ok", None),
        ]);
        let err = save_config(&state, config).unwrap_err().to_string();
        for needle in ["badkeys", "badurl", "duplicate id"] {
            assert!(err.contains(needle), "{err}");
        }
        assert!(!err.contains("nope"), "arguments must not be echoed: {err}");
        assert_eq!(get_config(&state), before);
        assert!(!state.config_tx.subscribe().has_changed().unwrap());
        assert!(!dir.join("config.json").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn colors_and_dangling_links_are_rejected_not_dropped() {
        let (state, dir) = state("editor-strict");
        let mut b = button("c", None);
        b.color = Some("red".into());
        let err = save_config(&state, with_buttons(vec![b])).unwrap_err();
        assert!(err.to_string().contains("color"));
        let link = button("l", Some(r#"{"kind":"openPage","pageId":"ghost"}"#));
        let err = save_config(&state, with_buttons(vec![link])).unwrap_err();
        assert!(err.to_string().contains("missing page"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn port_and_lan_cannot_be_changed_from_the_editor() {
        let (state, dir) = state("editor-port");
        let config = Config {
            port: 5000,
            lan_enabled: true,
            ..Config::default()
        };
        let saved = save_config(&state, config).unwrap();
        assert_eq!(saved.port, crate::config::DEFAULT_PORT);
        assert!(!saved.lan_enabled);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_lan_flips_only_the_wifi_switches_and_persists() {
        let (state, dir) = state("editor-lan");
        let before = state.config();
        assert!(!before.lan_enabled && before.discovery);
        let saved = set_lan(&state, true, false).unwrap();
        assert!(saved.lan_enabled && !saved.discovery);
        assert_eq!(saved.pages, before.pages);
        assert_eq!(saved.port, before.port);
        assert_eq!(saved.lan_port, before.lan_port);
        assert!(state.config().lan_enabled);
        let on_disk = config::load_or_create(&dir).unwrap();
        assert!(on_disk.lan_enabled && !on_disk.discovery);
        // The regular save cannot undo it.
        let again = save_config(&state, Config::default()).unwrap();
        assert!(again.lan_enabled && !again.discovery);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn indicators_are_validated_strictly_and_saved() {
        let (state, dir) = state("editor-indicators");
        let mut config = Config::default();
        let saved = save_config(&state, config.clone()).unwrap();
        assert_eq!(saved.pages[0].indicators.len(), 13);

        // An overlapping indicator is refused and nothing changes.
        let first = config.pages[0].indicators[0].clone();
        let mut clash = first.clone();
        clash.id = "clash".into();
        config.pages[0].indicators.push(clash);
        let err = save_config(&state, config).unwrap_err().to_string();
        assert!(err.contains("clash") && err.contains("overlaps"), "{err}");
        assert_eq!(get_config(&state), saved);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_editor_cannot_roll_the_schema_version_back() {
        let (state, dir) = state("editor-schema");
        let config = Config {
            schema_version: 0,
            ..Config::default()
        };
        let saved = save_config(&state, config).unwrap();
        assert_eq!(saved.schema_version, config::SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reset_page_is_valid_and_can_be_swapped_in() {
        let (state, dir) = state("editor-reset");
        let mut config = get_config(&state);
        config.pages[0].indicators.clear();
        config.pages[0] = crate::commands::reset_default_page();
        let saved = save_config(&state, config).unwrap();
        assert_eq!(saved.pages[0], config::sensors_page());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn layout_broadcast_reaches_subscribers_with_the_new_button() {
        let (state, dir) = state("editor-broadcast");
        let mut rx = state.config_tx.subscribe();
        rx.borrow_and_update();
        let config = with_buttons(vec![button("fresh", None)]);
        save_config(&state, config).unwrap();
        assert!(rx.has_changed().unwrap());
        let message = layout_message(&rx.borrow_and_update());
        assert_eq!(message["type"], "layout");
        assert_eq!(message["pages"][0]["buttons"][0]["id"], "fresh");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn revoking_blocks_the_token_and_notifies_connections() {
        let (state, dir) = state("editor-revoke");
        let (id, token) = lock(&state.devices).add("Tablet", 100).unwrap();
        assert_eq!(list_devices(&state).len(), 1);
        assert!(lock(&state.devices).authenticate(&token, 200).is_some());
        let mut rev = state.devices_rev.subscribe();
        assert!(revoke_device(&state, &id).unwrap());
        assert!(rev.has_changed().unwrap());
        rev.borrow_and_update();
        assert!(lock(&state.devices).authenticate(&token, 300).is_none());
        assert!(!lock(&state.devices).contains(&id));
        assert!(list_devices(&state).is_empty());
        // Unknown or malformed ids change nothing.
        assert!(!revoke_device(&state, "nope").unwrap());
        assert!(!rev.has_changed().unwrap());
        assert!(revoke_device(&state, "../x").is_err());
        assert!(revoke_device(&state, "").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sensor_settings_reach_the_sampler_and_a_zero_port_is_refused() {
        let (state, dir) = state("editor-sensors");
        let mut rx = state.sensors_cfg_tx.subscribe();
        let mut config = Config::default();
        config.sensors.afterburner_enabled = false;
        config.sensors.lhm_port = 9000;
        save_config(&state, config).unwrap();
        assert!(rx.has_changed().unwrap());
        let seen = rx.borrow_and_update().clone();
        assert!(!seen.afterburner_enabled && seen.lhm_port == 9000);
        let mut bad = Config::default();
        bad.sensors.lhm_port = 0;
        assert!(
            save_config(&state, bad)
                .unwrap_err()
                .to_string()
                .contains("port")
        );
        assert!(!rx.has_changed().unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn device_listing_never_exposes_the_hash() {
        let (state, dir) = state("editor-devices");
        lock(&state.devices).add("Tablet", 100).unwrap();
        let json = serde_json::to_string(&list_devices(&state)).unwrap();
        assert!(!json.to_ascii_lowercase().contains("hash"));
        assert!(json.contains("Tablet"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn key_validation_uses_the_executor_table() {
        let names = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(validate_keys(&names(&["ctrl", "shift", "esc"])).valid);
        let bad = validate_keys(&names(&["ctrl", "banana"]));
        assert!(!bad.valid);
        assert_eq!(bad.invalid, ["banana"]);
        assert!(!validate_keys(&[]).valid);
    }
}
