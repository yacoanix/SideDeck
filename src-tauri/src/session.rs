//! Detects whether the Windows session is locked so the panel can switch its screen off.
//!
//! Polling `OpenInputDesktop` every 2 s needs no admin rights and no hidden window: while the
//! session is locked (or a secure desktop such as the lock screen or UAC is up) the input
//! desktop is not the user's `Default` desktop.

use std::time::Duration;
use tokio::sync::watch;

/// Poll interval of the lock monitor.
const POLL: Duration = Duration::from_secs(2);

/// Name of the interactive desktop of an unlocked session.
const USER_DESKTOP: &str = "Default";

/// Whether the input desktop name means the screen should be off. `None` (the desktop cannot
/// be opened or named) happens on the secure desktop and counts as locked.
pub fn desktop_is_locked(name: Option<&str>) -> bool {
    name.is_none_or(|n| !n.eq_ignore_ascii_case(USER_DESKTOP))
}

/// Publishes a probe result and reports whether the value changed.
pub fn publish(tx: &watch::Sender<bool>, locked: bool) -> bool {
    tx.send_if_modified(|current| {
        let changed = *current != locked;
        *current = locked;
        changed
    })
}

/// Name of the current input desktop, if it can be read.
#[allow(unsafe_code)]
fn input_desktop_name() -> Option<String> {
    use windows::Win32::System::StationsAndDesktops::{
        CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
        OpenInputDesktop, UOI_NAME,
    };
    // SAFETY: the handle is closed before returning and the buffer outlives the call.
    unsafe {
        let desktop =
            OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS).ok()?;
        let mut buf = [0u16; 128];
        let mut needed = 0u32;
        let result = GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(desktop.0),
            UOI_NAME,
            Some(buf.as_mut_ptr().cast()),
            std::mem::size_of_val(&buf) as u32,
            Some(&mut needed),
        );
        let _ = CloseDesktop(desktop);
        result.ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

/// Starts the 2 s poll and returns the receiving side (`true` = locked).
pub fn spawn_lock_monitor() -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(POLL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Ok(name) = tokio::task::spawn_blocking(input_desktop_name).await else {
                continue;
            };
            publish(&tx, desktop_is_locked(name.as_deref()));
            if tx.is_closed() {
                break;
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_default_desktop_is_unlocked() {
        assert!(!desktop_is_locked(Some("Default")));
        assert!(!desktop_is_locked(Some("default")));
        assert!(desktop_is_locked(Some("Winlogon")));
        assert!(desktop_is_locked(Some("Screen-saver")));
        assert!(desktop_is_locked(None));
    }

    #[test]
    fn publish_notifies_only_on_change() {
        let (tx, mut rx) = watch::channel(false);
        assert!(!publish(&tx, false));
        assert!(!rx.has_changed().unwrap());
        assert!(publish(&tx, true));
        assert!(rx.has_changed().unwrap());
        assert!(*rx.borrow_and_update());
        assert!(!publish(&tx, true));
        assert!(!rx.has_changed().unwrap());
        assert!(publish(&tx, false));
        assert!(!*rx.borrow_and_update());
    }
}
