//! Network transport: one port for the web interface (files, `/health`,
//! `/api/*`) and the WebSocket. See "HTTP" in `docs/PROTOCOL.md`.
//!
//! Every request is checked against the allowed hosts and origins (DNS
//! rebinding, cross-site WebSocket hijacking). Being on the loopback interface
//! grants nothing: behind a reverse proxy, everyone comes from it.

use std::convert::Infallible;
use std::io::{self, Read};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, bail};
use futures::stream::{SplitSink, SplitStream};
use futures::{SinkExt, StreamExt};
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Full, Limited, StreamBody};
use hyper::body::{Body, Bytes, Frame as BodyFrame};
use hyper::header::{self, HeaderMap, HeaderName, HeaderValue};
use hyper::http::uri::{Authority, Uri};
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use include_dir::{Dir, include_dir};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc, oneshot};
use tokio::time::{interval, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Message as Frame, Utf8Bytes};
use veloce_core::attachments::{MAX_SIZE, UploadError, clean_name};
use veloce_memory::{PairError, Store};
use veloce_proto::Device;

use super::rpc::{Client, Heard};
use super::voice::{self, Refused};
use super::{MAX_REQUEST, Notice, Server};
use crate::voice::catalog;

/// The built interface, or the placeholder of `build.rs`.
static UI: Dir<'_> = include_dir!("$VELOCE_UI_DIR");

const COOKIE: &str = "veloce_device";
/// The browser keeps the cookie as long as it may (400 days); the server is
/// the one that expires an unused device.
const COOKIE_AGE: u32 = 400 * 24 * 3600;

/// What an artifact may do. `sandbox` gives it an opaque origin even when the
/// route is opened alone in a tab: no cookie, no storage, no access to the
/// interface, and `default-src 'none'` closes the network.
const ARTIFACT_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
    script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; font-src data:; \
    frame-ancestors 'self'";

/// The Trusted Types policies are those of Svelte, DOMPurify and the interface:
/// without one of the three names, the page breaks.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
    img-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; \
    form-action 'self'; frame-ancestors 'none'; require-trusted-types-for 'script'; \
    trusted-types svelte-trusted-html dompurify veloce";

/// Connections that have not proven anything yet; the next ones wait.
const MAX_ANONYMOUS: usize = 128;
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Life of a plain HTTP connection, however busy its peer keeps it.
const HTTP_LIFETIME: Duration = Duration::from_secs(120);
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(10);
/// Life of a connection of a paired device that moves a file.
const TRANSFER_LIFETIME: Duration = Duration::from_secs(900);
/// Longest silence in the middle of an upload.
const UPLOAD_IDLE: Duration = Duration::from_secs(30);
/// A peer that reads nothing for this long is gone.
const SEND_TIMEOUT: Duration = Duration::from_secs(60);
/// Keeps idle WebSockets open through a proxy (nginx cuts them after 60 s).
const PING_EVERY: Duration = Duration::from_secs(30);
/// How often a connected device is checked again: it may have been revoked by
/// another process, or have expired.
const RECHECK_EVERY: Duration = Duration::from_secs(10);
/// Bytes of a pairing request.
const MAX_PAIR: usize = 4096;
/// Bytes of a WAV to transcribe: two minutes of speech.
const MAX_WAV: usize = 4_000_000;
/// Bytes of a text to say, as JSON.
const MAX_SAY: usize = 16 * 1024;
/// Bytes of a file read at once when it is sent.
const CHUNK: u64 = 64 * 1024;

/// Constant-time comparison.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

#[derive(Debug, PartialEq, Eq)]
struct Site {
    https: bool,
    host: String,
    port: u16,
}

impl Site {
    fn default_port(https: bool) -> u16 {
        if https { 443 } else { 80 }
    }

    /// `host[:port]` as given in a header; the port is `None` if left out.
    fn split(authority: &str) -> Option<(String, Option<u16>)> {
        let parsed: Authority = authority.parse().ok()?;
        let port = parsed.port_u16();
        let complete = port.is_some() || parsed.host().len() == authority.len();
        (complete && !authority.contains('@')).then(|| (parsed.host().to_ascii_lowercase(), port))
    }

    fn is(&self, host: &str, port: Option<u16>) -> bool {
        self.host == host && self.port == port.unwrap_or(Self::default_port(self.https))
    }
}

/// The addresses under which this server may be reached.
#[derive(Debug)]
struct Allowed {
    sites: Vec<Site>,
    /// `public_url` is `https`: the cookie is `Secure`.
    secure: bool,
}

