//! Local HTTPS and WebSocket server (axum). The loopback listener (USB through `adb reverse`) binds
//! to 127.0.0.1 only and speaks TLS with the same self-signed identity as the Wi-Fi listener (see
//! `lan`), so the tablet can pin the certificate: another app that grabs the port on the tablet
//! while the cable is out cannot present it. Each listener has its own Host/Origin rules ([`Scope`]).
//!
//! * `GET /` and the other panel files: the embedded `panel/` with security headers.
//! * `POST /api/pair`: exchanges a pairing code for a device token.
//! * `GET /ws`: authenticated sensor stream. The first message must be
//!   `{"type":"hello","token":"..."}` within five seconds; the token never travels in the URL.
//!   With `"only":"power"` in it the connection gets nothing but the PC lock state and cannot
//!   press anything (the tablet waiting, screen off, for the PC to be unlocked).
//!
//! Every request must carry a `Host` of `localhost:<port>` or `127.0.0.1:<port>` and, when it
//! has an `Origin` (browsers always send one on WebSocket upgrades and cross-site POSTs), an
//! `https` origin on one of those hosts. Requests without `Origin` come from non-browser clients and
//! still need a valid token or pairing code.

use crate::actions::macros::{self, MacroRuns, MacroStep};
use crate::actions::typing;
use crate::actions::{self, Action, Executor};
use crate::assets;
use crate::config::Config;
use crate::images;
use crate::lan::tls::TlsIdentity;
use crate::presence::{self, Transport};
use crate::security::cert_proof;
use crate::security::devices::clean_name;
use crate::security::pairing::PairError;
use crate::state::{AppState, lock, unix_now};
use axum::Extension;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;

/// Largest accepted request body or WebSocket message.
const MAX_BODY: usize = 4096;
/// Time a new WebSocket has to authenticate.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest an action (or one macro step) may run before the device is told it timed out.
const ACTION_TIMEOUT: Duration = Duration::from_secs(5);
/// Minimum time between two presses of the same connection.
const PRESS_GAP: Duration = Duration::from_millis(150);
/// WebSocket close code "policy violation", used for authentication failures.
const CLOSE_POLICY: u16 = 1008;
/// WebSocket close code "going away", used when the listener stops.
const CLOSE_GOING_AWAY: u16 = 1001;
/// How often a power-only connection is pinged, as it may have nothing else to send for hours.
const PING_EVERY: Duration = if cfg!(test) {
    Duration::from_millis(100)
} else {
    Duration::from_secs(25)
};
/// A power-only connection that sent nothing (not even a pong) for this long is dropped, so a
/// tablet that left the network does not keep a client slot.
const SILENCE_LIMIT: Duration = if cfg!(test) {
    Duration::from_millis(600)
} else {
    Duration::from_secs(90)
};
/// Longest a Close frame may take to send before the socket is dropped anyway.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Longest an image message may take to send before the connection is dropped.
const IMAGE_SEND_TIMEOUT: Duration = Duration::from_secs(10);
/// Most distinct images pushed to one device; the buttons past it keep their text icon.
const MAX_PUSHED_IMAGES: usize = 256;

/// Whether the `Host` header names this server on the loopback interface.
pub fn host_allowed(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| {
        let h = h.to_ascii_lowercase();
        h == format!("localhost:{port}") || h == format!("127.0.0.1:{port}")
    })
}

/// Whether the `Origin` header, when present, is a page served by this server (always over TLS).
pub fn origin_allowed(origin: Option<&str>, port: u16) -> bool {
    origin.is_none_or(|o| {
        let o = o.to_ascii_lowercase();
        o == format!("https://localhost:{port}") || o == format!("https://127.0.0.1:{port}")
    })
}

/// Which listener a request came in on; decides the Host/Origin rules and the pairing reply.
#[derive(Clone)]
pub enum Scope {
    /// TLS on 127.0.0.1 (USB through `adb reverse`).
    Loopback {
        /// SHA-256 of the certificate, bound to the pairing code in `certProof`.
        fingerprint: [u8; 32],
    },
    /// TLS on one Private-network address (Wi-Fi mode).
    Lan(LanScope),
}

/// The Wi-Fi listener a request arrived on.
#[derive(Clone)]
pub struct LanScope {
    /// Address the listener is bound to; the only IP a `Host` may name.
    pub ip: Ipv4Addr,
    pub port: u16,
    /// SHA-256 of the certificate, bound to the pairing code in `certProof`.
    pub fingerprint: [u8; 32],
    /// Cancelled when this listener stops; open WebSockets of the listener close at once.
    pub cancel: CancellationToken,
}

/// Name devices may use instead of the IP (the certificate names it; no DNS is provided).
const LAN_HOST_NAME: &str = "sidedeck.local";

/// Whether the `Host` header names this Wi-Fi listener.
pub fn lan_host_allowed(host: Option<&str>, ip: Ipv4Addr, port: u16) -> bool {
    host.is_some_and(|h| {
        let h = h.to_ascii_lowercase();
        h == format!("{ip}:{port}") || h == format!("{LAN_HOST_NAME}:{port}")
    })
}

/// Whether the `Origin` header, when present, is this listener served over HTTPS.
pub fn lan_origin_allowed(origin: Option<&str>, ip: Ipv4Addr, port: u16) -> bool {
    origin.is_none_or(|o| {
        let o = o.to_ascii_lowercase();
        o == format!("https://{ip}:{port}") || o == format!("https://{LAN_HOST_NAME}:{port}")
    })
}

fn header_str<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// Content-Security-Policy of the panel. `socket_origins` are the WebSocket origins of this server.
fn csp(socket_origins: &str) -> String {
    format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
         manifest-src 'self'; connect-src 'self' {socket_origins}; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    )
}

/// Rejects requests with a foreign Host/Origin and adds the security headers to every response.
async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let Some(scope) = req.extensions().get::<Scope>().cloned() else {
        return (StatusCode::FORBIDDEN, "forbidden").into_response();
    };
    let headers = req.headers();
    let host = header_str(headers, &header::HOST);
    let origin = header_str(headers, &header::ORIGIN);
    let (ok, policy) = match &scope {
        Scope::Loopback { .. } => {
            let port = state.config().port;
            (
                host_allowed(host, port) && origin_allowed(origin, port),
                csp(&format!("wss://localhost:{port} wss://127.0.0.1:{port}")),
            )
        }
        Scope::Lan(lan) => (
            lan_host_allowed(host, lan.ip, lan.port)
                && lan_origin_allowed(origin, lan.ip, lan.port),
            csp(&format!("wss://{}:{}", lan.ip, lan.port)),
        ),
    };
    let mut res = if ok {
        next.run(req).await
    } else {
        (StatusCode::FORBIDDEN, "forbidden").into_response()
    };
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    if let Ok(value) = HeaderValue::from_str(&policy) {
        h.insert(header::CONTENT_SECURITY_POLICY, value);
    }
    res
}

/// Builds the router for one listener, with the Host/Origin guard.
pub fn router_for(state: Arc<AppState>, scope: Scope) -> Router {
    Router::new()
        .route(
            "/api/pair",
            post(pair).layer(DefaultBodyLimit::max(MAX_BODY)),
        )
        .route("/ws", get(ws_upgrade))
        .fallback(get(static_file))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        // Outermost, so the guard and the handlers can read it.
        .layer(Extension(scope))
        .with_state(state)
}

/// Builds the router of the loopback listener.
pub fn router(state: Arc<AppState>, identity: &TlsIdentity) -> Router {
    router_for(
        state,
        Scope::Loopback {
            fingerprint: identity.fingerprint,
        },
    )
}

/// Serves TLS on an already bound listener until the task is dropped.
pub async fn serve(listener: TcpListener, state: Arc<AppState>, identity: TlsIdentity) {
    let app = router(state, &identity);
    crate::lan::accept_loop(listener, TlsAcceptor::from(identity.config), app).await;
}

