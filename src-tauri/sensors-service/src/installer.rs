//! The elevated commands the installer runs (and `install`/`uninstall` by hand). None of them
//! takes an argument: every path comes from where this exe is.

use crate::pawnio::signed_by_pawnio;
use crate::scm::WindowsScm;
use crate::service::protected_exe;
use crate::setup::{self, Failure, PawnIoPlan, Scm};
use sidedeck_sensors_ipc::pawnio_setup::{self, SetupResult};
use sidedeck_sensors_ipc::program_files;
use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// Exit codes read by `windows/hooks.nsh`.
const OK: i32 = 0;
const FAILED: i32 = 1;
const FOREIGN_SERVICE: i32 = 2;
const REBOOT_REQUIRED: i32 = pawnio_setup::EXIT_REBOOT_REQUIRED as i32;
const SETUP_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// This exe without the `\\?\` prefix, which the service manager does not take.
fn own_exe() -> Result<PathBuf, String> {
    let exe = protected_exe()?;
    let text = exe.to_string_lossy();
    Ok(PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
}

fn folders() -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let exe = own_exe()?;
    let folder = exe.parent().ok_or("no parent folder")?.to_owned();
    let program_files = program_files().ok_or("cannot locate Program Files")?;
    Ok((exe, folder, program_files))
}

fn exit_code(result: Result<(), Failure>) -> i32 {
    match result {
        Ok(()) => OK,
        Err(failure) => {
            eprintln!("sidedeck-sensors: {failure}");
            match failure {
                Failure::Foreign => FOREIGN_SERVICE,
                Failure::Failed(_) => FAILED,
            }
        }
    }
}

/// Installs this exe as the service, replacing and starting it.
pub fn setup_install() -> i32 {
    exit_code(
        folders()
            .map_err(Failure::from)
            .and_then(|(exe, folder, program_files)| {
                setup::install_service(&mut WindowsScm, &exe, &folder, &program_files)
            }),
    )
}

/// Stops and deletes the service.
pub fn setup_remove() -> i32 {
    exit_code(
        folders()
            .map_err(Failure::from)
            .and_then(|(_, _, program_files)| {
                setup::remove_service(&mut WindowsScm, &program_files)
            }),
    )
}

/// Registers this exe as the service without starting it.
pub fn register() -> Result<(), String> {
    let (exe, _, program_files) = folders()?;
    let config = WindowsScm.query()?;
    if setup::classify(config.as_ref(), &program_files) == setup::Existing::Foreign {
        return Err(Failure::Foreign.to_string());
    }
    WindowsScm.register(&setup::command_line(&exe), setup::DISPLAY_NAME)
}

/// Runs the bundled setup after checking, from a handle that stops anyone changing the file,
/// that it is the pinned one and signed by PawnIO's author.
fn run_setup(path: &Path) -> Result<SetupResult, String> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ.0)
        .open(path)
        .map_err(|e| format!("cannot open the PawnIO setup: {e}"))?;
    if !pawnio_setup::is_pinned_setup(&file) || !signed_by_pawnio(path) {
        return Err("the bundled PawnIO setup is not the expected file; it was not run".to_owned());
    }
    let mut child = std::process::Command::new(path)
        .args(pawnio_setup::SETUP_ARGS)
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| format!("cannot run the PawnIO setup: {e}"))?;
    let deadline = Instant::now() + SETUP_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().map_or(1, |c| c as u32);
                return Ok(pawnio_setup::setup_result(code));
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Ok(None) => return Err("the PawnIO setup did not finish in time".to_owned()),
            Err(e) => return Err(format!("cannot wait for the PawnIO setup: {e}")),
        }
    }
}

/// Installs or updates PawnIO when this CPU can use it. Never uninstalls it.
pub fn setup_pawnio() -> i32 {
    let folder = match folders() {
        Ok((_, folder, _)) => folder,
        Err(e) => {
            eprintln!("sidedeck-sensors: {e}");
            return FAILED;
        }
    };
    let bundled = pawnio_setup::bundled_setup(&folder);
    let plan = setup::pawnio_plan(
        crate::cpu::detect().is_some(),
        pawnio_setup::installed(),
        bundled.is_file(),
    );
    match plan {
        PawnIoPlan::UnsupportedCpu => {
            println!("PawnIO not installed: this CPU is not read by the sensor service");
            OK
        }
        PawnIoPlan::AlreadyInstalled => {
            println!("PawnIO is already installed");
            OK
        }
        PawnIoPlan::NotBundled => {
            eprintln!("sidedeck-sensors: this installer does not include PawnIO");
            FAILED
        }
        PawnIoPlan::Run => match run_setup(&bundled) {
            Ok(SetupResult::Installed) => {
                println!("PawnIO {} installed", pawnio_setup::bundled_version());
                OK
            }
            Ok(SetupResult::RebootRequired) => REBOOT_REQUIRED,
            Ok(SetupResult::Failed(code)) => {
                eprintln!("sidedeck-sensors: the PawnIO setup failed with code {code}");
                FAILED
            }
            Err(e) => {
                eprintln!("sidedeck-sensors: {e}");
                FAILED
            }
        },
    }
}
