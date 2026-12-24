//! The real service control manager behind [`Scm`]. Needs an elevated prompt.

use crate::service::wide;
use crate::setup::{Scm, ServiceConfig};
use sidedeck_sensors_ipc::SERVICE_NAME;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE, WAIT_OBJECT_0,
};
use windows::Win32::System::Services::{
    ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
    CreateServiceW, DeleteService, ENUM_SERVICE_TYPE, OpenSCManagerW, OpenServiceW,
    QUERY_SERVICE_CONFIGW, QueryServiceConfigW, QueryServiceStatusEx, SC_ACTION, SC_ACTION_NONE,
    SC_ACTION_RESTART, SC_HANDLE, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
    SC_STATUS_PROCESS_INFO, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG,
    SERVICE_CONFIG_DESCRIPTION, SERVICE_CONFIG_FAILURE_ACTIONS,
    SERVICE_CONFIG_REQUIRED_PRIVILEGES_INFO, SERVICE_CONFIG_SERVICE_SID_INFO, SERVICE_CONTROL_STOP,
    SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_FAILURE_ACTIONSW,
    SERVICE_REQUIRED_PRIVILEGES_INFOW, SERVICE_RUNNING, SERVICE_SID_INFO,
    SERVICE_SID_TYPE_UNRESTRICTED, SERVICE_STATUS, SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
    SERVICE_WIN32_OWN_PROCESS, StartServiceW,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::core::{Error, PCWSTR, PWSTR};

const DESCRIPTION: &str =
    "Reads CPU temperature, power and frame rates while SideDeck is listening.";
/// The only privilege kept. Opening PawnIO's device needs the SYSTEM identity (its DACL allows
/// SYSTEM and Administrators), and so does controlling and reading a real-time ETW session
/// (LocalSystem is one of the accounts allowed): neither needs a privilege.
const PRIVILEGES: &str = "SeChangeNotifyPrivilege";
const STATE_TIMEOUT: Duration = Duration::from_secs(20);
/// Restart delays after a crash, in milliseconds; a third crash within a day is left stopped.
const RESTART_AFTER_MS: [u32; 2] = [5_000, 30_000];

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

/// The service, or `None` if there is none.
fn open() -> Result<Option<ScHandle>, String> {
    let manager = manager(SC_MANAGER_CONNECT)?;
    let name = wide(SERVICE_NAME);
    // SAFETY: valid manager handle and NUL-terminated name.
    match unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) } {
        Ok(service) => Ok(Some(ScHandle(service))),
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => Ok(None),
        Err(e) => Err(format!("cannot open the service: {e}")),
    }
}

fn existing() -> Result<ScHandle, String> {
    open()?.ok_or_else(|| "the service does not exist".to_owned())
}

fn status(service: &ScHandle) -> Result<SERVICE_STATUS_PROCESS, String> {
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    // SAFETY: the buffer is exactly one SERVICE_STATUS_PROCESS, which outlives the call.
    unsafe {
        let buffer = std::slice::from_raw_parts_mut(
            (&raw mut status).cast::<u8>(),
            size_of::<SERVICE_STATUS_PROCESS>(),
        );
        QueryServiceStatusEx(service.0, SC_STATUS_PROCESS_INFO, Some(buffer), &mut needed)
    }
    .map_err(|e| format!("cannot query the service: {e}"))?;
    Ok(status)
}

fn text(value: PWSTR) -> String {
    if value.is_null() {
        return String::new();
    }
    // SAFETY: NUL-terminated string inside the queried buffer.
    String::from_utf16_lossy(unsafe { value.as_wide() })
}

fn configure<T>(service: &ScHandle, level: SERVICE_CONFIG, value: &T) -> Result<(), Error> {
    // SAFETY: each caller passes the structure that belongs to `level`.
    unsafe { ChangeServiceConfig2W(service.0, level, Some((&raw const *value).cast())) }
}

/// Description, service SID, the reduced privilege list and restarting after a crash.
fn harden(service: &ScHandle) -> Result<(), Error> {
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
    )?;
    let mut actions: Vec<SC_ACTION> = RESTART_AFTER_MS
        .iter()
        .map(|&delay| SC_ACTION {
            Type: SC_ACTION_RESTART,
            Delay: delay,
        })
        .collect();
    actions.push(SC_ACTION {
        Type: SC_ACTION_NONE,
        Delay: 0,
    });
    configure(
        service,
        SERVICE_CONFIG_FAILURE_ACTIONS,
        &SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 24 * 60 * 60,
            lpRebootMsg: PWSTR::null(),
            lpCommand: PWSTR::null(),
            cActions: actions.len() as u32,
            lpsaActions: actions.as_mut_ptr(),
        },
    )
}