/// Binds `127.0.0.1:<port>`, records the outcome in the runtime status and serves forever.
pub async fn run(state: Arc<AppState>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, state.config().port));
    let loader = state.clone();
    let identity = match tokio::task::spawn_blocking(move || loader.tls_identity()).await {
        Ok(Ok(identity)) => identity,
        Ok(Err(e)) => {
            lock(&state.runtime).server_error = Some(e.to_string());
            return;
        }
        Err(_) => {
            lock(&state.runtime).server_error = Some("certificate task failed".to_owned());
            return;
        }
    };
    match TcpListener::bind(addr).await {
        Ok(listener) => {
            {
                let mut rt = lock(&state.runtime);
                rt.server_running = true;
                rt.server_error = None;
            }
            serve(listener, state.clone(), identity).await;
            lock(&state.runtime).server_running = false;
        }
        Err(e) => {
            lock(&state.runtime).server_error = Some(format!("cannot listen on {addr}: {e}"));
        }
    }
}

/// Panel files are always revalidated (`no-cache`) and carry the build id as ETag, so a device
/// that already has the current files gets a cheap 304 and one with stale files gets the new ones.
async fn static_file(req: Request) -> Response {
    let Some(asset) = assets::find(req.uri().path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let etag = format!("\"{}\"", assets::build_id());
    let fresh = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    let headers = [
        (header::CACHE_CONTROL, "no-cache".to_owned()),
        (header::ETAG, etag),
    ];
    if fresh {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    (
        [(header::CONTENT_TYPE, asset.mime.to_owned())],
        headers,
        asset.bytes,
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest {
    code: String,
    device_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PairResponse {
    token: String,
    device_id: String,
    /// `base64url(HMAC-SHA256(code, certificate fingerprint))`, an extra check. The device already
    /// authenticated this PC with the pairing tag before it sent the code.
    cert_proof: String,
}

fn error_response(status: StatusCode, error: &str) -> Response {
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

async fn pair(
    State(state): State<Arc<AppState>>,
    Extension(scope): Extension<Scope>,
    Json(req): Json<PairRequest>,
) -> Response {
    // Validate the name first so a malformed request does not consume the code.
    let Some(device_name) = clean_name(&req.device_name) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid_name");
    };
    let verdict = lock(&state.pairing).verify(&req.code, Instant::now());
    match verdict {
        Err(PairError::Locked { retry_after_secs }) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, retry_after_secs.to_string())],
            Json(serde_json::json!({ "error": "locked", "retryAfterSecs": retry_after_secs })),
        )
            .into_response(),
        Err(PairError::Invalid) => error_response(StatusCode::UNAUTHORIZED, "invalid_code"),
        Ok(()) => match lock(&state.devices).add(&device_name, unix_now()) {
            Ok((device_id, token)) => {
                // Both listeners speak TLS: the proof binds the code to the certificate.
                let fingerprint = match &scope {
                    Scope::Lan(lan) => lan.fingerprint,
                    Scope::Loopback { fingerprint } => *fingerprint,
                };
                let cert_proof = cert_proof(&req.code, &fingerprint);
                (
                    [(header::CACHE_CONTROL, "no-store")],
                    Json(PairResponse {
                        token,
                        device_id,
                        cert_proof,
                    }),
                )
                    .into_response()
            }
            Err(_) => error_response(StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        },
    }
}

async fn ws_upgrade(
    State(state): State<Arc<AppState>>,
    Extension(scope): Extension<Scope>,
    ws: WebSocketUpgrade,
) -> Response {
    // The upgraded socket lives in its own task, outside the listener's connection set, so it
    // has to watch the listener's token itself. The loopback listener never stops.
    let (cancel, transport) = match scope {
        Scope::Lan(lan) => (lan.cancel, Transport::Wifi),
        Scope::Loopback { .. } => (CancellationToken::new(), Transport::Usb),
    };
    if cancel.is_cancelled() {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "stopped");
    }
    let Ok(permit) = state.ws_slots.clone().try_acquire_owned() else {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "too_many_clients");
    };
    ws.max_message_size(MAX_BODY)
        .max_frame_size(MAX_BODY)
        .on_upgrade(move |socket| client(state, socket, permit, cancel, transport))
}

#[derive(Deserialize)]
struct Hello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
    /// What to be told. Absent (or unknown) is everything.
    #[serde(default)]
    only: Option<String>,
}

/// An authenticated connection.
struct Session {
    device_id: String,
    power_only: bool,
}

/// Waits for the hello message and returns who authenticated.
async fn authenticate(state: &AppState, socket: &mut WebSocket) -> Option<Session> {
    let first = tokio::time::timeout(HELLO_TIMEOUT, async {
        loop {
            match socket.recv().await {
                Some(Ok(Message::Text(text))) => return Some(text),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    })
    .await
    .ok()??;
    let hello: Hello = serde_json::from_str(first.as_str()).ok()?;
    if hello.kind != "hello" {
        return None;
    }
    let device_id = lock(&state.devices).authenticate(&hello.token, unix_now())?;
    Some(Session {
        device_id,
        power_only: hello.only.as_deref() == Some("power"),
    })
}

async fn send_json(socket: &mut WebSocket, value: &serde_json::Value) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => false,
    }
}

/// The images a connection still has to receive. Each one is sent once per connection; ids the
/// layout stops using are forgotten on both sides, so they are sent again if they come back.
#[derive(Default)]
struct ImageQueue {
    sent: HashSet<String>,
    pending: VecDeque<String>,
}

impl ImageQueue {
    fn update(&mut self, config: &Config) {
        let mut wanted = config.image_ids();
        wanted.truncate(MAX_PUSHED_IMAGES);
        self.sent.retain(|id| wanted.contains(&id.as_str()));
        self.pending = wanted
            .into_iter()
            .filter(|id| !self.sent.contains(*id))
            .map(str::to_owned)
            .collect();
    }
}

/// The `image` message of a stored picture, or `None` when it is missing or damaged.
async fn image_message(state: &AppState, id: &str) -> Option<serde_json::Value> {
    let (dir, wanted) = (state.data_dir.clone(), id.to_owned());
    let png = tokio::task::spawn_blocking(move || images::load(&dir, &wanted))
        .await
        .ok()
        .flatten()?;
    Some(serde_json::json!({ "type": "image", "id": id, "data": STANDARD.encode(&png) }))
}

#[derive(Deserialize)]
struct Press {
    #[serde(rename = "type")]
    kind: String,
    id: String,
}

/// Extracts the button id of a well-formed `press` message; anything else from the device is
/// ignored.
fn parse_press(text: &str) -> Option<String> {
    let press: Press = serde_json::from_str(text).ok()?;
    (press.kind == "press").then_some(press.id)
}

/// Result of a press: the `ack` for the device and the microphone state when it changed.
pub struct PressReply {
    pub ack: serde_json::Value,
    pub mic_muted: Option<bool>,
}

fn ack(id: &str, error: Option<&str>) -> serde_json::Value {
    match error {
        None => serde_json::json!({ "type": "ack", "id": id, "ok": true }),
        Some(code) => serde_json::json!({ "type": "ack", "id": id, "ok": false, "code": code }),
    }
}

/// Looks the button up in the local config and runs its action. Unknown ids execute nothing.
/// Only a short code reaches the device on failure, never an OS error.
pub async fn press(config: &Config, executor: &Arc<dyn Executor>, id: &str) -> PressReply {
    let Some(button) = config.find_button(id) else {
        return PressReply {
            ack: ack(id, Some("unknown")),
            mic_muted: None,
        };
    };
    let Some(action) = button.action.clone() else {
        return PressReply {
            ack: ack(id, None),
            mic_muted: None,
        };
    };
    let exec = executor.clone();
    let limit = typing::time_limit(&action, ACTION_TIMEOUT);
    let run = tokio::task::spawn_blocking(move || actions::execute(exec.as_ref(), &action));
    match tokio::time::timeout(limit, run).await {
        Ok(Ok(Ok(outcome))) => PressReply {
            ack: ack(id, None),
            mic_muted: outcome.mic_muted,
        },
        Ok(Ok(Err(e))) => PressReply {
            ack: ack(id, Some(e.code())),
            mic_muted: None,
        },
        Ok(Err(_)) => PressReply {
            ack: ack(id, Some("failed")),
            mic_muted: None,
        },
        Err(_) => PressReply {
            ack: ack(id, Some("timeout")),
            mic_muted: None,
        },
    }
}

