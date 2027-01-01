//! Tests of the HTTP server, on a real socket. What needs a paired device goes
//! through the store of the `devices` track: those tests are ignored until its
//! methods are written.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::MaybeTlsStream;
use tokio_tungstenite::tungstenite::Error as SocketError;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use veloce_core::hub::Hub;
use veloce_core::team::Team;

use super::*;

pub(super) const TOKEN: &str = "0123456789abcdef0123456789abcdef";
pub(super) const PUBLIC: &str = "https://veloce.example.org";

pub(super) struct Running {
    pub(super) server: Arc<Server>,
    pub(super) port: u16,
    pub(super) folder: std::path::PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

async fn start(name: &str) -> Running {
    start_with(name, Some(PUBLIC)).await
}

pub(super) async fn start_with(name: &str, public_url: Option<&str>) -> Running {
    let folder = std::env::temp_dir().join(format!("veloce-http-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut team = Team::new(folder.clone(), None, None);
    team.attachments = veloce_core::Attachments::new(folder.join("cache"));
    team.open_store().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Arc::new(Server {
        hub: Arc::new(Hub::new(team)),
        token: TOKEN.to_owned(),
        public_url: public_url.map(str::to_owned),
        address: Some(address),
        notices: broadcast::channel(16).0,
        push: super::super::push::Push::idle(),
        oauth: Default::default(),
        installs: Default::default(),
        signins: Default::default(),
        allowances: Default::default(),
        quotas: Default::default(),
        voice: super::super::voice::Voice::new().unwrap(),
        updates: super::super::updates::Updates::new(None, broadcast::channel(16).0),
    });
    tokio::spawn(accept(listener, server.clone()));
    Running {
        server,
        port: address.port(),
        folder,
    }
}

impl Running {
    pub(super) fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// The whole response to a request sent as is.
    pub(super) async fn raw(&self, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        timeout(Duration::from_secs(5), stream.read_to_end(&mut response))
            .await
            .unwrap()
            .unwrap();
        String::from_utf8_lossy(&response).into_owned()
    }

    pub(super) async fn get(&self, path: &str, headers: &str) -> String {
        let host = self.host();
        self.raw(&format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{headers}\r\n"
        ))
        .await
    }

    async fn post(&self, headers: &str, body: &str) -> String {
        let host = self.host();
        let length = body.len();
        self.raw(&format!(
            "POST /api/pair HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\
             Content-Length: {length}\r\n{headers}\r\n{body}"
        ))
        .await
    }

    pub(super) async fn socket(
        &self,
        path: &str,
        headers: &[(&'static str, String)],
    ) -> Result<WebSocketStream<MaybeTlsStream<TcpStream>>, SocketError> {
        let mut request = format!("ws://{}{path}", self.host()).into_client_request()?;
        for (name, value) in headers {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
        Ok(tokio_tungstenite::connect_async(request).await?.0)
    }
}

pub(super) async fn next<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
) -> Frame {
    loop {
        let frame = timeout(Duration::from_secs(5), socket.next()).await;
        match frame.unwrap().expect("socket closed").unwrap() {
            Frame::Ping(_) => {}
            frame => return frame,
        }
    }
}

pub(super) async fn json_of<S: AsyncRead + AsyncWrite + Unpin>(
    socket: &mut WebSocketStream<S>,
) -> Value {
    serde_json::from_str(next(socket).await.to_text().unwrap()).unwrap()
}

pub(super) fn status(response: &str) -> u16 {
    response.split(' ').nth(1).unwrap().parse().unwrap()
}

#[test]
fn allowed_hosts_and_origins() {
    let allowed = Allowed::new(7878, Some("https://Veloce.Example.org/"));
    for host in [
        "127.0.0.1:7878",
        "localhost:7878",
        "LocalHost:7878",
        "[::1]:7878",
        "veloce.example.org",
        "veloce.example.org:443",
        "VELOCE.example.ORG",
    ] {
        assert!(allowed.host(host), "{host}");
    }
    for host in [
        "127.0.0.1",
        "127.0.0.1:80",
        "127.0.0.1:7879",
        "localhost",
        "evil.example",
        "evil.example:7878",
        "veloce.example.org:80",
        "veloce.example.org:",
        "veloce.example.org:x",
        "veloce.example.org.evil.example",
        "user@veloce.example.org",
        "veloce.example.org/x",
        "",
    ] {
        assert!(!allowed.host(host), "{host}");
    }
    for origin in [
        "http://127.0.0.1:7878",
        "http://localhost:7878",
        "http://[::1]:7878",
        "https://veloce.example.org",
        "HTTPS://veloce.example.org:443",
    ] {
        assert!(allowed.origin(origin), "{origin}");
    }
    for origin in [
        "null",
        "",
        "127.0.0.1:7878",
        "http://127.0.0.1",
        "https://127.0.0.1:7878",
        "http://veloce.example.org",
        "https://veloce.example.org:8443",
        "https://veloce.example.org/",
        "https://evil.example",
        "file://localhost:7878",
    ] {
        assert!(!allowed.origin(origin), "{origin}");
    }
    assert!(allowed.secure);

    // A port of its own must be named; default ports of the loopback.
    let other = Allowed::new(80, Some("http://nas:8080"));
    assert!(other.host("localhost") && other.origin("http://127.0.0.1"));
    assert!(other.host("nas:8080") && !other.host("nas") && !other.secure);
    assert!(!Allowed::new(7878, Some("veloce.example.org")).host("veloce.example.org"));
}

#[test]
fn names_and_cookies() {
    let android = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) \
                   Chrome/130.0 Mobile Safari/537.36";
    assert_eq!(device_name(android), "Chrome (Android)");
    let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 \
                  (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    assert_eq!(device_name(iphone), "Safari (iPhone)");
    assert_eq!(device_name("curl/8"), "Browser");

    let mut headers = HeaderMap::new();
    let value = "a=1; veloce_device=abc; xveloce_device=no; veloce_device=";
    headers.insert(header::COOKIE, value.parse().unwrap());
    assert_eq!(cookies(&headers).collect::<Vec<_>>(), ["abc"]);
    // Each value costs a query: a flood of them is not all looked up.
    let many = "veloce_device=x; ".repeat(100);
    headers.insert(header::COOKIE, many.parse().unwrap());
    assert_eq!(cookies(&headers).count(), 4);
    assert!(cookie("t", true).ends_with("; Secure"));
    assert!(!cookie("t", false).contains("Secure"));
    assert!(cookie("t", false).contains("HttpOnly; SameSite=Strict; Path=/"));
}

/// What the update helper asks, of the real server.
#[tokio::test]
async fn health_gives_the_version_to_the_update_helper() {
    let running = start("helper").await;
    let address = ([127, 0, 0, 1], running.port).into();
    let found = tokio::task::spawn_blocking(move || crate::apply::health(address));
    assert_eq!(
        found.await.unwrap().as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
}

#[tokio::test]
async fn pages_and_headers() {
    let server = start("pages").await;
    let health = server.get("/health", "").await;
    assert_eq!(status(&health), 200);
    assert!(health.ends_with(&format!("{{\"veloce\":\"{}\"}}", env!("CARGO_PKG_VERSION"))));

    let page = server.get("/", "").await;
    assert_eq!(status(&page), 200);
    assert!(page.contains("content-type: text/html; charset=utf-8"));
    assert!(page.contains("cache-control: no-cache"));
    // Unknown paths are pages of the application, a missing asset is not.
    assert!(
        server
            .get("/pair", "")
            .await
            .contains("content-type: text/html")
    );
    let missing = server.get("/assets/gone-123.js", "").await;
    assert_eq!(status(&missing), 404);
    assert!(!missing.contains("immutable"));

    let denied = server.get("/", "Origin: https://evil.example\r\n").await;
    assert_eq!(status(&denied), 403);
    for response in [health, page, missing, denied] {
        assert!(response.contains("script-src 'self';"));
        assert!(response.contains("frame-ancestors 'none'"));
        assert!(response.contains("require-trusted-types-for 'script'"));
        assert!(response.contains("trusted-types svelte-trusted-html dompurify veloce"));
        assert!(response.contains("x-content-type-options: nosniff"));
        assert!(response.contains("referrer-policy: no-referrer"));
    }

    // DNS rebinding: the name of the attacker leads to this server.
    let rebound = "GET /health HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n";
    assert_eq!(status(&server.raw(rebound).await), 403);
    assert_eq!(
        status(&server.raw("GET /health HTTP/1.0\r\n\r\n").await),
        403
    );
    let proxied = "GET /health HTTP/1.1\r\nHost: veloce.example.org\r\nConnection: close\r\n\r\n";
    assert_eq!(status(&server.raw(proxied).await), 200);

    assert_eq!(status(&server.get("/api/session", "").await), 401);
}

#[tokio::test]
async fn pairing_requests_are_filtered() {
    let server = start("filtered").await;
    let origin = format!("Origin: http://{}\r\n", server.host());
    let json = format!("{origin}Content-Type: application/json\r\n");
    let body = r#"{"secret":"ABCD-EFGH"}"#;
    let without_origin = "Content-Type: application/json\r\n";
    assert_eq!(status(&server.post(without_origin, body).await), 403);
    let form = format!("{origin}Content-Type: text/plain\r\n");
    assert_eq!(status(&server.post(&form, body).await), 415);
    let large = format!(r#"{{"secret":"{}"}}"#, "a".repeat(MAX_PAIR));
    assert_eq!(status(&server.post(&json, &large).await), 413);
    assert_eq!(status(&server.post(&json, "{}").await), 400);
    assert_eq!(status(&server.get("/api/pair", "").await), 405);
}

#[tokio::test]
async fn websocket_with_the_token() {
    let server = start("token").await;
    for path in ["/", "/ws"] {
        // No Origin, as the command line and scripts.
        let mut socket = server.socket(path, &[]).await.unwrap();
        let auth = json!({"jsonrpc": "2.0", "id": 0, "method": "auth", "params": {"token": TOKEN}});
        socket.send(Frame::text(auth.to_string())).await.unwrap();
        assert_eq!(json_of(&mut socket).await["result"], true);
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "server.hello"});
        socket.send(Frame::text(hello.to_string())).await.unwrap();
        assert_eq!(json_of(&mut socket).await["result"]["protocol"], 1);

        server
            .server
            .notices
            .send(Notice::DeviceRevoked(4))
            .unwrap();
        let heard = json_of(&mut socket).await;
        assert_eq!(heard["method"], "device_revoked");
        assert_eq!(heard["params"]["id"], 4);
    }

    // A wrong token, or a cookie that no device holds, gets nothing.
    let cookie = [
        ("origin", format!("http://{}", server.host())),
        ("cookie", format!("{COOKIE}=unknown")),
    ];
    let mut socket = server.socket("/ws", &cookie).await.unwrap();
    let auth = json!({"jsonrpc": "2.0", "id": 0, "method": "auth", "params": {"token": "no"}});
    socket.send(Frame::text(auth.to_string())).await.unwrap();
    assert!(matches!(next(&mut socket).await, Frame::Close(_)));

    let hijack = [("origin", "https://evil.example".to_owned())];
    match server.socket("/ws", &hijack).await {
        Err(SocketError::Http(response)) => assert_eq!(response.status(), 403),
        other => panic!("accepted: {other:?}"),
    }
}

#[tokio::test]
async fn revocation_closes_the_connection_of_the_device() {
    let server = start("revoked").await;
    let (near, far) = tokio::io::duplex(4096);
    let near = WebSocketStream::from_raw_socket(near, Role::Server, None).await;
    let mut far = WebSocketStream::from_raw_socket(far, Role::Client, None).await;
    let shared = server.server.clone();
    let notices = shared.notices.subscribe();
    // As after a valid cookie: no `auth` message.
    let store = shared.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, paired) = store.redeem_pairing(&pairing.secret, "a").unwrap();
    let device = Some((paired.id, token));
    let task = tokio::spawn(websocket(near, shared.clone(), device, notices, ()));
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "server.hello"});
    far.send(Frame::text(hello.to_string())).await.unwrap();
    // The server pings as soon as it starts, before or after this answer: read
    // both and send the pong now, while it still reads, or a later read writes
    // it to a closed pipe (`BrokenPipe`).
    let (mut answered, mut pinged) = (false, false);
    while !(answered && pinged) {
        let frame = timeout(Duration::from_secs(5), far.next()).await;
        match frame.unwrap().expect("socket closed").unwrap() {
            Frame::Ping(_) => pinged = true,
            frame => {
                let answer: Value = serde_json::from_str(frame.to_text().unwrap()).unwrap();
                assert_eq!(answer["id"], 1);
                answered = true;
            }
        }
    }
    far.flush().await.unwrap();
    shared
        .notices
        .send(Notice::DeviceRevoked(paired.id))
        .unwrap();
    match next(&mut far).await {
        Frame::Close(Some(close)) => assert_eq!(close.code, CloseCode::Policy),
        other => panic!("not closed: {other:?}"),
    }
    drop(far);
    task.await.unwrap().unwrap();
}

#[tokio::test]
async fn pairing_then_cookie() {
    let server = start("paired").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let mut notices = server.server.notices.subscribe();
    let origin = format!("http://{}", server.host());
    let headers = format!("Origin: {origin}\r\nContent-Type: application/json\r\n");
    let body = json!({"secret": pairing.secret, "name": "phone"}).to_string();
    let paired = server.post(&headers, &body).await;
    assert_eq!(status(&paired), 200, "{paired}");
    let cookie = paired
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .and_then(|value| value.split(';').next())
        .unwrap()
        .to_owned();
    assert!(matches!(notices.try_recv(), Ok(Notice::DevicePaired(d)) if d.name == "phone"));
    assert_eq!(status(&server.post(&headers, &body).await), 403);

    let session = server
        .get("/api/session", &format!("Cookie: {cookie}\r\n"))
        .await;
    assert_eq!(status(&session), 200);
    assert!(session.contains("\"current\":true"));

    let mut socket = server
        .socket("/ws", &[("origin", origin), ("cookie", cookie.clone())])
        .await
        .unwrap();
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "server.hello"});
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    assert_eq!(json_of(&mut socket).await["id"], 1);

    // Without an Origin, the cookie is not enough.
    let mut socket = server.socket("/ws", &[("cookie", cookie)]).await.unwrap();
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    assert!(matches!(next(&mut socket).await, Frame::Close(_)));
}

