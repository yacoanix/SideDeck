//! What the editor can do about a missing PawnIO or sensor service. The app stays unprivileged:
//! the only program it ever asks Windows to elevate is the bundled, pinned PawnIO setup in a
//! folder under Program Files, with fixed arguments. Nothing here takes input, and nothing is
//! reachable from the panel server.

use serde::Serialize;
use sidedeck_sensors_ipc::pawnio_setup::{self, Installed, SetupResult};
use sidedeck_sensors_ipc::under_program_files;
use std::fs::File;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

/// Where a newer installer (and with it the sensor service) comes from.
const RELEASES_PAGE: &str = "https://github.com/yacoanix/SideDeck/releases";
const SETUP_TIMEOUT_MS: u32 = 5 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PawnIoState {
    Missing,
    Outdated,
    Current,
}

pub fn pawnio_state() -> PawnIoState {
    match pawnio_setup::installed() {
        Installed::Missing => PawnIoState::Missing,
        Installed::Outdated => PawnIoState::Outdated,
        Installed::Current => PawnIoState::Current,
    }
}

/// How the "install PawnIO" button ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PawnIoOutcome {
    Installed,
    RebootRequired,
    Failed,
    /// The Windows permission prompt was declined.
    Cancelled,
    /// This copy of SideDeck has no usable bundled setup.
    OpenedWebsite,
}

/// The bundled setup, only if it is the pinned file in a folder a normal user cannot write to,
/// so it cannot be swapped between this check and the launch.
fn bundled_setup(folder: &Path) -> Option<PathBuf> {
    let path = under_program_files(&pawnio_setup::bundled_setup(folder))?;
    pawnio_setup::is_pinned_setup(File::open(&path).ok()?).then(|| {
        let text = path.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `ShellExecuteExW`; with `keep_process` returns a handle to the started process.
pub(crate) fn start_program(
    verb: PCWSTR,
    file: &str,
    parameters: &str,
    keep_process: bool,
) -> windows::core::Result<Option<OwnedHandle>> {
    let (file, parameters) = (wide(file), wide(parameters));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC
            | SEE_MASK_FLAG_NO_UI
            | if keep_process {
                SEE_MASK_NOCLOSEPROCESS
            } else {
                0
            },
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the call; a returned process handle is
    // owned by the result; COM initialization is balanced.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = ShellExecuteExW(&mut info);
        if com.is_ok() {
            CoUninitialize();
        }
        result?;
        Ok((!info.hProcess.is_invalid()).then(|| OwnedHandle::from_raw_handle(info.hProcess.0)))
    }
}

/// Exit code of `process`, or `None` if it is still running after `timeout_ms`.
pub(crate) fn exit_code(process: &OwnedHandle, timeout_ms: u32) -> Option<u32> {
    let handle = HANDLE(process.as_raw_handle());
    let mut code = 0;
    // SAFETY: `process` keeps the handle open for both calls.
    let finished = unsafe {
        WaitForSingleObject(handle, timeout_ms) == WAIT_OBJECT_0
            && GetExitCodeProcess(handle, &mut code).is_ok()
    };
    finished.then_some(code)
}

fn open_page(url: &str) -> std::io::Result<()> {
    start_program(w!("open"), url, "", false)
        .map(|_| ())
        .map_err(|_| std::io::Error::other("cannot open the browser"))
}

pub fn open_releases_page() -> std::io::Result<()> {
    open_page(RELEASES_PAGE)
}

/// Blocks until the setup ends.
pub fn install_pawnio() -> std::io::Result<PawnIoOutcome> {
    let folder = std::env::current_exe()?;
    let Some(setup) = folder.parent().and_then(bundled_setup) else {
        open_page(pawnio_setup::WEBSITE)?;
        return Ok(PawnIoOutcome::OpenedWebsite);
    };
    let arguments = pawnio_setup::SETUP_ARGS.join(" ");
    Ok(
        match start_program(w!("runas"), &setup.to_string_lossy(), &arguments, true) {
            Ok(process) => outcome(process.and_then(|p| exit_code(&p, SETUP_TIMEOUT_MS))),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => PawnIoOutcome::Cancelled,
            Err(_) => PawnIoOutcome::Failed,
        },
    )
}

fn outcome(exit_code: Option<u32>) -> PawnIoOutcome {
    match exit_code.map(pawnio_setup::setup_result) {
        Some(SetupResult::Installed) => PawnIoOutcome::Installed,
        Some(SetupResult::RebootRequired) => PawnIoOutcome::RebootRequired,
        Some(SetupResult::Failed(_)) | None => PawnIoOutcome::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_become_outcomes() {
        assert_eq!(outcome(Some(0)), PawnIoOutcome::Installed);
        assert_eq!(outcome(Some(3010)), PawnIoOutcome::RebootRequired);
        assert_eq!(outcome(Some(2)), PawnIoOutcome::Failed);
        assert_eq!(outcome(None), PawnIoOutcome::Failed);
    }

    #[test]
    fn a_setup_outside_program_files_is_never_elevated() {
        let folder = std::env::temp_dir().join(format!("sidedeck-pawnio-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("pawnio")).unwrap();
        std::fs::write(pawnio_setup::bundled_setup(&folder), "MZ").unwrap();
        assert_eq!(bundled_setup(&folder), None);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
