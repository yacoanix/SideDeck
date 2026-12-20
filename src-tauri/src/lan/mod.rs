//! Wi-Fi mode: a second listener, with TLS, on the addresses of Private networks only.
//!
//! * The loopback plain-HTTP listener (USB) is untouched; this one is added when `lanEnabled` is
//!   on and removed when it is turned off.
//! * It binds to the IPv4 address of every adapter whose Windows network category is **Private**
//!   (never `0.0.0.0`, never Public networks). Every 10 s the set of addresses is re-evaluated:
//!   a network that turns Public stops being served at once and its open connections are closed.
//! * TLS uses one self-signed certificate that devices pin by fingerprint (see [`tls`]).
//! * UDP discovery answers on the same addresses (see [`discovery`]).
//!
//! The app never touches the Windows Firewall (no admin rights): Windows may ask the user to
//! allow SideDeck the first time it listens.

pub mod discovery;
pub mod net;
pub mod tls;

use crate::server::{self, LanScope, Scope};
use crate::state::{AppState, lock};
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use net::LanInterface;
use serde::Serialize;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tls::{TlsIdentity, fingerprint_display};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::{CancellationToken, DropGuard};

/// How often the set of Private-network addresses is re-evaluated.
const RESCAN: Duration = Duration::from_secs(10);
/// Time a new connection has to finish the TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// Time a connection has to send its request headers.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Simultaneous TLS connections per listener (the panel needs one or two).
const MAX_CONNECTIONS: usize = 32;

/// Wi-Fi mode state shown in the editor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanStatus {
    /// `lanEnabled` is on.
    pub enabled: bool,
    /// Addresses currently serving, as `ip:port`.
    pub listening: Vec<String>,
    /// Enabled but no Private network is connected, so nothing is served.
    pub no_private_network: bool,
    /// Certificate fingerprint in groups of four (empty until the certificate exists).
    pub fingerprint: String,
    /// Last problem (certificate or bind failure), if any.
    pub error: Option<String>,
}

/// Aborts its task when dropped.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What serves one address.
struct Listener {
    /// Cancels the token handed to the router when the listener is dropped, which closes the
    /// WebSockets that axum moved out of the connection set.
    _cancel: DropGuard,
    _tcp: Task,
    _udp: Option<Task>,
}

/// The settings a running listener was started with; any change restarts it.
#[derive(Clone, PartialEq, Eq)]
struct Settings {
    port: u16,
    discovery: bool,
    interface: LanInterface,
    fingerprint: [u8; 32],
}

/// Serves one TLS listener until aborted. Dropping the future drops every connection task too.
async fn accept_loop(listener: TcpListener, acceptor: TlsAcceptor, app: axum::Router) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((tcp, _peer)) = accepted else {
                    // e.g. too many open files: do not spin.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                };
                let Ok(permit) = slots.clone().try_acquire_owned() else {
                    continue; // over the cap: the connection is dropped
                };
                let acceptor = acceptor.clone();
                let app = app.clone();
                connections.spawn(async move {
                    let _permit = permit;
                    let Ok(Ok(stream)) =
                        tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(tcp)).await
                    else {
                        return;
                    };
                    let _ = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(HEADER_TIMEOUT)
                        .serve_connection(TokioIo::new(stream), TowerToHyperService::new(app))
                        .with_upgrades()
                        .await;
                });
            }
            // Reap finished connections so the set does not grow.
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
}

async fn start_listener(
    state: &Arc<AppState>,
    identity: &TlsIdentity,
    settings: &Settings,
) -> std::io::Result<Listener> {
    let ip = settings.interface.ip;
    let tcp = TcpListener::bind(SocketAddr::from((ip, settings.port))).await?;
    // A fresh token per listener: a restarted listener never inherits a cancelled one.
    let cancel = CancellationToken::new();
    let app = server::router_for(
        state.clone(),
        Scope::Lan(LanScope {
            ip,
            port: settings.port,
            fingerprint: identity.fingerprint,
            cancel: cancel.clone(),
        }),
    );
    let acceptor = TlsAcceptor::from(identity.config.clone());
    let task = Task(tokio::spawn(accept_loop(tcp, acceptor, app)));
    let udp = if settings.discovery {
        // Discovery is a convenience: a busy UDP port must not stop the TLS listener.
        discovery::spawn(
            settings.interface,
            discovery::pc_name(),
            settings.port,
            identity.fingerprint,
        )
        .await
        .ok()
        .map(Task)
    } else {
        None
    };
    Ok(Listener {
        _cancel: cancel.drop_guard(),
        _tcp: task,
        _udp: udp,
    })
}