/// Revoked by another process: no notice arrives, yet nothing more is done.
#[tokio::test]
async fn a_device_revoked_elsewhere_gets_no_answer() {
    let server = start("elsewhere").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, device) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let origin = format!("http://{}", server.host());
    let cookie = format!("{COOKIE}={token}");
    let mut socket = server
        .socket("/ws", &[("origin", origin), ("cookie", cookie)])
        .await
        .unwrap();
    let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "server.hello"});
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    assert_eq!(json_of(&mut socket).await["id"], 1);
    store.revoke_device(device.id).unwrap();
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    match next(&mut socket).await {
        Frame::Close(Some(close)) => assert_eq!(close.code, CloseCode::Policy),
        other => panic!("answered: {other:?}"),
    }
}

#[tokio::test]
async fn files_go_in_and_out_for_paired_devices_only() {
    let server = start("files").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, _) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let host = server.host();
    let cookie = format!("Cookie: {COOKIE}={token}\r\n");
    let origin = format!("Origin: http://{host}\r\n");
    let post = async |headers: &str, name: &str, body: &str, length: u64| {
        server
            .raw(&format!(
                "POST /api/attachments?name={name} HTTP/1.1\r\nHost: {host}\r\n\
                 Connection: close\r\nContent-Length: {length}\r\n{headers}\r\n{body}"
            ))
            .await
    };
    let both = format!("{origin}{cookie}");

    let bearer = format!("{origin}Authorization: Bearer {TOKEN}\r\n");
    assert_eq!(status(&post(&origin, "a", "hi", 2).await), 401);
    assert_eq!(status(&post(&bearer, "a", "hi", 2).await), 401);
    assert_eq!(status(&post(&cookie, "a", "hi", 2).await), 403);
    let foreign = format!("Origin: https://evil.example\r\n{cookie}");
    assert_eq!(status(&post(&foreign, "a", "hi", 2).await), 403);
    assert_eq!(status(&post(&both, "a", "", MAX_SIZE + 1).await), 413);

    let sent = post(&both, "..%2F..%2F%0Aa%20b.html", "<script>", 8).await;
    assert_eq!(status(&sent), 200, "{sent}");
    let body: Value = serde_json::from_str(sent.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["name"], "a b.html");
    assert_eq!(body["media_type"], "application/octet-stream");
    assert_eq!(body["size"], 8);
    let path = format!("/api/attachments/{}", body["id"].as_str().unwrap());

    assert_eq!(status(&server.get(&path, "").await), 401);
    let got = server.get(&path, &cookie).await.to_ascii_lowercase();
    assert_eq!(status(&got), 200, "{got}");
    for header in [
        "content-type: application/octet-stream",
        "content-disposition: attachment; filename*=utf-8''a%20b.html",
        "x-content-type-options: nosniff",
    ] {
        assert!(got.contains(header), "{header}: {got}");
    }

    // The name of the message, which cannot forge headers.
    let evil = "r%C3%A9sum%C3%A9%22%3B%0D%0AX-Evil%3A%201%0A..%2F%E2%80%AEa%27.html";
    let got = server.get(&format!("{path}?name={evil}"), &cookie).await;
    let got = got.to_ascii_lowercase();
    assert_eq!(status(&got), 200, "{got}");
    assert!(!got.contains("\nx-evil"), "{got}");
    let line = got.lines().find(|l| l.starts_with("content-disposition"));
    assert_eq!(
        line.unwrap(),
        "content-disposition: attachment; filename*=utf-8''a%27.html"
    );
    let plain = format!("{path}?name=r%C3%A9sum%C3%A9%3B%22.txt");
    let got = server.get(&plain, &cookie);
    let got = got.await.to_ascii_lowercase();
    assert!(
        got.contains("filename*=utf-8''r%c3%a9sum%c3%a9%3b%22.txt\r\n"),
        "{got}"
    );

    let png = post(&both, "p", "GIF89a", 6).await;
    let body: Value = serde_json::from_str(png.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    let path = format!("/api/attachments/{}", body["id"].as_str().unwrap());
    let got = server.get(&path, &cookie).await;
    assert!(got.contains("content-type: image/gif"), "{got}");
    assert!(got.contains("content-disposition: inline"), "{got}");
    let absent = format!("/api/attachments/{}", "0".repeat(64));
    assert_eq!(status(&server.get(&absent, &cookie).await), 404);
    assert_eq!(
        status(&server.get("/api/attachments/..%2Fx", &cookie).await),
        404
    );
}

