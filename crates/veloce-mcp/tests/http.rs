//! Tests of the streamable HTTP client against `examples/test_server.rs`
//! serving on 127.0.0.1 (no outside network).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use veloce_mcp::{Manager, McpTool, Options, ServerSpec, check_url};
use veloce_policy::Checkpoints;
use veloce_tools::{Call, Context, Limits, Tool};

const TOKEN: &str = "tok-4f9a1c7e-very-secret";

fn example() -> PathBuf {
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    path.push("examples/mcp-test-server");
    assert!(path.exists(), "build the examples first: {path:?}");
    path
}

/// The test server over HTTP, killed at the end.
struct Http {
    child: Child,
    url: String,
}

impl Http {
    fn start(token: Option<&str>, description: Option<&str>) -> Self {
        let mut command = Command::new(example());
        command
            .env_clear()
            .env("MCP_HTTP", "127.0.0.1:0")
            .stdout(Stdio::piped());
        if let Some(token) = token {
            command.env("MCP_TOKEN", token);
        }
        if let Some(text) = description {
            command.env("ECHO_DESCRIPTION", text);
        }
        let mut child = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let address = line
            .trim()
            .strip_prefix("listening ")
            .expect(&line)
            .to_string();
        Self {
            child,
            url: format!("http://{address}/mcp"),
        }
    }

    fn spec(&self, bearer_env: Option<&str>) -> ServerSpec {
        let mut spec = ServerSpec::http("web", &self.url);
        spec.bearer_env = bearer_env.map(Into::into);
        spec
    }
}

impl Drop for Http {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn manager() -> Manager {
    Manager::new(Options::default(), |name| match name {
        "GOOD" => Some(TOKEN.into()),
        "BAD" => Some("not-the-token-at-all".into()),
        "BLANK" => Some("  ".into()),
        _ => None,
    })
}

fn context(dir: &Path) -> Context {
    Context {
        workspace: dir.to_path_buf(),
        private: dir.join(".veloce"),
        checkpoints: Checkpoints::new(dir, dir),
        limits: Limits::default(),
    }
}

fn find<'a>(tools: &'a [McpTool], name: &str) -> &'a McpTool {
    tools
        .iter()
        .find(|t| t.def().name == name)
        .unwrap_or_else(|| panic!("no tool {name}"))
}

async fn call(tool: &McpTool, args: Value) -> Result<String, String> {
    let dir = std::env::temp_dir();
    tool.run(
        Call {
            args,
            turn: "t".into(),
        },
        context(&dir),
    )
    .await
}

fn dir() -> PathBuf {
    std::env::temp_dir()
}

#[tokio::test]
async fn lists_and_calls_without_a_token() {
    let server = Http::start(None, None);
    let m = manager();
    let listing = m.tools(&server.spec(None), &dir()).await.unwrap();
    let echo = find(&listing.tools, "mcp__web__echo");
    assert_eq!(echo.def().description, "Gives the text back");
    assert_eq!(call(echo, json!({"text": "hi"})).await.unwrap(), "hi");
    assert_eq!(
        call(find(&listing.tools, "mcp__web__fail"), json!({}))
            .await
            .unwrap_err(),
        "boom"
    );
    // One client per server, not per folder.
    m.tools(&server.spec(None), Path::new("/var/tmp"))
        .await
        .unwrap();
    assert_eq!(m.running().await.len(), 1);
    m.shutdown().await;
    assert!(m.running().await.is_empty());
}

#[tokio::test]
async fn the_right_token_is_accepted() {
    let server = Http::start(Some(TOKEN), None);
    let m = manager();
    let listing = m.tools(&server.spec(Some("GOOD")), &dir()).await.unwrap();
    let echo = find(&listing.tools, "mcp__web__echo");
    assert_eq!(call(echo, json!({"text": "ok"})).await.unwrap(), "ok");
    m.shutdown().await;
}

