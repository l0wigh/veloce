//! The sign-in by OAuth through the return route and the `mcp.oauth.*`
//! methods, against a provider played on 127.0.0.1.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::SinkExt;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message as Frame;
use veloce_mcp::OAuthState;

use crate::serve::mcp::CALLBACK;

use super::tests::{PUBLIC, Running, TOKEN, json_of, next, start_with, status};
use super::*;

const CALLBACK_URL: &str = "https://veloce.example.org/api/mcp/oauth/callback";

// ---- the provider --------------------------------------------------------

#[derive(Default)]
struct St {
    base: Mutex<String>,
    counter: AtomicU32,
    codes: Mutex<HashSet<String>>,
    /// Every code and token it issued: none must show anywhere else.
    secrets: Mutex<Vec<String>>,
    exchanges: AtomicU32,
    registrations: AtomicU32,
    revoked: Mutex<Vec<(String, String)>>,
    revoke_status: AtomicU16,
    token_fails: AtomicBool,
}

struct Provider {
    st: Arc<St>,
    base: String,
    task: tokio::task::JoinHandle<()>,
}

type Reply = hyper::Response<http_body_util::combinators::BoxBody<Bytes, Infallible>>;

fn reply(status: u16, headers: &[(&str, &str)], body: impl Into<Bytes>) -> Reply {
    let mut builder = hyper::Response::builder().status(status);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    builder
        .body(Full::new(body.into()).map_err(|e| match e {}).boxed())
        .unwrap()
}

fn json_reply(status: u16, value: Value) -> Reply {
    reply(
        status,
        &[("content-type", "application/json")],
        value.to_string(),
    )
}

fn form(text: &str) -> HashMap<String, String> {
    text.split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_owned(), super::percent_decode(&v.replace('+', " "))))
        .collect()
}

async fn serve(st: Arc<St>, request: hyper::Request<hyper::body::Incoming>) -> Reply {
    let base = st.base.lock().unwrap().clone();
    let (method, path) = (
        request.method().to_string(),
        request.uri().path().to_string(),
    );
    let query = request.uri().query().unwrap_or("").to_string();
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let body = String::from_utf8_lossy(&body).into_owned();
    match (method.as_str(), path.as_str()) {
        (_, p) if p.starts_with("/.well-known/oauth-protected-resource") => json_reply(
            200,
            json!({"resource": format!("{base}/mcp"), "authorization_servers": [base]}),
        ),
        (_, p) if p.starts_with("/.well-known/oauth-authorization-server") => json_reply(
            200,
            json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"),
                "revocation_endpoint": format!("{base}/revoke"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
                "authorization_response_iss_parameter_supported": true,
            }),
        ),
        ("POST", "/register") => {
            let value: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            st.registrations.fetch_add(1, Ordering::SeqCst);
            json_reply(
                201,
                json!({"client_id": "client-1", "redirect_uris": value["redirect_uris"]}),
            )
        }
        ("GET", "/authorize") => {
            let q = form(&query);
            let n = st.counter.fetch_add(1, Ordering::SeqCst);
            let code = format!("code-{n}-topsecretcode");
            st.codes.lock().unwrap().insert(code.clone());
            st.secrets.lock().unwrap().push(code.clone());
            let location = format!(
                "{}?code={code}&state={}&iss={base}",
                q["redirect_uri"], q["state"]
            );
            reply(302, &[("location", &location)], "")
        }
        ("POST", "/token") => {
            let f = form(&body);
            st.exchanges.fetch_add(1, Ordering::SeqCst);
            let known = f
                .get("code")
                .is_some_and(|c| st.codes.lock().unwrap().remove(c));
            if st.token_fails.load(Ordering::SeqCst) || !known {
                return json_reply(400, json!({"error": "invalid_grant"}));
            }
            let n = st.counter.fetch_add(1, Ordering::SeqCst);
            let (access, refresh) = (
                format!("at-{n}-secretaccess"),
                format!("rt-{n}-secretrefresh"),
            );
            st.secrets
                .lock()
                .unwrap()
                .extend([access.clone(), refresh.clone()]);
            json_reply(
                200,
                json!({"access_token": access, "refresh_token": refresh,
                       "token_type": "Bearer", "expires_in": 3600}),
            )
        }
        ("POST", "/revoke") => {
            let f = form(&body);
            st.revoked.lock().unwrap().push((
                f.get("token").cloned().unwrap_or_default(),
                f.get("token_type_hint").cloned().unwrap_or_default(),
            ));
            reply(st.revoke_status.load(Ordering::SeqCst), &[], "")
        }
        _ => reply(404, &[], "not found"),
    }
}