fn set_status(state: &AppState, status: LanStatus) {
    lock(&state.runtime).lan = status;
}

/// Brings the listeners in line with the config and the current networks.
async fn reconcile(
    state: &Arc<AppState>,
    identity: &mut Option<TlsIdentity>,
    running: &mut HashMap<Ipv4Addr, (Settings, Listener)>,
) {
    let config = state.config();
    if !config.lan_enabled {
        running.clear();
        let fingerprint = identity
            .as_ref()
            .map(|i| fingerprint_display(&i.fingerprint, 16))
            .unwrap_or_default();
        set_status(
            state,
            LanStatus {
                fingerprint,
                ..LanStatus::default()
            },
        );
        return;
    }

    let mut error = None;
    if identity.is_none() {
        let dir = state.data_dir.clone();
        match tokio::task::spawn_blocking(move || tls::load_or_create(&dir)).await {
            Ok(Ok(loaded)) => *identity = Some(loaded),
            Ok(Err(e)) => error = Some(e.to_string()),
            Err(_) => error = Some("certificate task failed".to_owned()),
        }
    }
    let Some(identity) = identity.as_ref() else {
        running.clear();
        set_status(
            state,
            LanStatus {
                enabled: true,
                error,
                ..LanStatus::default()
            },
        );
        return;
    };

    let interfaces = tokio::task::spawn_blocking(net::scan)
        .await
        .unwrap_or_default();
    // Stop what is no longer wanted: network gone or turned Public, or settings changed.
    running.retain(|ip, (settings, _)| {
        settings.port == config.lan_port
            && settings.discovery == config.discovery
            && settings.fingerprint == identity.fingerprint
            && interfaces
                .iter()
                .any(|i| i.ip == *ip && *i == settings.interface)
    });
    for interface in &interfaces {
        if running.contains_key(&interface.ip) {
            continue;
        }
        let settings = Settings {
            port: config.lan_port,
            discovery: config.discovery,
            interface: *interface,
            fingerprint: identity.fingerprint,
        };
        match start_listener(state, identity, &settings).await {
            Ok(listener) => {
                running.insert(interface.ip, (settings, listener));
            }
            Err(e) => {
                error = Some(format!(
                    "cannot listen on {}:{}: {e}",
                    interface.ip, config.lan_port
                ));
            }
        }
    }
    let mut listening: Vec<String> = running
        .keys()
        .map(|ip| format!("{ip}:{}", config.lan_port))
        .collect();
    listening.sort();
    set_status(
        state,
        LanStatus {
            enabled: true,
            no_private_network: interfaces.is_empty(),
            listening,
            fingerprint: fingerprint_display(&identity.fingerprint, 16),
            error,
        },
    );
}

