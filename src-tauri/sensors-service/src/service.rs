//! Windows service plumbing: the SCM dispatcher and the sampling loop. Registration is in `scm`.

use crate::fps::{EtwTracer, FpsMonitor, SERVICE_SESSION, stop_session};
use crate::monitor::Monitor;
use crate::pawnio::PawnIo;
use sidedeck_sensors_ipc::{SERVICE_NAME, Server, ServerOptions, under_program_files, unix_ms};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, HANDLE, NO_ERROR, WAIT_TIMEOUT};
use windows::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP,
    SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING,
    SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_CURRENT_STATE, SERVICE_STATUS_HANDLE,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    SetServiceStatus, StartServiceCtrlDispatcherW,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetEvent, SetThreadAffinityMask, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

const TICK: Duration = Duration::from_secs(1);
const PIPE_RETRY: Duration = Duration::from_secs(30);

/// Set by the control handler to end the service. Handles are stored as integers to be `Sync`.
static STOP: OnceLock<usize> = OnceLock::new();
static STATUS: OnceLock<usize> = OnceLock::new();

pub(crate) fn wide(s: &str) -> Vec<u16> {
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