impl Allowed {
    fn new(port: u16, public_url: Option<&str>) -> Self {
        let mut sites: Vec<Site> = ["127.0.0.1", "localhost", "[::1]"]
            .into_iter()
            .map(|host| Site {
                https: false,
                host: host.to_owned(),
                port,
            })
            .collect();
        let public = public_url.and_then(|url| {
            let uri: Uri = url.trim().parse().ok()?;
            let https = match uri.scheme_str()? {
                "https" => true,
                "http" => false,
                _ => return None,
            };
            let (host, port) = Site::split(uri.authority()?.as_str())?;
            Some(Site {
                https,
                host,
                port: port.unwrap_or(Site::default_port(https)),
            })
        });
        if let (Some(url), None) = (public_url, &public) {
            eprintln!("warning: [web] public_url is not an http(s) address, ignored: {url}");
        }
        let secure = public.as_ref().is_some_and(|site| site.https);
        sites.extend(public);
        Self { sites, secure }
    }

    fn host(&self, value: &str) -> bool {
        Site::split(value).is_some_and(|(host, port)| self.sites.iter().any(|s| s.is(&host, port)))
    }

    fn origin(&self, value: &str) -> bool {
        let Some((scheme, authority)) = value.split_once("://") else {
            return false;
        };
        let https = scheme.eq_ignore_ascii_case("https");
        (https || scheme.eq_ignore_ascii_case("http"))
            && Site::split(authority).is_some_and(|(host, port)| {
                self.sites
                    .iter()
                    .any(|s| s.https == https && s.is(&host, port))
            })
    }

    /// `Ok(true)`: the request carries an allowed `Origin`. `Ok(false)`: it
    /// carries none. `Err`: refused.
    fn check(&self, headers: &HeaderMap) -> Result<bool, ()> {
        let one = |name: HeaderName| {
            let mut values = headers.get_all(name).iter();
            match (values.next(), values.next()) {
                (value, None) => value.map(|v| v.to_str().map_err(drop)).transpose(),
                _ => Err(()),
            }
        };
        if !one(header::HOST)?.is_some_and(|host| self.host(host)) {
            return Err(());
        }
        match one(header::ORIGIN)? {
            None => Ok(false),
            Some(origin) if self.origin(origin) => Ok(true),
            Some(_) => Err(()),
        }
    }
}

struct Context {
    server: Arc<Server>,
    allowed: Allowed,
}

impl Context {
    fn store(&self) -> Option<&Store> {
        self.server.hub.team().store.as_deref()
    }

    /// The device of the cookie, with its token.
    fn device(&self, headers: &HeaderMap) -> Option<(Device, String)> {
        let store = self.store()?;
        cookies(headers).find_map(|token| match store.authenticate_device(token) {
            Ok(device) => Some((device?, token.to_owned())),
            Err(e) => {
                eprintln!("device authentication: {e}");
                None
            }
        })
    }
}

/// Values of the device cookie.
fn cookies(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(name, value)| *name == COOKIE && !value.is_empty())
        .map(|(_, value)| value)
        // Each one costs a query, and a browser sends one.
        .take(4)
}

fn cookie(token: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{COOKIE}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age={COOKIE_AGE}{secure}")
}

/// Name of a device that gave none, such as `Chrome (Android)`.
fn device_name(user_agent: &str) -> String {
    let find = |names: &[(&str, &'static str)]| {
        names
            .iter()
            .find(|(mark, _)| user_agent.contains(mark))
            .map(|(_, name)| *name)
    };
    // Order matters: most browsers also claim to be Chrome or Safari.
    let browser = find(&[
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("SamsungBrowser", "Samsung Internet"),
        ("Firefox", "Firefox"),
        ("FxiOS", "Firefox"),
        ("Chrome", "Chrome"),
        ("CriOS", "Chrome"),
        ("Safari", "Safari"),
    ])
    .unwrap_or("Browser");
    let system = find(&[
        ("Android", "Android"),
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]);
    match system {
        Some(system) => format!("{browser} ({system})"),
        None => browser.to_owned(),
    }
}

type Payload = UnsyncBoxBody<Bytes, io::Error>;
type Answer = Response<Payload>;

fn answer(status: StatusCode, content_type: &str, body: impl Into<Bytes>) -> Answer {
    let body = Full::new(body.into()).map_err(|never| match never {});
    typed(status, content_type, body.boxed_unsync())
}

fn typed(status: StatusCode, content_type: &str, body: Payload) -> Answer {
    let mut response = Response::new(body);
    *response.status_mut() = status;
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}

/// An answer of the API, never cached.
fn data(status: StatusCode, body: Value) -> Answer {
    let mut response = answer(status, "application/json", body.to_string());
    let no_store = HeaderValue::from_static("no-store");
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, no_store);
    response
}

