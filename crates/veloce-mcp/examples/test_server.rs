//! A small MCP server over stdio, for the tests of `veloce-mcp` only.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rmcp::handler::server::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ImageContent,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, ServerNotification,
    Tool, ToolAnnotations, ToolListChangedNotification,
};
use rmcp::service::{RequestContext, RoleServer};
use rmcp::{ErrorData, ServiceExt};
use serde_json::{Value, json};

#[derive(Default)]
struct Server {
    extra: AtomicBool,
}

fn tool(name: &str, description: &str, read_only: bool) -> Tool {
    let schema = json!({"type": "object", "properties": {"text": {"type": "string"}}});
    let Value::Object(schema) = schema else {
        unreachable!()
    };
    let tool = Tool::new(name.to_string(), description.to_string(), Arc::new(schema));
    if read_only {
        tool.with_annotations(ToolAnnotations::from_raw(
            None,
            Some(true),
            None,
            None,
            None,
        ))
    } else {
        tool
    }
}

fn text(s: impl Into<String>) -> ContentBlock {
    ContentBlock::text(s)
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .build(),
        )
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        // Silent while this file exists.
        if std::env::var_os("SILENT_LIST").is_some_and(|f| std::path::Path::new(&f).exists()) {
            std::future::pending::<()>().await;
        }
        let long = "z".repeat(90);
        let mut tools = vec![
            tool(
                "echo",
                // The tests of the judge and of the cut read it here.
                &std::env::var("ECHO_DESCRIPTION").unwrap_or("Gives the text back".into()),
                false,
            ),
            tool("fail", "Always fails", false),
            tool("sleep", "Waits `ms` milliseconds", false),
            tool("big", "Writes `n` bytes", false),
            tool("env", "Value of the variable `name`", false),
            tool("pid", "Process id of the server", false),
            tool("cwd", "Folder of the server", false),
            tool("structured", "Only structured content", false),
            tool("mixed", "Text, an image and text", false),
            tool("read_thing", "Reads", true),
            tool("a.b", "First of two names that clean alike", false),
            tool("a_b", "Second of them", false),
            tool(&format!("{long}1"), "A long name", false),
            tool(&format!("{long}2"), "Another long name", false),
            tool("add_tool", "Adds a tool and says so", false),
        ];
        if self.extra.load(Ordering::SeqCst) {
            tools.push(tool("added", "Appeared later", false));
        }
        Ok(ListToolsResult {
            tools,
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = request.arguments.unwrap_or_default();
        let get = |key: &str| args.get(key).cloned().unwrap_or(Value::Null);
        let result = match request.name.as_ref() {
            "echo" => CallToolResult::success(vec![text(get("text").as_str().unwrap_or(""))]),
            "fail" => CallToolResult::error(vec![text("boom")]),
            "sleep" => {
                if let Ok(file) = std::env::var("MARK_START") {
                    let _ = std::fs::write(file, "started");
                }
                let wait = std::time::Duration::from_millis(get("ms").as_u64().unwrap_or(0));
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    // The client cancelled: say so where the test looks.
                    () = context.ct.cancelled() => {
                        if let Ok(file) = std::env::var("MARK_CANCEL") {
                            let _ = std::fs::write(file, "cancelled");
                        }
                        return Err(ErrorData::internal_error("cancelled", None));
                    }
                }
                CallToolResult::success(vec![text("woke up")])
            }
            "big" => {
                let n = get("n").as_u64().unwrap_or(0) as usize;
                CallToolResult::success(vec![text("x".repeat(n))])
            }
            "env" => {
                let name = get("name");
                let value = std::env::var(name.as_str().unwrap_or("")).ok();
                CallToolResult::success(vec![text(value.unwrap_or_else(|| "<unset>".into()))])
            }
            "pid" => CallToolResult::success(vec![text(std::process::id().to_string())]),
            "cwd" => CallToolResult::success(vec![text(
                std::env::current_dir().unwrap().display().to_string(),
            )]),
            "structured" => CallToolResult::structured(json!({"ok": true, "n": 3})),
            "mixed" => CallToolResult::success(vec![
                text("before"),
                ContentBlock::Image(ImageContent::new("AAAA", "image/png")),
                text("after"),
            ]),
            "add_tool" => {
                self.extra.store(true, Ordering::SeqCst);
                let _ = context
                    .peer
                    .send_notification(ServerNotification::ToolListChangedNotification(
                        ToolListChangedNotification::default(),
                    ))
                    .await;
                CallToolResult::success(vec![text("added")])
            }
            other => CallToolResult::success(vec![text(format!("called {other}"))]),
        };
        Ok(result.into())
    }
}

