//! Sign-in by OAuth against a provider played in this process on 127.0.0.1:
//! discovery, registration, PKCE, the tokens file, refresh, 401 in the middle
//! of a call, revocation. No network outside the machine.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use veloce_mcp::{
    Manager, McpTool, OAuthSpec, OAuthState, Options, Pending, RECONNECT, Revocation, ServerSpec,
};
use veloce_policy::Checkpoints;
use veloce_tools::{Call, Context, Limits, Tool as _};

const REDIRECT: &str = "http://localhost:3000/api/mcp/oauth/callback";

type Body = BoxBody<Bytes, Infallible>;

// ---- the MCP server behind the token -------------------------------------

#[derive(Clone, Default)]
struct Ping;

impl ServerHandler for Ping {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, rmcp::ErrorData> {
        let Value::Object(schema) = json!({"type": "object"}) else {
            unreachable!()
        };
        Ok(ListToolsResult {
            tools: vec![Tool::new("ping", "Answers pong", Arc::new(schema))],
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, rmcp::ErrorData> {
        // The sign-in is good, but not for what is asked.
        if request.arguments.is_some_and(|a| a.contains_key("private")) {
            let why = "Unauthorized: no access to this project (401)";
            return Err(rmcp::ErrorData::invalid_request(why, None));
        }
        Ok(CallToolResult::success(vec![ContentBlock::text("pong")]).into())
    }
}

// ---- the provider --------------------------------------------------------

#[derive(Default)]
struct St {
    base: Mutex<String>,
    /// code -> (challenge, client)
    codes: Mutex<HashMap<String, (String, String)>>,
    access: Mutex<HashSet<String>>,
    refresh: Mutex<HashSet<String>>,
    /// Every code, token and verifier that went through, for the leak checks.
    secrets: Mutex<Vec<String>>,
    counter: AtomicU32,
    refreshes: AtomicU32,
    registrations: Mutex<Vec<Value>>,
    revoked: Mutex<Vec<(String, String)>>,
    revoke_status: AtomicU16,
    expires_in: AtomicU64,
    reject_refresh: AtomicBool,
    refresh_fails: AtomicBool,
    refresh_delay_ms: AtomicU64,
    no_refresh: AtomicBool,
    tamper: AtomicBool,
    no_registration: AtomicBool,
    log: Mutex<Vec<String>>,
    mcp_calls: AtomicU32,
}

struct Provider {
    st: Arc<St>,
    base: String,
    task: tokio::task::JoinHandle<()>,
}

fn reply(status: u16, headers: &[(&str, &str)], body: impl Into<Bytes>) -> hyper::Response<Body> {
    let mut builder = hyper::Response::builder().status(status);
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    builder
        .body(Full::new(body.into()).map_err(|e| match e {}).boxed())
        .unwrap()
}

fn json_reply(status: u16, value: Value) -> hyper::Response<Body> {
    reply(
        status,
        &[("content-type", "application/json")],
        value.to_string(),
    )
}

fn form(bytes: &[u8]) -> HashMap<String, String> {
    url::form_urlencoded::parse(bytes).into_owned().collect()
}

async fn serve(
    st: Arc<St>,
    mcp: StreamableHttpService<Ping, LocalSessionManager>,
    request: hyper::Request<hyper::body::Incoming>,
) -> hyper::Response<Body> {
    let base = st.base.lock().unwrap().clone();
    let method = request.method().to_string();
    let path = request.uri().path().to_string();
    let query = request.uri().query().unwrap_or("").to_string();
    st.log.lock().unwrap().push(format!("{method} {path}"));
    let bearer = request
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    if path == "/mcp" {
        let good = bearer.is_some_and(|t| st.access.lock().unwrap().contains(&t));
        if !good {
            let challenge =
                format!("Bearer resource_metadata=\"{base}/.well-known/oauth-protected-resource\"");
            return reply(401, &[("www-authenticate", &challenge)], "no");
        }
        st.mcp_calls.fetch_add(1, Ordering::SeqCst);
        return mcp
            .handle(request)
            .await
            .map(|b| b.map_err(|e| match e {}).boxed());
    }
    let body = request.into_body().collect().await.unwrap().to_bytes();
    match (method.as_str(), path.as_str()) {
        (_, p) if p.starts_with("/.well-known/oauth-protected-resource") => json_reply(
            200,
            json!({"resource": format!("{base}/mcp"), "authorization_servers": [base]}),
        ),
        (_, p) if p.starts_with("/.well-known/oauth-authorization-server") => {
            let mut meta = json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "revocation_endpoint": format!("{base}/revoke"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported": ["none"],
                "authorization_response_iss_parameter_supported": true,
            });
            if !st.no_registration.load(Ordering::SeqCst) {
                meta["registration_endpoint"] = json!(format!("{base}/register"));
            }
            json_reply(200, meta)
        }
        ("POST", "/register") => {
            let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let uris = value["redirect_uris"].clone();
            st.registrations.lock().unwrap().push(value);
            let n = st.counter.fetch_add(1, Ordering::SeqCst);
            json_reply(
                201,
                json!({"client_id": format!("client-{n}"), "redirect_uris": uris}),
            )
        }
        ("GET", "/authorize") => {
            let q = form(query.as_bytes());
            let n = st.counter.fetch_add(1, Ordering::SeqCst);
            let code = format!("code-{n}-{}", q["state"].len());
            let challenge = if st.tamper.load(Ordering::SeqCst) {
                "not-the-challenge-of-this-client".to_string()
            } else {
                q["code_challenge"].clone()
            };
            st.codes
                .lock()
                .unwrap()
                .insert(code.clone(), (challenge, q["client_id"].clone()));
            st.secrets.lock().unwrap().push(code.clone());
            let back = url::Url::parse_with_params(
                &q["redirect_uri"],
                &[
                    ("code", code.as_str()),
                    ("state", &q["state"]),
                    ("iss", &base),
                ],
            )
            .unwrap();
            reply(302, &[("location", back.as_str())], "")
        }
        ("POST", "/token") => token(&st, &form(&body)).await,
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

fn issue(st: &St) -> Value {
    let n = st.counter.fetch_add(1, Ordering::SeqCst);
    let (access, refresh) = (
        format!("at-{n}-secretaccess"),
        format!("rt-{n}-secretrefresh"),
    );
    // Only the newest access token is good: a refreshed token is really used.
    let mut good = st.access.lock().unwrap();
    good.clear();
    good.insert(access.clone());
    st.refresh.lock().unwrap().insert(refresh.clone());
    st.secrets
        .lock()
        .unwrap()
        .extend([access.clone(), refresh.clone()]);
    let mut tokens = json!({
        "access_token": access,
        "token_type": "Bearer",
        "expires_in": st.expires_in.load(Ordering::SeqCst),
    });
    if !st.no_refresh.load(Ordering::SeqCst) {
        tokens["refresh_token"] = json!(refresh);
    }
    tokens
}

async fn token(st: &St, f: &HashMap<String, String>) -> hyper::Response<Body> {
    let bad = |what: &str| json_reply(400, json!({"error": what}));
    match f.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let verifier = f.get("code_verifier").cloned().unwrap_or_default();
            st.secrets.lock().unwrap().push(verifier.clone());
            let Some((challenge, client)) = f
                .get("code")
                .and_then(|c| st.codes.lock().unwrap().remove(c))
            else {
                return bad("invalid_grant");
            };
            let computed = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            if computed != challenge || f.get("client_id") != Some(&client) {
                return bad("invalid_grant");
            }
            if !f.get("resource").is_some_and(|r| r.ends_with("/mcp")) {
                return bad("invalid_target");
            }
            json_reply(200, issue(st))
        }
        Some("refresh_token") => {
            let delay = st.refresh_delay_ms.load(Ordering::SeqCst);
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
            st.refreshes.fetch_add(1, Ordering::SeqCst);
            if st.refresh_fails.load(Ordering::SeqCst) {
                return reply(500, &[], "the provider is down");
            }
            let given = f.get("refresh_token").cloned().unwrap_or_default();
            if st.reject_refresh.load(Ordering::SeqCst)
                || !st.refresh.lock().unwrap().remove(&given)
            {
                return bad("invalid_grant");
            }
            json_reply(200, issue(st))
        }
        _ => bad("unsupported_grant_type"),
    }
}

impl Provider {
    async fn start() -> Self {
        let st = Arc::new(St::default());
        st.expires_in.store(3600, Ordering::SeqCst);
        st.revoke_status.store(200, Ordering::SeqCst);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        *st.base.lock().unwrap() = base.clone();
        let mcp = StreamableHttpService::new(
            || Ok(Ping),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default(),
        );
        let shared = st.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                let (st, mcp) = (shared.clone(), mcp.clone());
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request| {
                        let (st, mcp) = (st.clone(), mcp.clone());
                        async move { Ok::<_, Infallible>(serve(st, mcp, request).await) }
                    });
                    let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self { st, base, task }
    }

