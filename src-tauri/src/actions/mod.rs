//! Button actions. Everything that runs is defined here from the PC's local config; the device
//! only ever names a button id.
//!
//! * [`Action`] is the serde model of the `action` field of a button.
//! * [`Executor`] is the thin OS layer (implemented in `win.rs`), so press handling is testable
//!   with a fake.
//! * Folders are nested pages: a `folder` button carries its own `pages`. The panel opens them
//!   locally and adds a back button; the server only validates ids (nested ones included).

pub mod keys;
pub mod launch;
pub mod win;

use crate::config::Page;
use serde::{Deserialize, Serialize};

/// Deepest folder nesting accepted from the config.
pub const MAX_FOLDER_DEPTH: usize = 3;

/// What a button does when pressed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    /// Opens a program, file, folder or `http(s)` URL with the shell "open" verb.
    Launch {
        target: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        cwd: Option<String>,
    },
    /// Presses a key combination, e.g. `["ctrl", "shift", "esc"]`.
    Keys { combo: Vec<String> },
    /// Sends a media or volume key.
    Media { key: MediaKey },
    /// Mutes or unmutes the default microphone.
    MicMute { mode: MicMode },
    /// Opens nested pages on the panel (the first one is shown).
    Folder { pages: Vec<Page> },
    /// Jumps to a page (top-level or inside a folder) by id.
    OpenPage { page_id: String },
    /// Placeholder for an action that failed to parse; removed when the config is sanitized.
    #[serde(skip)]
    Invalid,
}

/// Media and volume keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
    Stop,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl MediaKey {
    /// Windows virtual-key code of the key.
    pub fn vk(self) -> u16 {
        match self {
            Self::PlayPause => 0xB3,
            Self::Next => 0xB0,
            Self::Previous => 0xB1,
            Self::Stop => 0xB2,
            Self::VolumeUp => 0xAF,
            Self::VolumeDown => 0xAE,
            Self::Mute => 0xAD,
        }
    }
}

/// What a `micMute` button does to the microphone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MicMode {
    Toggle,
    Mute,
    Unmute,
}

impl MicMode {
    /// The mute state wanted given the current one.
    pub fn target(self, currently_muted: bool) -> bool {
        match self {
            Self::Toggle => !currently_muted,
            Self::Mute => true,
            Self::Unmute => false,
        }
    }
}

/// Short failure code sent to the device; never an OS error text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionError {
    /// The action is malformed (should have been removed at load).
    Invalid,
    /// The OS call failed.
    Failed,
}

impl ActionError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Failed => "failed",
        }
    }
}

/// Result of a successful action.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Microphone mute state after the action, when it touched the microphone.
    pub mic_muted: Option<bool>,
}

/// The OS layer. Every method blocks; call them from `spawn_blocking`.
pub trait Executor: Send + Sync + 'static {
    fn launch(&self, target: &str, args: &[String], cwd: Option<&str>) -> Result<(), ActionError>;
    fn send_keys(&self, events: &[keys::KeyEvent]) -> Result<(), ActionError>;
    /// Applies the mode to the default microphone(s) and returns the new muted state.
    fn mic(&self, mode: MicMode) -> Result<bool, ActionError>;
    /// Current mute state of the default microphone, if it can be read.
    fn mic_muted(&self) -> Option<bool>;
}

/// Runs an action on the executor.
pub fn execute(exec: &dyn Executor, action: &Action) -> Result<Outcome, ActionError> {
    match action {
        Action::Launch { target, args, cwd } => {
            if !launch::valid_launch(target, args, cwd.as_deref()) {
                return Err(ActionError::Invalid);
            }
            exec.launch(target, args, cwd.as_deref())?;
            Ok(Outcome::default())
        }
        Action::Keys { combo } => {
            let parsed = keys::parse_combo(combo).ok_or(ActionError::Invalid)?;
            exec.send_keys(&keys::build_sequence(&parsed))?;
            Ok(Outcome::default())
        }
        Action::Media { key } => {
            let key = keys::Key {
                vk: key.vk(),
                extended: keys::is_extended(key.vk()),
            };
            exec.send_keys(&keys::build_sequence(&[key]))?;
            Ok(Outcome::default())
        }
        Action::MicMute { mode } => Ok(Outcome {
            mic_muted: Some(exec.mic(*mode)?),
        }),
        // Navigation happens on the panel; nothing to run on the PC.
        Action::Folder { .. } | Action::OpenPage { .. } => Ok(Outcome::default()),
        Action::Invalid => Err(ActionError::Invalid),
    }
}

