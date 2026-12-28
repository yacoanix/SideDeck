//! Paired devices, stored in `devices.json`. Only the SHA-256 hash of each token is persisted.

use super::{ct_eq, hash_token, new_token, random_bytes};
use crate::error::Result;
use crate::presence::Transport;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const MAX_NAME_CHARS: usize = 64;
/// Minimum seconds between `lastSeen` writes for the same device.
const LAST_SEEN_GRANULARITY: u64 = 60;

/// A paired device as stored on disk. Timestamps are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Stable public identifier (not a secret).
    pub id: String,
    /// Human-readable name given by the device while pairing.
    pub name: String,
    /// Hex SHA-256 of the token.
    pub token_hash: String,
    /// Pairing time.
    pub created_at: u64,
    /// Last time it was connected.
    pub last_seen: u64,
    /// The listener of its latest connection; unknown until it has connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_transport: Option<Transport>,
}

/// File-backed list of paired devices.
#[derive(Debug)]
pub struct DeviceStore {
    path: PathBuf,
    devices: Vec<Device>,
}

/// Characters that draw nothing or reorder the text around them.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// A name typed by the user on the PC: trimmed, and refused (never altered) when it is empty,
/// too long or has control or invisible characters.
pub fn typed_name(raw: &str) -> Option<String> {
    let name = raw.trim();
    let usable = !name.is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(|c| c.is_control() || invisible(c));
    usable.then(|| name.to_owned())
}

/// Normalizes a device-supplied name: drops control characters, trims, bounds the length.
/// Returns `None` when nothing usable is left.
pub fn clean_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !invisible(*c))
        .collect();
    let name: String = cleaned.trim().chars().take(MAX_NAME_CHARS).collect();
    let name = name.trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Like [`clean_name`] but falls back to a generic name.
pub fn sanitize_name(raw: &str) -> String {
    clean_name(raw).unwrap_or_else(|| "Device".to_owned())
}