#[tokio::test]
async fn a_large_file_is_sent_in_pieces() {
    let server = start("pieces").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, _) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let cookie = format!("Cookie: {COOKIE}={token}\r\n");

    let content: String = (0..40_000).map(|n| format!("{n:07}\n")).collect();
    let mut upload = server
        .server
        .hub
        .team()
        .attachments
        .upload(MAX_SIZE)
        .unwrap();
    upload.write(content.as_bytes()).unwrap();
    let file = upload.finish("big.txt").unwrap();
    let path = format!("/api/attachments/{}", file.id);

    let got = server.get(&path, &cookie).await;
    let (head, body) = got.split_once("\r\n\r\n").unwrap();
    let length = format!("content-length: {}", content.len());
    assert!(head.to_ascii_lowercase().contains(&length), "{head}");
    assert!(body == content, "{} bytes", body.len());

    let host = server.host();
    let head = server
        .raw(&format!(
            "HEAD {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{cookie}\r\n"
        ))
        .await;
    assert!(head.to_ascii_lowercase().contains(&length), "{head}");
    assert!(head.ends_with("\r\n\r\n"));

    let (_, blob) = server.server.hub.team().attachments.get(&file.id).unwrap();
    let open = || std::fs::File::open(&blob).unwrap();
    let mut pieces = stream(open(), file.size);
    let mut sizes = Vec::new();
    while let Some(frame) = pieces.frame().await {
        sizes.push(frame.unwrap().into_data().unwrap().len() as u64);
    }
    assert!(sizes.len() > 1 && sizes.iter().all(|&n| n <= CHUNK));
    assert_eq!(sizes.iter().sum::<u64>(), file.size);
    // Shorter than announced, the body does not end as if it were whole.
    assert!(stream(open(), file.size + 1).collect().await.is_err());
}

