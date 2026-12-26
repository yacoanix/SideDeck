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
pub mod macros;
pub mod sound;
pub mod typing;
pub mod win;

use crate::config::Page;
use macros::MacroStep;
use serde::{Deserialize, Serialize};
use sound::{AudioDevice, SoundCommand};

/// Deepest folder nesting accepted from the config.
pub const MAX_FOLDER_DEPTH: usize = 3;

/// What a button does when pressed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Sets the volume of the default output device, in percent.
    Volume { level: u8 },
    /// Switches the default output device, or cycles through several.
    AudioOutput { devices: Vec<AudioDevice> },
    /// Opens nested pages on the panel (the first one is shown).
    Folder { pages: Vec<Page> },
    /// Jumps to a page (top-level or inside a folder) by id.
    OpenPage { page_id: String },
    /// Types a Unicode text.
    Text { text: String },
    /// Locks, sleeps, turns the screen off, restarts or shuts down the PC.
    System { command: SystemCommand },
    /// Runs several steps in order (see [`macros`]).
    Macro { steps: Vec<MacroStep> },
    /// Placeholder for an action that failed to parse; removed when the config is sanitized.
    #[serde(skip)]
    Invalid,
}

impl Action {
    /// Whether the panel must ask for a second tap whatever the button says.
    pub fn always_confirms(&self) -> bool {
        matches!(
            self,
            Self::System {
                command: SystemCommand::Restart | SystemCommand::Shutdown
            }
        )
    }

    /// Whether the panel handles it itself, without ever sending a press.
    pub fn is_navigation(&self) -> bool {
        matches!(self, Self::Folder { .. } | Self::OpenPage { .. })
    }
}

/// What a `system` button does. Nothing here forces applications closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SystemCommand {
    Lock,
    Sleep,
    DisplayOff,
    Restart,
    Shutdown,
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
    /// A macro step or a text took too long.
    Timeout,
    /// A text is being typed, so the keyboard takes nothing else.
    Busy,
}