/// Whether the action is well formed. Folder pages and `openPage` targets are checked by the
/// config sanitizer, which owns the id sets.
pub fn is_valid_leaf(action: &Action) -> bool {
    match action {
        Action::Launch { target, args, cwd } => launch::valid_launch(target, args, cwd.as_deref()),
        Action::Keys { combo } => keys::parse_combo(combo).is_some(),
        Action::OpenPage { page_id } => !page_id.is_empty() && page_id.len() <= 64,
        Action::Invalid => false,
        Action::Media { .. } | Action::MicMute { .. } | Action::Folder { .. } => true,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Records what would have been executed.
    #[derive(Default)]
    pub struct Fake {
        pub calls: Mutex<Vec<String>>,
        pub muted: Mutex<bool>,
        pub fail: bool,
    }

    impl Executor for Fake {
        fn launch(
            &self,
            target: &str,
            args: &[String],
            cwd: Option<&str>,
        ) -> Result<(), ActionError> {
            if self.fail {
                return Err(ActionError::Failed);
            }
            self.calls
                .lock()
                .unwrap()
                .push(format!("launch {target} {args:?} {cwd:?}"));
            Ok(())
        }
        fn send_keys(&self, events: &[keys::KeyEvent]) -> Result<(), ActionError> {
            if self.fail {
                return Err(ActionError::Failed);
            }
            let list: Vec<String> = events
                .iter()
                .map(|e| format!("{:x}{}", e.vk, if e.up { "^" } else { "v" }))
                .collect();
            self.calls
                .lock()
                .unwrap()
                .push(format!("keys {}", list.join(",")));
            Ok(())
        }
        fn mic(&self, mode: MicMode) -> Result<bool, ActionError> {
            if self.fail {
                return Err(ActionError::Failed);
            }
            let mut muted = self.muted.lock().unwrap();
            *muted = mode.target(*muted);
            self.calls.lock().unwrap().push(format!("mic {mode:?}"));
            Ok(*muted)
        }
        fn mic_muted(&self) -> Option<bool> {
            Some(*self.muted.lock().unwrap())
        }
    }

    #[test]
    fn executes_each_kind_through_the_executor() {
        let fake = Fake::default();
        let run = |json: &str| execute(&fake, &serde_json::from_str::<Action>(json).unwrap());
        run(r#"{"kind":"media","key":"volumeUp"}"#).unwrap();
        run(r#"{"kind":"keys","combo":["ctrl","c"]}"#).unwrap();
        run(r#"{"kind":"launch","target":"notepad.exe","args":["a b"]}"#).unwrap();
        let out = run(r#"{"kind":"micMute","mode":"toggle"}"#).unwrap();
        assert_eq!(out.mic_muted, Some(true));
        let out = run(r#"{"kind":"micMute","mode":"toggle"}"#).unwrap();
        assert_eq!(out.mic_muted, Some(false));
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls[0], "keys afv,af^");
        assert_eq!(calls[1], "keys a2v,43v,43^,a2^");
        assert!(calls[2].starts_with("launch notepad.exe [\"a b\"]"));
    }

    #[test]
    fn refuses_invalid_actions_at_execution_too() {
        let fake = Fake::default();
        let bad = Action::Launch {
            target: "file:///x".into(),
            args: vec![],
            cwd: None,
        };
        assert_eq!(execute(&fake, &bad), Err(ActionError::Invalid));
        let bad = Action::Keys {
            combo: vec!["nope".into()],
        };
        assert_eq!(execute(&fake, &bad), Err(ActionError::Invalid));
        assert_eq!(execute(&fake, &Action::Invalid), Err(ActionError::Invalid));
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn mic_modes() {
        assert!(MicMode::Toggle.target(false));
        assert!(!MicMode::Toggle.target(true));
        assert!(MicMode::Mute.target(true));
        assert!(!MicMode::Unmute.target(true));
    }
}
