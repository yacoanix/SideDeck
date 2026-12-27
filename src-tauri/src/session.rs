//! Detects whether the Windows session is locked so the panel can switch its screen off.
//!
//! Every second two cheap probes run, neither needing admin rights or a hidden window:
//!
//! - the session lock flag (`WTSQuerySessionInformationW`, `WTSSessionInfoEx`), which covers the
//!   clock/picture lock screen: that one leaves the input desktop as `Default`;
//! - the name of the input desktop (`OpenInputDesktop`), which covers the secure desktop (UAC,
//!   screen saver) and stands alone when the flag cannot be read.

use std::time::Duration;
use tokio::sync::watch;

/// Poll interval of the lock monitor.
const POLL: Duration = Duration::from_secs(1);

/// Name of the interactive desktop of an unlocked session.
const USER_DESKTOP: &str = "Default";

/// Whether the input desktop name means the screen should be off. `None` (the desktop cannot
/// be opened or named) happens on the secure desktop and counts as locked.
pub fn desktop_is_locked(name: Option<&str>) -> bool {
    name.is_none_or(|n| !n.eq_ignore_ascii_case(USER_DESKTOP))
}

/// Reads `SessionFlags` of `WTSINFOEX_LEVEL1`: `Some(true)` locked, `Some(false)` unlocked and
/// `None` for unknown. (Windows 7 reports the two values swapped; it is not supported.)
fn lock_from_flags(flags: i32) -> Option<bool> {
    use windows::Win32::System::RemoteDesktop::{WTS_SESSIONSTATE_LOCK, WTS_SESSIONSTATE_UNLOCK};
    match flags.cast_unsigned() {
        WTS_SESSIONSTATE_LOCK => Some(true),
        WTS_SESSIONSTATE_UNLOCK => Some(false),
        _ => None,
    }
}

/// Whether the screen should be off: the session says it is locked, or the input desktop is not
/// the user's. An unknown session state (`None`) leaves the desktop to decide alone.
pub fn is_locked(session: Option<bool>, desktop: Option<&str>) -> bool {
    session == Some(true) || desktop_is_locked(desktop)
}

/// Publishes a probe result and reports whether the value changed.
pub fn publish(tx: &watch::Sender<bool>, locked: bool) -> bool {
    tx.send_if_modified(|current| {
        let changed = *current != locked;
        *current = locked;
        changed
    })
}

/// `SessionFlags` of this session, if Windows answers with the expected structure.
#[allow(unsafe_code)]
fn session_flags() -> Option<i32> {
    use windows::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSFreeMemory, WTSINFOEXW,
        WTSQuerySessionInformationW, WTSSessionInfoEx,
    };
    let mut buffer = windows::core::PWSTR::null();
    let mut bytes = 0u32;
    // SAFETY: the buffer is only read when it is non-null and large enough for the structure
    // (without assuming its alignment), the union only at level 1, and it is always freed.
    unsafe {
        WTSQuerySessionInformationW(
            Some(WTS_CURRENT_SERVER_HANDLE),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        )
        .ok()?;
        if buffer.is_null() {
            return None;
        }
        let flags = (bytes as usize >= std::mem::size_of::<WTSINFOEXW>())
            .then(|| buffer.0.cast::<WTSINFOEXW>().read_unaligned())
            .filter(|info| info.Level == 1)
            .map(|info| info.Data.WTSInfoExLevel1.SessionFlags);
        WTSFreeMemory(buffer.0.cast());
        flags
    }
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

/// Both probes, combined.
fn probe() -> bool {
    is_locked(
        session_flags().and_then(lock_from_flags),
        input_desktop_name().as_deref(),
    )
}

/// Starts the poll and returns the receiving side (`true` = locked). The first value is already
/// a real probe, so starting with the PC locked never looks unlocked.
pub fn spawn_lock_monitor() -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(probe());
    tauri::async_runtime::spawn(async move {
        let mut tick = tokio::time::interval(POLL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tick.tick().await;
            let Ok(locked) = tokio::task::spawn_blocking(probe).await else {
                continue;
            };
            publish(&tx, locked);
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
    fn a_locked_session_on_the_default_desktop_is_locked() {
        // The clock/picture lock screen.
        assert!(is_locked(Some(true), Some("Default")));
    }

    #[test]
    fn either_probe_can_say_locked() {
        assert!(!is_locked(Some(false), Some("Default")));
        assert!(is_locked(Some(false), Some("Winlogon")));
        assert!(is_locked(Some(false), None));
        assert!(is_locked(Some(true), Some("Winlogon")));
    }

    #[test]
    fn an_unknown_session_state_leaves_the_desktop_alone_to_decide() {
        assert!(!is_locked(None, Some("Default")));
        assert!(is_locked(None, Some("Winlogon")));
        assert!(is_locked(None, None));
    }

    #[test]
    fn reads_the_session_flags() {
        assert_eq!(lock_from_flags(0), Some(true));
        assert_eq!(lock_from_flags(1), Some(false));
        // WTS_SESSIONSTATE_UNKNOWN (0xFFFFFFFF) and anything else.
        assert_eq!(lock_from_flags(-1), None);
        assert_eq!(lock_from_flags(2), None);
    }

    /// Manual check on a real PC: lock and unlock it while this runs.
    #[test]
    #[ignore = "manual: prints the lock probes for 180 s"]
    #[allow(unsafe_code)]
    fn print_lock_changes() {
        use std::time::Instant;
        use windows::Win32::System::SystemInformation::GetLocalTime;

        let start = Instant::now();
        let mut last = None;
        while start.elapsed() < Duration::from_secs(180) {
            let flags = session_flags();
            let desktop = input_desktop_name();
            let locked = is_locked(flags.and_then(lock_from_flags), desktop.as_deref());
            let seen = (flags, desktop, locked);
            if last.as_ref() != Some(&seen) {
                // SAFETY: no arguments; returns the structure by value.
                let t = unsafe { GetLocalTime() };
                println!(
                    "{:02}:{:02}:{:02}.{:03} flags={:?} desktop={:?} locked={}",
                    t.wHour, t.wMinute, t.wSecond, t.wMilliseconds, seen.0, seen.1, seen.2
                );
                last = Some(seen);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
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
