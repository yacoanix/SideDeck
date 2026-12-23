//! Windows service plumbing: the SCM dispatcher, the sampling loop, install and uninstall.

use crate::fps::{EtwTracer, FpsMonitor, SERVICE_SESSION, stop_session};
use crate::location::under_program_files;
use crate::monitor::Monitor;
use crate::pawnio::PawnIo;
use sidedeck_sensors_ipc::{SERVICE_NAME, Server, ServerOptions, unix_ms};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, HANDLE, NO_ERROR, WAIT_TIMEOUT};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
    OpenSCManagerW, OpenServiceW, RegisterServiceCtrlHandlerExW, SC_HANDLE, SC_MANAGER_CONNECT,
    SC_MANAGER_CREATE_SERVICE, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS,
    SERVICE_AUTO_START, SERVICE_CONFIG, SERVICE_CONFIG_DESCRIPTION,
    SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, SERVICE_CONFIG_SERVICE_SID_INFO,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING,
    SERVICE_SID_INFO, SERVICE_SID_TYPE_UNRESTRICTED, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE, SERVICE_STOP, SERVICE_STOP_PENDING,
    SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetEvent, SetThreadAffinityMask, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

const DISPLAY_NAME: &str = "SideDeck sensors";
const DESCRIPTION: &str =
    "Reads CPU temperature, power and frame rates while SideDeck is listening.";
/// The only privilege kept. Opening PawnIO's device needs the SYSTEM identity (its DACL allows
/// SYSTEM and Administrators), and so does controlling and reading a real-time ETW session
/// (LocalSystem is one of the accounts allowed): neither needs a privilege.
const PRIVILEGES: &str = "SeChangeNotifyPrivilege";
const TICK: Duration = Duration::from_secs(1);
const PIPE_RETRY: Duration = Duration::from_secs(30);

/// Set by the control handler to end the service. Handles are stored as integers to be `Sync`.
static STOP: OnceLock<usize> = OnceLock::new();
static STATUS: OnceLock<usize> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Running as SYSTEM from a folder a user can write to would hand them SYSTEM.
pub(crate) fn protected_exe() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    under_program_files(&exe).ok_or_else(|| {
        format!(
            "refusing to run: {} is not under Program Files",
            exe.display()
        )
    })
}

fn stop_event() -> Option<HANDLE> {
    STOP.get().map(|&h| HANDLE(h as *mut c_void))
}

/// True once stop was requested; otherwise waits for `time`.
fn stopped_within(time: Duration) -> bool {
    stop_event().is_none_or(|event| {
        // SAFETY: valid event for the life of the process.
        unsafe { WaitForSingleObject(event, time.as_millis() as u32) != WAIT_TIMEOUT }
    })
}

fn report(state: SERVICE_STATUS_CURRENT_STATE, exit_code: u32) {
    let Some(&handle) = STATUS.get() else {
        return;
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: exit_code,
        dwWaitHint: 5_000,
        ..Default::default()
    };
    // SAFETY: handle from RegisterServiceCtrlHandlerExW.
    let _ = unsafe { SetServiceStatus(SERVICE_STATUS_HANDLE(handle as *mut c_void), &status) };
}

unsafe extern "system" fn on_control(
    control: u32,
    _event_type: u32,
    _event_data: *mut c_void,
    _context: *mut c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            report(SERVICE_STOP_PENDING, NO_ERROR.0);
            if let Some(event) = stop_event() {
                // SAFETY: valid event.
                let _ = unsafe { SetEvent(event) };
            }
            NO_ERROR.0
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR.0,
        _ => ERROR_CALL_NOT_IMPLEMENTED.0,
    }
}

/// Serves the pipe until stopped. The hardware is only touched while a client is connected.
fn sample_loop() {
    // The package energy counter is per socket: always read it from the same processor.
    // SAFETY: pseudo handle of the current thread.
    unsafe { SetThreadAffinityMask(GetCurrentThread(), 1) };
    let mut monitor = Monitor::new(PawnIo::default(), crate::cpu::detect());
    // A crash leaves the trace session running.
    stop_session(SERVICE_SESSION);
    let mut fps = FpsMonitor::new(EtwTracer::new(SERVICE_SESSION));
    let server = loop {
        match Server::start(&ServerOptions::service()) {
            Ok(server) => break server,
            // Most likely another program holds the name; the app will reject it.
            Err(_) if stopped_within(PIPE_RETRY) => return,
            Err(_) => {}
        }
    };
    loop {
        let started = Instant::now();
        if server.clients() == 0 {
            monitor.idle();
            fps.idle();
        } else {
            let mut frame = monitor.tick(started, unix_ms());
            frame.fps = Some(fps.tick(started));
            server.publish(&frame);
        }
        if stopped_within(TICK.saturating_sub(started.elapsed())) {
            // Returning drops `monitor`, which closes the driver handle, and `fps`, which
            // stops the trace session.
            return;
        }
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
    let name = wide(SERVICE_NAME);
    // SAFETY: NUL-terminated name and a handler with the required signature.
    let Ok(status) =
        (unsafe { RegisterServiceCtrlHandlerExW(PCWSTR(name.as_ptr()), Some(on_control), None) })
    else {
        return;
    };
    let _ = STATUS.set(status.0 as usize);
    report(SERVICE_START_PENDING, NO_ERROR.0);
    // SAFETY: unnamed manual-reset event.
    let Ok(event) = (unsafe { CreateEventW(None, true, false, PCWSTR::null()) }) else {
        report(SERVICE_STOPPED, 1);
        return;
    };
    let _ = STOP.set(event.0 as usize);
    report(SERVICE_RUNNING, NO_ERROR.0);
    sample_loop();
    report(SERVICE_STOPPED, NO_ERROR.0);
}

/// Entry point when started by the service control manager.
pub fn dispatch() -> Result<(), String> {
    protected_exe()?;
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: PWSTR(name.as_mut_ptr()),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    // SAFETY: the table ends with a null entry and outlives the call, which blocks.
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) }
        .map_err(|e| format!("only the service control manager can start this: {e}"))
}