fn refusal(status: StatusCode, reason: &str) -> Answer {
    data(status, json!({"error": reason}))
}

fn secured(mut response: Answer) -> Answer {
    let headers = response.headers_mut();
    // An artifact brings its own, much stricter, policy.
    if !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
    }
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map_or("", |(_, extension)| extension) {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Whether `Accept-Encoding` names brotli, without refusing it (`q=0`).
fn takes_brotli(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .any(|coding| {
            let mut parts = coding.split(';').map(str::trim);
            parts.next().is_some_and(|c| c.eq_ignore_ascii_case("br"))
                && !parts
                    .filter_map(|p| p.strip_prefix("q="))
                    .any(|q| q.parse::<f32>().is_ok_and(|q| q <= 0.0))
        })
}

/// The file that ties the Android application to this address, if the human
/// put one in the folder of Veloce: the application then opens without the bar
/// of the browser. It is public by nature.
fn app_links(context: &Context) -> Answer {
    let path = context.server.hub.team().global.join("assetlinks.json");
    let links = std::fs::read(path)
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok())
        .filter(Value::is_array);
    match links {
        Some(links) => data(StatusCode::OK, links),
        None => refusal(StatusCode::NOT_FOUND, "not found"),
    }
}

/// A file of the interface; any other path is a page of the application.
fn file(path: &str, headers: &HeaderMap) -> Answer {
    let path = path.trim_start_matches('/');
    // Vite puts a hash of the content in the name of what it puts there.
    let hashed = path.starts_with("assets/");
    let (name, file) = match UI.get_file(path) {
        Some(file) => (path, Some(file)),
        // A missing script must not be answered with a page.
        None if hashed || path.starts_with("api/") => ("", None),
        None => ("index.html", UI.get_file("index.html")),
    };
    let Some(file) = file else {
        return refusal(StatusCode::NOT_FOUND, "not found");
    };
    // The build leaves a compressed copy beside each script and style sheet.
    let packed = UI.get_file(format!("{name}.br"));
    let small = packed.filter(|_| takes_brotli(headers));
    let body = small.unwrap_or(file).contents();
    let mut response = answer(StatusCode::OK, content_type(name), body);
    if packed.is_some() {
        let vary = HeaderValue::from_static("accept-encoding");
        response.headers_mut().insert(header::VARY, vary);
    }
    if small.is_some() {
        let brotli = HeaderValue::from_static("br");
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, brotli);
    }
    let cache = if hashed {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

fn session(context: &Context, headers: &HeaderMap) -> Answer {
    let Some((mut device, token)) = context.device(headers) else {
        return refusal(StatusCode::UNAUTHORIZED, "not paired");
    };
    device.current = true;
    let mut response = data(StatusCode::OK, json!({"device": device}));
    if let Ok(value) = HeaderValue::from_str(&cookie(&token, context.allowed.secure)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

/// `POST /api/pair`; the caller has checked the `Origin`.
async fn pair<B>(context: &Context, request: Request<B>) -> Answer
where
    B: Body<Data = Bytes> + Send + Sync,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let (parts, body) = request.into_parts();
    let text = |name: HeaderName| parts.headers.get(name).and_then(|v| v.to_str().ok());
    let json_type = text(header::CONTENT_TYPE)
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
    if !json_type {
        return refusal(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "application/json expected",
        );
    }
    let body = match timeout(BODY_TIMEOUT, Limited::new(body, MAX_PAIR).collect()).await {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(_)) => return refusal(StatusCode::PAYLOAD_TOO_LARGE, "body too large"),
        Err(_) => return refusal(StatusCode::REQUEST_TIMEOUT, "body too slow"),
    };
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    let Some(secret) = body["secret"].as_str().filter(|s| !s.trim().is_empty()) else {
        return refusal(StatusCode::BAD_REQUEST, "`secret` is required");
    };
    let given: String = body["name"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let name = match given.trim() {
        "" => device_name(text(header::USER_AGENT).unwrap_or_default()),
        name => name.to_owned(),
    };
    let Some(store) = context.store() else {
        return refusal(StatusCode::INTERNAL_SERVER_ERROR, "no database");
    };
    match store.redeem_pairing(secret.trim(), &name) {
        Ok((token, mut device)) => {
            device.current = false;
            // Nobody listening is not a failure.
            let _ = context
                .server
                .notices
                .send(Notice::DevicePaired(device.clone()));
            device.current = true;
            let mut response = data(StatusCode::OK, json!({"device": device}));
            match HeaderValue::from_str(&cookie(&token, context.allowed.secure)) {
                Ok(value) => response.headers_mut().insert(header::SET_COOKIE, value),
                Err(_) => return refusal(StatusCode::INTERNAL_SERVER_ERROR, "invalid token"),
            };
            response
        }
        Err(PairError::Invalid) => refusal(StatusCode::FORBIDDEN, "invalid, used or expired"),
        Err(PairError::Locked) => refusal(StatusCode::TOO_MANY_REQUESTS, "too many wrong codes"),
        Err(PairError::Store(e)) => {
            eprintln!("pairing: {e}");
            refusal(StatusCode::INTERNAL_SERVER_ERROR, "pairing failed")
        }
    }
}

fn wants_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// Accepts the WebSocket handshake; the connection goes on in its own task.
fn upgrade<B: Send + 'static>(
    context: &Context,
    mut request: Request<B>,
    origin: bool,
    permit: Arc<OwnedSemaphorePermit>,
) -> Answer {
    let headers = request.headers();
    let upgrading = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|v| v.trim().eq_ignore_ascii_case("upgrade"));
    let version = headers.get(header::SEC_WEBSOCKET_VERSION);
    let key = headers.get(header::SEC_WEBSOCKET_KEY);
    let accept = match (request.method(), key) {
        (&Method::GET, Some(key)) if upgrading && version.is_some_and(|v| v == "13") => {
            derive_accept_key(key.as_bytes())
        }
        _ => return refusal(StatusCode::BAD_REQUEST, "invalid WebSocket handshake"),
    };
    // Subscribed before authenticating: no revocation can slip in between.
    let notices = context.server.notices.subscribe();
    // A cookie counts only with an allowed Origin: without one, the token.
    let device = origin.then(|| context.device(headers)).flatten();
    let device = device.map(|(device, token)| (device.id, token));
    let server = context.server.clone();
    let upgraded = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        let Ok(Ok(upgraded)) = timeout(AUTH_TIMEOUT, upgraded).await else {
            return;
        };
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_REQUEST))
            .max_frame_size(Some(MAX_REQUEST));
        let io = TokioIo::new(upgraded);
        let socket = WebSocketStream::from_raw_socket(io, Role::Server, Some(config)).await;
        if let Err(e) = websocket(socket, server, device, notices, permit).await {
            eprintln!("websocket: {e}");
        }
    });
    let mut response = answer(StatusCode::SWITCHING_PROTOCOLS, "", Bytes::new());
    let headers = response.headers_mut();
    headers.remove(header::CONTENT_TYPE);
    headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    if let Ok(value) = HeaderValue::from_str(&accept) {
        headers.insert(header::SEC_WEBSOCKET_ACCEPT, value);
    }
    response
}