    fn spec(&self) -> ServerSpec {
        let mut spec = ServerSpec::http("notion", &format!("{}/mcp", self.base));
        spec.oauth = Some(OAuthSpec::default());
        spec
    }

    fn seen(&self, what: &str) -> usize {
        self.st
            .log
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains(what))
            .count()
    }
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// ---- helpers -------------------------------------------------------------

/// A private folder for the tokens, removed at the end.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "veloce-oauth-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn tokens(&self) -> PathBuf {
        self.0.join("mcp").join("oauth")
    }

    fn file(&self) -> PathBuf {
        self.tokens().join("notion.json")
    }

    fn manager(&self) -> Manager {
        Manager::new(Options::default(), |name| match name {
            "SECRET" => Some("the-client-secret".into()),
            _ => None,
        })
        .with_oauth_dir(self.tokens())
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What the human does: opens the address, signs in, the provider sends them
/// back with a `code`. Returns that return address.
async fn human(pending: &Pending) -> url::Url {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let answer = client.get(&pending.url).send().await.unwrap();
    assert_eq!(answer.status().as_u16(), 302);
    url::Url::parse(answer.headers()["location"].to_str().unwrap()).unwrap()
}

async fn finish(pending: Pending) -> Result<(), String> {
    let back = human(&pending).await;
    let get = |key: &str| {
        back.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    pending
        .finish(
            &get("code").unwrap(),
            &get("state").unwrap(),
            get("iss").as_deref(),
        )
        .await
}

async fn sign_in(m: &Manager, spec: &ServerSpec) {
    let pending = m.authorize(spec, REDIRECT).await.unwrap();
    finish(pending).await.unwrap();
}

fn context(dir: &Path) -> Context {
    Context {
        workspace: dir.to_path_buf(),
        private: dir.join(".veloce"),
        checkpoints: Checkpoints::new(dir, dir),
        limits: Limits::default(),
    }
}

fn dir() -> PathBuf {
    std::env::temp_dir()
}

async fn ping(tool: &McpTool) -> Result<String, String> {
    call(tool, json!({})).await
}

async fn call(tool: &McpTool, args: Value) -> Result<String, String> {
    tool.run(
        Call {
            args,
            turn: "t".into(),
        },
        context(&dir()),
    )
    .await
}

async fn tool_of(m: &Manager, spec: &ServerSpec) -> McpTool {
    let listing = m.tools(spec, &dir()).await.unwrap();
    listing
        .tools
        .into_iter()
        .find(|t| t.def().name == "mcp__notion__ping")
        .unwrap()
}

fn file_text(home: &Home) -> String {
    std::fs::read_to_string(home.file()).unwrap()
}

// ---- tests ---------------------------------------------------------------

#[tokio::test]
async fn discovery_registration_and_a_pkce_request() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let pending = m.authorize(&p.spec(), REDIRECT).await.unwrap();
    // 9728 then 8414, then the registration.
    assert!(p.seen("/.well-known/oauth-protected-resource") >= 1);
    assert!(p.seen("/.well-known/oauth-authorization-server") >= 1);
    assert_eq!(p.seen("POST /register"), 1);
    let registered = p.st.registrations.lock().unwrap()[0].clone();
    assert_eq!(registered["client_name"], "Veloce");
    assert_eq!(registered["redirect_uris"], json!([REDIRECT]));
    assert_eq!(registered["token_endpoint_auth_method"], "none");
    // The address for the human: S256, a state, the resource, our return address.
    let url = url::Url::parse(&pending.url).unwrap();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(url.path(), "/authorize");
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["client_id"], "client-0");
    assert_eq!(q["redirect_uri"], REDIRECT);
    assert_eq!(q["resource"], format!("{}/mcp", p.base));
    assert_eq!(q["state"], pending.state);
    assert!(q["state"].len() >= 16 && q["code_challenge"].len() >= 40);
    // Nothing is kept before the human has signed in.
    assert!(!home.file().exists());
    assert_eq!(m.oauth_state(&p.spec()), OAuthState::NotConnected);
}

