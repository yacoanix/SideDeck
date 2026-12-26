//! Making a device the default one through `IPolicyConfig`.
//!
//! This COM interface is **undocumented**: Windows offers no public API for this, and every tool
//! that switches the default device (SoundSwitch, EarTrumpet, ...) declares it by hand as done
//! here. A Windows update may change or remove it; then creating the object fails and the button
//! reports `failed`. It needs no admin rights.

use std::ffi::c_void;
use windows::Win32::Media::Audio::{ERole, eCommunications, eConsole, eMultimedia};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR};

/// Class of the system object that implements the interface (`CPolicyConfigClient`).
const POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// The interface as of Windows 7 and later.
#[repr(transparent)]
#[derive(Clone)]
struct IPolicyConfig(IUnknown);

/// The order of the methods is the ABI: only `set_default_endpoint` is ever called.
#[repr(C)]
#[allow(non_snake_case)]
struct IPolicyConfigVtbl {
    base: IUnknown_Vtbl,
    /// GetMixFormat, GetDeviceFormat, ResetDeviceFormat, SetDeviceFormat, GetProcessingPeriod,
    /// SetProcessingPeriod, GetShareMode, SetShareMode, GetPropertyValue, SetPropertyValue.
    unused: [usize; 10],
    set_default_endpoint: unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT,
    set_endpoint_visibility: usize,
}

// SAFETY: a transparent wrapper of a COM pointer, with the IID and method table of the
// interface the pointer is obtained for.
unsafe impl Interface for IPolicyConfig {
    type Vtable = IPolicyConfigVtbl;
    const IID: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
}

/// Fails when this Windows does not provide the interface. The caller has initialized COM.
fn create() -> windows::core::Result<IPolicyConfig> {
    // SAFETY: plain COM activation; the object is released on drop.
    unsafe { CoCreateInstance(&POLICY_CONFIG_CLIENT, None, CLSCTX_ALL) }
}

/// Makes the endpoint the default for the console, multimedia and communications roles.
pub(super) fn set_default(id: &str) -> Option<()> {
    let policy = create().ok()?;
    let id: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    let mut all_ok = true;
    for role in [eConsole, eMultimedia, eCommunications] {
        // SAFETY: `policy` is a live interface of this type and `id` a terminated string that
        // outlives the call.
        let result = unsafe {
            (policy.vtable().set_default_endpoint)(policy.as_raw(), PCWSTR(id.as_ptr()), role)
        };
        all_ok &= result.is_ok();
    }
    all_ok.then_some(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    /// Only creates the object; nothing on the PC changes.
    #[test]
    #[ignore = "needs a Windows with an audio stack"]
    fn the_interface_is_available() {
        // SAFETY: the test thread ends with the initialization.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .unwrap();
        super::create().unwrap();
    }
}