/// The reply to a press of a macro button. It takes as long as the macro, so it is never awaited
/// on a connection's loop. A macro that is already running is refused with `busy`.
pub async fn press_macro(
    runs: &MacroRuns,
    executor: &Arc<dyn Executor>,
    id: &str,
    steps: &[MacroStep],
) -> PressReply {
    let result = match runs.try_start(id) {
        Some(guard) => macros::run(executor.clone(), steps, guard, ACTION_TIMEOUT)
            .await
            .map_err(|e| e.code()),
        None => Err("busy"),
    };
    PressReply {
        ack: ack(id, result.err()),
        mic_muted: result.ok().and_then(|outcome| outcome.mic_muted),
    }
}

/// Sends the `ack` of a press and, when it touched the microphone, its new state.
async fn send_reply(
    socket: &mut WebSocket,
    reply: PressReply,
    last_mic: &mut Option<bool>,
) -> bool {
    if !send_json(socket, &reply.ack).await {
        return false;
    }
    let Some(muted) = reply.mic_muted else {
        return true;
    };
    *last_mic = Some(muted);
    send_json(
        socket,
        &serde_json::json!({ "type": "state", "micMuted": muted }),
    )
    .await
}

/// The `layout` message: theme and pages as the device may see them.
pub fn layout_message(config: &Config) -> serde_json::Value {
    serde_json::json!({
        "type": "layout",
        "theme": config.theme,
        "animation": config.animation,
        "brightness": config.panel_brightness,
        "build": assets::build_id(),
        "pages": config.panel_pages(),
    })
}

/// The page the panel should show by itself, or `null` to go back: a page id and nothing else.
fn auto_page_message(id: Option<&str>) -> serde_json::Value {
    serde_json::json!({ "type": "autoPage", "id": id })
}

fn power_message(locked: bool) -> serde_json::Value {
    serde_json::json!({ "type": "power", "screen": if locked { "off" } else { "on" } })
}

async fn read_mic(state: &Arc<AppState>) -> Option<bool> {
    let exec = state.executor.clone();
    tokio::task::spawn_blocking(move || exec.mic_muted())
        .await
        .ok()
        .flatten()
}

/// Sends a Close frame, giving up after `CLOSE_TIMEOUT` so a peer that stopped reading cannot
/// keep the socket alive; the caller drops the socket either way.
async fn send_close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let _ = tokio::time::timeout(
        CLOSE_TIMEOUT,
        socket.send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }))),
    )
    .await;
}

async fn close_revoked(socket: &mut WebSocket) {
    send_close(socket, CLOSE_POLICY, "revoked").await;
}

async fn close_going_away(socket: &mut WebSocket) {
    send_close(socket, CLOSE_GOING_AWAY, "stopped").await;
}