type Sink<S> = SplitSink<WebSocketStream<S>, Frame>;

/// First message of a connection without a device:
/// `{"method":"auth","params":{"token":…}}`.
async fn authenticate<S>(
    sink: &mut Sink<S>,
    source: &mut SplitStream<WebSocketStream<S>>,
    token: &str,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let first = timeout(AUTH_TIMEOUT, source.next()).await?;
    let auth: Value = match first {
        Some(Ok(Frame::Text(text))) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Value::Null,
    };
    let given = auth["params"]["token"].as_str().unwrap_or_default();
    if auth["method"] != "auth" || token.is_empty() || !same(given, token) {
        sink.close().await?;
        bail!("connection refused: missing or wrong token");
    }
    let ok = json!({"jsonrpc": "2.0", "id": auth["id"], "result": true});
    timeout(SEND_TIMEOUT, sink.send(Frame::text(ok.to_string()))).await??;
    Ok(())
}

/// Sends the lines of a connection, until there are none left or `revoked`.
async fn write<S>(
    mut sink: Sink<S>,
    mut lines: mpsc::Receiver<String>,
    mut revoked: oneshot::Receiver<()>,
) where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let mut ping = interval(PING_EVERY);
    loop {
        let frame = tokio::select! {
            biased;
            Ok(()) = &mut revoked => {
                let close = CloseFrame {
                    code: CloseCode::Policy,
                    reason: Utf8Bytes::from_static("device revoked"),
                };
                let _ = timeout(AUTH_TIMEOUT, sink.send(Frame::Close(Some(close)))).await;
                return;
            }
            line = lines.recv() => match line {
                Some(line) => Frame::text(line),
                None => return,
            },
            _ = ping.tick() => Frame::Ping(Bytes::new()),
        };
        if !matches!(timeout(SEND_TIMEOUT, sink.send(frame)).await, Ok(Ok(()))) {
            return;
        }
    }
}