#[tokio::test]
async fn every_connection_hears_of_deleted_conversations() {
    let server = start("deleted").await;
    let team = server.server.hub.team();
    std::fs::write(
        server.folder.join("config.toml"),
        "[providers.mock]\nkind = \"mock\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(server.folder.join("bots")).unwrap();
    std::fs::write(
        server.folder.join("bots/a.toml"),
        "name='a'\nprovider='mock'\nmodel='m'\n",
    )
    .unwrap();
    let one = team.conversation("a", true).unwrap().id;
    let two = team.conversation("a", true).unwrap().id;

    let mut sockets = Vec::new();
    for _ in 0..2 {
        let mut socket = server.socket("/ws", &[]).await.unwrap();
        let auth = json!({"jsonrpc": "2.0", "id": 0, "method": "auth", "params": {"token": TOKEN}});
        socket.send(Frame::text(auth.to_string())).await.unwrap();
        assert_eq!(json_of(&mut socket).await["result"], true);
        sockets.push(socket);
    }
    let [asking, other] = sockets.as_mut_slice() else {
        unreachable!()
    };
    for (method, params, gone) in [
        ("conversation.delete", json!({"conversation": one}), one),
        ("bot.delete", json!({"bot": "a", "data": true}), two),
    ] {
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        asking.send(Frame::text(call.to_string())).await.unwrap();
        let heard = json_of(other).await;
        assert_eq!(heard["method"], "conversations_deleted", "{heard}");
        assert_eq!(heard["params"]["conversations"], json!([gone]));
    }
}

#[tokio::test]
async fn artifacts_are_served_sandboxed_and_only_artifacts() {
    let server = start("artifacts").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, _) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let cookie = format!("Cookie: {COOKIE}={token}\r\n");
    let attachments = &server.server.hub.team().attachments;
    let html = "<h1>hi</h1><script>1</script>";
    let result =
        veloce_core::images::keep_html(attachments, "Mon \"résumé\"", html.as_bytes()).unwrap();
    let id = result
        .rsplit_once("artifact ")
        .unwrap()
        .1
        .trim_end_matches(')');
    let path = format!("/api/artifacts/{id}");

    assert_eq!(status(&server.get(&path, "").await), 401);
    let got = server.get(&path, &cookie).await;
    assert_eq!(status(&got), 200, "{got}");
    assert!(got.ends_with(html), "{got}");
    let lower = got.to_ascii_lowercase();
    let csp = "content-security-policy: sandbox allow-scripts; default-src 'none'; \
               script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; \
               font-src data:; frame-ancestors 'self'\r\n";
    for header in [
        "content-type: text/html; charset=utf-8",
        csp,
        "x-content-type-options: nosniff",
        "referrer-policy: no-referrer",
        "cache-control: private\r\n",
    ] {
        assert!(lower.contains(header), "{header}: {got}");
    }
    // One policy only, not the one of the interface.
    assert_eq!(lower.matches("content-security-policy").count(), 1);
    assert!(!lower.contains("content-disposition"), "{got}");

    let got = server.get(&format!("{path}?download=1"), &cookie).await;
    let line = got
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("content-disposition"))
        .unwrap();
    assert!(
        line.contains("attachment; filename=\"Mon__r_sum__.html\""),
        "{line}"
    );
    assert!(line.contains(".html\""), "{line}");

    // An attachment, even HTML, is never served as a page; nor an absent one.
    let other = {
        let mut upload = attachments.upload(MAX_SIZE).unwrap();
        upload.write(b"<h1>other</h1>").unwrap();
        upload.finish("page.html").unwrap()
    };
    assert_eq!(
        status(
            &server
                .get(&format!("/api/artifacts/{}", other.id), &cookie)
                .await
        ),
        404
    );
    let absent = format!("/api/artifacts/{}", "0".repeat(64));
    assert_eq!(status(&server.get(&absent, &cookie).await), 404);
    assert_eq!(
        status(&server.get("/api/artifacts/..%2Fx", &cookie).await),
        404
    );
    // And through the attachments route, an artifact is a download.
    let got = server
        .get(&format!("/api/attachments/{id}"), &cookie)
        .await
        .to_ascii_lowercase();
    assert!(
        got.contains("content-type: application/octet-stream"),
        "{got}"
    );
    assert!(got.contains("content-disposition: attachment"), "{got}");
}