/// The `"only":"power"` connection: the lock state and pings, nothing else. Whatever the device
/// sends is discarded, so it cannot press buttons.
async fn power_client(
    state: &AppState,
    mut socket: WebSocket,
    device_id: &str,
    cancel: &CancellationToken,
) {
    let mut devices_rev = state.devices_rev.subscribe();
    let mut power = state.locked.clone();
    let locked = *power.borrow_and_update();
    if !send_json(&mut socket, &power_message(locked)).await {
        return;
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                close_going_away(&mut socket).await;
                return;
            }
            changed = power.changed() => {
                if changed.is_err() {
                    return;
                }
                let locked = *power.borrow_and_update();
                if !lock(&state.devices).contains(device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
                if !send_json(&mut socket, &power_message(locked)).await {
                    return;
                }
            }
            changed = devices_rev.changed() => {
                if changed.is_err() {
                    return;
                }
                if !lock(&state.devices).contains(device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
            }
            _ = ping.tick() => {
                if !lock(&state.devices).contains(device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
                if heard.elapsed() > SILENCE_LIMIT {
                    return;
                }
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => heard = Instant::now(),
            },
        }
    }
}

async fn client(
    state: Arc<AppState>,
    mut socket: WebSocket,
    _permit: OwnedSemaphorePermit,
    cancel: CancellationToken,
    transport: Transport,
) {
    let auth = tokio::select! {
        auth = authenticate(&state, &mut socket) => auth,
        () = cancel.cancelled() => {
            close_going_away(&mut socket).await;
            return;
        }
    };
    let Some(Session {
        device_id,
        power_only,
    }) = auth
    else {
        send_close(&mut socket, CLOSE_POLICY, "unauthorized").await;
        return;
    };
    let _presence = presence::Guard::new(&state, &device_id, transport, power_only);
    if power_only {
        power_client(&state, socket, &device_id, &cancel).await;
        return;
    }

    let mut config_rx = state.config_tx.subscribe();
    let mut devices_rev = state.devices_rev.subscribe();
    let config = config_rx.borrow_and_update().clone();
    // The lock state goes first, so a panel that (re)connects while the PC is locked never
    // lights up.
    let mut power = state.locked.clone();
    let locked = *power.borrow_and_update();
    if !send_json(&mut socket, &power_message(locked)).await {
        return;
    }
    if !send_json(&mut socket, &layout_message(&config)).await {
        return;
    }
    // After the layout, so the device knows the page the id names.
    let mut auto_page = state.auto_page.subscribe();
    let page = auto_page.borrow_and_update().clone();
    if !send_json(&mut socket, &auto_page_message(page.as_deref())).await {
        return;
    }
    let mut pictures = ImageQueue::default();
    pictures.update(&config);
    let mut tracks_mic = config.uses_mic();
    let mut last_mic = None;
    if tracks_mic && let Some(muted) = read_mic(&state).await {
        last_mic = Some(muted);
        if !send_json(
            &mut socket,
            &serde_json::json!({ "type": "state", "micMuted": muted }),
        )
        .await
        {
            return;
        }
    }

    let mut sensors = state.sensors.clone();
    let first = sensors.borrow_and_update().clone();
    if let Some(snapshot) = first
        && !send_json(
            &mut socket,
            &serde_json::json!({ "type": "sensors", "data": &*snapshot }),
        )
        .await
    {
        return;
    }
    let mut last_press: Option<Instant> = None;
    // Replies of the macros this connection started; they arrive when each one ends.
    let (macro_tx, mut macro_rx) = mpsc::unbounded_channel::<PressReply>();
    loop {
        tokio::select! {
            () = cancel.cancelled() => {
                close_going_away(&mut socket).await;
                return;
            }
            changed = sensors.changed() => {
                if changed.is_err() {
                    return;
                }
                let current = sensors.borrow_and_update().clone();
                if let Some(snapshot) = current {
                    let message = serde_json::json!({ "type": "sensors", "data": &*snapshot });
                    if !send_json(&mut socket, &message).await {
                        return;
                    }
                }
                // The microphone can be muted from elsewhere; follow it once a second.
                if tracks_mic
                    && let Some(muted) = read_mic(&state).await
                    && last_mic != Some(muted)
                {
                    last_mic = Some(muted);
                    let message = serde_json::json!({ "type": "state", "micMuted": muted });
                    if !send_json(&mut socket, &message).await {
                        return;
                    }
                }
                // A revoked device is disconnected at the next sensor tick.
                if !lock(&state.devices).contains(&device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
            }
            changed = config_rx.changed() => {
                if changed.is_err() {
                    return;
                }
                // The editor saved: redraw the panel without a reload.
                let config = config_rx.borrow_and_update().clone();
                if !send_json(&mut socket, &layout_message(&config)).await {
                    return;
                }
                pictures.update(&config);
                tracks_mic = config.uses_mic();
                if tracks_mic && let Some(muted) = read_mic(&state).await {
                    last_mic = Some(muted);
                    let message = serde_json::json!({ "type": "state", "micMuted": muted });
                    if !send_json(&mut socket, &message).await {
                        return;
                    }
                }
            }
            changed = devices_rev.changed() => {
                if changed.is_err() {
                    return;
                }
                if !lock(&state.devices).contains(&device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
            }
            changed = power.changed() => {
                if changed.is_err() {
                    return;
                }
                let locked = *power.borrow_and_update();
                if !send_json(&mut socket, &power_message(locked)).await {
                    return;
                }
            }
            changed = auto_page.changed() => {
                if changed.is_err() {
                    return;
                }
                let page = auto_page.borrow_and_update().clone();
                if !send_json(&mut socket, &auto_page_message(page.as_deref())).await {
                    return;
                }
            }
            // One picture per turn, so presses, power and revocation are not held up.
            () = std::future::ready(()), if !pictures.pending.is_empty() => {
                let Some(id) = pictures.pending.pop_front() else { continue };
                let Some(message) = image_message(&state, &id).await else { continue };
                if !lock(&state.devices).contains(&device_id) {
                    close_revoked(&mut socket).await;
                    return;
                }
                let delivered = tokio::select! {
                    sent = tokio::time::timeout(
                        IMAGE_SEND_TIMEOUT,
                        send_json(&mut socket, &message),
                    ) => sent.unwrap_or(false),
                    () = cancel.cancelled() => false,
                };
                if !delivered {
                    return;
                }
                pictures.sent.insert(id);
            }
            Some(reply) = macro_rx.recv() => {
                if !send_reply(&mut socket, reply, &mut last_mic).await {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(Message::Text(text))) => {
                    let Some(id) = parse_press(text.as_str()) else { continue };
                    // Presses are handled one at a time and rate limited per connection.
                    let now = Instant::now();
                    let reply = if last_press.is_some_and(|t| now.duration_since(t) < PRESS_GAP) {
                        PressReply { ack: ack(&id, Some("busy")), mic_muted: None }
                    } else {
                        last_press = Some(now);
                        let config = state.config();
                        let action = config.find_button(&id).and_then(|b| b.action.as_ref());
                        if let Some(Action::Macro { steps }) = action {
                            // Its own task: the loop keeps serving sensors and presses, and the
                            // macro finishes even if this connection drops.
                            let (state, steps, tx) =
                                (state.clone(), steps.clone(), macro_tx.clone());
                            tokio::spawn(async move {
                                let reply =
                                    press_macro(&state.macros, &state.executor, &id, &steps).await;
                                // Nobody to tell when the device is already gone.
                                let _ = tx.send(reply);
                            });
                            continue;
                        }
                        if let Some(Action::Text { .. }) = action {
                            // Typing takes seconds, so it gets its own task too. The keyboard
                            // answers `busy` to anything else until it ends.
                            let (state, config, tx) =
                                (state.clone(), config.clone(), macro_tx.clone());
                            tokio::spawn(async move {
                                let reply = press(&config, &state.executor, &id).await;
                                let _ = tx.send(reply);
                            });
                            continue;
                        }
                        press(&config, &state.executor, &id).await
                    };
                    if !send_reply(&mut socket, reply, &mut last_mic).await {
                        return;
                    }
                }
                Some(Ok(_)) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::lan::testutil::{connect, https};
    use crate::presence::Activity;
    use crate::security::devices::DeviceStore;
    use crate::sensors::Snapshot;
    use crate::state::MAX_WS_CLIENTS;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::watch;
    use tokio_rustls::client::TlsStream;

    use crate::actions::keys::{KeyEvent, TextStroke};
    use crate::actions::sound::SoundCommand;
    use crate::actions::tests::Fake;
    use crate::actions::typing::Keyboard;
    use crate::actions::typing::tests::Recorder;
    use crate::actions::{ActionError, MicMode, SystemCommand};

    fn fake() -> (Arc<Fake>, Arc<dyn Executor>) {
        let fake = Arc::new(Fake::default());
        (fake.clone(), fake)
    }

    fn calls(fake: &Fake) -> Vec<String> {
        fake.calls.lock().unwrap().clone()
    }

    fn nested_config() -> Config {
        serde_json::from_str::<Config>(
            r#"{"pages":[{"id":"p","name":"P","columns":2,"rows":2,"buttons":[
              {"id":"vol","label":"v","action":{"kind":"media","key":"volumeUp"}},
              {"id":"idle","label":"i"},
              {"id":"dir","label":"d","action":{"kind":"folder","pages":[
                {"id":"sub","name":"S","columns":1,"rows":1,"buttons":[
                  {"id":"deep","label":"x","action":{"kind":"keys","combo":["ctrl","c"]}}]}]}}]}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn parse_press_only_accepts_well_formed_presses() {
        assert_eq!(
            parse_press(r#"{"type":"press","id":"example-1"}"#).as_deref(),
            Some("example-1")
        );
        assert!(parse_press(r#"{"type":"press"}"#).is_none());
        assert!(parse_press(r#"{"type":"run","id":"example-1"}"#).is_none());
        assert!(parse_press(r#"{"type":"press","id":5}"#).is_none());
        assert!(parse_press("garbage").is_none());
        // Extra fields (a smuggled command, say) are never read.
        assert_eq!(
            parse_press(r#"{"type":"press","id":"a","cmd":"calc.exe","args":["x"]}"#).as_deref(),
            Some("a")
        );
    }

    #[tokio::test]
    async fn unknown_ids_execute_nothing() {
        let (fake, exec) = fake();
        let config = nested_config();
        for id in ["rm -rf", "", "sub", "VOL", "ctrl"] {
            let reply = press(&config, &exec, id).await;
            assert_eq!(reply.ack["ok"], false, "{id}");
            assert_eq!(reply.ack["code"], "unknown");
        }
        assert!(calls(&fake).is_empty());
    }

    #[tokio::test]
    async fn known_ids_run_their_action_including_nested_ones() {
        let (fake, exec) = fake();
        let config = nested_config();
        let reply = press(&config, &exec, "vol").await;
        assert_eq!(reply.ack["ok"], true);
        assert!(reply.ack.get("code").is_none());
        // A folder button and a button without action run nothing and succeed.
        assert_eq!(press(&config, &exec, "dir").await.ack["ok"], true);
        assert_eq!(press(&config, &exec, "idle").await.ack["ok"], true);
        assert_eq!(calls(&fake), ["keys afv,af^"]);
        let reply = press(&config, &exec, "deep").await;
        assert_eq!(reply.ack["ok"], true);
        assert_eq!(calls(&fake).len(), 2);
    }

    #[tokio::test]
    async fn indicator_ids_are_unknown_to_the_press_path() {
        let (fake, exec) = fake();
        let config = Config::default();
        let button = config.pages[1].buttons[0].id.clone();
        assert_eq!(press(&config, &exec, &button).await.ack["ok"], true);
        let before = calls(&fake).len();
        for indicator in &config.pages[0].indicators {
            let reply = press(&config, &exec, &indicator.id).await;
            assert_eq!(reply.ack["ok"], false, "{}", indicator.id);
            assert_eq!(reply.ack["code"], "unknown", "{}", indicator.id);
        }
        assert_eq!(calls(&fake).len(), before, "an indicator ran something");
    }

    #[tokio::test]
    async fn failures_send_a_short_code_only() {
        let fake = Arc::new(Fake {
            fail: true,
            ..Fake::default()
        });
        let exec: Arc<dyn Executor> = fake;
        let reply = press(&nested_config(), &exec, "vol").await;
        assert_eq!(reply.ack["ok"], false);
        assert_eq!(reply.ack["code"], "failed");
    }

    #[tokio::test]
    async fn mic_press_reports_the_new_state() {
        let (_fake, exec) = fake();
        let config: Config = serde_json::from_str(
            r#"{"pages":[{"id":"p","name":"P","columns":1,"rows":1,"buttons":[
              {"id":"mic","label":"m","action":{"kind":"micMute","mode":"toggle"}}]}]}"#,
        )
        .unwrap();
        assert_eq!(press(&config, &exec, "mic").await.mic_muted, Some(true));
        assert_eq!(press(&config, &exec, "mic").await.mic_muted, Some(false));
    }

    #[test]
    fn host_must_be_loopback_with_the_configured_port() {
        assert!(host_allowed(Some("localhost:47130"), 47130));
        assert!(host_allowed(Some("127.0.0.1:47130"), 47130));
        assert!(host_allowed(Some("LocalHost:47130"), 47130));
        assert!(!host_allowed(Some("localhost:47131"), 47130));
        assert!(!host_allowed(Some("localhost"), 47130));
        assert!(!host_allowed(Some("evil.com:47130"), 47130));
        assert!(!host_allowed(Some("127.0.0.1.evil.com:47130"), 47130));
        assert!(!host_allowed(Some("192.168.1.2:47130"), 47130));
        assert!(!host_allowed(None, 47130));
    }

    #[test]
    fn origin_is_optional_but_must_be_ours() {
        assert!(origin_allowed(None, 47130));
        assert!(origin_allowed(Some("https://localhost:47130"), 47130));
        assert!(origin_allowed(Some("https://127.0.0.1:47130"), 47130));
        assert!(!origin_allowed(Some("https://evil.com"), 47130));
        assert!(!origin_allowed(Some("https://localhost:1234"), 47130));
        // The panel is served over TLS only: a plain-HTTP origin is not ours.
        assert!(!origin_allowed(Some("http://localhost:47130"), 47130));
        assert!(!origin_allowed(Some("http://127.0.0.1:47130"), 47130));
        assert!(!origin_allowed(Some("null"), 47130));
    }

    #[test]
    fn lan_host_is_the_bound_address_or_the_local_name() {
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        assert!(lan_host_allowed(Some("192.168.1.20:47132"), ip, 47132));
        assert!(lan_host_allowed(Some("SideDeck.local:47132"), ip, 47132));
        assert!(!lan_host_allowed(Some("192.168.1.20"), ip, 47132));
        assert!(!lan_host_allowed(Some("192.168.1.20:47130"), ip, 47132));
        assert!(!lan_host_allowed(Some("192.168.1.21:47132"), ip, 47132));
        assert!(!lan_host_allowed(Some("localhost:47132"), ip, 47132));
        assert!(!lan_host_allowed(Some("127.0.0.1:47132"), ip, 47132));
        assert!(!lan_host_allowed(
            Some("192.168.1.20.evil.com:47132"),
            ip,
            47132
        ));
        assert!(!lan_host_allowed(None, ip, 47132));
    }

    #[test]
    fn lan_origin_is_optional_but_must_be_https_on_the_same_listener() {
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        assert!(lan_origin_allowed(None, ip, 47132));
        assert!(lan_origin_allowed(
            Some("https://192.168.1.20:47132"),
            ip,
            47132
        ));
        assert!(lan_origin_allowed(
            Some("https://sidedeck.local:47132"),
            ip,
            47132
        ));
        assert!(!lan_origin_allowed(
            Some("http://192.168.1.20:47132"),
            ip,
            47132
        ));
        assert!(!lan_origin_allowed(
            Some("https://192.168.1.21:47132"),
            ip,
            47132
        ));
        assert!(!lan_origin_allowed(Some("https://192.168.1.20"), ip, 47132));
        assert!(!lan_origin_allowed(
            Some("https://localhost:47132"),
            ip,
            47132
        ));
        assert!(!lan_origin_allowed(Some("null"), ip, 47132));
    }

    async fn start() -> (u16, Arc<AppState>, [u8; 32]) {
        start_with(Arc::new(Fake::default())).await
    }

    async fn start_with(executor: Arc<dyn Executor>) -> (u16, Arc<AppState>, [u8; 32]) {
        let (lock_tx, lock_rx) = watch::channel(false);
        // The server ends a client when a channel closes; keep the sender alive for the test.
        std::mem::forget(lock_tx);
        start_locked_by(executor, lock_rx).await
    }

    async fn start_locked_by(
        executor: Arc<dyn Executor>,
        lock_rx: watch::Receiver<bool>,
    ) -> (u16, Arc<AppState>, [u8; 32]) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("sidedeck-test-server-{port}"));
        let _ = std::fs::remove_dir_all(&dir);
        let devices = DeviceStore::open(dir.join("devices.json")).unwrap();
        let (tx, rx) = watch::channel(Some(Arc::new(Snapshot::default())));
        let config = Config {
            port,
            ..Config::default()
        };
        // The server ends a client when a channel closes; keep the sender alive for the test.
        std::mem::forget(tx);
        let state = AppState::new(
            dir,
            config,
            watch::channel(Default::default()).0,
            devices,
            rx,
            executor,
            lock_rx,
        );
        let identity = state.tls_identity().unwrap();
        let fingerprint = identity.fingerprint;
        tokio::spawn(serve(listener, state.clone(), identity));
        (port, state, fingerprint)
    }

    /// Sends a raw HTTP/1.1 request over TLS and returns the whole response as text.
    async fn http(port: u16, request: &str) -> String {
        https(port, request).await.0
    }

    fn post_pair(port: u16, host: &str, origin: Option<&str>, body: &str) -> String {
        let origin = origin.map_or(String::new(), |o| format!("Origin: {o}\r\n"));
        format!(
            "POST /api/pair HTTP/1.1\r\nHost: {host}\r\n{origin}Content-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .replace("{port}", &port.to_string())
    }

    #[tokio::test]
    async fn serves_panel_with_security_headers() {
        let (port, _state, _fp) = start().await;
        let res = http(
            port,
            &format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        let lower = res.to_ascii_lowercase();
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert!(lower.contains("content-security-policy: default-src 'none'"));
        assert!(lower.contains(&format!(
            "connect-src 'self' wss://localhost:{port} wss://127.0.0.1:{port}"
        )));
        assert!(lower.contains("x-content-type-options: nosniff"));
        assert!(lower.contains("referrer-policy: no-referrer"));
        assert!(lower.contains("x-frame-options: deny"));
        assert!(res.contains("SideDeck"));
    }

    #[tokio::test]
    async fn panel_files_revalidate_with_the_build_id_as_etag() {
        let (port, _state, _fp) = start().await;
        let get = |extra: &'static str| {
            format!(
                "GET /panel.js HTTP/1.1\r\nHost: localhost:{port}\r\n{extra}Connection: close\r\n\r\n"
            )
        };
        let first = http(port, &get("")).await;
        let lower = first.to_ascii_lowercase();
        let etag = format!("etag: \"{}\"", assets::build_id());
        assert!(first.starts_with("HTTP/1.1 200"), "{first}");
        assert!(lower.contains("cache-control: no-cache"));
        assert!(lower.contains(&etag), "{first}");
        // The security headers (CSP) are still there.
        assert!(lower.contains("content-security-policy: default-src 'none'"));
        let cond = format!("If-None-Match: \"{}\"\r\n", assets::build_id());
        let cond: &'static str = Box::leak(cond.into_boxed_str());
        let second = http(port, &get(cond)).await;
        assert!(second.starts_with("HTTP/1.1 304"), "{second}");
        assert!(
            second
                .to_ascii_lowercase()
                .contains("content-security-policy")
        );
        let stale = http(port, &get("If-None-Match: \"old\"\r\n")).await;
        assert!(stale.starts_with("HTTP/1.1 200"), "{stale}");
        // A foreign Host is still refused, with or without validators.
        let evil = http(
            port,
            "GET /panel.js HTTP/1.1\r\nHost: evil.com\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(evil.starts_with("HTTP/1.1 403"), "{evil}");
    }

    #[test]
    fn layout_message_carries_the_animation_and_build_id() {
        let mut config = Config::default();
        config.animation = crate::config::Animation::Smooth;
        let m = layout_message(&config);
        assert_eq!(m["animation"], "smooth");
        assert_eq!(m["build"], assets::build_id());
        assert!(m["pages"].is_array());
    }

    #[test]
    fn layout_message_carries_the_panel_brightness() {
        let mut config = Config::default();
        assert!(layout_message(&config)["brightness"].is_null());
        config.panel_brightness = Some(40);
        assert_eq!(layout_message(&config)["brightness"], 40);
    }

    #[tokio::test]
    async fn rejects_fake_host_and_origin() {
        let (port, state, _fp) = start().await;
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let body = format!(r#"{{"code":"{code}","deviceName":"x"}}"#);

        let fake_host = http(port, &post_pair(port, "evil.com", None, &body)).await;
        assert!(fake_host.starts_with("HTTP/1.1 403"), "{fake_host}");

        let host = format!("localhost:{port}");
        let fake_origin = http(
            port,
            &post_pair(port, &host, Some("https://evil.com"), &body),
        )
        .await;
        assert!(fake_origin.starts_with("HTTP/1.1 403"), "{fake_origin}");
        // A plain-HTTP origin on our own host is not ours either.
        let plain_origin = http(
            port,
            &post_pair(port, &host, Some(&format!("http://{host}")), &body),
        )
        .await;
        assert!(plain_origin.starts_with("HTTP/1.1 403"), "{plain_origin}");

        // Neither attempt consumed the code.
        let ok = http(port, &post_pair(port, &host, None, &body)).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("\"token\""));

        let ws = http(
            port,
            &format!(
                "GET /ws HTTP/1.1\r\nHost: {host}\r\nOrigin: https://evil.com\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
            ),
        )
        .await;
        assert!(ws.starts_with("HTTP/1.1 403"), "{ws}");
    }

    #[tokio::test]
    async fn pairing_locks_after_five_wrong_codes_and_stores_only_the_hash() {
        let (port, state, _fp) = start().await;
        let host = format!("localhost:{port}");
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let wrong = if code == "000000" { "000001" } else { "000000" };
        let bad = format!(r#"{{"code":"{wrong}","deviceName":"x"}}"#);
        for _ in 0..5 {
            let res = http(port, &post_pair(port, &host, None, &bad)).await;
            assert!(res.starts_with("HTTP/1.1 401"), "{res}");
        }
        let good = format!(r#"{{"code":"{code}","deviceName":"x"}}"#);
        let res = http(port, &post_pair(port, &host, None, &good)).await;
        assert!(res.starts_with("HTTP/1.1 429"), "{res}");
        assert!(res.to_ascii_lowercase().contains("retry-after"));
        assert_eq!(lock(&state.devices).list().len(), 0);
    }

    #[tokio::test]
    async fn empty_or_control_only_device_name_is_rejected_without_consuming_the_code() {
        let (port, state, _fp) = start().await;
        let host = format!("localhost:{port}");
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let bad = format!(r#"{{"code":"{code}","deviceName":" \u0007\n "}}"#);
        let res = http(port, &post_pair(port, &host, None, &bad)).await;
        assert!(res.starts_with("HTTP/1.1 400"), "{res}");
        assert!(res.contains("invalid_name"));
        let long = "n".repeat(200);
        let good = format!(r#"{{"code":"{code}","deviceName":"  {long}\u0007 "}}"#);
        let res = http(port, &post_pair(port, &host, None, &good)).await;
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert_eq!(lock(&state.devices).list()[0].name.chars().count(), 64);
    }

    #[tokio::test]
    async fn the_usb_port_only_speaks_tls() {
        let (port, _state, _fp) = start().await;
        let mut tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        tcp.write_all(format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(2), tcp.read_to_end(&mut out)).await;
        assert!(!String::from_utf8_lossy(&out).contains("HTTP/1.1 200"));
    }

    #[tokio::test]
    async fn usb_pairing_returns_a_cert_proof_that_binds_the_certificate() {
        let (port, state, fp) = start().await;
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let host = format!("127.0.0.1:{port}");
        let body = format!(r#"{{"code":"{code}","deviceName":"Tablet"}}"#);
        let request = post_pair(port, &host, Some(&format!("https://{host}")), &body);
        let (res, seen) = https(port, &request).await;
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        // The certificate the tablet pins is the one the proof is bound to.
        assert_eq!(seen, fp);
        assert_eq!(seen, state.tls_identity().unwrap().fingerprint);
        let json: serde_json::Value =
            serde_json::from_str(res.split("\r\n\r\n").nth(1).unwrap().trim()).unwrap();
        assert_eq!(json["certProof"], cert_proof(&code, &fp));
        // A server that does not know the code (or serves another certificate) cannot match it.
        assert_ne!(json["certProof"], cert_proof("000000", &fp));
        assert_ne!(json["certProof"], cert_proof(&code, &[0u8; 32]));
        assert_eq!(lock(&state.devices).list().len(), 1);
    }

    #[tokio::test]
    async fn rejects_oversized_pair_body() {
        let (port, _state, _fp) = start().await;
        let host = format!("localhost:{port}");
        let body = format!(r#"{{"code":"{}","deviceName":"x"}}"#, "1".repeat(5000));
        let res = http(port, &post_pair(port, &host, None, &body)).await;
        assert!(res.starts_with("HTTP/1.1 413"), "{res}");
    }

    /// Opens a WebSocket by hand, authenticates and waits for the server's first messages.
    async fn ws_connect(port: u16, token: &str) -> TlsStream<TcpStream> {
        let (mut stream, _fp) = connect(port).await;
        let request = format!(
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let payload = format!(r#"{{"type":"hello","token":"{token}"}}"#);
        assert!(payload.len() < 126);
        // Client frames are masked; an all-zero key leaves the payload as is.
        let mut frame = vec![0x81, 0x80 | payload.len() as u8, 0, 0, 0, 0];
        frame.extend_from_slice(payload.as_bytes());
        stream.write_all(&frame).await.unwrap();
        let mut chunk = [0u8; 4096];
        let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut chunk))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&chunk[..n]).starts_with("HTTP/1.1 101"));
        // Let the server authenticate and send its first messages.
        tokio::time::sleep(Duration::from_millis(300)).await;
        stream
    }

    /// Reads one server frame (unmasked) and returns its opcode and payload.
    async fn read_frame(stream: &mut TlsStream<TcpStream>) -> (u8, Vec<u8>) {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).await.unwrap();
        let len = match head[1] & 0x7f {
            126 => {
                let mut n = [0u8; 2];
                stream.read_exact(&mut n).await.unwrap();
                usize::from(u16::from_be_bytes(n))
            }
            127 => {
                let mut n = [0u8; 8];
                stream.read_exact(&mut n).await.unwrap();
                usize::try_from(u64::from_be_bytes(n)).unwrap()
            }
            n => usize::from(n),
        };
        let mut payload = vec![0; len];
        stream.read_exact(&mut payload).await.unwrap();
        (head[0] & 0x0f, payload)
    }

    async fn send_text(stream: &mut TlsStream<TcpStream>, payload: &str) {
        assert!(payload.len() < 126);
        let mut frame = vec![0x81, 0x80 | payload.len() as u8, 0, 0, 0, 0];
        frame.extend_from_slice(payload.as_bytes());
        stream.write_all(&frame).await.unwrap();
    }

    /// Upgrades and says hello without reading anything past the HTTP response head.
    async fn ws_hello(port: u16, token: &str) -> TlsStream<TcpStream> {
        ws_hello_with(port, &format!(r#"{{"type":"hello","token":"{token}"}}"#)).await
    }

    async fn ws_hello_with(port: u16, hello: &str) -> TlsStream<TcpStream> {
        let (mut stream, _fp) = connect(port).await;
        let request = format!(
            "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
             Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        assert!(head.starts_with(b"HTTP/1.1 101"));
        send_text(&mut stream, hello).await;
        stream
    }

    /// A power-only connection with its paired device's id.
    async fn power_only(port: u16, state: &AppState) -> (TlsStream<TcpStream>, String) {
        let (id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        let hello = format!(r#"{{"type":"hello","token":"{token}","only":"power"}}"#);
        (ws_hello_with(port, &hello).await, id)
    }

    /// The next frame that is not a ping.
    async fn next_frame(stream: &mut TlsStream<TcpStream>) -> (u8, Vec<u8>) {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), read_frame(stream))
                .await
                .unwrap();
            if frame.0 != 0x9 {
                return frame;
            }
        }
    }

    async fn pong(stream: &mut TlsStream<TcpStream>) {
        stream.write_all(&[0x8a, 0x80, 0, 0, 0, 0]).await.unwrap();
    }

    fn screen(frame: &(u8, Vec<u8>)) -> String {
        let message: serde_json::Value = serde_json::from_slice(&frame.1).unwrap();
        assert_eq!(message["type"], "power", "{message}");
        message["screen"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn a_power_only_connection_gets_the_lock_state_and_nothing_else() {
        let (lock_tx, lock_rx) = watch::channel(false);
        let fake = Arc::new(Fake::default());
        let (port, state, _fp) = start_locked_by(fake.clone(), lock_rx).await;
        let (mut stream, _id) = power_only(port, &state).await;
        assert_eq!(screen(&next_frame(&mut stream).await), "on");
        // A press of a real button is discarded: no ack, nothing executed.
        let button = state.config().pages[1].buttons[0].id.clone();
        send_text(
            &mut stream,
            &format!(r#"{{"type":"press","id":"{button}"}}"#),
        )
        .await;
        lock_tx.send_replace(true);
        assert_eq!(screen(&next_frame(&mut stream).await), "off");
        lock_tx.send_replace(false);
        assert_eq!(screen(&next_frame(&mut stream).await), "on");
        assert!(calls(&fake).is_empty());
    }

    #[tokio::test]
    async fn a_power_only_connection_of_a_revoked_device_is_closed() {
        let (port, state, _fp) = start().await;
        let (mut stream, id) = power_only(port, &state).await;
        assert_eq!(screen(&next_frame(&mut stream).await), "on");
        lock(&state.devices).revoke(&id).unwrap();
        let (opcode, payload) = next_frame(&mut stream).await;
        assert_eq!(opcode, 0x8);
        assert_eq!(u16::from_be_bytes([payload[0], payload[1]]), CLOSE_POLICY);
    }

    #[tokio::test]
    async fn a_power_only_connection_lasts_while_it_answers_the_pings() {
        let (port, state, _fp) = start().await;
        let (mut stream, _id) = power_only(port, &state).await;
        let started = Instant::now();
        while started.elapsed() < SILENCE_LIMIT * 2 {
            let (opcode, _) = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut stream))
                .await
                .unwrap();
            if opcode == 0x9 {
                pong(&mut stream).await;
            }
        }
        assert_eq!(state.ws_slots.available_permits(), MAX_WS_CLIENTS - 1);
        // Silent from here on: dropped, and its client slot is free again.
        tokio::time::sleep(SILENCE_LIMIT * 3).await;
        assert_eq!(state.ws_slots.available_permits(), MAX_WS_CLIENTS);
    }

    #[tokio::test]
    async fn connected_devices_are_listed_until_they_leave() {
        let (port, state, _fp) = start().await;
        let (id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        let connection = || state.presence.of(&id);
        let waiting = format!(r#"{{"type":"hello","token":"{token}","only":"power"}}"#);
        let mut resting = ws_hello_with(port, &waiting).await;
        next_frame(&mut resting).await;
        assert_eq!(connection().unwrap().activity, Activity::Resting);
        let mut panel = ws_hello(port, &token).await;
        next_frame(&mut panel).await;
        assert_eq!(connection().unwrap().activity, Activity::Connected);
        assert_eq!(connection().unwrap().transport, Transport::Usb);
        drop((panel, resting));
        let started = Instant::now();
        while connection().is_some() {
            assert!(started.elapsed() < Duration::from_secs(5), "still listed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let devices = lock(&state.devices);
        assert_eq!(devices.list()[0].last_transport, Some(Transport::Usb));
        assert!(devices.list()[0].last_seen > 0);
    }

    /// The JSON messages that arrive until the socket is quiet, closed or says Close.
    async fn messages(stream: &mut TlsStream<TcpStream>) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        while let Ok((opcode, payload)) =
            tokio::time::timeout(Duration::from_millis(500), read_frame(stream)).await
        {
            if opcode != 1 {
                break;
            }
            out.push(serde_json::from_slice(&payload).unwrap());
        }
        out
    }

    fn images_in(messages: &[serde_json::Value]) -> Vec<String> {
        messages
            .iter()
            .filter(|m| m["type"] == "image")
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn config_with_images(port: u16, ids: &[&str]) -> Arc<Config> {
        let buttons: Vec<serde_json::Value> = ids
            .iter()
            .enumerate()
            .map(|(n, id)| serde_json::json!({ "id": format!("b{n}"), "label": "L", "image": id }))
            .collect();
        let mut config: Config = serde_json::from_value(serde_json::json!({
            "pages": [{ "id": "p", "name": "P", "columns": 4, "rows": 4, "buttons": buttons }]
        }))
        .unwrap();
        config.port = port;
        Arc::new(config)
    }

    #[tokio::test]
    async fn the_automatic_page_is_sent_on_connect_and_on_change_as_an_id_only() {
        let (port, state, _fp) = start().await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        state.auto_page.send_replace(Some("sensors".into()));
        let auto = |got: Vec<serde_json::Value>| -> Vec<serde_json::Value> {
            got.into_iter()
                .filter(|m| m["type"] == "autoPage")
                .collect()
        };

        let mut ws = ws_hello(port, &token).await;
        let got = messages(&mut ws).await;
        assert_eq!(got[1]["type"], "layout");
        assert_eq!(
            auto(got),
            [serde_json::json!({ "type": "autoPage", "id": "sensors" })]
        );
        state.auto_page.send_replace(None);
        assert_eq!(
            auto(messages(&mut ws).await),
            [serde_json::json!({ "type": "autoPage", "id": null })]
        );
        // The device cannot ask for a page: it is ignored like any unknown message.
        send_text(&mut ws, r#"{"type":"autoPage","id":"example"}"#).await;
        assert!(auto(messages(&mut ws).await).is_empty());
    }

    #[tokio::test]
    async fn the_lock_state_is_the_first_message_of_a_connection() {
        let (lock_tx, lock_rx) = watch::channel(true);
        let (port, state, _fp) = start_locked_by(Arc::new(Fake::default()), lock_rx).await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();

        let mut ws = ws_hello(port, &token).await;
        let got = messages(&mut ws).await;
        assert_eq!(got[0], power_message(true));
        assert_eq!(got[1]["type"], "layout");

        lock_tx.send_replace(false);
        assert_eq!(messages(&mut ws).await, [power_message(false)]);
    }

    #[tokio::test]
    async fn images_are_pushed_once_and_only_to_authenticated_devices() {
        let (port, state, _fp) = start().await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        // Larger than 64 KiB once encoded, to cross the WebSocket length formats.
        let big = vec![7u8; 100_000];
        let first = crate::images::store(&state.data_dir, &big).unwrap();
        let second = crate::images::store(&state.data_dir, b"second").unwrap();
        let missing = "0".repeat(64);
        state
            .config_tx
            .send_replace(config_with_images(port, &[&first, &first, &missing]));

        let mut intruder = ws_hello(port, "wrong-token").await;
        assert!(messages(&mut intruder).await.is_empty());

        let mut ws = ws_hello(port, &token).await;
        let got = messages(&mut ws).await;
        assert_eq!(got[1]["type"], "layout");
        assert_eq!(got[1]["pages"][0]["buttons"][0]["image"], first.as_str());
        assert_eq!(images_in(&got), std::slice::from_ref(&first));
        let data = got.iter().find(|m| m["type"] == "image").unwrap()["data"]
            .as_str()
            .unwrap();
        assert_eq!(STANDARD.decode(data).unwrap(), big);

        // A new layout sends only the new image.
        state
            .config_tx
            .send_replace(config_with_images(port, &[&first, &second]));
        assert_eq!(
            images_in(&messages(&mut ws).await),
            std::slice::from_ref(&second)
        );

        // The device has no message to ask for images or files: it is ignored.
        send_text(&mut ws, &format!(r#"{{"type":"image","id":"{first}"}}"#)).await;
        send_text(&mut ws, r#"{"type":"getImage","id":"../devices.json"}"#).await;
        assert!(messages(&mut ws).await.is_empty());

        // An id that stops being used is sent again when it comes back.
        state
            .config_tx
            .send_replace(config_with_images(port, &[&second]));
        assert!(images_in(&messages(&mut ws).await).is_empty());
        state
            .config_tx
            .send_replace(config_with_images(port, &[&second, &first]));
        assert_eq!(images_in(&messages(&mut ws).await), [first]);
    }

    #[tokio::test]
    async fn a_running_macro_blocks_nothing_runs_once_and_survives_a_disconnect() {
        let (fake, exec) = fake();
        let (port, state, _fp) = start_with(exec).await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        let mut config: Config = serde_json::from_str(
            r#"{"pages":[{"id":"p","name":"P","columns":2,"rows":1,"buttons":[
              {"id":"mac","label":"m","action":{"kind":"macro","steps":[
                {"kind":"delay","ms":2500},{"kind":"media","key":"mute"}]}},
              {"id":"vol","label":"v","action":{"kind":"media","key":"volumeUp"}}]}]}"#,
        )
        .unwrap();
        config.port = port;
        state.config_tx.send_replace(Arc::new(config.clone()));
        let mut first = ws_connect(port, &token).await;
        let mut second = ws_connect(port, &token).await;
        messages(&mut first).await;
        messages(&mut second).await;
        let acks = |all: Vec<serde_json::Value>| -> Vec<serde_json::Value> {
            all.into_iter().filter(|m| m["type"] == "ack").collect()
        };
        let busy = serde_json::json!({ "type": "ack", "id": "mac", "ok": false, "code": "busy" });

        send_text(&mut first, r#"{"type":"press","id":"mac"}"#).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        // The same macro cannot start again, from this connection or from another one.
        send_text(&mut first, r#"{"type":"press","id":"mac"}"#).await;
        send_text(&mut second, r#"{"type":"press","id":"mac"}"#).await;
        assert_eq!(
            acks(messages(&mut first).await),
            std::slice::from_ref(&busy)
        );
        assert_eq!(acks(messages(&mut second).await), [busy]);
        // Meanwhile the connection still gets pushes and serves other buttons.
        state.config_tx.send_replace(Arc::new(config));
        send_text(&mut first, r#"{"type":"press","id":"vol"}"#).await;
        let got = messages(&mut first).await;
        assert!(got.iter().any(|m| m["type"] == "layout"), "{got:?}");
        assert_eq!(acks(got)[0]["id"], "vol");
        assert_eq!(calls(&fake).len(), 1, "the macro is still waiting");

        drop(first);
        tokio::time::sleep(Duration::from_millis(2000)).await;
        assert_eq!(calls(&fake).len(), 2, "the macro did not finish");
        assert!(state.macros.try_start("mac").is_some());
    }

    /// The fake executor behind a real [`Keyboard`] that types slowly into a recorder.
    struct SlowTypist {
        other: Fake,
        keyboard: Keyboard,
        typed: Recorder,
    }

    impl Executor for SlowTypist {
        fn launch(
            &self,
            target: &str,
            args: &[String],
            cwd: Option<&str>,
        ) -> Result<(), ActionError> {
            self.other.launch(target, args, cwd)
        }
        fn send_keys(&self, events: &[KeyEvent]) -> Result<(), ActionError> {
            self.keyboard.keys(|| self.other.send_keys(events))
        }
        fn send_text(&self, strokes: &[TextStroke]) -> Result<(), ActionError> {
            self.keyboard.text(&self.typed, strokes)
        }
        fn system(&self, command: SystemCommand) -> Result<(), ActionError> {
            self.other.system(command)
        }
        fn mic(&self, mode: MicMode) -> Result<bool, ActionError> {
            self.other.mic(mode)
        }
        fn mic_muted(&self) -> Option<bool> {
            self.other.mic_muted()
        }
        fn sound(&self, command: SoundCommand<'_>) -> Result<(), ActionError> {
            self.other.sound(command)
        }
    }

    #[tokio::test]
    async fn typing_blocks_nothing_and_refuses_other_keyboard_presses() {
        let typist = Arc::new(SlowTypist {
            other: Fake::default(),
            keyboard: Keyboard::default(),
            typed: Recorder::slow(Duration::from_millis(100)),
        });
        let (port, state, _fp) = start_with(typist.clone()).await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        let mut config: Config = serde_json::from_str(
            r#"{"pages":[{"id":"p","name":"P","columns":2,"rows":1,"buttons":[
              {"id":"txt","label":"t","action":{"kind":"text","text":"abcdefghijklmnopqrstuvwxy"}},
              {"id":"vol","label":"v","action":{"kind":"media","key":"volumeUp"}}]}]}"#,
        )
        .unwrap();
        config.port = port;
        state.config_tx.send_replace(Arc::new(config.clone()));
        let mut ws = ws_connect(port, &token).await;
        messages(&mut ws).await;
        let busy =
            |id: &str| serde_json::json!({ "type": "ack", "id": id, "ok": false, "code": "busy" });

        // 25 characters with 100 ms pauses: about 2.5 s of typing.
        send_text(&mut ws, r#"{"type":"press","id":"txt"}"#).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        send_text(&mut ws, r#"{"type":"press","id":"txt"}"#).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        send_text(&mut ws, r#"{"type":"press","id":"vol"}"#).await;
        state.config_tx.send_replace(Arc::new(config));
        let got = messages(&mut ws).await;
        assert!(got.iter().any(|m| m["type"] == "layout"), "{got:?}");
        let acks: Vec<_> = got.into_iter().filter(|m| m["type"] == "ack").collect();
        assert_eq!(acks, [busy("txt"), busy("vol")]);

        tokio::time::sleep(Duration::from_millis(2500)).await;
        let got = messages(&mut ws).await;
        assert!(
            got.iter().any(|m| m["id"] == "txt" && m["ok"] == true),
            "{got:?}"
        );
        assert_eq!(typist.typed.batches.lock().unwrap().len(), 25);
        assert!(calls(&typist.other).is_empty(), "the refused press ran");
    }

    #[tokio::test]
    async fn a_macro_is_acked_when_it_ends() {
        let (fake, exec) = fake();
        let runs = MacroRuns::default();
        let steps: Vec<MacroStep> =
            serde_json::from_str(r#"[{"kind":"text","text":"a"},{"kind":"delay","ms":10}]"#)
                .unwrap();
        let reply = press_macro(&runs, &exec, "m", &steps).await;
        assert_eq!(reply.ack["ok"], true);
        assert_eq!(calls(&fake).len(), 1);
        let held = runs.try_start("m").unwrap();
        let reply = press_macro(&runs, &exec, "m", &steps).await;
        assert_eq!(reply.ack["code"], "busy");
        drop(held);
        assert_eq!(calls(&fake).len(), 1);
    }

    #[tokio::test]
    async fn cancelling_the_listener_token_closes_only_its_websockets() {
        let (usb_port, state, _fp) = start().await;
        let (_id, token) = lock(&state.devices).add("Tablet", 0).unwrap();
        let cancel = CancellationToken::new();
        let lan = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let lan_port = lan.local_addr().unwrap().port();
        let app = router_for(
            state.clone(),
            Scope::Lan(LanScope {
                ip: Ipv4Addr::LOCALHOST,
                port: lan_port,
                fingerprint: [0; 32],
                cancel: cancel.clone(),
            }),
        );
        let identity = state.tls_identity().unwrap();
        tokio::spawn(crate::lan::accept_loop(
            lan,
            TlsAcceptor::from(identity.config),
            app,
        ));

        let mut lan_ws = ws_connect(lan_port, &token).await;
        let mut usb_ws = ws_connect(usb_port, &token).await;

        cancel.cancel();

        // The Wi-Fi socket ends (close frame, then EOF) well within the timeout.
        let mut out = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), lan_ws.read_to_end(&mut out))
            .await
            .expect("the Wi-Fi socket was not closed")
            .ok();
        // 0x88 is the close opcode; code 1001 follows the length byte.
        assert!(
            out.windows(4).any(|w| w == [0x88, 0x09, 0x03, 0xE9]),
            "no close frame: {out:?}"
        );

        // The USB socket is untouched: it does not end.
        let mut chunk = [0u8; 1024];
        let usb = tokio::time::timeout(Duration::from_millis(500), async {
            loop {
                match usb_ws.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
            }
        })
        .await;
        assert!(
            usb.is_err(),
            "cancelling the Wi-Fi token closed a USB client"
        );

        // A new upgrade on the stopped listener is refused.
        let res = http(
            lan_port,
            &format!(
                "GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{lan_port}\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
            ),
        )
        .await;
        assert!(res.starts_with("HTTP/1.1 503"), "{res}");
    }
}