impl Provider {
    async fn start() -> Self {
        let st = Arc::new(St::default());
        st.revoke_status.store(200, Ordering::SeqCst);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        *st.base.lock().unwrap() = base.clone();
        let shared = st.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let st = shared.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request| {
                        let st = st.clone();
                        async move { Ok::<_, Infallible>(serve(st, request).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { st, base, task }
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---- helpers -------------------------------------------------------------

struct Fixture {
    run: Running,
    provider: Provider,
}

impl Fixture {
    async fn new(name: &str, public: Option<&str>) -> Self {
        let run = start_with(&format!("oauth-{name}"), public).await;
        let provider = Provider::start().await;
        let fixture = Self { run, provider };
        fixture.configure(&fixture.provider.base.clone());
        fixture
    }

    /// Two OAuth servers at the same provider.
    fn configure(&self, base: &str) {
        let config = format!(
            "[providers.mock]\nkind = \"mock\"\n\
             [mcp.notion]\nurl = \"{base}/mcp\"\nauth = \"oauth\"\n\
             [mcp.other]\nurl = \"{base}/mcp\"\nauth = \"oauth\"\n"
        );
        std::fs::write(self.run.folder.join("config.toml"), config).unwrap();
    }

    /// One JSON-RPC call, from a connection that proved itself with the token.
    async fn call(&self, method: &str, params: Value) -> Value {
        let mut socket = self.run.socket("/ws", &[]).await.unwrap();
        let auth = json!({"jsonrpc": "2.0", "id": 0, "method": "auth", "params": {"token": TOKEN}});
        socket.send(Frame::text(auth.to_string())).await.unwrap();
        assert_eq!(json_of(&mut socket).await["result"], true);
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        socket.send(Frame::text(request.to_string())).await.unwrap();
        loop {
            let answer = json_of(&mut socket).await;
            if answer["id"] == 1 {
                return answer;
            }
        }
    }

    /// `mcp.oauth.start`, then the human at the provider: the query string
    /// of the address they are sent back to.
    async fn sign_in(&self, name: &str) -> (Value, String) {
        let answer = self.call("mcp.oauth.start", json!({"name": name})).await;
        let url = answer["result"]["authorize_url"]
            .as_str()
            .unwrap_or_else(|| panic!("no address: {answer}"))
            .to_owned();
        assert!(url.starts_with(&self.provider.base), "{url}");
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let back = client.get(&url).send().await.unwrap();
        let location = back.headers()["location"].to_str().unwrap().to_owned();
        let query = location.split_once('?').unwrap().1.to_owned();
        (answer["result"].clone(), query)
    }

    fn callback(&self, query: &str) -> String {
        format!("{CALLBACK}?{query}")
    }

    async fn back(&self, query: &str) -> String {
        self.run.get(&self.callback(query), "").await
    }

    fn state(&self, name: &str) -> OAuthState {
        let team = self.run.server.hub.team();
        team.mcp.oauth_state(&team.oauth_server(name).unwrap())
    }

    fn token_file(&self, name: &str) -> std::path::PathBuf {
        self.run
            .folder
            .join("mcp/oauth")
            .join(format!("{name}.json"))
    }

    /// Nothing the provider issued, no code and no token, in this text.
    fn assert_clean(&self, text: &str) {
        for secret in self.provider.st.secrets.lock().unwrap().iter() {
            assert!(
                !text.contains(secret.as_str()),
                "{secret} leaked in: {text}"
            );
        }
    }
}

fn state_of(query: &str) -> String {
    form(query)["state"].clone()
}

fn body(response: &str) -> &str {
    response.split_once("\r\n\r\n").map_or("", |(_, b)| b)
}

fn header(response: &str, name: &str) -> Option<String> {
    response.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_owned())
    })
}

// ---- the return route ----------------------------------------------------

#[tokio::test]
async fn a_valid_state_connects_once_and_a_replay_is_refused() {
    let f = Fixture::new("valid", Some(PUBLIC)).await;
    let mut heard = f.run.server.notices.subscribe();
    let (started, query) = f.sign_in("notion").await;
    assert_eq!(started["redirect_uri"], CALLBACK_URL);
    assert_eq!(started["paste"], false);
    assert_eq!(f.state("notion"), OAuthState::NotConnected);

    // Neither cookie nor token: the browser comes from another site.
    let response = f.back(&query).await;
    assert_eq!(status(&response), 200, "{response}");
    assert!(body(&response).contains("Signed in to notion"));
    assert_eq!(
        header(&response, "cache-control").as_deref(),
        Some("no-store")
    );
    assert!(header(&response, "content-security-policy").is_some());
    assert_eq!(
        header(&response, "referrer-policy").as_deref(),
        Some("no-referrer")
    );
    assert!(header(&response, "set-cookie").is_none());
    f.assert_clean(&response);
    assert!(matches!(f.state("notion"), OAuthState::Connected { .. }));

    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(f.token_file("notion"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let notice = heard.try_recv().unwrap();
    let Notice::McpState(value) = notice else {
        panic!("{notice:?}")
    };
    assert_eq!(value["name"], "notion");
    assert_eq!(value["result"], "connected");
    assert_eq!(value["oauth"]["connected"], true);
    f.assert_clean(&value.to_string());

    // The same address again: refused, nothing exchanged.
    let exchanges = f.provider.st.exchanges.load(Ordering::SeqCst);
    let again = f.back(&query).await;
    assert_eq!(status(&again), 400);
    assert!(body(&again).contains("expired or is unknown"));
    f.assert_clean(&again);
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), exchanges);
}

#[tokio::test]
async fn expired_unknown_and_absent_states_are_refused_alike() {
    let f = Fixture::new("states", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    f.run.server.oauth.backdate(Duration::from_secs(10 * 60));
    let expired = f.back(&query).await;
    assert_eq!(status(&expired), 400);

    let (_, query) = f.sign_in("notion").await;
    let code = form(&query)["code"].clone();
    let unknown = f.back(&format!("code={code}&state=not-a-state")).await;
    let absent = f.back(&format!("code={code}")).await;
    let empty = f.back("").await;
    for response in [&unknown, &absent, &empty] {
        assert_eq!(status(response), 400);
        // The same words in every case: nothing says which one it was.
        assert_eq!(body(response), body(&expired));
        f.assert_clean(response);
    }
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), 0);
    assert!(!f.token_file("notion").exists());
    // The state is still good after these attempts, the right one comes.
    assert_eq!(status(&f.back(&query).await), 200);
}

#[tokio::test]
async fn a_changed_configuration_refuses_the_return() {
    let f = Fixture::new("changed", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    f.configure("http://127.0.0.1:9");
    assert_eq!(status(&f.back(&query).await), 400);
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), 0);
    assert!(!f.token_file("notion").exists());
}

