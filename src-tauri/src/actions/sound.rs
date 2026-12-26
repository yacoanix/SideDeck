//! Sound actions: the volume and the choice of the default output device. The model, its limits
//! and which device to switch to live here; the Core Audio calls are in `win/audio.rs`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Highest volume level, in percent.
pub const MAX_LEVEL: u8 = 100;
/// Most devices one button cycles through.
pub const MAX_DEVICES: usize = 8;
/// Longest endpoint id and device name, in characters.
pub const MAX_ID_CHARS: usize = 256;
pub const MAX_NAME_CHARS: usize = 128;

/// An output device as the config keeps it. Neither field is ever sent to a panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    /// Core Audio endpoint id; it only means something on this PC.
    pub id: String,
    /// Friendly name, to show the device while it is not connected.
    pub name: String,
}

/// What the executor is asked to do.
#[derive(Debug, Clone, Copy)]
pub enum SoundCommand<'a> {
    /// Volume of the default output, in percent.
    Volume(u8),
    /// One device to switch to, or several to cycle through.
    Output(&'a [AudioDevice]),
}

pub fn valid_level(level: u8) -> bool {
    level <= MAX_LEVEL
}

fn valid_text(text: &str, max: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

/// One to [`MAX_DEVICES`] distinct devices with usable ids and names.
pub fn valid_devices(devices: &[AudioDevice]) -> bool {
    let mut seen = HashSet::new();
    (1..=MAX_DEVICES).contains(&devices.len())
        && devices.iter().all(|d| {
            valid_text(&d.id, MAX_ID_CHARS)
                && valid_text(&d.name, MAX_NAME_CHARS)
                && seen.insert(d.id.as_str())
        })
}

/// The id to make the default output. `current` is the default now and `active` the ids of the
/// devices that can be used. A single device is chosen while it is active. A list is followed
/// from the current one, skipping what is not active (which may leave the current one); when the
/// current one is not in the list, the first active one is taken. `None` when none is active.
pub fn next_output<'a>(
    devices: &'a [AudioDevice],
    current: Option<&str>,
    active: &[String],
) -> Option<&'a str> {
    let start = current
        .and_then(|id| devices.iter().position(|d| d.id == id))
        .map_or(0, |i| i + 1);
    (0..devices.len())
        .map(|n| devices[(start + n) % devices.len()].id.as_str())
        .find(|id| active.iter().any(|a| a == id))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str) -> AudioDevice {
        AudioDevice {
            id: id.into(),
            name: format!("Device {id}"),
        }
    }

    fn list(ids: &[&str]) -> Vec<AudioDevice> {
        ids.iter().map(|id| device(id)).collect()
    }

    fn next<'a>(
        devices: &'a [AudioDevice],
        current: Option<&str>,
        active: &[&str],
    ) -> Option<&'a str> {
        let active: Vec<String> = active.iter().map(|&a| a.to_owned()).collect();
        next_output(devices, current, &active)
    }

    #[test]
    fn a_single_device_is_chosen_only_while_active() {
        let one = list(&["a"]);
        assert_eq!(next(&one, Some("b"), &["a", "b"]), Some("a"));
        assert_eq!(next(&one, Some("a"), &["a"]), Some("a"));
        assert_eq!(next(&one, None, &["a"]), Some("a"));
        assert_eq!(next(&one, Some("b"), &["b"]), None);
    }

    #[test]
    fn a_list_is_cycled_from_the_current_device() {
        let three = list(&["a", "b", "c"]);
        let all = ["a", "b", "c", "x"];
        assert_eq!(next(&three, Some("a"), &all), Some("b"));
        assert_eq!(next(&three, Some("b"), &all), Some("c"));
        assert_eq!(next(&three, Some("c"), &all), Some("a"));
    }

    #[test]
    fn missing_devices_are_skipped() {
        let three = list(&["a", "b", "c"]);
        assert_eq!(next(&three, Some("a"), &["a", "c"]), Some("c"));
        assert_eq!(next(&three, Some("c"), &["b", "c"]), Some("b"));
        assert_eq!(next(&three, Some("b"), &["b"]), Some("b"));
        assert_eq!(next(&three, Some("x"), &["x"]), None);
    }

    #[test]
    fn an_unlisted_current_device_goes_to_the_first_available() {
        let three = list(&["a", "b", "c"]);
        assert_eq!(next(&three, Some("x"), &["x", "a", "b"]), Some("a"));
        assert_eq!(next(&three, Some("x"), &["x", "c", "b"]), Some("b"));
        assert_eq!(next(&three, None, &["c"]), Some("c"));
    }

    #[test]
    fn levels_and_device_lists_are_limited() {
        assert!(valid_level(0) && valid_level(100));
        assert!(!valid_level(101));
        assert!(!valid_devices(&[]));
        assert!(valid_devices(&list(&["a"])));
        let many: Vec<_> = (0..=MAX_DEVICES).map(|n| device(&n.to_string())).collect();
        assert!(valid_devices(&many[..MAX_DEVICES]));
        assert!(!valid_devices(&many));
        assert!(!valid_devices(&list(&["a", "a"])));
        for (id, name) in [
            (String::new(), "n".into()),
            ("i".into(), String::new()),
            ("i\0".into(), "n".into()),
            ("i".into(), "n\n".into()),
            ("i".repeat(MAX_ID_CHARS + 1), "n".into()),
            ("i".into(), "n".repeat(MAX_NAME_CHARS + 1)),
        ] {
            assert!(!valid_devices(&[AudioDevice { id, name }]));
        }
        assert!(valid_devices(&[AudioDevice {
            id: "i".repeat(MAX_ID_CHARS),
            name: "\u{f1}".repeat(MAX_NAME_CHARS),
        }]));
    }
}
