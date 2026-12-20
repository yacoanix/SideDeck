//! Local HTTP and WebSocket server (axum). The loopback listener binds to 127.0.0.1 only; the Wi-Fi
//! listener (see `lan`) serves the same router over TLS with its own Host/Origin rules ([`Scope`]).
//!
//! * `GET /` and the other panel files: the embedded `panel/` with security headers.
//! * `POST /api/pair`: exchanges a pairing code for a device token.
//! * `GET /ws`: authenticated sensor stream. The first message must be
//!   `{"type":"hello","token":"..."}` within five seconds; the token never travels in the URL.
//!
//! Every request must carry a `Host` of `localhost:<port>` or `127.0.0.1:<port>` and, when it
//! has an `Origin` (browsers always send one on WebSocket upgrades and cross-site POSTs), an
//! origin on one of those hosts. Requests without `Origin` come from non-browser clients and
//! still need a valid token or pairing code.

use crate::actions::{self, Executor};
use crate::assets;
use crate::config::Config;
use crate::error::{AppError, Result};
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
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::OwnedSemaphorePermit;
use tokio_util::sync::CancellationToken;

/// Largest accepted request body or WebSocket message.
const MAX_BODY: usize = 4096;
/// Time a new WebSocket has to authenticate.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest an action may run before the device is told it timed out.
const ACTION_TIMEOUT: Duration = Duration::from_secs(5);
/// Minimum time between two presses of the same connection.
const PRESS_GAP: Duration = Duration::from_millis(150);
/// WebSocket close code "policy violation", used for authentication failures.
const CLOSE_POLICY: u16 = 1008;
/// WebSocket close code "going away", used when the listener stops.
const CLOSE_GOING_AWAY: u16 = 1001;
/// Longest a Close frame may take to send before the socket is dropped anyway.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Whether the `Host` header names this server on the loopback interface.
pub fn host_allowed(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| {
        let h = h.to_ascii_lowercase();
        h == format!("localhost:{port}") || h == format!("127.0.0.1:{port}")
    })
}

/// Whether the `Origin` header, when present, is a page served by this server.
pub fn origin_allowed(origin: Option<&str>, port: u16) -> bool {
    origin.is_none_or(|o| {
        let o = o.to_ascii_lowercase();
        o == format!("http://localhost:{port}") || o == format!("http://127.0.0.1:{port}")
    })
}