#[tokio::test]
async fn the_code_is_exchanged_and_the_tokens_are_private() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&home.file()), 0o600);
    assert_eq!(mode(&home.tokens()), 0o700);
    let saved: Value = serde_json::from_str(&file_text(&home)).unwrap();
    assert_eq!(saved["url"], spec.url.clone().unwrap());
    assert_eq!(saved["redirect_uri"], REDIRECT);
    assert_eq!(saved["credentials"]["client_id"], "client-0");
    assert!(matches!(m.oauth_state(&spec), OAuthState::Connected { .. }));
    // And the tools work with that token.
    assert_eq!(ping(&tool_of(&m, &spec).await).await.unwrap(), "pong");
    // No temporary file left beside it.
    let names: Vec<_> = std::fs::read_dir(home.tokens())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("notion.json")]);
    m.shutdown().await;
}

#[tokio::test]
async fn a_wrong_verifier_or_a_wrong_issuer_gives_nothing() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    // The provider checks the verifier: a forged one is refused...
    let pending = m.authorize(&spec, REDIRECT).await.unwrap();
    let back = human(&pending).await;
    let code = back
        .query_pairs()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .into_owned();
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("grant_type", "authorization_code")
        .append_pair("code", &code)
        .append_pair("code_verifier", "a-verifier-nobody-sent-0123456789")
        .append_pair("client_id", "client-0")
        .append_pair("resource", &format!("{}/mcp", p.base))
        .finish();
    let direct = reqwest::Client::new()
        .post(format!("{}/token", p.base))
        .header("content-type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(direct.status().as_u16(), 400);
    // ...and the code is spent: the real exchange then fails too.
    let state = pending.state.clone();
    let error = pending
        .finish(&code, &state, Some(&p.base))
        .await
        .unwrap_err();
    assert!(error.contains("sign-in failed"), "{error}");
    assert!(!home.file().exists());

    // A provider that bound the code to another challenge: the verifier we hold does not fit.
    p.st.tamper.store(true, Ordering::SeqCst);
    let error = finish(m.authorize(&spec, REDIRECT).await.unwrap())
        .await
        .unwrap_err();
    assert!(error.contains("sign-in failed"), "{error}");
    assert!(!home.file().exists());
    p.st.tamper.store(false, Ordering::SeqCst);

    // A return that names another issuer (RFC 9207).
    let pending = m.authorize(&spec, REDIRECT).await.unwrap();
    let back = human(&pending).await;
    let code = back
        .query_pairs()
        .find(|(k, _)| k == "code")
        .unwrap()
        .1
        .into_owned();
    let error = pending
        .finish(
            &code,
            &back.query_pairs().find(|(k, _)| k == "state").unwrap().1,
            Some("http://evil.example"),
        )
        .await
        .unwrap_err();
    assert!(error.contains("sign-in failed"), "{error}");
    assert!(!home.file().exists());

    // A state that was never given.
    let pending = m.authorize(&spec, REDIRECT).await.unwrap();
    let error = pending
        .finish("whatever", "not-the-state", None)
        .await
        .unwrap_err();
    assert!(error.contains("sign-in failed"), "{error}");
    assert!(!home.file().exists());

    // The honest way still works afterwards.
    sign_in(&m, &spec).await;
    assert!(home.file().exists());
}