/// One connection, from the end of the handshake. `device` is the paired
/// device of the cookie, with its token.
async fn websocket<S>(
    socket: WebSocketStream<S>,
    server: Arc<Server>,
    device: Option<(i64, String)>,
    mut notices: broadcast::Receiver<Notice>,
    anonymous: impl Send,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sink, mut source) = socket.split();
    if device.is_none() {
        authenticate(&mut sink, &mut source, &server.token).await?;
    }
    drop(anonymous);

    let (out, lines) = mpsc::channel::<String>(256);
    let (revoke, revoked) = oneshot::channel();
    let writer = tokio::spawn(write(sink, lines, revoked));
    let (id, token) = device.unzip();
    let mut client = Client::new(server.clone(), out, id);
    // Is the device of this connection still allowed?
    let valid = || match (&token, server.hub.team().store.as_deref()) {
        (Some(token), Some(store)) => !matches!(store.authenticate_device(token), Ok(None)),
        _ => true,
    };
    let mut recheck = interval(RECHECK_EVERY);
    recheck.tick().await;
    let close = loop {
        tokio::select! {
            biased;
            notice = notices.recv() => match notice {
                Ok(notice) => match client.hear(notice) {
                    Heard::Send(line) => {
                        if client.out.send(line).await.is_err() {
                            break false;
                        }
                    }
                    Heard::Close => break true,
                },
                // A revocation may be among the missed notices.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    if !valid() {
                        break true;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => break false,
            },
            _ = recheck.tick() => {
                if !valid() {
                    break true;
                }
            }
            frame = source.next() => match frame {
                Some(Ok(Frame::Text(text))) => {
                    // Revoked from the command line, it gets nothing more done.
                    if !valid() {
                        break true;
                    }
                    if !client.handle(&text).await {
                        break false;
                    }
                }
                Some(Ok(Frame::Close(_)) | Err(_)) | None => break false,
                Some(Ok(_)) => {}
            },
        }
    };
    if close {
        let _ = revoke.send(());
    }
    drop(client);
    writer.await?;
    Ok(())
}

/// A query or a file name, percent-encoded.
pub(super) fn percent_decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, tail @ ..] = rest {
        let escaped = match (first, tail) {
            (b'%', [a, b, ..]) if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => {
                let pair = [*a, *b];
                std::str::from_utf8(&pair)
                    .ok()
                    .and_then(|p| u8::from_str_radix(p, 16).ok())
            }
            _ => None,
        };
        match escaped {
            Some(byte) => (bytes.push(byte), rest = &tail[2..]),
            None => (bytes.push(*first), rest = tail),
        };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'.' | b'-' | b'_' => char::from(b).to_string(),
            b if b.is_ascii_alphanumeric() => char::from(b).to_string(),
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// The `name` of a query, decoded.
fn query_name(query: Option<&str>) -> Option<String> {
    query_value(query, "name")
}

fn query_value(query: Option<&str>, key: &str) -> Option<String> {
    query?
        .split('&')
        .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
        .map(percent_decode)
}

/// `POST /api/attachments?name=…`, the body being the file; the caller has
/// checked the `Origin`. Written to disk as it arrives.
async fn upload<B>(context: &Context, request: Request<B>, long: &AtomicBool) -> Answer
where
    B: Body<Data = Bytes> + Send + Sync,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    if context.device(request.headers()).is_none() {
        return refusal(StatusCode::UNAUTHORIZED, "not paired");
    }
    let too_large = || refusal(StatusCode::PAYLOAD_TOO_LARGE, "file too large");
    // Said before anything is read, when the length is announced.
    if request.body().size_hint().lower() > MAX_SIZE {
        return too_large();
    }
    let name = query_name(request.uri().query()).unwrap_or_default();
    let failed = |e: UploadError| match e {
        UploadError::TooLarge => too_large(),
        UploadError::Io(e) => {
            eprintln!("upload: {e}");
            refusal(StatusCode::INTERNAL_SERVER_ERROR, "upload failed")
        }
    };
    let mut file = match context.server.hub.team().attachments.upload(MAX_SIZE) {
        Ok(file) => file,
        Err(e) => return failed(e),
    };
    long.store(true, Ordering::Relaxed);
    let mut body = std::pin::pin!(request.into_body());
    loop {
        match timeout(UPLOAD_IDLE, body.frame()).await {
            Err(_) => return refusal(StatusCode::REQUEST_TIMEOUT, "body too slow"),
            Ok(None) => break,
            Ok(Some(Err(_))) => return refusal(StatusCode::BAD_REQUEST, "body interrupted"),
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data()
                    && let Err(e) = file.write(&data)
                {
                    return failed(e);
                }
            }
        }
    }
    match file.finish(&name) {
        Ok(attachment) => data(StatusCode::OK, json!(attachment)),
        Err(e) => failed(e),
    }
}