impl DeviceStore {
    /// Opens the store at `path`; a missing file is an empty store.
    pub fn open(path: PathBuf) -> Result<Self> {
        let devices = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, devices })
    }

    /// Registers a device and returns `(device id, plaintext token)`. The token is returned
    /// exactly once; only its hash is kept.
    pub fn add(&mut self, name: &str, now: u64) -> Result<(String, String)> {
        let token = new_token();
        let id = URL_SAFE_NO_PAD.encode(random_bytes::<12>());
        self.devices.push(Device {
            id: id.clone(),
            name: sanitize_name(name),
            token_hash: hash_token(&token),
            created_at: now,
            last_seen: now,
            last_transport: None,
        });
        self.save()?;
        Ok((id, token))
    }

    /// Returns the id of the device owning `token`, if any, and refreshes its `lastSeen`.
    pub fn authenticate(&mut self, token: &str, now: u64) -> Option<String> {
        let hash = hash_token(token);
        // Compare against every entry (no early exit on the first match).
        let mut found = None;
        for (i, d) in self.devices.iter().enumerate() {
            if ct_eq(d.token_hash.as_bytes(), hash.as_bytes()) {
                found = Some(i);
            }
        }
        let i = found?;
        if now.saturating_sub(self.devices[i].last_seen) >= LAST_SEEN_GRANULARITY {
            self.devices[i].last_seen = now;
            // A failed write must not reject a valid device.
            let _ = self.save();
        }
        Some(self.devices[i].id.clone())
    }

    /// Records a connection, or its end. A failed write is ignored: it is only information.
    pub fn seen(&mut self, id: &str, transport: Transport, now: u64) {
        let Some(device) = self.devices.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if device.last_seen == now && device.last_transport == Some(transport) {
            return;
        }
        device.last_seen = now;
        device.last_transport = Some(transport);
        let _ = self.save();
    }

    /// Changes the name shown on the PC. Returns whether the device exists.
    pub fn rename(&mut self, id: &str, name: String) -> Result<bool> {
        let Some(i) = self.devices.iter().position(|d| d.id == id) else {
            return Ok(false);
        };
        let previous = std::mem::replace(&mut self.devices[i].name, name);
        if let Err(e) = self.save() {
            self.devices[i].name = previous;
            return Err(e);
        }
        Ok(true)
    }

    /// Whether a device id is still paired.
    pub fn contains(&self, id: &str) -> bool {
        self.devices.iter().any(|d| d.id == id)
    }

    /// Removes a device; its token stops working immediately. Returns whether it existed.
    pub fn revoke(&mut self, id: &str) -> Result<bool> {
        let before = self.devices.len();
        self.devices.retain(|d| d.id != id);
        let removed = self.devices.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Paired devices (hashes included; never send this to the device).
    pub fn list(&self) -> &[Device] {
        &self.devices
    }

    fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.devices)?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sidedeck-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("devices.json")
    }

    fn cleanup(path: &std::path::Path) {
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn only_the_hash_is_persisted() {
        let path = temp_path("devices-hash");
        let mut store = DeviceStore::open(path.clone()).unwrap();
        let (id, token) = store.add("Tablet", 100).unwrap();
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains(&token), "plaintext token leaked to disk");
        assert!(on_disk.contains(&hash_token(&token)));
        assert!(on_disk.contains(&id));
        cleanup(&path);
    }

    #[test]
    fn authenticates_and_survives_reload() {
        let path = temp_path("devices-reload");
        let mut store = DeviceStore::open(path.clone()).unwrap();
        let (id, token) = store.add("Tablet", 100).unwrap();
        assert_eq!(store.authenticate(&token, 200), Some(id.clone()));
        assert_eq!(store.authenticate("wrong", 200), None);

        let mut reopened = DeviceStore::open(path.clone()).unwrap();
        assert_eq!(reopened.authenticate(&token, 300), Some(id));
        assert_eq!(reopened.list()[0].last_seen, 300);
        cleanup(&path);
    }

    #[test]
    fn revoked_token_stops_working() {
        let path = temp_path("devices-revoke");
        let mut store = DeviceStore::open(path.clone()).unwrap();
        let (id, token) = store.add("Tablet", 100).unwrap();
        assert!(store.revoke(&id).unwrap());
        assert!(!store.contains(&id));
        assert_eq!(store.authenticate(&token, 200), None);
        assert!(!store.revoke(&id).unwrap());
        cleanup(&path);
    }

    #[test]
    fn rename_and_connections_survive_a_reload() {
        let path = temp_path("devices-rename");
        let mut store = DeviceStore::open(path.clone()).unwrap();
        let (id, token) = store.add("SM-T220", 100).unwrap();
        assert_eq!(store.list()[0].last_transport, None);
        assert!(store.rename(&id, "Sofa".into()).unwrap());
        assert!(!store.rename("missing", "Sofa".into()).unwrap());
        store.seen(&id, Transport::Wifi, 500);
        let mut reopened = DeviceStore::open(path.clone()).unwrap();
        assert_eq!(reopened.list()[0].name, "Sofa");
        assert_eq!(reopened.list()[0].last_seen, 500);
        assert_eq!(reopened.list()[0].last_transport, Some(Transport::Wifi));
        assert_eq!(reopened.authenticate(&token, 501), Some(id));
        cleanup(&path);
    }

    #[test]
    fn a_file_without_the_transport_still_opens() {
        let path = temp_path("devices-old");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let old = r#"[{"id":"a","name":"Tablet","tokenHash":"00","createdAt":1,"lastSeen":2}]"#;
        std::fs::write(&path, old).unwrap();
        let store = DeviceStore::open(path.clone()).unwrap();
        assert_eq!(store.list()[0].last_transport, None);
        cleanup(&path);
    }

    #[test]
    fn typed_names_are_refused_rather_than_altered() {
        assert_eq!(
            typed_name("  Salon tablet  "),
            Some("Salon tablet".to_owned())
        );
        assert_eq!(
            typed_name("Ni\u{f1}o \u{1F4F1}"),
            Some("Ni\u{f1}o \u{1F4F1}".to_owned())
        );
        for bad in ["", "   ", "a\nb", "a\u{0}", "a\u{202E}b", "\u{200B}"] {
            assert_eq!(typed_name(bad), None, "{bad:?}");
        }
        assert!(typed_name(&"x".repeat(MAX_NAME_CHARS)).is_some());
        assert_eq!(typed_name(&"x".repeat(MAX_NAME_CHARS + 1)), None);
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("  Tab\u{0}let\n "), "Tablet");
        assert_eq!(sanitize_name("   "), "Device");
        assert_eq!(clean_name(" \n\t "), None);
        assert_eq!(clean_name("  Tab  "), Some("Tab".to_owned()));
        assert_eq!(
            sanitize_name(&"x".repeat(500)).chars().count(),
            MAX_NAME_CHARS
        );
    }
}
