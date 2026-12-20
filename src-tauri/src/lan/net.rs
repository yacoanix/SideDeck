//! Which local IPv4 addresses may serve the Wi-Fi mode.
//!
//! Only addresses of adapters that are up, belong to a network Windows classifies as **Private**
//! (the user's own choice of "this is a trusted network") and are in a private address range
//! qualify. Public and domain networks, loopback, link-local and public addresses never do. The
//! filter is a pure function over a list of adapters; `scan` fills that list from Windows.

use std::collections::HashSet;
use std::net::Ipv4Addr;

/// A local address that may serve the Wi-Fi listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanInterface {
    pub ip: Ipv4Addr,
    /// Length of the on-link prefix (`24` for `255.255.255.0`).
    pub prefix: u8,
}

/// A network adapter as reported by the IP helper API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adapter {
    /// Adapter GUID, braces optional, any case.
    pub id: String,
    /// Operational status is "up".
    pub up: bool,
    /// IPv4 unicast addresses with their prefix length.
    pub addrs: Vec<(Ipv4Addr, u8)>,
}

/// Normalizes an adapter GUID so the two Windows APIs can be matched.
pub fn normalize_guid(id: &str) -> String {
    id.trim_matches(|c| c == '{' || c == '}')
        .to_ascii_lowercase()
}

/// Whether an address is one a home or office LAN hands out (RFC 1918).
pub fn is_lan_address(ip: Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_loopback() && !ip.is_link_local()
}