#[tokio::test]
async fn a_file_sent_by_a_bot_is_never_served_inline() {
    let server = start("sent-file").await;
    let store = server.server.hub.team().store.clone().unwrap();
    let pairing = store.create_pairing(Duration::from_secs(60)).unwrap();
    let (token, _) = store.redeem_pairing(&pairing.secret, "phone").unwrap();
    let cookie = format!("Cookie: {COOKIE}={token}\r\n");
    let attachments = &server.server.hub.team().attachments;
    for (name, content) in [
        ("page.html", "<script>1</script>"),
        (
            "a.svg",
            "<svg xmlns='http://www.w3.org/2000/svg' onload='1'/>",
        ),
    ] {
        // What `send_file` stores: the bytes as they are, typed by content.
        let mut upload = attachments.upload(MAX_SIZE).unwrap();
        upload.write(content.as_bytes()).unwrap();
        let id = upload.finish(name).unwrap().id;
        let got = server
            .get(&format!("/api/attachments/{id}?name={name}"), &cookie)
            .await
            .to_ascii_lowercase();
        assert_eq!(status(&got), 200, "{got}");
        assert!(
            got.contains("content-type: application/octet-stream"),
            "{got}"
        );
        assert!(
            got.contains(&format!(
                "content-disposition: attachment; filename*=utf-8''{name}"
            )),
            "{got}"
        );
        assert!(got.contains("x-content-type-options: nosniff"), "{got}");
        // Not a page either.
        let page = server.get(&format!("/api/artifacts/{id}"), &cookie).await;
        assert_eq!(status(&page), 404);
    }
}

#[test]
fn brotli_is_sent_only_to_who_takes_it() {
    let takes = |value: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static(value));
        takes_brotli(&headers)
    };
    assert!(takes("gzip, deflate, br, zstd"));
    assert!(takes("BR;q=0.5"));
    assert!(!takes("gzip, deflate"));
    assert!(!takes("gzip, br;q=0"));
    assert!(!takes_brotli(&HeaderMap::new()));
}

#[tokio::test]
async fn the_android_application_is_tied_by_a_file_of_the_human() {
    let server = start("links").await;
    let path = "/.well-known/assetlinks.json";
    assert_eq!(status(&server.get(path, "").await), 404);
    let file = server.folder.join("assetlinks.json");
    std::fs::write(&file, "not a list").unwrap();
    assert_eq!(status(&server.get(path, "").await), 404);
    std::fs::write(&file, r#"[{"relation":[]}]"#).unwrap();
    let links = server.get(path, "").await;
    assert_eq!(status(&links), 200);
    assert!(links.contains("content-type: application/json"));
    assert!(links.ends_with(r#"[{"relation":[]}]"#));
}