struct ScHandle(SC_HANDLE);

impl Drop for ScHandle {
    fn drop(&mut self) {
        // SAFETY: owned handle closed once.
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}

fn manager(access: u32) -> Result<ScHandle, String> {
    // SAFETY: local machine.
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), access) }
        .map(ScHandle)
        .map_err(|e| format!("cannot open the service manager (run as administrator): {e}"))
}

fn configure<T>(service: &ScHandle, level: SERVICE_CONFIG, value: &T) -> Result<(), String> {
    // SAFETY: each caller passes the structure that belongs to `level`.
    unsafe { ChangeServiceConfig2W(service.0, level, Some((&raw const *value).cast())) }
        .map_err(|e| format!("cannot configure the service: {e}"))
}

/// Description, service SID and the reduced privilege list.
fn harden(service: &ScHandle) -> Result<(), String> {
    let mut description = wide(DESCRIPTION);
    configure(
        service,
        SERVICE_CONFIG_DESCRIPTION,
        &SERVICE_DESCRIPTIONW {
            lpDescription: PWSTR(description.as_mut_ptr()),
        },
    )?;
    // Not "restricted": that write-restricts the token and PawnIO's device would refuse it.
    configure(
        service,
        SERVICE_CONFIG_SERVICE_SID_INFO,
        &SERVICE_SID_INFO {
            dwServiceSidType: SERVICE_SID_TYPE_UNRESTRICTED,
        },
    )?;
    // A list of strings ended by an empty one.
    let mut privileges = wide(PRIVILEGES);
    privileges.push(0);
    configure(
        service,
        SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO,
        &SERVICE_REQUIRED_PRIVILEGES_INFOW {
            pmszRequiredPrivileges: PWSTR(privileges.as_mut_ptr()),
        },
    )
}

/// Registers the service (LocalSystem, automatic start). Does not start it.
pub fn install() -> Result<(), String> {
    let exe = protected_exe()?;
    let exe = exe.to_string_lossy();
    // The SCM does not take the `\\?\` form; quotes avoid the unquoted-path problem.
    let command = wide(&format!(
        "\"{}\" service",
        exe.strip_prefix(r"\\?\").unwrap_or(&exe)
    ));
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)?;
    let (name, display) = (wide(SERVICE_NAME), wide(DISPLAY_NAME));
    // SAFETY: NUL-terminated strings; a null account means LocalSystem.
    let service = unsafe {
        CreateServiceW(
            manager.0,
            PCWSTR(name.as_ptr()),
            PCWSTR(display.as_ptr()),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            PCWSTR(command.as_ptr()),
            PCWSTR::null(),
            None,
            PCWSTR::null(),
            PCWSTR::null(),
            PCWSTR::null(),
        )
    }
    .map(ScHandle)
    .map_err(|e| format!("cannot create the service: {e}"))?;
    harden(&service).inspect_err(|_| {
        // Never leave a service behind with more privileges than intended.
        // SAFETY: valid service handle with delete access.
        let _ = unsafe { DeleteService(service.0) };
    })
}

pub fn uninstall() -> Result<(), String> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    let name = wide(SERVICE_NAME);
    // SAFETY: valid manager handle and NUL-terminated name. 0x10000 is DELETE.
    let service =
        unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_STOP | 0x1_0000) }
            .map(ScHandle)
            .map_err(|e| format!("cannot open the service (run as administrator): {e}"))?;
    let mut status = SERVICE_STATUS::default();
    // SAFETY: valid handle and out pointer. Fails harmlessly when not running.
    let _ = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut status) };
    // SAFETY: valid service handle with delete access.
    unsafe { DeleteService(service.0) }.map_err(|e| format!("cannot delete the service: {e}"))
}