#[tokio::test]
async fn the_human_refusing_consumes_the_state_and_shows_nothing_of_the_provider() {
    let f = Fixture::new("denied", Some(PUBLIC)).await;
    let mut heard = f.run.server.notices.subscribe();
    let (_, query) = f.sign_in("notion").await;
    let state = state_of(&query);
    let response = f
        .back(&format!(
            "error=access_denied&error_description=%3Cscript%3Ealert(1)%3C/script%3E&state={state}"
        ))
        .await;
    assert_eq!(status(&response), 200);
    assert!(body(&response).contains("was refused"));
    assert!(!body(&response).contains("alert"));
    assert!(!body(&response).contains("access_denied"));
    assert!(!f.token_file("notion").exists());
    assert_eq!(f.state("notion"), OAuthState::NotConnected);
    let Notice::McpState(value) = heard.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(value["result"], "denied");

    // Consumed: the good code with this state does not work any more.
    assert_eq!(status(&f.back(&query).await), 400);
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_refused_exchange_consumes_the_state_and_says_only_fixed_words() {
    let f = Fixture::new("exchange", Some(PUBLIC)).await;
    f.provider.st.token_fails.store(true, Ordering::SeqCst);
    let (_, query) = f.sign_in("notion").await;
    let response = f.back(&query).await;
    assert_eq!(status(&response), 502);
    assert!(body(&response).contains("did not work"));
    assert!(!body(&response).contains("invalid_grant"));
    f.assert_clean(&response);
    assert!(!f.token_file("notion").exists());
    f.provider.st.token_fails.store(false, Ordering::SeqCst);
    assert_eq!(status(&f.back(&query).await), 400);
}

#[tokio::test]
async fn a_wrong_issuer_is_refused() {
    let f = Fixture::new("issuer", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    let tampered = query.replace(&f.provider.base, "http://127.0.0.1:1");
    assert_ne!(tampered, query);
    let response = f.back(&tampered).await;
    assert_eq!(status(&response), 502);
    assert!(!f.token_file("notion").exists());
}

#[tokio::test]
async fn the_route_keeps_the_rules_of_the_server() {
    let f = Fixture::new("rules", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    // A host that is not ours: refused before anything is read.
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
        f.callback(&query)
    );
    assert_eq!(status(&f.run.raw(&request).await), 403);
    // GET only.
    let host = f.run.host();
    for method in ["POST", "HEAD", "PUT"] {
        let request = format!(
            "{method} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            f.callback(&query)
        );
        assert_eq!(status(&f.run.raw(&request).await), 405, "{method}");
    }
    // None of that used the state.
    assert_eq!(status(&f.back(&query).await), 200);
}

#[tokio::test]
async fn the_page_reflects_nothing_of_the_request() {
    let f = Fixture::new("reflect", Some(PUBLIC)).await;
    let response = f
        .back("code=%3Cb%3Eevil%3C/b%3E&state=%22%3E%3Cscript%3Ex%3C/script%3E&iss=%3Ci%3E")
        .await;
    assert_eq!(status(&response), 400);
    let text = body(&response);
    for echoed in ["evil", "script", "<b>", "<i>"] {
        assert!(!text.contains(echoed), "{echoed} in {text}");
    }
}

// ---- the methods ---------------------------------------------------------

#[tokio::test]
async fn the_methods_are_refused_without_authentication() {
    let f = Fixture::new("noauth", Some(PUBLIC)).await;
    for method in [
        "mcp.list",
        "mcp.get",
        "mcp.save",
        "mcp.test",
        "mcp.delete",
        "mcp.enable",
        "mcp.oauth.start",
        "mcp.oauth.logout",
        "mcp.oauth.paste",
    ] {
        // Not authenticated: the first message is not `auth`.
        let mut socket = f.run.socket("/ws", &[]).await.unwrap();
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method,
                             "params": {"name": "notion", "url": CALLBACK_URL}});
        socket.send(Frame::text(request.to_string())).await.unwrap();
        assert!(
            matches!(next(&mut socket).await, Frame::Close(_)),
            "{method}"
        );

        // A wrong token.
        let mut socket = f.run.socket("/ws", &[]).await.unwrap();
        let auth = json!({"jsonrpc": "2.0", "id": 0, "method": "auth", "params": {"token": "no"}});
        socket.send(Frame::text(auth.to_string())).await.unwrap();
        assert!(matches!(next(&mut socket).await, Frame::Close(_)));
    }
    // Nothing started at the provider.
    assert_eq!(f.provider.st.registrations.load(Ordering::SeqCst), 0);
    // The methods are announced.
    let hello = f.call("server.hello", json!({})).await;
    let capabilities = hello["result"]["capabilities"].as_array().unwrap();
    for method in [
        "mcp.list",
        "mcp.get",
        "mcp.save",
        "mcp.test",
        "mcp.delete",
        "mcp.enable",
        "mcp.oauth.start",
        "mcp.oauth.logout",
        "mcp.oauth.paste",
    ] {
        assert!(capabilities.contains(&json!(method)), "{method}");
    }
}