/// `POST /api/voice/transcribe?language=…`, the body being a WAV, and `POST
/// /api/voice/speak`, `{"text": …, "bot"?: …, "voice"?: …}`; the caller has checked the `Origin`.
async fn speech<B>(context: &Context, request: Request<B>, long: &AtomicBool) -> Answer
where
    B: Body<Data = Bytes> + Send + Sync,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    if context.device(request.headers()).is_none() {
        return refusal(StatusCode::UNAUTHORIZED, "not paired");
    }
    let listens = request.uri().path().ends_with("/transcribe");
    let language = query_value(request.uri().query(), "language");
    let max = if listens { MAX_WAV } else { MAX_SAY };
    let too_large = || refusal(StatusCode::PAYLOAD_TOO_LARGE, "body too large");
    // Said before anything is read, when the length is announced.
    if request.body().size_hint().lower() > max as u64 {
        return too_large();
    }
    long.store(true, Ordering::Relaxed);
    let body = match timeout(UPLOAD_IDLE, Limited::new(request, max).collect()).await {
        Err(_) => return refusal(StatusCode::REQUEST_TIMEOUT, "body too slow"),
        Ok(Err(e)) if e.is::<http_body_util::LengthLimitError>() => return too_large(),
        Ok(Err(_)) => return refusal(StatusCode::BAD_REQUEST, "body interrupted"),
        Ok(Ok(body)) => body.to_bytes(),
    };
    let server = &context.server;
    let refused = |e: Refused| match e {
        Refused::Unusable(reason) => refusal(StatusCode::CONFLICT, &reason),
        Refused::Broken(reason) => refusal(StatusCode::BAD_GATEWAY, &reason),
        Refused::TooLong(reason) => refusal(StatusCode::PAYLOAD_TOO_LARGE, &reason),
    };
    if listens {
        return match voice::hear(server, body.into(), language).await {
            Ok(text) => data(StatusCode::OK, json!({"text": text})),
            Err(e) => refused(e),
        };
    }
    let asked: Value = serde_json::from_slice(&body).unwrap_or_default();
    let Some(text) = asked["text"].as_str().filter(|t| !t.trim().is_empty()) else {
        return refusal(StatusCode::BAD_REQUEST, "`text` is required");
    };
    let voice = match &asked["voice"] {
        Value::Null => None,
        name => match name.as_str().and_then(catalog::voice) {
            Some(voice) => Some(voice),
            None => return refusal(StatusCode::BAD_REQUEST, "unknown `voice`"),
        },
    };
    let said = voice::Said {
        bot: asked["bot"].as_str(),
        voice,
    };
    match voice::say(server, text, said).await {
        Ok(speech) => {
            let frames = speech
                .pcm
                .map(|chunk| chunk.map(BodyFrame::data).map_err(io::Error::other));
            let body = StreamBody::new(frames).boxed_unsync();
            let mut response = typed(StatusCode::OK, "application/octet-stream", body);
            let headers = response.headers_mut();
            headers.insert("x-sample-rate", HeaderValue::from(speech.rate));
            let no_store = HeaderValue::from_static("no-store");
            headers.insert(header::CACHE_CONTROL, no_store);
            response
        }
        Err(e) => refused(e),
    }
}