fn create_or_change(command: &str, display_name: &str) -> Result<(), Error> {
    let (command, display) = (wide(command), wide(display_name));
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE)
        .map_err(|e| Error::new(windows::Win32::Foundation::E_FAIL, e))?;
    let name = wide(SERVICE_NAME);
    // SAFETY: valid manager handle and NUL-terminated strings.
    let opened = unsafe { OpenServiceW(manager.0, PCWSTR(name.as_ptr()), SERVICE_ALL_ACCESS) };
    let (service, created) = match opened {
        Ok(service) => {
            let service = ScHandle(service);
            // SAFETY: valid handle; null parameters are left as they are.
            unsafe {
                ChangeServiceConfigW(
                    service.0,
                    ENUM_SERVICE_TYPE(SERVICE_WIN32_OWN_PROCESS.0),
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(command.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR(display.as_ptr()),
                )
            }?;
            (service, false)
        }
        Err(e) if e.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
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
            }?;
            (ScHandle(service), true)
        }
        Err(e) => return Err(e),
    };
    harden(&service).inspect_err(|_| {
        // Never leave a new service behind with more privileges than intended.
        if created {
            // SAFETY: valid service handle with delete access.
            let _ = unsafe { DeleteService(service.0) };
        }
    })
}

pub struct WindowsScm;

impl Scm for WindowsScm {
    fn query(&mut self) -> Result<Option<ServiceConfig>, String> {
        let Some(service) = open()? else {
            return Ok(None);
        };
        // 8 KiB is the documented maximum; u64 elements give the structure its alignment.
        let mut buffer = [0u64; 1024];
        let mut needed = 0;
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        // SAFETY: the buffer holds the stated number of bytes.
        unsafe {
            QueryServiceConfigW(
                service.0,
                Some(config),
                size_of_val(&buffer) as u32,
                &mut needed,
            )
        }
        .map_err(|e| format!("cannot read the service configuration: {e}"))?;
        // SAFETY: filled by the successful call; its strings point into `buffer`.
        let config = unsafe { &*config };
        Ok(Some(ServiceConfig {
            command: text(config.lpBinaryPathName),
            display_name: text(config.lpDisplayName),
            account: text(config.lpServiceStartName),
            own_process: config.dwServiceType.0 == SERVICE_WIN32_OWN_PROCESS.0,
            running: status(&service)?.dwCurrentState != SERVICE_STOPPED,
        }))
    }

    fn stop(&mut self) -> Result<(), String> {
        let service = existing()?;
        let current = status(&service)?;
        if current.dwCurrentState == SERVICE_STOPPED {
            return Ok(());
        }
        // Held from before the stop request, so that the wait is for this very process.
        // SAFETY: plain call; the handle is closed below.
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, current.dwProcessId) }.ok();
        let mut ignored = SERVICE_STATUS::default();
        // SAFETY: valid handle and out pointer. Fails when already stopping; the wait decides.
        let _ = unsafe { ControlService(service.0, SERVICE_CONTROL_STOP, &mut ignored) };
        let ended = wait_for_state(&service, SERVICE_STOPPED.0)
            && process.is_none_or(|process| {
                // SAFETY: valid handle with synchronize access.
                unsafe {
                    WaitForSingleObject(process, STATE_TIMEOUT.as_millis() as u32) == WAIT_OBJECT_0
                }
            });
        if let Some(process) = process {
            // SAFETY: opened above, closed once.
            let _ = unsafe { CloseHandle(process) };
        }
        ended
            .then_some(())
            .ok_or_else(|| "the service did not stop".to_owned())
    }

    fn register(&mut self, command: &str, display_name: &str) -> Result<(), String> {
        let mut attempts = 0;
        loop {
            match create_or_change(command, display_name) {
                Ok(()) => return Ok(()),
                // Just uninstalled, and someone (the Services window) still holds it.
                Err(e)
                    if e.code() == ERROR_SERVICE_MARKED_FOR_DELETE.to_hresult()
                        && attempts < 10 =>
                {
                    attempts += 1;
                    std::thread::sleep(Duration::from_secs(1));
                }
                Err(e) => return Err(format!("cannot register the service: {e}")),
            }
        }
    }

    fn start(&mut self) -> Result<(), String> {
        let service = existing()?;
        // SAFETY: valid handle, no arguments.
        unsafe { StartServiceW(service.0, None) }
            .map_err(|e| format!("cannot start the service: {e}"))?;
        wait_for_state(&service, SERVICE_RUNNING.0)
            .then_some(())
            .ok_or_else(|| "the service did not start".to_owned())
    }

    fn delete(&mut self) -> Result<(), String> {
        let Some(service) = open()? else {
            return Ok(());
        };
        // SAFETY: valid service handle with delete access.
        unsafe { DeleteService(service.0) }.map_err(|e| format!("cannot delete the service: {e}"))
    }
}

/// Polls until the service reaches `state`; gives up on the timeout or, when waiting for it to
/// run, as soon as it is stopped.
fn wait_for_state(service: &ScHandle, state: u32) -> bool {
    let deadline = Instant::now() + STATE_TIMEOUT;
    while Instant::now() < deadline {
        match status(service) {
            Ok(s) if s.dwCurrentState.0 == state => return true,
            Ok(s) if state == SERVICE_RUNNING.0 && s.dwCurrentState == SERVICE_STOPPED => {
                return false;
            }
            Ok(_) => std::thread::sleep(Duration::from_millis(200)),
            Err(_) => return false,
        }
    }
    false
}