#[tokio::test]
async fn a_server_not_signed_in_stays_unavailable_and_nothing_is_tried() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(
        error.contains("not signed in") && error.contains("Settings"),
        "{error}"
    );
    assert_eq!(p.seen("/mcp"), 0);
    assert!(m.running().await.is_empty());
    // As soon as the human has signed in, no waiting for a retry delay.
    sign_in(&m, &spec).await;
    assert_eq!(ping(&tool_of(&m, &spec).await).await.unwrap(), "pong");
    m.shutdown().await;
}

#[tokio::test]
async fn a_token_about_to_expire_is_refreshed_before_the_call() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    p.st.expires_in.store(2, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 0);
    // The next tokens last.
    p.st.expires_in.store(3600, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    assert_eq!(ping(&tool).await.unwrap(), "pong");
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 1);
    // The new pair was written (the old one is dead at the provider).
    assert!(file_text(&home).contains("-secretrefresh"));
    assert_eq!(ping(&tool).await.unwrap(), "pong");
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 1);
    m.shutdown().await;
}

#[tokio::test]
async fn two_calls_at_once_make_one_refresh() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    p.st.expires_in.store(2, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    p.st.expires_in.store(3600, Ordering::SeqCst);
    p.st.refresh_delay_ms.store(400, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let (a, b, c) = tokio::join!(ping(&tool), ping(&tool), ping(&tool));
    assert_eq!(
        (a.unwrap(), b.unwrap(), c.unwrap()),
        ("pong".into(), "pong".into(), "pong".into())
    );
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 1);
    m.shutdown().await;
}