/// Runs the Wi-Fi supervisor: follows the config and the network list for the whole session.
pub async fn run(state: Arc<AppState>) {
    let mut config_rx = state.config_tx.subscribe();
    let mut identity: Option<TlsIdentity> = None;
    let mut running: HashMap<Ipv4Addr, (Settings, Listener)> = HashMap::new();
    loop {
        reconcile(&state, &mut identity, &mut running).await;
        tokio::select! {
            () = tokio::time::sleep(RESCAN) => {}
            changed = config_rx.changed() => {
                if changed.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::tests::Fake;
    use crate::config::Config;
    use crate::security::cert_proof;
    use crate::security::devices::DeviceStore;
    use crate::sensors::Snapshot;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::watch;
    use tokio_rustls::TlsConnector;

    /// Accepts any certificate, like the device does provisionally while pairing.
    #[derive(Debug)]
    struct AcceptAny;

    impl ServerCertVerifier for AcceptAny {
        fn verify_server_cert(
            &self,
            _end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp: &[u8],
            _now: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            Ok(HandshakeSignatureValid::assertion())
        }
        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![SignatureScheme::ECDSA_NISTP256_SHA256]
        }
    }

    fn connector() -> TlsConnector {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(AcceptAny))
            .with_no_client_auth();
        TlsConnector::from(Arc::new(config))
    }

    /// One HTTPS request on a fresh connection; returns the response text and the fingerprint
    /// of the certificate the server presented.
    async fn https(port: u16, request: &str) -> (String, [u8; 32]) {
        let tcp = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        let name = ServerName::try_from("127.0.0.1").unwrap();
        let mut stream = connector().connect(name, tcp).await.unwrap();
        let fp = {
            let certs = stream.get_ref().1.peer_certificates().unwrap();
            tls::fingerprint_of(certs[0].as_ref())
        };
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        let mut chunk = [0u8; 2048];
        while let Ok(Ok(n)) =
            tokio::time::timeout(Duration::from_millis(500), stream.read(&mut chunk)).await
        {
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
        }
        (String::from_utf8_lossy(&out).into_owned(), fp)
    }

    fn pair_request(host: &str, origin: Option<&str>, code: &str) -> String {
        let body = format!(r#"{{"code":"{code}","deviceName":"Tablet"}}"#);
        let origin = origin.map_or(String::new(), |o| format!("Origin: {o}\r\n"));
        format!(
            "POST /api/pair HTTP/1.1\r\nHost: {host}\r\n{origin}Content-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn start() -> (u16, Arc<AppState>, [u8; 32]) {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sidedeck-test-lan-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let identity = tls::load_or_create(&dir).unwrap();
        let devices = DeviceStore::open(dir.join("devices.json")).unwrap();
        let (_tx, rx) = watch::channel(Some(Arc::new(Snapshot::default())));
        let (_lock_tx, lock_rx) = watch::channel(false);
        let state = AppState::new(
            dir,
            Config::default(),
            watch::channel(Default::default()).0,
            devices,
            rx,
            Arc::new(Fake::default()),
            lock_rx,
        );
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = tcp.local_addr().unwrap().port();
        let app = server::router_for(
            state.clone(),
            Scope::Lan(LanScope {
                ip: Ipv4Addr::LOCALHOST,
                port,
                fingerprint: identity.fingerprint,
                cancel: CancellationToken::new(),
            }),
        );
        tokio::spawn(accept_loop(
            tcp,
            TlsAcceptor::from(identity.config.clone()),
            app,
        ));
        (port, state, identity.fingerprint)
    }

    #[tokio::test]
    async fn serves_the_panel_over_tls_with_security_headers() {
        let (port, _state, _fp) = start().await;
        let (res, _) = https(
            port,
            &format!("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        let lower = res.to_ascii_lowercase();
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert!(lower.contains(&format!("connect-src 'self' wss://127.0.0.1:{port}")));
        assert!(lower.contains("x-frame-options: deny"));
    }

    #[tokio::test]
    async fn rejects_fake_host_and_origin_over_tls() {
        let (port, state, _fp) = start().await;
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let host = format!("127.0.0.1:{port}");

        let (res, _) = https(port, &pair_request("evil.com", None, &code)).await;
        assert!(res.starts_with("HTTP/1.1 403"), "{res}");
        // The loopback names do not work on the Wi-Fi listener.
        let (res, _) = https(
            port,
            &pair_request(&format!("localhost:{port}"), None, &code),
        )
        .await;
        assert!(res.starts_with("HTTP/1.1 403"), "{res}");
        let (res, _) = https(port, &pair_request(&host, Some("https://evil.com"), &code)).await;
        assert!(res.starts_with("HTTP/1.1 403"), "{res}");
        // Plain-HTTP origins are not this listener's origin.
        let (res, _) = https(
            port,
            &pair_request(&host, Some(&format!("http://{host}")), &code),
        )
        .await;
        assert!(res.starts_with("HTTP/1.1 403"), "{res}");
        // None of them consumed the code.
        assert!(lock(&state.pairing).has_active_code(Instant::now()));
    }

    #[tokio::test]
    async fn pairing_over_tls_returns_a_cert_proof_that_binds_the_certificate() {
        let (port, state, fp) = start().await;
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let host = format!("127.0.0.1:{port}");
        let (res, seen) = https(
            port,
            &pair_request(&host, Some(&format!("https://{host}")), &code),
        )
        .await;
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert_eq!(seen, fp);
        let body = res.split("\r\n\r\n").nth(1).unwrap();
        let json: serde_json::Value = serde_json::from_str(body.trim()).unwrap();
        assert_eq!(json["certProof"], cert_proof(&code, &fp));
        assert!(json["token"].as_str().unwrap().len() >= 40);
        // A different code (or a different certificate) would not verify.
        assert_ne!(json["certProof"], cert_proof("000000", &fp));
        assert_ne!(json["certProof"], cert_proof(&code, &[0u8; 32]));
        assert_eq!(lock(&state.devices).list().len(), 1);
    }

    #[tokio::test]
    async fn plain_http_on_the_tls_port_is_dropped() {
        let (port, _state, _fp) = start().await;
        let mut tcp = tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        tcp.write_all(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(2), tcp.read_to_end(&mut out)).await;
        assert!(!String::from_utf8_lossy(&out).contains("HTTP/1.1 200"));
    }
}
