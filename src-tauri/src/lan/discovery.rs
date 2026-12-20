//! UDP discovery of the PC by the Android app (Wi-Fi mode only).
//!
//! The device broadcasts `{"type":"discover","v":1}` to UDP 47131; the PC answers the sender
//! with `{"type":"sidedeck","name":"<PC name>","port":<tls port>,"fp":"<certificate sha-256>"}`.
//! The reply holds nothing secret (the fingerprint is public by nature and the pairing code is
//! still required). Sockets are bound to the addresses of Private networks only, requests from
//! outside the interface's subnet and anything that is not a well-formed request are ignored
//! silently, and replies are rate limited.

use super::net::{LanInterface, peer_is_on_lan};
use super::tls::fingerprint_hex;
use crate::config::DISCOVERY_PORT;
use crate::security::devices::clean_name;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;

/// Largest datagram looked at; real requests are about 25 bytes.
const MAX_REQUEST: usize = 128;
/// Replies per second a socket will send at most.
const MAX_REPLIES_PER_SEC: u32 = 20;
/// Longest PC name put in a reply, in characters.
const MAX_NAME_CHARS: usize = 32;

/// Whether a datagram is a discovery request. Everything else is ignored.
pub fn is_request(datagram: &[u8]) -> bool {
    if datagram.len() > MAX_REQUEST {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(datagram) else {
        return false;
    };
    value.get("type").and_then(|t| t.as_str()) == Some("discover")
        && value.get("v").and_then(serde_json::Value::as_u64) == Some(1)
}

/// The reply for a request: name, TLS port and certificate fingerprint, nothing else.
pub fn reply(name: &str, port: u16, fingerprint: &[u8; 32]) -> Vec<u8> {
    let name = clean_name(name)
        .map(|n| n.chars().take(MAX_NAME_CHARS).collect::<String>())
        .unwrap_or_else(|| "SideDeck PC".to_owned());
    serde_json::json!({
        "type": "sidedeck",
        "name": name,
        "port": port,
        "fp": fingerprint_hex(fingerprint),
    })
    .to_string()
    .into_bytes()
}

/// The name shown to devices: the Windows computer name.
pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

/// Directed broadcast address of an interface (`192.168.1.255` for `192.168.1.20/24`).
pub fn broadcast_address(interface: LanInterface) -> Ipv4Addr {
    let host_bits = 32 - u32::from(interface.prefix.min(32));
    let mask = u32::MAX.checked_shl(host_bits).unwrap_or(0);
    Ipv4Addr::from(u32::from(interface.ip) | !mask)
}

/// Allows a burst of replies per second and drops the rest.
struct Limiter {
    window_start: Instant,
    count: u32,
}

impl Limiter {
    fn allow(&mut self, now: Instant) -> bool {
        if now.duration_since(self.window_start) >= Duration::from_secs(1) {
            self.window_start = now;
            self.count = 0;
        }
        self.count += 1;
        self.count <= MAX_REPLIES_PER_SEC
    }
}

/// Serves one socket until the task is dropped. Replies always leave through `unicast`, which
/// is bound to the interface address, so the source address of the answer is right.
async fn serve_socket(
    socket: Arc<UdpSocket>,
    unicast: Arc<UdpSocket>,
    interface: LanInterface,
    payload: Arc<Vec<u8>>,
) {
    let mut limiter = Limiter {
        window_start: Instant::now(),
        count: 0,
    };
    let mut buf = [0u8; MAX_REQUEST + 1];
    loop {
        let Ok((len, peer)) = socket.recv_from(&mut buf).await else {
            // Windows reports ICMP port-unreachable of earlier replies as a receive error.
            continue;
        };
        let SocketAddr::V4(peer) = peer else {
            continue;
        };
        if !is_request(&buf[..len]) || !peer_is_on_lan(&[interface], *peer.ip()) {
            continue;
        }
        if limiter.allow(Instant::now()) {
            let _ = unicast.send_to(&payload, SocketAddr::V4(peer)).await;
        }
    }
}

/// Starts answering discovery requests on one interface. Returns the sockets' tasks, which stop
/// when dropped or aborted.
pub async fn spawn(
    interface: LanInterface,
    name: String,
    port: u16,
    fingerprint: [u8; 32],
) -> std::io::Result<Vec<tokio::task::JoinHandle<()>>> {
    let payload = Arc::new(reply(&name, port, &fingerprint));
    let unicast =
        Arc::new(UdpSocket::bind(SocketAddr::new(IpAddr::V4(interface.ip), DISCOVERY_PORT)).await?);
    let mut tasks = vec![tokio::spawn(serve_socket(
        unicast.clone(),
        unicast.clone(),
        interface,
        payload.clone(),
    ))];
    // Windows does not hand broadcasts to a socket bound to a unicast address, so the directed
    // broadcast address of the subnet gets its own socket (still never 0.0.0.0).
    let broadcast = broadcast_address(interface);
    if let Ok(socket) =
        UdpSocket::bind(SocketAddr::new(IpAddr::V4(broadcast), DISCOVERY_PORT)).await
    {
        tasks.push(tokio::spawn(serve_socket(
            Arc::new(socket),
            unicast,
            interface,
            payload,
        )));
    }
    Ok(tasks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_the_exact_request() {
        assert!(is_request(br#"{"type":"discover","v":1}"#));
        assert!(is_request(br#"{ "v": 1, "type": "discover" }"#));
        assert!(!is_request(br#"{"type":"discover","v":2}"#));
        assert!(!is_request(br#"{"type":"discover"}"#));
        assert!(!is_request(br#"{"type":"hello","v":1}"#));
        assert!(!is_request(br#"{"type":1,"v":1}"#));
        assert!(!is_request(b"discover"));
        assert!(!is_request(b""));
        assert!(!is_request(&[0xff, 0xfe, 0x00]));
        assert!(!is_request(b"[]"));
    }

    #[test]
    fn oversized_requests_are_ignored() {
        let padding = "x".repeat(200);
        let big = format!(r#"{{"type":"discover","v":1,"pad":"{padding}"}}"#);
        assert!(!is_request(big.as_bytes()));
    }

    #[test]
    fn reply_has_name_port_and_fingerprint_only() {
        let fp = [0xabu8; 32];
        let bytes = reply("DESKTOP-1", 47132, &fp);
        assert!(bytes.len() < 200);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let object = value.as_object().unwrap();
        let mut keys: Vec<_> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["fp", "name", "port", "type"]);
        assert_eq!(value["type"], "sidedeck");
        assert_eq!(value["name"], "DESKTOP-1");
        assert_eq!(value["port"], 47132);
        assert_eq!(value["fp"], "ab".repeat(32));
    }

    #[test]
    fn reply_cleans_and_bounds_the_name() {
        let value: serde_json::Value =
            serde_json::from_slice(&reply("  \u{7}Gaming\nPC ", 1, &[0; 32])).unwrap();
        assert_eq!(value["name"], "GamingPC");
        let long = "n".repeat(100);
        let value: serde_json::Value = serde_json::from_slice(&reply(&long, 1, &[0; 32])).unwrap();
        assert_eq!(value["name"].as_str().unwrap().len(), 32);
        let value: serde_json::Value = serde_json::from_slice(&reply("", 1, &[0; 32])).unwrap();
        assert_eq!(value["name"], "SideDeck PC");
    }

    #[test]
    fn broadcast_follows_the_prefix() {
        let at = |a, b, c, d, prefix| {
            broadcast_address(LanInterface {
                ip: Ipv4Addr::new(a, b, c, d),
                prefix,
            })
        };
        assert_eq!(at(192, 168, 1, 20, 24), Ipv4Addr::new(192, 168, 1, 255));
        assert_eq!(at(10, 1, 2, 3, 8), Ipv4Addr::new(10, 255, 255, 255));
        assert_eq!(at(172, 16, 5, 9, 20), Ipv4Addr::new(172, 16, 15, 255));
    }

    #[test]
    fn limiter_caps_replies_per_second() {
        let t0 = Instant::now();
        let mut limiter = Limiter {
            window_start: t0,
            count: 0,
        };
        let allowed = (0..50).filter(|_| limiter.allow(t0)).count();
        assert_eq!(allowed, MAX_REPLIES_PER_SEC as usize);
        assert!(limiter.allow(t0 + Duration::from_millis(1100)));
    }
}