#[tokio::test]
async fn a_refused_refresh_asks_to_reconnect_and_keeps_the_client() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    p.st.expires_in.store(2, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    p.st.reject_refresh.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let error = ping(&tool).await.unwrap_err();
    assert!(
        error.contains(RECONNECT) && error.contains("Do not retry"),
        "{error}"
    );
    assert_eq!(m.oauth_state(&spec), OAuthState::Reconnect);
    // The tokens are gone from the file, the client stays.
    let saved: Value = serde_json::from_str(&file_text(&home)).unwrap();
    assert_eq!(saved["reconnect"], true);
    assert_eq!(saved["credentials"]["client_id"], "client-0");
    assert!(saved["credentials"]["token_response"].is_null());
    assert!(
        !file_text(&home).contains("secretaccess") && !file_text(&home).contains("secretrefresh")
    );
    // The next turn is not offered the tools, and nothing is sent to the server.
    let before = p.seen("/mcp");
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(
        error.contains("reconnect") && error.contains("Settings"),
        "{error}"
    );
    assert_eq!(p.seen("/mcp"), before);
    assert!(m.running().await.is_empty());
    // Signing in again reuses the registered client.
    p.st.reject_refresh.store(false, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    assert_eq!(p.seen("POST /register"), 1);
    assert!(matches!(m.oauth_state(&spec), OAuthState::Connected { .. }));
    assert_eq!(ping(&tool_of(&m, &spec).await).await.unwrap(), "pong");
    m.shutdown().await;
}

#[tokio::test]
async fn a_network_failure_during_refresh_keeps_the_tokens() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    p.st.expires_in.store(2, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    p.st.refresh_fails.store(true, Ordering::SeqCst);
    p.st.expires_in.store(3600, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    let error = ping(&tool).await.unwrap_err();
    assert!(!error.contains(RECONNECT), "{error}");
    assert!(matches!(m.oauth_state(&spec), OAuthState::Connected { .. }));
    // The provider is back: the next call refreshes and works.
    p.st.refresh_fails.store(false, Ordering::SeqCst);
    assert_eq!(ping(&tool).await.unwrap(), "pong");
    m.shutdown().await;
}

#[tokio::test]
async fn a_401_in_the_middle_of_a_call_refreshes_once_and_tries_again() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    // The server drops the token early (revoked, restarted): not expired for us.
    p.st.access.lock().unwrap().clear();
    assert_eq!(ping(&tool).await.unwrap(), "pong");
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 1);
    m.shutdown().await;
}

#[tokio::test]
async fn a_401_that_a_refresh_cannot_cure_asks_to_reconnect() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    p.st.access.lock().unwrap().clear();
    p.st.reject_refresh.store(true, Ordering::SeqCst);
    let error = ping(&tool).await.unwrap_err();
    assert!(error.contains(RECONNECT), "{error}");
    // One refresh, no second try.
    assert_eq!(p.st.refreshes.load(Ordering::SeqCst), 1);
    assert_eq!(m.oauth_state(&spec), OAuthState::Reconnect);
    assert!(m.running().await.is_empty());
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(error.contains("reconnect"), "{error}");
}