#[tokio::test]
async fn start_refuses_what_is_not_an_oauth_server() {
    let f = Fixture::new("unknown", Some(PUBLIC)).await;
    let answer = f.call("mcp.oauth.start", json!({"name": "nobody"})).await;
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("nobody")
    );
    let answer = f.call("mcp.oauth.start", json!({})).await;
    assert!(answer["error"].is_object());
    assert_eq!(f.provider.st.registrations.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn without_public_url_the_return_is_local_and_the_human_pastes_it() {
    let f = Fixture::new("local", None).await;
    let (started, query) = f.sign_in("notion").await;
    let expected = format!("http://localhost:{}{CALLBACK}", f.run.port);
    assert_eq!(started["redirect_uri"], json!(expected));
    assert_eq!(started["paste"], true);
    // The browser of a phone cannot reach localhost: the human copies the
    // address it shows and pastes it.
    let pasted = format!("{expected}?{query}");
    let answer = f
        .call("mcp.oauth.paste", json!({"name": "notion", "url": pasted}))
        .await;
    assert_eq!(answer["result"]["oauth"]["connected"], true, "{answer}");
    f.assert_clean(&answer.to_string());
    assert!(matches!(f.state("notion"), OAuthState::Connected { .. }));
}

#[tokio::test]
async fn paste_does_the_checks_of_the_route() {
    let f = Fixture::new("paste", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    let valid = format!("{CALLBACK_URL}?{query}");
    let paste = |name: &str, url: String| {
        let name = name.to_owned();
        let f = &f;
        async move {
            f.call("mcp.oauth.paste", json!({"name": name, "url": url}))
                .await
        }
    };

    // Not the address of a sign-in.
    for url in [
        "hello".to_owned(),
        "javascript:alert(1)".to_owned(),
        format!("https://veloce.example.org/api/other?{query}"),
        format!("ftp://veloce.example.org{CALLBACK}?{query}"),
        CALLBACK_URL.to_owned(),
        format!("{valid}&x={}", "a".repeat(5000)),
    ] {
        let answer = paste("notion", url).await;
        let message = answer["error"]["message"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"));
        f.assert_clean(message);
        assert!(!message.contains(&state_of(&query)));
    }
    // Another server than the one of the state: refused, and the state is used up.
    let answer = paste("other", valid.clone()).await;
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("expired or is unknown")
    );
    let answer = paste("notion", valid.clone()).await;
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("expired or is unknown")
    );
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), 0);
    assert!(!f.token_file("notion").exists());

    // A good one, once.
    let (_, query) = f.sign_in("notion").await;
    let valid = format!("{CALLBACK_URL}?{query}");
    let answer = paste("notion", valid.clone()).await;
    assert_eq!(answer["result"]["oauth"]["connected"], true, "{answer}");
    f.assert_clean(&answer.to_string());
    let answer = paste("notion", valid).await;
    assert!(answer["error"].is_object());
    f.assert_clean(&answer.to_string());
}