#[tokio::test]
async fn a_missing_or_wrong_token_is_a_clear_401_without_the_token() {
    let server = Http::start(Some(TOKEN), None);
    let m = manager();
    // No `bearer_env` at all.
    let error = m.tools(&server.spec(None), &dir()).await.err().unwrap();
    assert!(
        error.contains("401") && error.contains("bearer_env"),
        "{error}"
    );
    // A token the server refuses.
    let error = m
        .tools(&server.spec(Some("BAD")), &dir())
        .await
        .err()
        .unwrap();
    assert!(error.contains("401") && error.contains("BAD"), "{error}");
    // Neither the right token nor the wrong one is anywhere in what is shown.
    for text in [&error, &format!("{error:?}")] {
        assert!(
            !text.contains(TOKEN) && !text.contains("not-the-token-at-all"),
            "{text}"
        );
    }
    assert!(m.running().await.is_empty());
    m.shutdown().await;
}

#[tokio::test]
async fn a_variable_that_is_empty_or_unset_is_named() {
    let server = Http::start(Some(TOKEN), None);
    let m = manager();
    for name in ["UNSET", "BLANK"] {
        let error = m
            .tools(&server.spec(Some(name)), &dir())
            .await
            .err()
            .unwrap();
        assert!(error.contains(name) && error.contains("not set"), "{error}");
    }
}

#[test]
fn http_is_only_for_this_machine() {
    for ok in [
        "https://mcp.example.com/mcp",
        "http://localhost:8080/mcp",
        "http://LOCALHOST/mcp",
        "http://127.0.0.1:9/mcp",
        "http://[::1]:9/mcp",
    ] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in [
        "http://mcp.example.com/mcp",
        "http://localhost.evil.com/mcp",
        "http://127.0.0.1.evil.com/mcp",
        "http://192.168.1.5/mcp",
        "ftp://localhost/mcp",
        "localhost:8080",
        "javascript:alert(1)",
    ] {
        assert!(check_url(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn a_remote_http_address_is_refused_before_any_connection() {
    let m = manager();
    let spec = ServerSpec::http("web", "http://mcp.example.com/mcp");
    let error = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(
        error.contains("http is only accepted for localhost"),
        "{error}"
    );
    assert!(m.running().await.is_empty());
}

#[tokio::test]
async fn a_slow_call_times_out_and_the_server_survives() {
    let server = Http::start(None, None);
    let m = manager();
    let mut spec = server.spec(None);
    spec.timeout = Duration::from_millis(300);
    let listing = m.tools(&spec, &dir()).await.unwrap();
    let error = call(find(&listing.tools, "mcp__web__sleep"), json!({"ms": 5000}))
        .await
        .unwrap_err();
    assert!(error.contains("no answer"), "{error}");
    let echo = find(&listing.tools, "mcp__web__echo");
    assert_eq!(call(echo, json!({"text": "again"})).await.unwrap(), "again");
    m.shutdown().await;
}

#[tokio::test]
async fn a_long_output_is_cut() {
    let server = Http::start(None, None);
    let m = manager();
    let mut spec = server.spec(None);
    spec.max_output = 1_000;
    let listing = m.tools(&spec, &dir()).await.unwrap();
    let out = call(find(&listing.tools, "mcp__web__big"), json!({"n": 50_000}))
        .await
        .unwrap();
    assert!(out.len() < 2_000 && out.contains('x'), "{}", out.len());
    assert!(out.len() < 50_000);
    m.shutdown().await;
}

#[tokio::test]
async fn a_server_that_is_gone_fails_fast_and_is_not_retried_at_once() {
    let server = Http::start(None, None);
    let spec = server.spec(None);
    drop(server);
    let m = manager();
    let first = m.tools(&spec, &dir()).await.err().unwrap();
    assert!(first.contains("unavailable"), "{first}");
    // Same answer without trying again within the minute.
    assert_eq!(m.tools(&spec, &dir()).await.err().unwrap(), first);
}

#[tokio::test]
async fn descriptions_are_cut_to_1000_characters() {
    let long = format!("{}é", "d".repeat(1_500));
    let server = Http::start(None, Some(&long));
    let m = manager();
    let listing = m.tools(&server.spec(None), &dir()).await.unwrap();
    let description = find(&listing.tools, "mcp__web__echo").def().description;
    assert_eq!(description.chars().count(), 1_000, "{}", description.len());
    // A short one is left alone.
    assert_eq!(
        find(&listing.tools, "mcp__web__fail").def().description,
        "Always fails"
    );
    m.shutdown().await;
}