#[tokio::test]
async fn an_answer_that_speaks_of_access_does_not_sign_out() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    let error = call(&tool, json!({"private": true})).await.unwrap_err();
    // The model reads what the server said.
    assert!(error.contains("no access to this project"), "{error}");
    assert!(matches!(m.oauth_state(&spec), OAuthState::Connected { .. }));
    assert!(!m.running().await.is_empty());
    assert_eq!(ping(&tool).await.unwrap(), "pong");
    m.shutdown().await;
}

#[tokio::test]
async fn a_sign_in_lost_between_two_turns_asks_to_reconnect() {
    let p = Provider::start().await;
    p.st.no_refresh.store(true, Ordering::SeqCst);
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    tool_of(&m, &spec).await;
    p.st.access.lock().unwrap().clear();
    // The next turn starts by listing the tools.
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(error.contains(RECONNECT), "{error}");
    assert_eq!(m.oauth_state(&spec), OAuthState::Reconnect);
    assert!(m.running().await.is_empty());
}

#[tokio::test]
async fn another_address_means_other_tokens() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let mut moved = spec.clone();
    moved.url = Some(format!("{}/other", p.base));
    assert_eq!(m.oauth_state(&moved), OAuthState::Reconnect);
    let error = m.tools(&moved, &dir()).await.err().unwrap();
    assert!(error.contains("reconnect"), "{error}");
    // The tokens of the first address were not touched.
    assert!(matches!(m.oauth_state(&spec), OAuthState::Connected { .. }));
}

#[tokio::test]
async fn a_server_without_registration_needs_a_client_id() {
    let p = Provider::start().await;
    p.st.no_registration.store(true, Ordering::SeqCst);
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    let error = m.authorize(&spec, REDIRECT).await.err().unwrap();
    assert!(error.contains("client_id"), "{error}");
    // With one given there is no registration at all.
    let mut given = spec.clone();
    given.oauth = Some(OAuthSpec {
        client_id: Some("mine".into()),
        ..Default::default()
    });
    let pending = m.authorize(&given, REDIRECT).await.unwrap();
    assert!(pending.url.contains("client_id=mine"));
    assert_eq!(p.seen("POST /register"), 0);
    // A secret without a client id is a mistake.
    let mut lonely = spec.clone();
    lonely.oauth = Some(OAuthSpec {
        client_secret_env: Some("SECRET".into()),
        ..Default::default()
    });
    assert!(m.authorize(&lonely, REDIRECT).await.is_err());
    // A variable that is not set is named.
    let mut unset = given.clone();
    unset.oauth.as_mut().unwrap().client_secret_env = Some("NOPE".into());
    let error = m.authorize(&unset, REDIRECT).await.err().unwrap();
    assert!(error.contains("NOPE"), "{error}");
}

#[tokio::test]
async fn http_is_refused_for_a_provider_on_another_machine() {
    let home = Home::new();
    let m = home.manager();
    let mut spec = ServerSpec::http("notion", "http://mcp.example.com/mcp");
    spec.oauth = Some(OAuthSpec::default());
    assert!(m.authorize(&spec, REDIRECT).await.is_err());
    let p = Provider::start().await;
    let error = m
        .authorize(&p.spec(), "http://example.com/callback")
        .await
        .err()
        .unwrap();
    assert!(error.contains("return address"), "{error}");
}

#[tokio::test]
async fn signing_out_revokes_both_tokens_then_deletes_the_file() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    let _ = tool_of(&m, &spec).await;
    assert_eq!(m.running().await.len(), 1);
    assert_eq!(m.logout(&spec).await, Revocation::Done);
    let revoked = p.st.revoked.lock().unwrap().clone();
    assert_eq!(revoked.len(), 2);
    assert_eq!(revoked[0].1, "refresh_token");
    assert!(revoked[0].0.contains("secretrefresh"));
    assert_eq!(revoked[1].1, "access_token");
    assert!(!home.file().exists());
    assert!(m.running().await.is_empty());
    assert_eq!(m.oauth_state(&spec), OAuthState::NotConnected);
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(error.contains("not signed in"), "{error}");
}

