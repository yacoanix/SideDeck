//! The self-signed certificate of the Wi-Fi listener and its fingerprint.
//!
//! The certificate is created once (ECDSA P-256, long validity) and stored next to the config in
//! `tls\cert.pem` and `tls\key.pem`. Devices do not trust a CA: they pin the SHA-256 of the DER
//! certificate, which is what the editor shows. The key and the certificate are never logged and
//! never leave the PC (only the fingerprint is shown or sent).

use crate::error::{AppError, Result};
use rcgen::{CertificateParams, DnType, KeyPair, PKCS_ECDSA_P256_SHA256, date_time_ymd};
use rustls::ServerConfig;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;

/// Name in the certificate (devices connect by IP and pin the fingerprint, so it is informative).
pub const CERT_HOST: &str = "sidedeck.local";

/// The certificate in use: the rustls server config and its fingerprint.
#[derive(Clone)]
pub struct TlsIdentity {
    pub config: Arc<ServerConfig>,
    /// SHA-256 of the DER certificate.
    pub fingerprint: [u8; 32],
}

/// SHA-256 of a DER certificate.
pub fn fingerprint_of(der: &[u8]) -> [u8; 32] {
    Sha256::digest(der).into()
}

/// Lowercase hex of the fingerprint (64 characters), as sent in discovery replies.
pub fn fingerprint_hex(fp: &[u8; 32]) -> String {
    fp.iter().map(|b| format!("{b:02x}")).collect()
}

/// Uppercase hex in groups of four separated by spaces, limited to `groups` groups
/// (a full fingerprint has 16).
pub fn fingerprint_display(fp: &[u8; 32], groups: usize) -> String {
    fingerprint_hex(fp)
        .to_ascii_uppercase()
        .as_bytes()
        .chunks(4)
        .take(groups)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn tls_error(what: &str, e: impl std::fmt::Display) -> AppError {
    AppError::Server(format!("TLS {what}: {e}"))
}

/// Builds a fresh certificate and key, returned as PEM strings.
fn generate() -> Result<(String, String)> {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| tls_error("key", e))?;
    let mut params = CertificateParams::new(vec![CERT_HOST.to_owned()])
        .map_err(|e| tls_error("certificate", e))?;
    params
        .distinguished_name
        .push(DnType::CommonName, "SideDeck");
    // Generous validity: the fingerprint is the identity and re-pairing every year would hurt.
    params.not_before = date_time_ymd(2024, 1, 1);
    params.not_after = date_time_ymd(2074, 1, 1);
    let cert = params
        .self_signed(&key)
        .map_err(|e| tls_error("certificate", e))?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// Builds the rustls config (TLS 1.2 and 1.3, no client certificates) from PEM text.
fn identity_from_pem(cert_pem: &[u8], key_pem: &[u8]) -> Result<TlsIdentity> {
    let cert = CertificateDer::from_pem_slice(cert_pem).map_err(|e| tls_error("certificate", e))?;
    let key = PrivateKeyDer::from_pem_slice(key_pem).map_err(|e| tls_error("key", e))?;
    let fingerprint = fingerprint_of(cert.as_ref());
    // `ring` needs no C toolchain extras (NASM, CMake); post-quantum key exchange is not needed
    // for a LAN link to a tablet.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| tls_error("protocol", e))?
        .with_no_client_auth()
        // Fails when the key does not match the certificate.
        .with_single_cert(vec![cert], key)
        .map_err(|e| tls_error("identity", e))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(TlsIdentity {
        config: Arc::new(config),
        fingerprint,
    })
}

/// Writes a file through a temp file and a rename.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Loads the certificate from `<dir>\tls`, creating it when missing or unreadable. An unreadable
/// pair is replaced (the old fingerprint is lost, so devices have to pair again).
pub fn load_or_create(dir: &Path) -> Result<TlsIdentity> {
    let tls_dir = dir.join("tls");
    let cert_path = tls_dir.join("cert.pem");
    let key_path = tls_dir.join("key.pem");
    if let (Ok(cert), Ok(key)) = (std::fs::read(&cert_path), std::fs::read(&key_path))
        && let Ok(identity) = identity_from_pem(&cert, &key)
    {
        return Ok(identity);
    }
    std::fs::create_dir_all(&tls_dir)?;
    let (cert_pem, key_pem) = generate()?;
    write_atomic(&key_path, key_pem.as_bytes())?;
    write_atomic(&cert_path, cert_pem.as_bytes())?;
    identity_from_pem(cert_pem.as_bytes(), key_pem.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sidedeck-test-tls-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn fingerprint_is_stable_across_reloads() {
        let dir = temp_dir("stable");
        let first = load_or_create(&dir).unwrap();
        let second = load_or_create(&dir).unwrap();
        assert_eq!(first.fingerprint, second.fingerprint);
        assert!(dir.join("tls").join("cert.pem").exists());
        assert!(dir.join("tls").join("key.pem").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fingerprint_is_the_sha256_of_the_der_certificate() {
        let dir = temp_dir("der");
        let identity = load_or_create(&dir).unwrap();
        let pem = std::fs::read(dir.join("tls").join("cert.pem")).unwrap();
        let der = CertificateDer::from_pem_slice(&pem).unwrap();
        assert_eq!(identity.fingerprint, fingerprint_of(der.as_ref()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_pair_is_replaced() {
        let dir = temp_dir("broken");
        let first = load_or_create(&dir).unwrap();
        std::fs::write(dir.join("tls").join("key.pem"), "garbage").unwrap();
        let second = load_or_create(&dir).unwrap();
        assert_ne!(first.fingerprint, second.fingerprint);
        // And the replacement is stable again.
        assert_eq!(
            second.fingerprint,
            load_or_create(&dir).unwrap().fingerprint
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_key_that_does_not_match_the_certificate_is_replaced() {
        let dir = temp_dir("mismatch");
        let first = load_or_create(&dir).unwrap();
        let (_, other_key) = generate().unwrap();
        std::fs::write(dir.join("tls").join("key.pem"), other_key).unwrap();
        let second = load_or_create(&dir).unwrap();
        assert_ne!(first.fingerprint, second.fingerprint);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn display_groups_of_four() {
        let mut fp = [0u8; 32];
        fp[0] = 0xab;
        fp[1] = 0xcd;
        fp[2] = 0x01;
        fp[3] = 0x23;
        assert_eq!(fingerprint_display(&fp, 2), "ABCD 0123");
        assert_eq!(fingerprint_display(&fp, 99).split(' ').count(), 16);
        assert_eq!(fingerprint_hex(&fp).len(), 64);
        assert!(fingerprint_hex(&fp).starts_with("abcd0123"));
    }
}
