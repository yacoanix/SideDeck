//! `system` actions through Win32 calls: no shell, no child process, no admin rights. Nothing
//! forces applications closed, so one with unsaved work can still stop a restart or shutdown.

use super::{ActionError, SystemCommand};
use std::sync::mpsc::channel;
use std::time::Duration;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, GetLastError, HANDLE, LPARAM, LUID, WPARAM,
};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::{
    EWX_POWEROFF, EWX_REBOOT, EXIT_WINDOWS_FLAGS, ExitWindowsEx, LockWorkStation,
    SHTDN_REASON_FLAG_PLANNED,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, PostMessageW, SC_MONITORPOWER, WM_SYSCOMMAND,
};

/// Time left for the ack to reach the device before the PC goes to sleep.
const SLEEP_DELAY: Duration = Duration::from_millis(300);
/// How long to wait for a sleep request to fail; a successful one only returns on wake-up.
const SLEEP_ERROR_WINDOW: Duration = Duration::from_secs(1);
/// `lParam` of `SC_MONITORPOWER` that powers the display off.
const MONITOR_OFF: isize = 2;

pub(super) fn run(command: SystemCommand) -> Result<(), ActionError> {
    match command {
        // SAFETY: no arguments.
        SystemCommand::Lock => unsafe { LockWorkStation() }.map_err(|_| ActionError::Failed),
        SystemCommand::Sleep => sleep(),
        // Posted, not sent: a hung window cannot block us.
        // SAFETY: the message carries no pointers.
        SystemCommand::DisplayOff => unsafe {
            PostMessageW(
                Some(HWND_BROADCAST),
                WM_SYSCOMMAND,
                WPARAM(SC_MONITORPOWER as usize),
                LPARAM(MONITOR_OFF),
            )
        }
        .map_err(|_| ActionError::Failed),
        SystemCommand::Restart => exit_windows(EWX_REBOOT),
        SystemCommand::Shutdown => exit_windows(EWX_POWEROFF),
    }
}

/// Without `EWX_FORCE` or `EWX_FORCEIFHUNG`: every application is asked and may refuse.
fn exit_windows(flags: EXIT_WINDOWS_FLAGS) -> Result<(), ActionError> {
    enable_shutdown_privilege()?;
    // SAFETY: plain flags.
    unsafe { ExitWindowsEx(flags, SHTDN_REASON_FLAG_PLANNED) }.map_err(|_| ActionError::Failed)
}

fn sleep() -> Result<(), ActionError> {
    enable_shutdown_privilege()?;
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        std::thread::sleep(SLEEP_DELAY);
        // SAFETY: plain flags: sleep (not hibernate), not forced, wake events allowed.
        let ok = unsafe { SetSuspendState(false, false, false) };
        let _ = tx.send(ok);
    });
    match rx.recv_timeout(SLEEP_DELAY + SLEEP_ERROR_WINDOW) {
        Ok(false) => Err(ActionError::Failed),
        _ => Ok(()),
    }
}

/// Enables `SeShutdownPrivilege`, which interactive users hold but disabled, on our own token.
fn enable_shutdown_privilege() -> Result<(), ActionError> {
    // SAFETY: the pseudo handle of this process needs no closing; the token handle is closed
    // before returning; every pointer refers to a live local.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .map_err(|_| ActionError::Failed)?;
        let mut luid = LUID::default();
        let enabled = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid).and_then(|()| {
            let privileges = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: SE_PRIVILEGE_ENABLED,
                }],
            };
            AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None)
        });
        // The call "succeeds" even when the privilege was not granted.
        let granted = enabled.is_ok() && GetLastError() == ERROR_SUCCESS;
        let _ = CloseHandle(token);
        granted.then_some(()).ok_or(ActionError::Failed)
    }
}