#[tokio::test]
async fn the_file_goes_even_if_the_revocation_fails() {
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    sign_in(&m, &spec).await;
    p.st.revoke_status.store(500, Ordering::SeqCst);
    let outcome = m.logout(&spec).await;
    match &outcome {
        Revocation::Failed(why) => assert!(why.contains("500"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(!home.file().exists());
    // A provider that cannot be reached: the same.
    sign_in(&m, &spec).await;
    drop(p);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(matches!(m.logout(&spec).await, Revocation::Failed(_)));
    assert!(!home.file().exists());
    // Signing out when nothing is signed in is harmless.
    assert_eq!(m.logout(&spec).await, Revocation::Unsupported);
}

// ---- no token in what is written ----------------------------------------

/// Collects every event of `tracing`, at any level.
struct Capture(Arc<Mutex<Vec<(tracing::Level, String)>>>);

struct Visit<'a>(&'a mut String);

impl tracing::field::Visit for Visit<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write;
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut text = String::new();
        event.record(&mut Visit(&mut text));
        self.0
            .lock()
            .unwrap()
            .push((*event.metadata().level(), text));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn no_token_in_the_errors_nor_in_the_logs() {
    let events = Arc::new(Mutex::new(Vec::new()));
    // For the whole process: a scoped one misses the events of call sites that
    // another test (without a listener) has already seen. The other tests then
    // also write here; they hold other tokens, which only makes the check wider.
    tracing::subscriber::set_global_default(Capture(events.clone())).unwrap();
    let p = Provider::start().await;
    let home = Home::new();
    let m = home.manager();
    let spec = p.spec();
    let mut shown: Vec<String> = Vec::new();

    shown.push(m.tools(&spec, &dir()).await.err().unwrap());
    p.st.expires_in.store(2, Ordering::SeqCst);
    sign_in(&m, &spec).await;
    let tool = tool_of(&m, &spec).await;
    p.st.expires_in.store(3600, Ordering::SeqCst);
    // A provider that fails while refreshing.
    p.st.refresh_fails.store(true, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(2300)).await;
    shown.push(ping(&tool).await.unwrap_err());
    p.st.refresh_fails.store(false, Ordering::SeqCst);
    // A refresh that works, a 401 cured, a 401 not cured.
    shown.push(ping(&tool).await.unwrap());
    p.st.access.lock().unwrap().clear();
    shown.push(ping(&tool).await.unwrap());
    p.st.access.lock().unwrap().clear();
    p.st.reject_refresh.store(true, Ordering::SeqCst);
    shown.push(ping(&tool).await.unwrap_err());
    shown.push(m.tools(&spec, &dir()).await.err().unwrap());
    // Bad sign-ins.
    let pending = m.authorize(&spec, REDIRECT).await.unwrap();
    shown.push(
        pending
            .finish("a-wrong-code", "a-wrong-state", None)
            .await
            .unwrap_err(),
    );
    m.shutdown().await;

    let secrets = p.st.secrets.lock().unwrap().clone();
    assert!(secrets.len() >= 6);
    for secret in &secrets {
        for text in &shown {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
    // Neither the tokens nor the verifier, at any level of log.
    let events = events.lock().unwrap();
    // The capture works: the library does write logs.
    assert!(events.len() >= 5, "{} events", events.len());
    for secret in secrets.iter().filter(|s| !s.starts_with("code-")) {
        for (level, text) in events.iter() {
            assert!(
                !text.contains(secret.as_str()),
                "{secret} in a {level} log: {text}"
            );
        }
    }
    // The code is single-use; the library writes it at DEBUG only (nothing
    // listens to that in Veloce). From INFO up it must not appear.
    for secret in secrets.iter().filter(|s| s.starts_with("code-")) {
        for (level, text) in events.iter().filter(|(l, _)| *l <= tracing::Level::INFO) {
            assert!(
                !text.contains(secret.as_str()),
                "{secret} in a {level} log: {text}"
            );
        }
    }
}