#[tokio::test]
async fn paste_of_a_refusal_or_a_failed_exchange_is_an_error_without_secret() {
    let f = Fixture::new("paste-bad", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    let denied = format!(
        "{CALLBACK_URL}?error=access_denied&state={}",
        state_of(&query)
    );
    let answer = f
        .call("mcp.oauth.paste", json!({"name": "notion", "url": denied}))
        .await;
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("refused")
    );

    f.provider.st.token_fails.store(true, Ordering::SeqCst);
    let (_, query) = f.sign_in("notion").await;
    let url = format!("{CALLBACK_URL}?{query}");
    let answer = f
        .call("mcp.oauth.paste", json!({"name": "notion", "url": url}))
        .await;
    assert!(answer["error"].is_object());
    f.assert_clean(&answer.to_string());
    assert!(!f.token_file("notion").exists());
}

#[tokio::test]
async fn a_new_start_replaces_the_old_one() {
    let f = Fixture::new("replace", Some(PUBLIC)).await;
    let (_, old) = f.sign_in("notion").await;
    let (_, new) = f.sign_in("notion").await;
    assert_eq!(status(&f.back(&old).await), 400);
    assert_eq!(status(&f.back(&new).await), 200);
}

// ---- signing out -----------------------------------------------------------

#[tokio::test]
async fn logout_revokes_at_the_provider_then_deletes_the_tokens() {
    let f = Fixture::new("logout", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    assert_eq!(status(&f.back(&query).await), 200);
    assert!(f.token_file("notion").exists());
    let secrets = f.provider.st.secrets.lock().unwrap().clone();
    let (access, refresh) = (
        secrets
            .iter()
            .find(|s| s.starts_with("at-"))
            .unwrap()
            .clone(),
        secrets
            .iter()
            .find(|s| s.starts_with("rt-"))
            .unwrap()
            .clone(),
    );
    let mut heard = f.run.server.notices.subscribe();

    let answer = f.call("mcp.oauth.logout", json!({"name": "notion"})).await;
    assert_eq!(answer["result"]["revocation"], "done", "{answer}");
    f.assert_clean(&answer.to_string());
    assert_eq!(
        *f.provider.st.revoked.lock().unwrap(),
        [
            (refresh, "refresh_token".to_owned()),
            (access, "access_token".to_owned())
        ]
    );
    assert!(!f.token_file("notion").exists());
    assert_eq!(f.state("notion"), OAuthState::NotConnected);
    let Notice::McpState(value) = heard.try_recv().unwrap() else {
        panic!()
    };
    assert_eq!(value["result"], "signed_out");
}

#[tokio::test]
async fn logout_deletes_the_tokens_even_when_the_revocation_fails() {
    let f = Fixture::new("logout-fail", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    assert_eq!(status(&f.back(&query).await), 200);
    f.provider.st.revoke_status.store(500, Ordering::SeqCst);
    let answer = f.call("mcp.oauth.logout", json!({"name": "notion"})).await;
    assert_eq!(answer["result"]["revocation"], "failed", "{answer}");
    assert!(
        answer["result"]["message"]
            .as_str()
            .unwrap()
            .contains("500")
    );
    f.assert_clean(&answer.to_string());
    assert!(!f.token_file("notion").exists());
    assert_eq!(f.state("notion"), OAuthState::NotConnected);

    // Signed out already: nothing to revoke, and it is not an error.
    let answer = f.call("mcp.oauth.logout", json!({"name": "notion"})).await;
    assert_eq!(answer["result"]["revocation"], "unsupported");
    let answer = f.call("mcp.oauth.logout", json!({"name": "nobody"})).await;
    assert!(answer["error"].is_object());
}

#[tokio::test]
async fn logout_forgets_the_sign_in_under_way() {
    let f = Fixture::new("logout-pending", Some(PUBLIC)).await;
    let (_, query) = f.sign_in("notion").await;
    f.call("mcp.oauth.logout", json!({"name": "notion"})).await;
    assert_eq!(status(&f.back(&query).await), 400);
    assert_eq!(f.provider.st.exchanges.load(Ordering::SeqCst), 0);
}
