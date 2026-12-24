//! The real hardware: the installed `PawnIOLib.dll` and the embedded module of the CPU's vendor.
//! The only two module functions that can be called are reads.

use crate::cpu::{self, SMN_TCTL, Supported};
use crate::monitor::{Driver, Fault, Session};
use sidedeck_sensors_ipc::under_program_files;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, HANDLE, HLOCAL, HWND, LocalFree, WAIT_ABANDONED,
    WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ATTR_TYPE, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
    WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Threading::{
    CreateMutexExW, MUTEX_MODIFY_STATE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::{PCSTR, PCWSTR, w};

/// Official signed modules of PawnIO.Modules 0.2.12 (see `module/README.md`).
const AMD_MODULE: &[u8] = include_bytes!("../module/AMDFamily17.bin");
const INTEL_MODULE: &[u8] = include_bytes!("../module/IntelMSR.bin");
/// Who must have signed `PawnIOLib.dll`: the certificate's common name and organization.
const PUBLISHER: (&str, &str) = ("namazso.eu", "namazso");
const PCI_MUTEX: &str = r"Global\Access_PCI";
const MUTEX_TIMEOUT_MS: u32 = 100;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// `InstallLocation` of PawnIO's uninstall entry. Only HKLM: a user cannot write it.
fn install_location() -> Option<PathBuf> {
    let mut buffer = [0u16; 260];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `buffer` holds `size` bytes; the strings are NUL-terminated literals.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO"),
            w!("InstallLocation"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let text = String::from_utf16_lossy(&buffer);
    let text = text.trim_end_matches('\0').trim_matches('"');
    (status.is_ok() && !text.is_empty()).then(|| PathBuf::from(text))
}

fn certificate_name(certificate: *const CERT_CONTEXT, kind: u32, oid: Option<&[u8]>) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: `certificate` is valid while the trust state is open; `oid` is NUL-terminated.
    let len = unsafe {
        CertGetNameStringW(
            certificate,
            kind,
            0,
            oid.map(|o| o.as_ptr().cast::<c_void>()),
            Some(&mut buffer),
        )
    };
    String::from_utf16_lossy(&buffer[..(len as usize).saturating_sub(1)])
}

/// Valid embedded Authenticode signature, chaining to a trusted root, by the expected publisher.
/// Revocation is not checked online: a service must not stall on the network.
pub(crate) fn signed_by_pawnio(path: &Path) -> bool {
    let path = wide(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let window = HWND(-1isize as *mut c_void);
    // SAFETY: all structures outlive the verify and close calls; the certificate pointers are
    // only used before the state is closed.
    unsafe {
        let status = WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        let trusted = status == 0 && {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = if provider.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvSignerFromChain(provider, 0, false, 0)
            };
            !signer.is_null() && (*signer).csCertChain > 0 && !(*signer).pasCertChain.is_null() && {
                let certificate = (*(*signer).pasCertChain).pCert;
                certificate_name(certificate, CERT_NAME_SIMPLE_DISPLAY_TYPE, None) == PUBLISHER.0
                    && certificate_name(certificate, CERT_NAME_ATTR_TYPE, Some(b"2.5.4.10\0"))
                        == PUBLISHER.1
            }
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(window, &mut action, (&raw mut data).cast());
        trusted
    }
}

type Hresult = i32;
type OpenFn = unsafe extern "system" fn(*mut HANDLE) -> Hresult;
type LoadFn = unsafe extern "system" fn(HANDLE, *const u8, usize) -> Hresult;
type ExecuteFn = unsafe extern "system" fn(
    HANDLE,
    *const u8,
    *const u64,
    usize,
    *mut u64,
    usize,
    *mut usize,
) -> Hresult;
type CloseFn = unsafe extern "system" fn(HANDLE) -> Hresult;

#[derive(Clone, Copy)]
struct Library {
    open: OpenFn,
    load: LoadFn,
    execute: ExecuteFn,
    close: CloseFn,
}

/// Loads the installed library by absolute path, after checking where it is and who signed it.
/// Only an administrator can change a file under Program Files between the check and the load.
fn load_library() -> Option<Library> {
    let path = under_program_files(&install_location()?.join("PawnIOLib.dll"))?;
    if !signed_by_pawnio(&path) {
        return None;
    }
    let name = wide(&path);
    // SAFETY: NUL-terminated absolute path; dependencies only from its folder and System32.
    let module = unsafe {
        LoadLibraryExW(
            PCWSTR(name.as_ptr()),
            None,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    }
    .ok()?;
    macro_rules! symbol {
        ($name:literal, $ty:ty) => {{
            // SAFETY: valid module handle and NUL-terminated name.
            let address = unsafe { GetProcAddress(module, PCSTR($name.as_ptr())) }?;
            // SAFETY: the signature matches PawnIOLib.h.
            unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(address) }
        }};
    }
    Some(Library {
        open: symbol!(b"pawnio_open\0", OpenFn),
        load: symbol!(b"pawnio_load\0", LoadFn),
        execute: symbol!(b"pawnio_execute\0", ExecuteFn),
        close: symbol!(b"pawnio_close\0", CloseFn),
    })
}

/// The `Global\Access_PCI` mutex shared by hardware monitoring tools.
struct PciMutex(HANDLE);

impl PciMutex {
    /// Creates it with the "everyone" access other tools expect, or opens the existing one.
    fn open(name: &str) -> Option<Self> {
        let access = SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE;
        let name: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: literal SDDL and a valid out pointer.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:(A;;0x001F0001;;;WD)"),
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .ok()?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        // SAFETY: valid attributes and name.
        let handle = unsafe {
            CreateMutexExW(Some(&attributes), PCWSTR(name.as_ptr()), 0, access.0).or_else(|e| {
                if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    OpenMutexW(access, false, PCWSTR(name.as_ptr()))
                } else {
                    Err(e)
                }
            })
        };
        // SAFETY: allocated by the conversion function above.
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        handle.ok().map(Self)
    }

    /// Runs `read` while owning the mutex; `None` when it is not obtained in time.
    fn locked<T>(&self, read: impl FnOnce() -> T) -> Result<Option<T>, Fault> {
        // SAFETY: valid mutex handle; acquire and release happen on this thread.
        unsafe {
            match WaitForSingleObject(self.0, MUTEX_TIMEOUT_MS) {
                WAIT_OBJECT_0 => {
                    let guard = Release(self.0);
                    let value = read();
                    drop(guard);
                    Ok(Some(value))
                }
                // Ownership was granted: give it back and leave PCI alone this time.
                WAIT_ABANDONED => {
                    drop(Release(self.0));
                    Ok(None)
                }
                windows::Win32::Foundation::WAIT_TIMEOUT => Ok(None),
                _ => Err(Fault::Failed),
            }
        }
    }
}

struct Release(HANDLE);

impl Drop for Release {
    fn drop(&mut self) {
        // SAFETY: only created while this thread owns the mutex.
        let _ = unsafe { ReleaseMutex(self.0) };
    }
}

impl Drop for PciMutex {
    fn drop(&mut self) {
        // SAFETY: valid handle closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// The one module that is loaded on this CPU.
fn module_for(cpu: Supported) -> &'static [u8] {
    match cpu {
        Supported::Amd { .. } => AMD_MODULE,
        Supported::Intel { .. } => INTEL_MODULE,
    }
}

/// Every MSR that can be read.
#[derive(Clone, Copy)]
#[repr(u32)]
enum Msr {
    AmdPowerUnit = cpu::MSR_AMD_RAPL_POWER_UNIT,
    AmdPackageEnergy = cpu::MSR_AMD_PACKAGE_ENERGY,
    IntelThermStatus = cpu::MSR_IA32_PACKAGE_THERM_STATUS,
    IntelTemperatureTarget = cpu::MSR_TEMPERATURE_TARGET,
    IntelPowerUnit = cpu::MSR_RAPL_POWER_UNIT,
    IntelPackageEnergy = cpu::MSR_PKG_ENERGY_STATUS,
}

/// Open PawnIO executor with the module loaded; closed on drop.
pub struct Executor {
    library: Library,
    handle: HANDLE,
    cpu: Supported,
    /// AMD only: SMN goes through an index/data pair in PCI space that other tools share. MSR
    /// reads are single instructions, so Intel needs no lock.
    mutex: Option<PciMutex>,
}

impl Drop for Executor {
    fn drop(&mut self) {
        // SAFETY: handle came from pawnio_open and is closed once.
        unsafe { (self.library.close)(self.handle) };
    }
}

impl Executor {
    fn read(&self, function: &'static [u8], register: u32) -> Result<u64, Fault> {
        let input = [u64::from(register)];
        let mut output = [0u64];
        let mut written = 0usize;
        // SAFETY: handle is open, the name is NUL-terminated, buffers have the stated lengths.
        let result = unsafe {
            (self.library.execute)(
                self.handle,
                function.as_ptr(),
                input.as_ptr(),
                1,
                output.as_mut_ptr(),
                1,
                &mut written,
            )
        };
        (result >= 0 && written == 1)
            .then_some(output[0])
            .ok_or(Fault::Failed)
    }

    fn read_msr(&self, msr: Msr) -> Result<u64, Fault> {
        self.read(b"ioctl_read_msr\0", msr as u32)
    }
}

impl Session for Executor {
    fn read_tctl(&mut self) -> Result<Option<u32>, Fault> {
        self.mutex
            .as_ref()
            .ok_or(Fault::Failed)?
            .locked(|| self.read(b"ioctl_read_smn\0", SMN_TCTL))?
            .map(|value| value.map(|v| v as u32))
            .transpose()
    }

    // The package MSRs read the same from any core of the package, so which core the service
    // is pinned to does not matter (hybrid parts included).
    fn read_package_thermal(&mut self) -> Result<(u64, u64), Fault> {
        match self.cpu {
            Supported::Intel { .. } => Ok((
                self.read_msr(Msr::IntelThermStatus)?,
                self.read_msr(Msr::IntelTemperatureTarget)?,
            )),
            Supported::Amd { .. } => Err(Fault::Failed),
        }
    }

    fn read_power_unit(&mut self) -> Result<u64, Fault> {
        self.read_msr(match self.cpu {
            Supported::Amd { .. } => Msr::AmdPowerUnit,
            Supported::Intel { .. } => Msr::IntelPowerUnit,
        })
    }

    fn read_package_energy(&mut self) -> Result<u32, Fault> {
        self.read_msr(match self.cpu {
            Supported::Amd { .. } => Msr::AmdPackageEnergy,
            Supported::Intel { .. } => Msr::IntelPackageEnergy,
        })
        .map(|v| v as u32)
    }
}

#[derive(Default)]
pub struct PawnIo {
    /// Loaded once; a library is never unloaded.
    library: Option<Library>,
}

impl Driver for PawnIo {
    type Session = Executor;

    fn open(&mut self, cpu: Supported) -> Result<Executor, Fault> {
        if self.library.is_none() {
            self.library = load_library();
        }
        let library = self.library.ok_or(Fault::Missing)?;
        let mutex = match cpu {
            Supported::Amd { .. } => Some(PciMutex::open(PCI_MUTEX).ok_or(Fault::Failed)?),
            Supported::Intel { .. } => None,
        };
        let mut handle = HANDLE::default();
        // SAFETY: valid out pointer.
        let result = unsafe { (library.open)(&mut handle) };
        if result < 0 || handle.is_invalid() {
            return Err(Fault::Failed);
        }
        let executor = Executor {
            library,
            handle,
            cpu,
            mutex,
        };
        let module = module_for(cpu);
        // SAFETY: handle is open and the module is a static slice.
        let loaded = unsafe { (library.load)(handle, module.as_ptr(), module.len()) };
        if loaded < 0 {
            return Err(Fault::Failed);
        }
        Ok(executor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn embedded_modules_are_the_released_ones() {
        for (cpu, expected) in [
            (
                Supported::Amd { tctl_offset: 0.0 },
                "dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91",
            ),
            (
                Supported::Intel { readout_mask: 0x7F },
                "30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12",
            ),
        ] {
            let hash: String = Sha256::digest(module_for(cpu))
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(hash, expected, "{cpu:?}");
        }
    }

    #[test]
    fn unsigned_files_are_not_trusted() {
        assert!(!signed_by_pawnio(&std::env::current_exe().unwrap()));
    }

    /// Only checks the file; the library is not loaded. Skipped where PawnIO is not installed.
    #[test]
    fn the_installed_library_passes_verification() {
        let Some(folder) = install_location() else {
            return;
        };
        let path = under_program_files(&folder.join("PawnIOLib.dll")).unwrap();
        assert!(signed_by_pawnio(&path));
    }

    /// A private mutex name, so the real one is not touched.
    #[test]
    fn mutex_times_out_and_is_released() {
        let name = format!(r"Local\sidedeck-test-{}", std::process::id());
        let mutex = PciMutex::open(&name).unwrap();
        let other = || {
            std::thread::scope(|s| {
                s.spawn(|| PciMutex::open(&name).unwrap().locked(|| ()).unwrap())
                    .join()
                    .unwrap()
            })
        };
        assert_eq!(mutex.locked(other).unwrap(), Some(None));
        assert_eq!(other(), Some(()));
    }
}
