//! Raw ETW events to [`Event`]. Pure. Payloads are untrusted: every read is length checked.
//!
//! Providers, ids, keywords and field layouts follow PresentMon (MIT, `PresentData/ETW/` and
//! `PresentMonTraceSession.cpp`) and the manifests registered in Windows.

use super::tracker::{Api, Event};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Dxgi,
    D3d9,
    DxgKrnl,
    KernelProcess,
}

/// What a provider is asked for: only these event ids pass the session's filter.
pub struct Subscription {
    pub provider: Provider,
    pub guid: u128,
    pub keyword: u64,
    pub level: u8,
    pub ids: &'static [u16],
    /// Without it there is no measurement at all.
    pub required: bool,
}

/// `Present`, `Present` stop, `PresentMultiplaneOverlay` start and stop.
const DXGI_IDS: [u16; 4] = [42, 43, 55, 56];
/// `Present` start and stop.
const D3D9_IDS: [u16; 2] = [1, 2];
/// `Present` of the kernel: one per present of any API (Vulkan and OpenGL included).
const DXGKRNL_IDS: [u16; 1] = [184];
/// `ProcessStop`.
const PROCESS_IDS: [u16; 1] = [2];

pub const SUBSCRIPTIONS: [Subscription; 4] = [
    Subscription {
        provider: Provider::Dxgi,
        guid: 0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9,
        keyword: 0x8000_0000_0000_0002,
        level: 0,
        ids: &DXGI_IDS,
        required: true,
    },
    Subscription {
        provider: Provider::D3d9,
        guid: 0x783ACA0A_790E_4D7F_8451_AA850511C6B9,
        keyword: 0x8000_0000_0000_0002,
        level: 0,
        ids: &D3D9_IDS,
        required: true,
    },
    Subscription {
        provider: Provider::DxgKrnl,
        guid: 0x802EC45A_1E99_4B83_9920_87C98277BA9D,
        // `Base | Present`, never the Performance keyword (PresentMon: it can slow the system).
        keyword: 0x0800_0001,
        level: 0,
        ids: &DXGKRNL_IDS,
        required: false,
    },
    Subscription {
        provider: Provider::KernelProcess,
        guid: 0x22FB2CD6_0E7B_422B_A0C7_2FAD1FD0E716,
        keyword: 0x10,
        level: 4,
        ids: &PROCESS_IDS,
        required: false,
    },
];

/// DXGI: only tests whether presenting would work.
const DXGI_PRESENT_TEST: u32 = 0x1;
const DXGI_PRESENT_DO_NOT_WAIT: u32 = 0x8;
const D3DPRESENT_DONOTWAIT: u32 = 0x1;

/// The header of one event and its payload.
#[derive(Debug, Clone, Copy)]
pub struct Raw<'a> {
    pub provider: Provider,
    pub id: u16,
    /// 4 or 8, from the event header.
    pub pointer: usize,
    pub pid: u32,
    pub tid: u32,
    pub ticks: i64,
    pub data: &'a [u8],
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn pointer_at(data: &[u8], at: usize, size: usize) -> Option<u64> {
    match size {
        4 => u32_at(data, at).map(u64::from),
        8 => {
            let bytes = data.get(at..at.checked_add(8)?)?;
            Some(u64::from_le_bytes(bytes.try_into().ok()?))
        }
        _ => None,
    }
}