/// The first `size` bytes of a file, read as they are sent.
fn stream(file: std::fs::File, size: u64) -> Payload {
    let chunks = futures::stream::try_unfold((file, size), |(mut file, left)| async move {
        if left == 0 {
            return Ok(None);
        }
        let read = tokio::task::spawn_blocking(move || {
            let mut chunk = Vec::new();
            (&mut file).take(left.min(CHUNK)).read_to_end(&mut chunk)?;
            Ok::<_, io::Error>((file, chunk))
        });
        let (file, chunk) = read.await.map_err(io::Error::other)??;
        // Cut short since its length was announced: the transfer fails.
        if chunk.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let left = left - chunk.len() as u64;
        Ok(Some((BodyFrame::data(Bytes::from(chunk)), (file, left))))
    });
    StreamBody::new(Box::pin(chunks)).boxed_unsync()
}

/// `GET /api/attachments/<id>?name=…`. Only images are shown by the browser.
/// `name` is the one of the message: the same content may have had others.
async fn download(
    context: &Context,
    headers: &HeaderMap,
    id: &str,
    name: Option<String>,
    long: &AtomicBool,
) -> Answer {
    if context.device(headers).is_none() {
        return refusal(StatusCode::UNAUTHORIZED, "not paired");
    }
    let Some((attachment, path)) = context.server.hub.team().attachments.get(id) else {
        return refusal(StatusCode::NOT_FOUND, "not found");
    };
    long.store(true, Ordering::Relaxed);
    let opened = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        Ok::<_, io::Error>((file, size))
    });
    let Ok(Ok((file, size))) = opened.await else {
        return refusal(StatusCode::NOT_FOUND, "not found");
    };
    let image = attachment.media_type.starts_with("image/");
    let (content_type, shown) = match image {
        true => (attachment.media_type.as_str(), "inline"),
        false => ("application/octet-stream", "attachment"),
    };
    let mut response = typed(StatusCode::OK, content_type, stream(file, size));
    let disposition = format!(
        "{shown}; filename*=UTF-8''{}",
        percent_encode(&name.map_or(attachment.name, |n| clean_name(&n)))
    );
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    let cache = HeaderValue::from_static("private, max-age=3600");
    headers.insert(header::CACHE_CONTROL, cache);
    response
}

/// `GET /api/artifacts/<id>[?download=1]`: a page shown by `show_html`. Only
/// what `show_html` stored is served here, and as HTML only here.
async fn artifact(
    context: &Context,
    headers: &HeaderMap,
    id: &str,
    download: bool,
    long: &AtomicBool,
) -> Answer {
    if context.device(headers).is_none() {
        return refusal(StatusCode::UNAUTHORIZED, "not paired");
    }
    let Some((attachment, path)) = context.server.hub.team().attachments.artifact(id) else {
        return refusal(StatusCode::NOT_FOUND, "not found");
    };
    long.store(true, Ordering::Relaxed);
    let opened = tokio::task::spawn_blocking(move || {
        let file = std::fs::File::open(path)?;
        let size = file.metadata()?.len();
        Ok::<_, io::Error>((file, size))
    });
    let Ok(Ok((file, size))) = opened.await else {
        return refusal(StatusCode::NOT_FOUND, "not found");
    };
    let mut response = typed(
        StatusCode::OK,
        "text/html; charset=utf-8",
        stream(file, size),
    );
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(size));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(ARTIFACT_CSP),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private"));
    if download {
        let name = clean_name(&attachment.name);
        let name = name.strip_suffix(".html").unwrap_or(&name);
        let plain: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_graphic() && !matches!(c, '"' | '\\' | '%') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let line = format!(
            "attachment; filename=\"{plain}.html\"; filename*=UTF-8''{}.html",
            percent_encode(name)
        );
        if let Ok(value) = HeaderValue::from_str(&line) {
            headers.insert(header::CONTENT_DISPOSITION, value);
        }
    }
    response
}

/// The return of an OAuth provider. The browser comes from another site: no
/// cookie, no `Origin`. The `state` of the query is the only proof; the page
/// says what happened in fixed words.
async fn callback(context: &Context, query: Option<&str>) -> Answer {
    let back = super::mcp::Back::parse(query.unwrap_or_default());
    let done = super::mcp::complete(&context.server, None, &back).await;
    let (status, html) = super::mcp::page(&done);
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    let mut response = answer(status, "text/html; charset=utf-8", html);
    let no_store = HeaderValue::from_static("no-store");
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, no_store);
    response
}

