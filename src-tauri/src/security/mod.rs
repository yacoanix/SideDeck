//! Pairing codes, device tokens and their storage.

pub mod devices;
pub mod pairing;
pub mod qr;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

/// Fills a fixed-size array from the OS CSPRNG.
///
/// # Panics
/// Panics if the OS random source fails, which would make every secret unsafe to issue.
pub(crate) fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("OS random source unavailable");
    buf
}

/// Returns a uniformly distributed number in `0..bound` (rejection sampling, no modulo bias).
pub(crate) fn random_below(bound: u32) -> u32 {
    assert!(bound > 0);
    let zone = u32::MAX - (u32::MAX % bound);
    loop {
        let n = u32::from_le_bytes(random_bytes::<4>());
        if n < zone {
            return n % bound;
        }
    }
}

/// Generates a 256-bit token encoded as base64url without padding (43 characters).
pub(crate) fn new_token() -> String {
    URL_SAFE_NO_PAD.encode(random_bytes::<32>())
}

/// Hex-encoded SHA-256 of a token; the only form in which tokens are stored.
pub(crate) fn hash_token(token: &str) -> String {
    let digest = Sha256::digest(token.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// HMAC-SHA256 (RFC 2104).
pub(crate) fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    use hmac::{Hmac, KeyInit, Mac};
    // HMAC accepts keys of any length, so construction cannot fail.
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key size");
    mac.update(msg);
    mac.finalize().into_bytes().into()
}

/// Crockford base32 alphabet (no I, L, O, U).
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Domain separator of [`pair_tag`].
const PAIR_TAG_DOMAIN: &[u8] = b"sidedeck-pair-tag-v1";

/// Short tag the user types together with the pairing code so the tablet can authenticate the PC
/// before it sends the code: the first 20 bits of
/// `HMAC-SHA256(key = code, msg = "sidedeck-pair-tag-v1" || certificate fingerprint)`, as four
/// Crockford base32 characters. An impostor does not know the code, so it cannot predict the tag
/// for its own certificate. The Android app implements the same function (`PairTag`).
pub fn pair_tag(code: &str, fingerprint: &[u8; 32]) -> String {
    let mut msg = Vec::with_capacity(PAIR_TAG_DOMAIN.len() + 32);
    msg.extend_from_slice(PAIR_TAG_DOMAIN);
    msg.extend_from_slice(fingerprint);
    let mac = hmac_sha256(code.as_bytes(), &msg);
    let bits = (u32::from(mac[0]) << 12) | (u32::from(mac[1]) << 4) | (u32::from(mac[2]) >> 4);
    (0..4)
        .map(|i| CROCKFORD[((bits >> (15 - 5 * i)) & 31) as usize] as char)
        .collect()
}

/// Extra proof that the server holding the pairing code also owns the certificate with this
/// fingerprint: `base64url(HMAC-SHA256(key = pairing code, msg = SHA-256 of the certificate DER))`.
/// It only proves anything to a device that already authenticated the PC with [`pair_tag`]: an
/// impostor that received the code could compute it for its own certificate.
pub fn cert_proof(code: &str, fingerprint: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(hmac_sha256(code.as_bytes(), fingerprint))
}

/// Constant-time equality of two byte strings (a length mismatch is not secret).
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_has_256_bits_of_base64url() {
        let token = new_token();
        assert_eq!(token.len(), 43);
        assert!(
            token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert_ne!(token, new_token());
    }

    #[test]
    fn hash_is_sha256_hex() {
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn random_below_stays_in_range() {
        for _ in 0..1000 {
            assert!(random_below(1_000_000) < 1_000_000);
        }
    }

    #[test]
    fn ct_eq_compares_content_and_length() {
        assert!(ct_eq(b"123456", b"123456"));
        assert!(!ct_eq(b"123456", b"123457"));
        assert!(!ct_eq(b"123456", b"12345"));
    }

    #[test]
    fn hmac_matches_rfc_4231_case_2() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    /// Shared with the Android unit test (`PairTagTest`): same codes, same fingerprint bytes.
    #[test]
    fn pair_tag_known_vectors() {
        let mut fp = [0u8; 32];
        for (i, b) in fp.iter_mut().enumerate() {
            *b = i as u8;
        }
        assert_eq!(pair_tag("123456", &fp), "PWN5");
        assert_eq!(pair_tag("123457", &fp), "KJEB");
        assert_eq!(pair_tag("000000", &fp), "RCYG");
        assert_eq!(pair_tag("123456", &[0u8; 32]), "HY6C");
    }

    #[test]
    fn pair_tag_is_four_crockford_chars() {
        for n in 0..200 {
            let tag = pair_tag(&format!("{n:06}"), &[7u8; 32]);
            assert_eq!(tag.len(), 4);
            assert!(tag.bytes().all(|b| CROCKFORD.contains(&b)));
        }
    }

    /// Shared with the Android unit test (`CertProofTest`): same code, same fingerprint bytes.
    #[test]
    fn cert_proof_known_vector() {
        let mut fp = [0u8; 32];
        for (i, b) in fp.iter_mut().enumerate() {
            *b = i as u8;
        }
        assert_eq!(
            cert_proof("123456", &fp),
            "wgxv5q-7DUR2Sz-CDTjMyAqnYFjmZRxzaYx8xMFntXo"
        );
        assert_ne!(cert_proof("123457", &fp), cert_proof("123456", &fp));
    }
}