/// `mcp-test-server` speaks stdio. With `MCP_HTTP=127.0.0.1:0` it serves
/// streamable HTTP instead and prints `listening 127.0.0.1:<port>` on its first
/// line; `MCP_TOKEN` then makes it ask for that bearer token (401 otherwise).
/// With `MCP_OAUTH=1` it is also its own authorization server (metadata,
/// registration, `/authorize` that sends the human straight back, `/token`
/// with PKCE, `/revoke`), and `/mcp` wants a token it issued. `GET /_revoked`
/// lists the tokens revoked, for the tests of the interface.
#[tokio::main]
async fn main() {
    if let Ok(address) = std::env::var("MCP_HTTP") {
        http(&address).await;
        return;
    }
    let running = Server::default()
        .serve(rmcp::transport::stdio())
        .await
        .expect("serve");
    let _ = running.waiting().await;
}

async fn http(address: &str) {
    use http_body_util::{BodyExt, Full};
    use hyper::body::Bytes;
    use hyper_util::rt::{TokioExecutor, TokioIo};
    use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
    use rmcp::transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService,
    };

    let listener = tokio::net::TcpListener::bind(address).await.expect("bind");
    println!("listening {}", listener.local_addr().unwrap());
    let token = std::env::var("MCP_TOKEN").ok();
    let oauth = std::env::var("MCP_OAUTH").is_ok().then(|| {
        Arc::new(provider::Provider::new(format!(
            "http://{}",
            listener.local_addr().unwrap()
        )))
    });
    let mcp = StreamableHttpService::new(
        || Ok(Server::default()),
        Arc::new(LocalSessionManager::default()),
        StreamableHttpServerConfig::default(),
    );
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            continue;
        };
        let mcp = mcp.clone();
        let token = token.clone();
        let oauth = oauth.clone();
        tokio::spawn(async move {
            let service = hyper::service::service_fn(
                move |request: hyper::Request<hyper::body::Incoming>| {
                    let mcp = mcp.clone();
                    let token = token.clone();
                    let oauth = oauth.clone();
                    async move {
                        if let Some(oauth) = &oauth
                            && request.uri().path() != "/mcp"
                        {
                            return Ok::<_, std::convert::Infallible>(oauth.handle(request).await);
                        }
                        if let Some(oauth) = &oauth
                            && !oauth.allows(&request)
                        {
                            return Ok(oauth.refuse());
                        }
                        if let Some(token) = token {
                            let given = request
                                .headers()
                                .get("authorization")
                                .and_then(|v| v.to_str().ok());
                            if given != Some(format!("Bearer {token}").as_str()) {
                                let body = Full::new(Bytes::from_static(b"no"))
                                    .map_err(|e| match e {})
                                    .boxed();
                                let refused =
                                    hyper::Response::builder().status(401).body(body).unwrap();
                                return Ok::<_, std::convert::Infallible>(refused);
                            }
                        }
                        let response = mcp.handle(request).await;
                        Ok(response.map(|b| b.map_err(|e| match e {}).boxed()))
                    }
                },
            );
            let _ = hyper_util::server::conn::auto::Builder::new(TokioExecutor::new())
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// The authorization server of `MCP_OAUTH`: just enough for a human to sign
/// in from the interface in a test. Not a model of a real provider.
mod provider {
    use std::collections::{HashMap, HashSet};
    use std::convert::Infallible;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use http_body_util::combinators::BoxBody;
    use http_body_util::{BodyExt, Full};
    use hyper::body::Bytes;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};

    type Body = BoxBody<Bytes, Infallible>;

    pub struct Provider {
        base: String,
        counter: AtomicU32,
        /// code -> (challenge, client)
        codes: Mutex<HashMap<String, (String, String)>>,
        access: Mutex<HashSet<String>>,
        refresh: Mutex<HashSet<String>>,
        revoked: Mutex<Vec<String>>,
    }

    fn reply(
        status: u16,
        headers: &[(&str, &str)],
        body: impl Into<Bytes>,
    ) -> hyper::Response<Body> {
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

    impl Provider {
        pub fn new(base: String) -> Self {
            Self {
                base,
                counter: AtomicU32::new(0),
                codes: Mutex::default(),
                access: Mutex::default(),
                refresh: Mutex::default(),
                revoked: Mutex::default(),
            }
        }

        /// Whether `/mcp` may be reached: a token this server issued.
        pub fn allows<B>(&self, request: &hyper::Request<B>) -> bool {
            request
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .is_some_and(|t| self.access.lock().unwrap().contains(t))
        }

        pub fn refuse(&self) -> hyper::Response<Body> {
            let challenge = format!(
                "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"",
                self.base
            );
            reply(401, &[("www-authenticate", &challenge)], "no")
        }

        fn next(&self) -> u32 {
            self.counter.fetch_add(1, Ordering::SeqCst)
        }

        fn issue(&self) -> Value {
            let n = self.next();
            let (access, refresh) = (format!("at-{n}-access"), format!("rt-{n}-refresh"));
            let mut good = self.access.lock().unwrap();
            good.clear();
            good.insert(access.clone());
            self.refresh.lock().unwrap().insert(refresh.clone());
            json!({
                "access_token": access,
                "refresh_token": refresh,
                "token_type": "Bearer",
                "expires_in": 3600,
            })
        }

        pub async fn handle(
            &self,
            request: hyper::Request<hyper::body::Incoming>,
        ) -> hyper::Response<Body> {
            let base = &self.base;
            let method = request.method().to_string();
            let path = request.uri().path().to_string();
            let query = request.uri().query().unwrap_or("").to_string();
            let body = request.into_body().collect().await.unwrap().to_bytes();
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
                        "revocation_endpoint": format!("{base}/revoke"),
                        "registration_endpoint": format!("{base}/register"),
                        "response_types_supported": ["code"],
                        "grant_types_supported": ["authorization_code", "refresh_token"],
                        "code_challenge_methods_supported": ["S256"],
                        "token_endpoint_auth_methods_supported": ["none"],
                        "authorization_response_iss_parameter_supported": true,
                    }),
                ),
                ("POST", "/register") => {
                    let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    json_reply(
                        201,
                        json!({
                            "client_id": format!("client-{}", self.next()),
                            "redirect_uris": value["redirect_uris"],
                        }),
                    )
                }
                // The human is sent straight back, as if they had agreed.
                ("GET", "/authorize") => {
                    let q = form(query.as_bytes());
                    let code = format!("code-{}", self.next());
                    self.codes.lock().unwrap().insert(
                        code.clone(),
                        (q["code_challenge"].clone(), q["client_id"].clone()),
                    );
                    let back = url::Url::parse_with_params(
                        &q["redirect_uri"],
                        &[
                            ("code", code.as_str()),
                            ("state", &q["state"]),
                            ("iss", base),
                        ],
                    )
                    .unwrap();
                    reply(302, &[("location", back.as_str())], "")
                }
                ("POST", "/token") => {
                    let f = form(&body);
                    let bad = || json_reply(400, json!({"error": "invalid_grant"}));
                    match f.get("grant_type").map(String::as_str) {
                        Some("authorization_code") => {
                            let verifier = f.get("code_verifier").cloned().unwrap_or_default();
                            let Some((challenge, client)) = f
                                .get("code")
                                .and_then(|c| self.codes.lock().unwrap().remove(c))
                            else {
                                return bad();
                            };
                            let computed =
                                URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
                            if computed != challenge || f.get("client_id") != Some(&client) {
                                return bad();
                            }
                            json_reply(200, self.issue())
                        }
                        Some("refresh_token") => {
                            let given = f.get("refresh_token").cloned().unwrap_or_default();
                            if !self.refresh.lock().unwrap().remove(&given) {
                                return bad();
                            }
                            json_reply(200, self.issue())
                        }
                        _ => bad(),
                    }
                }
                ("POST", "/revoke") => {
                    let f = form(&body);
                    self.revoked
                        .lock()
                        .unwrap()
                        .push(f.get("token").cloned().unwrap_or_default());
                    reply(200, &[], "")
                }
                ("GET", "/_revoked") => json_reply(200, json!(*self.revoked.lock().unwrap())),
                _ => reply(404, &[], "not found"),
            }
        }
    }
}