/// The addresses allowed to serve the Wi-Fi mode: up adapters on a network in `private_ids`.
pub fn private_interfaces(
    adapters: &[Adapter],
    private_ids: &HashSet<String>,
) -> Vec<LanInterface> {
    let mut out = Vec::new();
    for adapter in adapters {
        if !adapter.up || !private_ids.contains(&normalize_guid(&adapter.id)) {
            continue;
        }
        for &(ip, prefix) in &adapter.addrs {
            if is_lan_address(ip) && (1..=30).contains(&prefix) {
                let candidate = LanInterface { ip, prefix };
                if !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
        }
    }
    out.sort_by_key(|i| u32::from(i.ip));
    out
}

/// Whether two addresses are on the same subnet of the given prefix length.
pub fn same_subnet(a: Ipv4Addr, b: Ipv4Addr, prefix: u8) -> bool {
    if prefix == 0 || prefix > 32 {
        return false;
    }
    let mask = u32::MAX << (32 - u32::from(prefix));
    u32::from(a) & mask == u32::from(b) & mask
}

/// Whether `peer` is on the subnet of one of the interfaces (and is not the interface itself).
pub fn peer_is_on_lan(interfaces: &[LanInterface], peer: Ipv4Addr) -> bool {
    interfaces
        .iter()
        .any(|i| i.ip != peer && same_subnet(i.ip, peer, i.prefix))
}

/// Current Private-network interfaces, or an empty list when Windows cannot say (never guess).
#[cfg(windows)]
pub fn scan() -> Vec<LanInterface> {
    match (
        windows_impl::private_network_adapters(),
        windows_impl::adapters(),
    ) {
        (Some(private_ids), Some(adapters)) => private_interfaces(&adapters, &private_ids),
        _ => Vec::new(),
    }
}

/// SideDeck is Windows-only; elsewhere no interface qualifies.
#[cfg(not(windows))]
pub fn scan() -> Vec<LanInterface> {
    Vec::new()
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows_impl {
    use super::{Adapter, normalize_guid};
    use std::collections::HashSet;
    use std::net::Ipv4Addr;
    use windows::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
    use windows::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows::Win32::Networking::NetworkListManager::{
        INetworkConnection, INetworkListManager, NLM_NETWORK_CATEGORY_PRIVATE, NetworkListManager,
    };
    use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    };

    /// Balances `CoInitializeEx` with `CoUninitialize` when the init call succeeded.
    struct ComGuard(bool);

    impl ComGuard {
        fn init() -> Self {
            // S_OK and S_FALSE (already initialized) both need a matching uninitialize; an
            // error (a different apartment model is active) does not.
            // SAFETY: plain COM initialization of the current thread.
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs with the successful CoInitializeEx in `init`.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// GUIDs of the adapters of connected networks whose category is Private.
    pub fn private_network_adapters() -> Option<HashSet<String>> {
        let _com = ComGuard::init();
        // SAFETY: COM calls on interfaces owned by this function, on an initialized thread.
        unsafe {
            let manager: INetworkListManager =
                CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL).ok()?;
            let connections = manager.GetNetworkConnections().ok()?;
            let mut ids = HashSet::new();
            loop {
                let mut batch: [Option<INetworkConnection>; 1] = [None];
                let mut fetched = 0u32;
                if connections.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                    break;
                }
                let Some(connection) = batch[0].take() else {
                    break;
                };
                if !connection.IsConnected().is_ok_and(|c| c.as_bool()) {
                    continue;
                }
                let private = connection
                    .GetNetwork()
                    .and_then(|n| n.GetCategory())
                    .is_ok_and(|c| c == NLM_NETWORK_CATEGORY_PRIVATE);
                if private && let Ok(guid) = connection.GetAdapterId() {
                    ids.insert(normalize_guid(&format!("{guid:?}")));
                }
            }
            Some(ids)
        }
    }

    /// Every adapter with its IPv4 addresses.
    pub fn adapters() -> Option<Vec<Adapter>> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size = 16 * 1024u32;
        // u64 storage keeps the buffer 8-byte aligned for the structures read from it.
        let mut buf: Vec<u64> = Vec::new();
        for _ in 0..4 {
            buf.resize((size as usize).div_ceil(8), 0);
            // SAFETY: the buffer is at least `size` bytes and outlives the call and the reads below.
            let result = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_INET.0),
                    flags,
                    None,
                    Some(buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>()),
                    &mut size,
                )
            };
            if result == ERROR_BUFFER_OVERFLOW.0 {
                continue;
            }
            if result != 0 {
                return None;
            }
            let mut out = Vec::new();
            // SAFETY: on success the buffer holds a valid linked list that stays alive in `buf`.
            unsafe {
                let mut node = buf.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
                while !node.is_null() {
                    let a = &*node;
                    let id = a.AdapterName.to_string().unwrap_or_default();
                    let mut addrs = Vec::new();
                    let mut unicast = a.FirstUnicastAddress;
                    while !unicast.is_null() {
                        let u = &*unicast;
                        let sock = u.Address.lpSockaddr;
                        if !sock.is_null() && (*sock).sa_family == AF_INET {
                            let v4 = &*sock.cast::<SOCKADDR_IN>();
                            let octets = v4.sin_addr.S_un.S_addr.to_ne_bytes();
                            addrs.push((Ipv4Addr::from(octets), u.OnLinkPrefixLength));
                        }
                        unicast = u.Next;
                    }
                    out.push(Adapter {
                        id,
                        up: a.OperStatus == IfOperStatusUp,
                        addrs,
                    });
                    node = a.Next;
                }
            }
            return Some(out);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(a: u8, b: u8, c: u8, d: u8) -> Ipv4Addr {
        Ipv4Addr::new(a, b, c, d)
    }

    fn adapter(id: &str, up: bool, addrs: &[(Ipv4Addr, u8)]) -> Adapter {
        Adapter {
            id: id.to_owned(),
            up,
            addrs: addrs.to_vec(),
        }
    }

    fn private(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|i| normalize_guid(i)).collect()
    }

    #[test]
    fn only_private_category_up_adapters_qualify() {
        let adapters = [
            adapter("{AAAA}", true, &[(ip(192, 168, 1, 20), 24)]),
            adapter("{BBBB}", true, &[(ip(192, 168, 50, 5), 24)]),
            adapter("{CCCC}", false, &[(ip(10, 0, 0, 2), 8)]),
        ];
        let found = private_interfaces(&adapters, &private(&["{aaaa}", "{cccc}"]));
        assert_eq!(
            found,
            vec![LanInterface {
                ip: ip(192, 168, 1, 20),
                prefix: 24
            }]
        );
    }

    #[test]
    fn public_networks_yield_nothing() {
        let adapters = [adapter("{AAAA}", true, &[(ip(192, 168, 1, 20), 24)])];
        assert!(private_interfaces(&adapters, &private(&[])).is_empty());
    }

    #[test]
    fn never_loopback_link_local_or_public_addresses() {
        let adapters = [adapter(
            "{AAAA}",
            true,
            &[
                (ip(127, 0, 0, 1), 8),
                (ip(169, 254, 3, 4), 16),
                (ip(8, 8, 8, 8), 24),
                (ip(100, 64, 0, 1), 10),
                (ip(172, 16, 5, 5), 12),
                (ip(10, 1, 2, 3), 8),
                (ip(192, 168, 0, 9), 0),
            ],
        )];
        let found = private_interfaces(&adapters, &private(&["aaaa"]));
        let ips: Vec<_> = found.iter().map(|i| i.ip).collect();
        assert_eq!(ips, vec![ip(10, 1, 2, 3), ip(172, 16, 5, 5)]);
    }

    #[test]
    fn guid_matching_ignores_braces_and_case() {
        assert_eq!(normalize_guid("{1A2B-FF}"), "1a2b-ff");
        let adapters = [adapter("{1A2B-FF}", true, &[(ip(192, 168, 1, 2), 24)])];
        assert_eq!(
            private_interfaces(&adapters, &private(&["1a2b-ff"])).len(),
            1
        );
    }

    #[test]
    fn subnet_checks() {
        assert!(same_subnet(ip(192, 168, 1, 20), ip(192, 168, 1, 77), 24));
        assert!(!same_subnet(ip(192, 168, 1, 20), ip(192, 168, 2, 77), 24));
        assert!(same_subnet(ip(192, 168, 1, 20), ip(192, 168, 2, 77), 16));
        assert!(!same_subnet(ip(1, 1, 1, 1), ip(1, 1, 1, 1), 0));
        let lan = [LanInterface {
            ip: ip(192, 168, 1, 20),
            prefix: 24,
        }];
        assert!(peer_is_on_lan(&lan, ip(192, 168, 1, 77)));
        assert!(!peer_is_on_lan(&lan, ip(192, 168, 1, 20)));
        assert!(!peer_is_on_lan(&lan, ip(8, 8, 8, 8)));
        assert!(!peer_is_on_lan(&lan, ip(10, 0, 0, 5)));
    }
}