impl ActionError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Failed => "failed",
            Self::Timeout => "timeout",
            Self::Busy => "busy",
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
    fn send_text(&self, strokes: &[keys::TextStroke]) -> Result<(), ActionError>;
    fn system(&self, command: SystemCommand) -> Result<(), ActionError>;
    /// Applies the mode to the default microphone(s) and returns the new muted state.
    fn mic(&self, mode: MicMode) -> Result<bool, ActionError>;
    /// Current mute state of the default microphone, if it can be read.
    fn mic_muted(&self) -> Option<bool>;
    fn sound(&self, command: SoundCommand<'_>) -> Result<(), ActionError>;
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
        Action::Volume { level } => {
            if !sound::valid_level(*level) {
                return Err(ActionError::Invalid);
            }
            exec.sound(SoundCommand::Volume(*level))?;
            Ok(Outcome::default())
        }
        Action::AudioOutput { devices } => {
            if !sound::valid_devices(devices) {
                return Err(ActionError::Invalid);
            }
            exec.sound(SoundCommand::Output(devices))?;
            Ok(Outcome::default())
        }
        Action::Text { text } => {
            if !keys::valid_text(text) {
                return Err(ActionError::Invalid);
            }
            exec.send_text(&keys::text_sequence(text))?;
            Ok(Outcome::default())
        }
        Action::System { command } => {
            exec.system(*command)?;
            Ok(Outcome::default())
        }
        // Macros take time and are run by `macros::run`, never through this function.
        Action::Macro { .. } => Err(ActionError::Invalid),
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
        Action::Text { text } => keys::valid_text(text),
        Action::Macro { steps } => macros::valid_steps(steps),
        Action::Volume { level } => sound::valid_level(*level),
        Action::AudioOutput { devices } => sound::valid_devices(devices),
        Action::Media { .. }
        | Action::MicMute { .. }
        | Action::Folder { .. }
        | Action::System { .. } => true,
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
        /// Only `launch` fails.
        pub fail_launch: bool,
        /// How long each key or text call takes.
        pub step_sleep: std::time::Duration,
    }

    impl Executor for Fake {
        fn launch(
            &self,
            target: &str,
            args: &[String],
            cwd: Option<&str>,
        ) -> Result<(), ActionError> {
            if self.fail || self.fail_launch {
                return Err(ActionError::Failed);
            }
            self.calls
                .lock()
                .unwrap()
                .push(format!("launch {target} {args:?} {cwd:?}"));
            Ok(())
        }
        fn send_keys(&self, events: &[keys::KeyEvent]) -> Result<(), ActionError> {
            std::thread::sleep(self.step_sleep);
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
        fn send_text(&self, strokes: &[keys::TextStroke]) -> Result<(), ActionError> {
            std::thread::sleep(self.step_sleep);
            if self.fail {
                return Err(ActionError::Failed);
            }
            let list: Vec<String> = strokes
                .iter()
                .map(|s| {
                    let kind = if s.unicode { "u" } else { "k" };
                    format!("{kind}{:x}{}", s.code, if s.up { "^" } else { "v" })
                })
                .collect();
            self.calls
                .lock()
                .unwrap()
                .push(format!("text {}", list.join(",")));
            Ok(())
        }
        fn system(&self, command: SystemCommand) -> Result<(), ActionError> {
            if self.fail {
                return Err(ActionError::Failed);
            }
            self.calls
                .lock()
                .unwrap()
                .push(format!("system {command:?}"));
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
        fn sound(&self, command: SoundCommand<'_>) -> Result<(), ActionError> {
            if self.fail {
                return Err(ActionError::Failed);
            }
            self.calls
                .lock()
                .unwrap()
                .push(format!("sound {command:?}"));
            Ok(())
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
    fn text_and_system_actions_round_trip_and_reach_the_executor() {
        let fake = Fake::default();
        for json in [
            r#"{"kind":"text","text":"a\n"}"#,
            r#"{"kind":"system","command":"lock"}"#,
            r#"{"kind":"system","command":"sleep"}"#,
            r#"{"kind":"system","command":"displayOff"}"#,
            r#"{"kind":"system","command":"restart"}"#,
            r#"{"kind":"system","command":"shutdown"}"#,
        ] {
            let action: Action = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&action).unwrap(), json);
            assert!(is_valid_leaf(&action));
            execute(&fake, &action).unwrap();
        }
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls[0], "text u61v,u61^,kdv,kd^");
        assert_eq!(
            calls[1..],
            [
                "system Lock",
                "system Sleep",
                "system DisplayOff",
                "system Restart",
                "system Shutdown"
            ]
        );
        assert!(serde_json::from_str::<Action>(r#"{"kind":"system","command":"format"}"#).is_err());
    }

    #[test]
    fn sound_actions_round_trip_and_reach_the_executor() {
        let fake = Fake::default();
        for json in [
            r#"{"kind":"volume","level":0}"#,
            r#"{"kind":"audioOutput","devices":[{"id":"a","name":"A"}]}"#,
        ] {
            let action: Action = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&action).unwrap(), json);
            assert!(is_valid_leaf(&action));
            execute(&fake, &action).unwrap();
        }
        for bad in [
            Action::Volume { level: 101 },
            Action::AudioOutput { devices: vec![] },
        ] {
            assert!(!is_valid_leaf(&bad));
            assert_eq!(execute(&fake, &bad), Err(ActionError::Invalid));
        }
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0], "sound Volume(0)");
        let failing = Fake {
            fail: true,
            ..Fake::default()
        };
        let action = Action::Volume { level: 50 };
        assert_eq!(execute(&failing, &action), Err(ActionError::Failed));
    }

    #[test]
    fn only_restart_and_shutdown_always_confirm() {
        let system = |command| Action::System { command };
        assert!(system(SystemCommand::Restart).always_confirms());
        assert!(system(SystemCommand::Shutdown).always_confirms());
        assert!(!system(SystemCommand::Sleep).always_confirms());
        assert!(!system(SystemCommand::Lock).always_confirms());
    }

    #[test]
    fn mic_modes() {
        assert!(MicMode::Toggle.target(false));
        assert!(!MicMode::Toggle.target(true));
        assert!(MicMode::Mute.target(true));
        assert!(!MicMode::Unmute.target(true));
    }
}