/// Answers one request.
async fn respond<B>(
    context: &Context,
    request: Request<B>,
    permit: Arc<OwnedSemaphorePermit>,
    long: &AtomicBool,
) -> Answer
where
    B: Body<Data = Bytes> + Send + Sync + 'static,
    B::Error: std::error::Error + Send + Sync + 'static,
{
    let Ok(origin) = context.allowed.check(request.headers()) else {
        return secured(refusal(StatusCode::FORBIDDEN, "host or origin not allowed"));
    };
    if wants_upgrade(request.headers()) {
        return secured(upgrade(context, request, origin, permit));
    }
    let read = matches!(*request.method(), Method::GET | Method::HEAD);
    let response = match request.uri().path() {
        "/api/pair" if request.method() == Method::POST => {
            if origin {
                pair(context, request).await
            } else {
                refusal(StatusCode::FORBIDDEN, "an Origin is required")
            }
        }
        "/api/pair" => refusal(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
        "/api/attachments" if request.method() == Method::POST => {
            if origin {
                upload(context, request, long).await
            } else {
                refusal(StatusCode::FORBIDDEN, "an Origin is required")
            }
        }
        "/api/voice/transcribe" | "/api/voice/speak" if request.method() == Method::POST => {
            if origin {
                speech(context, request, long).await
            } else {
                refusal(StatusCode::FORBIDDEN, "an Origin is required")
            }
        }
        "/api/voice/transcribe" | "/api/voice/speak" => {
            refusal(StatusCode::METHOD_NOT_ALLOWED, "method not allowed")
        }
        "/api/attachments" => refusal(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
        super::mcp::CALLBACK if request.method() == Method::GET => {
            callback(context, request.uri().query()).await
        }
        super::mcp::CALLBACK => refusal(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
        _ if !read => refusal(StatusCode::METHOD_NOT_ALLOWED, "method not allowed"),
        "/health" => data(StatusCode::OK, json!({"veloce": env!("CARGO_PKG_VERSION")})),
        "/.well-known/assetlinks.json" => app_links(context),
        "/api/session" => session(context, request.headers()),
        path if path.starts_with("/api/artifacts/") => {
            let id = &path["/api/artifacts/".len()..];
            let download = request
                .uri()
                .query()
                .is_some_and(|q| q.split('&').any(|p| p == "download=1"));
            artifact(context, request.headers(), id, download, long).await
        }
        path if path.starts_with("/api/attachments/") => {
            let id = &path["/api/attachments/".len()..];
            let name = query_name(request.uri().query());
            download(context, request.headers(), id, name, long).await
        }
        path => file(path, request.headers()),
    };
    secured(response)
}

async fn connection(stream: TcpStream, context: Arc<Context>, permit: OwnedSemaphorePermit) {
    let permit = Arc::new(permit);
    let long = Arc::new(AtomicBool::new(false));
    let transferring = long.clone();
    let service = service_fn(move |request| {
        let (context, permit, long) = (context.clone(), permit.clone(), transferring.clone());
        async move { Ok::<_, Infallible>(respond(&context, request, permit, &long).await) }
    });
    let http = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .max_buf_size(32 * 1024)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    // A peer that goes away or speaks nonsense is nothing to report.
    let mut http = std::pin::pin!(http);
    if timeout(HTTP_LIFETIME, &mut http).await.is_err() && long.load(Ordering::Relaxed) {
        let _ = timeout(TRANSFER_LIFETIME - HTTP_LIFETIME, http).await;
    }
}

async fn accept(listener: TcpListener, server: Arc<Server>) -> Result<()> {
    let port = listener.local_addr()?.port();
    let allowed = Allowed::new(port, server.public_url.as_deref());
    let context = Arc::new(Context { server, allowed });
    let anonymous = Arc::new(Semaphore::new(MAX_ANONYMOUS));
    loop {
        let permit = anonymous.clone().acquire_owned().await?;
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(connection(stream, context.clone(), permit));
            }
            // Out of file descriptors, for instance: it passes.
            Err(e) => {
                eprintln!("accept: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

pub async fn listen(server: Arc<Server>, address: SocketAddr) -> Result<()> {
    let listener = TcpListener::bind(address).await?;
    let local = listener.local_addr()?;
    eprintln!("veloce serve: ws://{local}");
    eprintln!("web interface: http://{local}");
    if !address.ip().is_loopback() {
        eprintln!(
            "warning: listening beyond this machine, without encryption. The token and the \
             conversations travel in clear text; prefer an SSH tunnel or a TLS proxy."
        );
    }
    accept(listener, server).await
}

#[cfg(test)]
#[path = "http_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod mcp_tests;

#[cfg(test)]
#[path = "voice_tests.rs"]
mod voice_tests;