/// Which listener a request came in on; decides the Host/Origin rules and the pairing reply.
#[derive(Clone)]
pub enum Scope {
    /// Plain HTTP on 127.0.0.1 (USB through `adb reverse`).
    Loopback,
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
    let scope = req
        .extensions()
        .get::<Scope>()
        .cloned()
        .unwrap_or(Scope::Loopback);
    let headers = req.headers();
    let host = header_str(headers, &header::HOST);
    let origin = header_str(headers, &header::ORIGIN);
    let (ok, policy) = match &scope {
        Scope::Loopback => {
            let port = state.config().port;
            (
                host_allowed(host, port) && origin_allowed(origin, port),
                csp(&format!("ws://localhost:{port} ws://127.0.0.1:{port}")),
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
pub fn router(state: Arc<AppState>) -> Router {
    router_for(state, Scope::Loopback)
}

/// Serves on an already bound listener until the task is dropped.
pub async fn serve(listener: TcpListener, state: Arc<AppState>) -> Result<()> {
    axum::serve(listener, router(state))
        .await
        .map_err(AppError::from)
}

/// Binds `127.0.0.1:<port>`, records the outcome in the runtime status and serves forever.
pub async fn run(state: Arc<AppState>) {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, state.config().port));
    match TcpListener::bind(addr).await {
        Ok(listener) => {
            {
                let mut rt = lock(&state.runtime);
                rt.server_running = true;
                rt.server_error = None;
            }
            let result = serve(listener, state.clone()).await;
            let mut rt = lock(&state.runtime);
            rt.server_running = false;
            if let Err(e) = result {
                rt.server_error = Some(e.to_string());
            }
        }
        Err(e) => {
            lock(&state.runtime).server_error = Some(format!("cannot listen on {addr}: {e}"));
        }
    }
}

async fn static_file(req: Request) -> Response {
    match assets::find(req.uri().path()) {
        Some(asset) => (
            [
                (header::CONTENT_TYPE, asset.mime),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            asset.bytes,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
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
    /// Only over TLS: `base64url(HMAC-SHA256(code, certificate fingerprint))`. The device checks
    /// it with the code the user typed before it pins the certificate.
    #[serde(skip_serializing_if = "Option::is_none")]
    cert_proof: Option<String>,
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
                let cert_proof = match &scope {
                    Scope::Lan(lan) => Some(cert_proof(&req.code, &lan.fingerprint)),
                    Scope::Loopback => None,
                };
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
    let cancel = match scope {
        Scope::Lan(lan) => lan.cancel,
        Scope::Loopback => CancellationToken::new(),
    };
    if cancel.is_cancelled() {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "stopped");
    }
    let Ok(permit) = state.ws_slots.clone().try_acquire_owned() else {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "too_many_clients");
    };
    ws.max_message_size(MAX_BODY)
        .max_frame_size(MAX_BODY)
        .on_upgrade(move |socket| client(state, socket, permit, cancel))
}

#[derive(Deserialize)]
struct Hello {
    #[serde(rename = "type")]
    kind: String,
    token: String,
}

/// Waits for the hello message and returns the id of the authenticated device.
async fn authenticate(state: &AppState, socket: &mut WebSocket) -> Option<String> {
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
    lock(&state.devices).authenticate(&hello.token, unix_now())
}

async fn send_json(socket: &mut WebSocket, value: &serde_json::Value) -> bool {
    match serde_json::to_string(value) {
        Ok(text) => socket.send(Message::Text(text.into())).await.is_ok(),
        Err(_) => false,
    }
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
    let run = tokio::task::spawn_blocking(move || actions::execute(exec.as_ref(), &action));
    match tokio::time::timeout(ACTION_TIMEOUT, run).await {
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

/// The `layout` message: theme and pages as the device may see them.
pub fn layout_message(config: &Config) -> serde_json::Value {
    serde_json::json!({
        "type": "layout",
        "theme": config.theme,
        "pages": config.panel_pages(),
    })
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

async fn client(
    state: Arc<AppState>,
    mut socket: WebSocket,
    _permit: OwnedSemaphorePermit,
    cancel: CancellationToken,
) {
    let auth = tokio::select! {
        auth = authenticate(&state, &mut socket) => auth,
        () = cancel.cancelled() => {
            close_going_away(&mut socket).await;
            return;
        }
    };
    let Some(device_id) = auth else {
        send_close(&mut socket, CLOSE_POLICY, "unauthorized").await;
        return;
    };

    let mut config_rx = state.config_tx.subscribe();
    let mut devices_rev = state.devices_rev.subscribe();
    let config = config_rx.borrow_and_update().clone();
    if !send_json(&mut socket, &layout_message(&config)).await {
        return;
    }
    let mut power = state.locked.clone();
    let locked = *power.borrow_and_update();
    if !send_json(&mut socket, &power_message(locked)).await {
        return;
    }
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
                        press(&state.config(), &state.executor, &id).await
                    };
                    if !send_json(&mut socket, &reply.ack).await {
                        return;
                    }
                    if let Some(muted) = reply.mic_muted {
                        last_mic = Some(muted);
                        let message = serde_json::json!({ "type": "state", "micMuted": muted });
                        if !send_json(&mut socket, &message).await {
                            return;
                        }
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
    use crate::security::devices::DeviceStore;
    use crate::sensors::Snapshot;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::watch;

    use crate::actions::tests::Fake;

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
        assert!(origin_allowed(Some("http://localhost:47130"), 47130));
        assert!(origin_allowed(Some("http://127.0.0.1:47130"), 47130));
        assert!(!origin_allowed(Some("http://evil.com"), 47130));
        assert!(!origin_allowed(Some("http://localhost:1234"), 47130));
        assert!(!origin_allowed(Some("https://localhost:47130"), 47130));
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

    async fn start() -> (u16, Arc<AppState>) {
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
        let (lock_tx, lock_rx) = watch::channel(false);
        // The server ends a client when a channel closes; keep the senders alive for the test.
        std::mem::forget((tx, lock_tx));
        let state = AppState::new(
            dir,
            config,
            watch::channel(Default::default()).0,
            devices,
            rx,
            Arc::new(Fake::default()),
            lock_rx,
        );
        tokio::spawn(serve(listener, state.clone()));
        (port, state)
    }

    /// Sends a raw HTTP/1.1 request and returns the whole response as text.
    async fn http(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        // Upgrade requests keep the connection open, so stop after a short silence.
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
        String::from_utf8_lossy(&out).into_owned()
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
        let (port, _state) = start().await;
        let res = http(
            port,
            &format!("GET / HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"),
        )
        .await;
        let lower = res.to_ascii_lowercase();
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert!(lower.contains("content-security-policy: default-src 'none'"));
        assert!(lower.contains("x-content-type-options: nosniff"));
        assert!(lower.contains("referrer-policy: no-referrer"));
        assert!(lower.contains("x-frame-options: deny"));
        assert!(res.contains("SideDeck"));
    }

    #[tokio::test]
    async fn rejects_fake_host_and_origin() {
        let (port, state) = start().await;
        let (code, _) = lock(&state.pairing).new_code(Instant::now());
        let body = format!(r#"{{"code":"{code}","deviceName":"x"}}"#);

        let fake_host = http(port, &post_pair(port, "evil.com", None, &body)).await;
        assert!(fake_host.starts_with("HTTP/1.1 403"), "{fake_host}");

        let host = format!("localhost:{port}");
        let fake_origin = http(
            port,
            &post_pair(port, &host, Some("http://evil.com"), &body),
        )
        .await;
        assert!(fake_origin.starts_with("HTTP/1.1 403"), "{fake_origin}");

        // Neither attempt consumed the code.
        let ok = http(port, &post_pair(port, &host, None, &body)).await;
        assert!(ok.starts_with("HTTP/1.1 200"), "{ok}");
        assert!(ok.contains("\"token\""));

        let ws = http(
            port,
            &format!(
                "GET /ws HTTP/1.1\r\nHost: {host}\r\nOrigin: http://evil.com\r\nUpgrade: websocket\r\n\
                 Connection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\
                 Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
            ),
        )
        .await;
        assert!(ws.starts_with("HTTP/1.1 403"), "{ws}");
    }

    #[tokio::test]
    async fn pairing_locks_after_five_wrong_codes_and_stores_only_the_hash() {
        let (port, state) = start().await;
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
        let (port, state) = start().await;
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
    async fn rejects_oversized_pair_body() {
        let (port, _state) = start().await;
        let host = format!("localhost:{port}");
        let body = format!(r#"{{"code":"{}","deviceName":"x"}}"#, "1".repeat(5000));
        let res = http(port, &post_pair(port, &host, None, &body)).await;
        assert!(res.starts_with("HTTP/1.1 413"), "{res}");
    }

    /// Opens a WebSocket by hand, authenticates and waits for the server's first messages.
    async fn ws_connect(port: u16, token: &str) -> TcpStream {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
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

    #[tokio::test]
    async fn cancelling_the_listener_token_closes_only_its_websockets() {
        let (usb_port, state) = start().await;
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
        tokio::spawn(async move { axum::serve(lan, app).await });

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