/// `None` for anything unknown, truncated or not a frame.
pub fn decode(raw: &Raw) -> Option<Event> {
    let Raw {
        provider,
        id,
        pointer,
        pid,
        tid,
        ticks,
        data,
    } = *raw;
    let present = |api, stream, may_fail| {
        Some(Event::Present {
            api,
            pid,
            tid,
            stream,
            may_fail,
            ticks,
        })
    };
    // The result is an HRESULT: negative means failure.
    let end = |api| {
        Some(Event::PresentEnd {
            api,
            tid,
            failed: (u32_at(data, 0)? as i32) < 0,
        })
    };
    match (provider, id) {
        // Swap chain (pointer), flags, sync interval.
        (Provider::Dxgi, 42 | 55) => {
            let swapchain = pointer_at(data, 0, pointer)?;
            let flags = u32_at(data, pointer)?;
            if flags & DXGI_PRESENT_TEST != 0 {
                return None;
            }
            present(Api::Dxgi, swapchain, flags & DXGI_PRESENT_DO_NOT_WAIT != 0)
        }
        (Provider::Dxgi, 43 | 56) => end(Api::Dxgi),
        // Swap chain (pointer), flags.
        (Provider::D3d9, 1) => {
            let swapchain = pointer_at(data, 0, pointer)?;
            let flags = u32_at(data, pointer)?;
            present(Api::D3d9, swapchain, flags & D3DPRESENT_DONOTWAIT != 0)
        }
        (Provider::D3d9, 2) => end(Api::D3d9),
        // Context (u32), window (pointer), ...
        (Provider::DxgKrnl, 184) => present(Api::Kernel, pointer_at(data, 4, pointer)?, false),
        // The id of the process that ended comes first in every version.
        (Provider::KernelProcess, 2) => Some(Event::ProcessExit {
            pid: u32_at(data, 0)?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(provider: Provider, id: u16, pointer: usize, data: &[u8]) -> Raw<'_> {
        Raw {
            provider,
            id,
            pointer,
            pid: 10,
            tid: 11,
            ticks: 5,
            data,
        }
    }

    fn payload(pointer: usize, value: u64, words: &[u32]) -> Vec<u8> {
        let mut out = value.to_le_bytes()[..pointer].to_vec();
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out
    }

    #[test]
    fn dxgi_and_d3d9_presents_for_both_pointer_sizes() {
        for pointer in [4, 8] {
            let data = payload(pointer, 0x1234, &[0, 1, 0, 0]);
            for (provider, id, api) in [
                (Provider::Dxgi, 42, Api::Dxgi),
                (Provider::Dxgi, 55, Api::Dxgi),
                (Provider::D3d9, 1, Api::D3d9),
            ] {
                assert_eq!(
                    decode(&raw(provider, id, pointer, &data)),
                    Some(Event::Present {
                        api,
                        pid: 10,
                        tid: 11,
                        stream: 0x1234,
                        may_fail: false,
                        ticks: 5
                    })
                );
            }
        }
    }

    #[test]
    fn flags_and_results() {
        let test = payload(8, 1, &[DXGI_PRESENT_TEST, 0]);
        assert_eq!(decode(&raw(Provider::Dxgi, 42, 8, &test)), None);
        let retry = payload(8, 1, &[DXGI_PRESENT_DO_NOT_WAIT, 0]);
        assert!(matches!(
            decode(&raw(Provider::Dxgi, 42, 8, &retry)),
            Some(Event::Present { may_fail: true, .. })
        ));
        for (result, failed) in [(0u32, false), (0x087A_0001, false), (0x887A_000A, true)] {
            assert_eq!(
                decode(&raw(Provider::Dxgi, 43, 8, &result.to_le_bytes())),
                Some(Event::PresentEnd {
                    api: Api::Dxgi,
                    tid: 11,
                    failed
                })
            );
        }
    }

    #[test]
    fn kernel_present_and_process_exit() {
        let mut data = 3u32.to_le_bytes().to_vec();
        data.extend_from_slice(&payload(8, 0xABCD, &[0; 4]));
        assert!(matches!(
            decode(&raw(Provider::DxgKrnl, 184, 8, &data)),
            Some(Event::Present {
                api: Api::Kernel,
                stream: 0xABCD,
                ..
            })
        ));
        assert_eq!(
            decode(&raw(Provider::KernelProcess, 2, 8, &77u32.to_le_bytes())),
            Some(Event::ProcessExit { pid: 77 })
        );
    }

    #[test]
    fn malformed_payloads_are_ignored() {
        let data = [0xFFu8; 16];
        for subscription in &SUBSCRIPTIONS {
            for &id in subscription.ids {
                for len in 0..4 {
                    for pointer in [0, 3, 4, 8, usize::MAX] {
                        let event = decode(&raw(subscription.provider, id, pointer, &data[..len]));
                        assert_eq!(event, None, "{id} {len} {pointer}");
                    }
                }
            }
        }
        // Enough for the swap chain but not for the flags; an unknown id.
        assert_eq!(decode(&raw(Provider::Dxgi, 42, 8, &data[..11])), None);
        assert_eq!(decode(&raw(Provider::DxgKrnl, 184, 8, &data[..11])), None);
        assert_eq!(decode(&raw(Provider::Dxgi, 10, 8, &data)), None);
    }
}
