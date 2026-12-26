//! The pairing QR shown next to the six-digit code.
//!
//! The payload is
//! `SDPAIR|2|<code>|<usb port>|<wifi port>|<fingerprint>|<ip>[,<ip>...]|<pc name>`: everything the
//! tablet needs to pair over USB (loopback, at the panel port) and over Wi-Fi (the addresses, an
//! empty field while Wi-Fi mode serves nothing), including the full SHA-256 certificate fingerprint
//! it pins before it connects. Both listeners use that certificate, one device list and one code.
//! It is deliberately neither a URL nor anything with a URI scheme, so no other app can be
//! registered to receive it. It carries the pairing code: it is turned into modules right away,
//! never logged, never written to disk and never handed to the editor as text.
//! The Android parser (`QrPayload.kt`) is tested against the same vectors.

use qrcodegen::{QrCode, QrCodeEcc};
use serde::Serialize;
use std::net::{Ipv4Addr, SocketAddrV4};

/// First field of every payload.
const MAGIC: &str = "SDPAIR";
/// Payload version; an app that does not know it asks to be updated.
const VERSION: u32 = 2;
/// Addresses offered to the tablet at most (virtual adapters can add several).
pub const MAX_ADDRESSES: usize = 4;
/// Characters of the PC name kept, the same as the discovery reply.
const MAX_NAME: usize = 32;

/// The symbol as the editor draws it: one string per row, `1` for a dark module. No quiet zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QrMatrix {
    pub rows: Vec<String>,
}

/// The payload text. `addresses` is empty when only USB can work.
pub fn payload(
    code: &str,
    usb_port: u16,
    lan_port: u16,
    fingerprint: &[u8; 32],
    addresses: &[Ipv4Addr],
    name: &str,
) -> String {
    let fingerprint: String = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    let addresses = addresses
        .iter()
        .take(MAX_ADDRESSES)
        .map(Ipv4Addr::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let name: String = name
        .chars()
        .filter(|c| !c.is_control() && *c != '|')
        .take(MAX_NAME)
        .collect();
    format!("{MAGIC}|{VERSION}|{code}|{usb_port}|{lan_port}|{fingerprint}|{addresses}|{name}")
}

/// Encodes a payload (error correction level M), or `None` if it does not fit a QR symbol.
pub fn encode(payload: &str) -> Option<QrMatrix> {
    let qr = QrCode::encode_text(payload, QrCodeEcc::Medium).ok()?;
    let rows = (0..qr.size())
        .map(|y| {
            (0..qr.size())
                .map(|x| if qr.get_module(x, y) { '1' } else { '0' })
                .collect()
        })
        .collect();
    Some(QrMatrix { rows })
}

/// The QR for a fresh code. `usb_port` is the loopback panel port, `listening` what the Wi-Fi
/// listeners serve right now (`ip:port`, possibly nothing) and `lan_port` their configured port.
/// `None` only if the payload does not fit a QR symbol.
pub fn for_listeners(
    code: &str,
    fingerprint: &[u8; 32],
    usb_port: u16,
    lan_port: u16,
    listening: &[String],
    name: &str,
) -> Option<QrMatrix> {
    let served: Vec<SocketAddrV4> = listening.iter().filter_map(|a| a.parse().ok()).collect();
    let lan_port = served.first().map_or(lan_port, SocketAddrV4::port);
    let addresses: Vec<Ipv4Addr> = served.iter().map(|a| *a.ip()).collect();
    let text = payload(code, usb_port, lan_port, fingerprint, &addresses, name);
    encode(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::security::pairing::{PairError, Pairing};
    use std::time::{Duration, Instant};

    /// Shared with the Android `QrPayloadTest` and `QrDecoderTest`.
    const VECTORS: &str = include_str!("../testdata/qr-pairing-v2.json");

    fn vectors() -> serde_json::Value {
        serde_json::from_str(VECTORS).unwrap()
    }

    fn fp() -> [u8; 32] {
        std::array::from_fn(|i| i as u8)
    }

    #[test]
    fn payload_and_modules_match_the_shared_vectors() {
        for case in vectors()["valid"].as_array().unwrap() {
            let addresses: Vec<Ipv4Addr> = case["addresses"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap().parse().unwrap())
                .collect();
            let text = payload(
                case["code"].as_str().unwrap(),
                case["usbPort"].as_u64().unwrap() as u16,
                case["lanPort"].as_u64().unwrap() as u16,
                &fp(),
                &addresses,
                case["name"].as_str().unwrap(),
            );
            assert_eq!(text, case["payload"].as_str().unwrap());
            let rows: Vec<&str> = case["rows"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r.as_str().unwrap())
                .collect();
            assert_eq!(encode(&text).unwrap().rows, rows);
        }
    }

    #[test]
    fn name_cannot_add_fields_and_is_bounded() {
        let name = format!("a|b\n{}", "x".repeat(100));
        let ip = [Ipv4Addr::new(192, 168, 1, 2)];
        let text = payload("123456", 47130, 47132, &fp(), &ip, &name);
        assert_eq!(text.split('|').count(), 8);
        assert_eq!(
            text.split('|').next_back().unwrap().chars().count(),
            MAX_NAME
        );
    }

    #[test]
    fn longest_payload_still_fits_and_addresses_are_capped() {
        let ips = [Ipv4Addr::new(192, 168, 100, 200); 9];
        let text = payload("123456", 65535, 65534, &fp(), &ips, &"\u{1F600}".repeat(32));
        assert_eq!(text.split('|').nth(6).unwrap().split(',').count(), 4);
        assert!(text.len() <= 512);
        assert!(encode(&text).is_some());
    }

    #[test]
    fn there_is_a_qr_with_and_without_wifi_listeners() {
        let matrix = |lan_port, ips: &[Ipv4Addr]| {
            encode(&payload("123456", 47130, lan_port, &fp(), ips, "PC")).unwrap()
        };
        let usb_only = for_listeners("123456", &fp(), 47130, 47132, &[], "PC").unwrap();
        assert_eq!(usb_only, matrix(47132, &[]));
        // What is being served wins over the configured Wi-Fi port.
        let listening = vec!["192.168.1.2:50000".to_owned()];
        let both = for_listeners("123456", &fp(), 47130, 47132, &listening, "PC").unwrap();
        assert_eq!(both, matrix(50000, &[Ipv4Addr::new(192, 168, 1, 2)]));
        assert!(both.rows.iter().all(|r| r.len() == both.rows.len()));
    }

    #[test]
    fn the_code_in_a_qr_expires_and_works_once() {
        let mut pairing = Pairing::default();
        let t0 = Instant::now();
        let (code, _) = pairing.new_code(t0);
        assert_eq!(
            pairing.verify(&code, t0 + Duration::from_secs(121)),
            Err(PairError::Invalid)
        );
        let (code, _) = pairing.new_code(t0);
        assert_eq!(pairing.verify(&code, t0), Ok(()));
        assert_eq!(pairing.verify(&code, t0), Err(PairError::Invalid));
    }
}
