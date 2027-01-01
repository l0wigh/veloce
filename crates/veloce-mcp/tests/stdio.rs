//! Tests of the stdio client against `examples/test_server.rs`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use veloce_mcp::{Manager, McpTool, NAME_MAX, Options, ServerSpec};
use veloce_policy::{Access, Checkpoints};
use veloce_tools::{Call, Context, Limits, Tool};

fn example(name: &str) -> PathBuf {
    // target/debug/deps/<test> -> target/debug/examples/<name>
    let mut path = std::env::current_exe().unwrap();
    path.pop();
    path.pop();
    path.push("examples");
    path.push(name);
    assert!(path.exists(), "build the examples first: {path:?}");
    path
}

fn server() -> String {
    example("mcp-test-server").display().to_string()
}

fn spec() -> ServerSpec {
    ServerSpec::new("srv", &server())
}

fn manager() -> Manager {
    Manager::new(Options::default(), |name| match name {
        "SECRET" => Some("s3cret".into()),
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

fn dir() -> tempdir::Dir {
    tempdir::Dir::new()
}

/// A folder in `$TMPDIR`, removed at the end.
mod tempdir {
    use std::path::{Path, PathBuf};
    pub struct Dir(PathBuf);
    impl Dir {
        pub fn new() -> Self {
            static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("veloce-mcp-test-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Dir(path.canonicalize().unwrap())
        }
        pub fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn find<'a>(tools: &'a [McpTool], name: &str) -> &'a McpTool {
    tools
        .iter()
        .find(|t| t.def().name == name)
        .unwrap_or_else(|| panic!("no tool {name}"))
}

async fn call(tool: &McpTool, dir: &Path, args: Value) -> Result<String, String> {
    tool.run(
        Call {
            args,
            turn: "t".into(),
        },
        context(dir),
    )
    .await
}

async fn gone(pid: u32) -> bool {
    for _ in 0..100 {
        if unsafe { libc::kill(pid as i32, 0) } != 0 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn starts_lists_and_calls() {
    let d = dir();
    let m = manager();
    assert!(m.running().await.is_empty(), "nothing starts before a need");
    let listing = m.tools(&spec(), d.path()).await.unwrap();
    assert_eq!(m.running().await.len(), 1);
    let echo = find(&listing.tools, "mcp__srv__echo");
    assert_eq!(echo.def().description, "Gives the text back");
    assert_eq!(echo.def().schema["type"], "object");
    assert_eq!(echo.original(), "echo");
    assert_eq!(
        echo.access(&json!({}), &context(d.path())).unwrap(),
        Access::External {
            server: "srv".into(),
            tool: "echo".into()
        }
    );
    assert_eq!(
        call(echo, d.path(), json!({"text": "hello"})).await,
        Ok("hello".into())
    );
    // The server works in the folder asked for.
    let cwd = call(find(&listing.tools, "mcp__srv__cwd"), d.path(), json!({}))
        .await
        .unwrap();
    assert_eq!(PathBuf::from(cwd).canonicalize().unwrap(), d.path());
    m.shutdown().await;
    assert!(m.running().await.is_empty());
}

#[tokio::test]
async fn read_only_hint_is_exposed() {
    let d = dir();
    let m = manager();
    let l = m.tools(&spec(), d.path()).await.unwrap();
    assert!(find(&l.tools, "mcp__srv__read_thing").read_only());
    assert!(!find(&l.tools, "mcp__srv__echo").read_only());
    m.shutdown().await;
}

#[tokio::test]
async fn tool_error_is_an_error() {
    let d = dir();
    let m = manager();
    let l = m.tools(&spec(), d.path()).await.unwrap();
    assert_eq!(
        call(find(&l.tools, "mcp__srv__fail"), d.path(), json!({})).await,
        Err("boom".into())
    );
    // The server still answers afterwards.
    assert!(
        call(find(&l.tools, "mcp__srv__echo"), d.path(), json!({}))
            .await
            .is_ok()
    );
    m.shutdown().await;
}

#[tokio::test]
async fn slow_call_times_out_and_server_survives() {
    let d = dir();
    let m = manager();
    let mut s = spec();
    s.timeout = Duration::from_millis(300);
    let l = m.tools(&s, d.path()).await.unwrap();
    let started = std::time::Instant::now();
    let err = call(
        find(&l.tools, "mcp__srv__sleep"),
        d.path(),
        json!({"ms": 20_000}),
    )
    .await
    .unwrap_err();
    assert!(err.contains("no answer"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(
        call(
            find(&l.tools, "mcp__srv__echo"),
            d.path(),
            json!({"text": "again"})
        )
        .await,
        Ok("again".into())
    );
    m.shutdown().await;
}

#[tokio::test]
async fn long_output_is_cut() {
    let d = dir();
    let m = manager();
    let mut s = spec();
    s.max_output = 100;
    let l = m.tools(&s, d.path()).await.unwrap();
    let out = call(
        find(&l.tools, "mcp__srv__big"),
        d.path(),
        json!({"n": 5000}),
    )
    .await
    .unwrap();
    assert!(out.len() < 400, "{} bytes", out.len());
    assert!(out.starts_with("xxxx"));
    m.shutdown().await;
}

#[tokio::test]
async fn structured_and_non_text_content() {
    let d = dir();
    let m = manager();
    let l = m.tools(&spec(), d.path()).await.unwrap();
    let structured = call(find(&l.tools, "mcp__srv__structured"), d.path(), json!({}))
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&structured).unwrap(),
        json!({"ok": true, "n": 3})
    );
    let mixed = call(find(&l.tools, "mcp__srv__mixed"), d.path(), json!({}))
        .await
        .unwrap();
    assert_eq!(mixed, "before\n[image omise]\nafter");
    m.shutdown().await;
}

#[tokio::test]
async fn long_names_and_collisions() {
    let d = dir();
    let m = manager();
    let l = m.tools(&spec(), d.path()).await.unwrap();
    let names: Vec<String> = l.tools.iter().map(|t| t.def().name).collect();
    assert!(names.iter().all(|n| n.len() <= NAME_MAX), "{names:?}");
    let unique: std::collections::HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    // The two long names begin alike and both stay, with a hash at the end.
    let long: Vec<_> = l
        .tools
        .iter()
        .filter(|t| t.original().starts_with("zzzz"))
        .collect();
    assert_eq!(long.len(), 2);
    assert!(long.iter().all(|t| t.def().name.len() == NAME_MAX));
    // `a.b` and `a_b` clean to the same name: the first stays, the other is
    // set aside and reported.
    assert!(names.contains(&"mcp__srv__a_b".to_string()));
    assert!(l.tools.iter().any(|t| t.original() == "a.b"));
    assert!(!l.tools.iter().any(|t| t.original() == "a_b"));
    assert_eq!(l.warnings.len(), 1, "{:?}", l.warnings);
    assert!(l.warnings[0].contains("a_b"), "{:?}", l.warnings);
    // A tool whose name was cleaned is still called by the name the server gave.
    assert_eq!(
        call(find(&l.tools, "mcp__srv__a_b"), d.path(), json!({})).await,
        Ok("called a.b".into())
    );
    m.shutdown().await;
}

#[tokio::test]
async fn allow_and_deny_filters() {
    let d = dir();
    let m = manager();
    let mut s = spec();
    s.allow_tools = vec!["echo".into(), "fail".into(), "read_*".into()];
    s.deny_tools = vec!["fail".into()];
    let l = m.tools(&s, d.path()).await.unwrap();
    let mut originals: Vec<&str> = l.tools.iter().map(|t| t.original()).collect();
    originals.sort();
    assert_eq!(originals, ["echo", "read_thing"]);
    // Deny alone.
    let mut s = spec();
    s.deny_tools = vec!["*".into()];
    assert!(m.tools(&s, d.path()).await.unwrap().tools.is_empty());
    m.shutdown().await;
}

#[tokio::test]
async fn environment_is_cleared() {
    let d = dir();
    let m = manager();
    let mut s = spec();
    s.env.insert("PLAIN".into(), "visible".into());
    s.env_from = vec!["SECRET".into(), "ABSENT".into()];
    let l = m.tools(&s, d.path()).await.unwrap();
    let env = find(&l.tools, "mcp__srv__env");
    let get = |name: &'static str| {
        let d = d.path().to_path_buf();
        async move { call(env, &d, json!({"name": name})).await.unwrap() }
    };
    assert_eq!(get("PLAIN").await, "visible");
    assert_eq!(get("SECRET").await, "s3cret");
    assert_eq!(get("ABSENT").await, "<unset>");
    // What Veloce itself has is not passed on.
    assert!(std::env::var("PATH").is_ok());
    assert_eq!(get("PATH").await, "<unset>");
    assert_eq!(get("HOME").await, "<unset>");
    m.shutdown().await;
}

async fn pid_of(l: &veloce_mcp::Listing, d: &Path) -> String {
    call(find(&l.tools, "mcp__srv__pid"), d, json!({}))
        .await
        .unwrap()
}

#[tokio::test]
async fn one_process_per_server_and_folder() {
    let (a, b) = (dir(), dir());
    let m = manager();
    let s = spec();
    let la = m.tools(&s, a.path()).await.unwrap();
    let again = m.tools(&s, a.path()).await.unwrap();
    let lb = m.tools(&s, b.path()).await.unwrap();
    let (pa, pa2, pb) = (
        pid_of(&la, a.path()).await,
        pid_of(&again, a.path()).await,
        pid_of(&lb, b.path()).await,
    );
    assert_eq!(pa, pa2);
    assert_ne!(pa, pb);
    assert_eq!(m.running().await.len(), 2);
    // Two concurrent first calls share the one start.
    let c = dir();
    let (x, y) = tokio::join!(m.tools(&s, c.path()), m.tools(&s, c.path()));
    x.unwrap();
    y.unwrap();
    assert_eq!(m.pids().await.len(), 3);
    m.shutdown().await;
}

/// Its tools are read at the start of every turn, which would never begin.
#[tokio::test]
async fn a_server_that_never_lists_its_tools_is_given_up() {
    let d = dir();
    let m = manager();
    let mut s = spec();
    s.env.insert("SILENT_LIST".into(), "/".into());
    s.timeout = Duration::from_millis(300);
    let listed = tokio::time::timeout(Duration::from_secs(20), m.tools(&s, d.path()));
    let error = listed.await.expect("still waiting").err().unwrap();
    assert!(error.starts_with("srv: no list of tools"), "{error}");
    m.shutdown().await;
}

/// Once frozen, it is stopped: the next turns do not wait for it again, and it
/// is started anew later. Busy for somebody else, it is left alone.
#[tokio::test]
async fn a_frozen_server_is_stopped_unless_it_works_for_somebody() {
    let d = dir();
    let options = Options {
        retry_after: Duration::from_secs(2),
        ..Options::default()
    };
    let m = Manager::new(options, |_| None);
    let frozen = d.path().join("frozen");
    let mut s = spec();
    let path = frozen.display().to_string();
    s.env.insert("SILENT_LIST".into(), path);
    s.timeout = Duration::from_secs(1);
    let l = m.tools(&s, d.path()).await.unwrap();
    let pid = m.pids().await[0];
    std::fs::write(&frozen, "").unwrap();

    // The call outlasts the wait for the list.
    let sleep = find(&l.tools, "mcp__srv__sleep");
    let (called, listed) = tokio::join!(call(sleep, d.path(), json!({"ms": 800})), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let busy = call(sleep, d.path(), json!({"ms": 900}));
        let late = async {
            tokio::time::sleep(Duration::from_millis(600)).await;
            call(sleep, d.path(), json!({"ms": 900})).await
        };
        tokio::join!(m.tools(&s, d.path()), busy, late)
    });
    assert!(called.is_ok(), "{called:?}");
    assert!(listed.0.is_err());
    assert!(listed.2.is_ok(), "{:?}", listed.2);
    assert_eq!(m.pids().await, [pid], "stopped under a call");

    let error = m.tools(&s, d.path()).await.err().unwrap();
    assert!(m.pids().await.is_empty(), "still there");
    let asked = std::time::Instant::now();
    assert_eq!(m.tools(&s, d.path()).await.err().unwrap(), error);
    assert!(asked.elapsed() < Duration::from_millis(500), "waited again");
    assert!(gone(pid).await);

    std::fs::remove_file(&frozen).unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(m.tools(&s, d.path()).await.is_ok());
    m.shutdown().await;
}

#[tokio::test]
async fn idle_server_is_stopped_and_restarts() {
    let d = dir();
    let m = Manager::new(
        Options {
            idle: Duration::from_millis(300),
            ..Options::default()
        },
        |_| None,
    );
    let l = m.tools(&spec(), d.path()).await.unwrap();
    let first = m.pids().await[0];
    for _ in 0..100 {
        if m.running().await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(m.running().await.is_empty(), "still running after idle");
    assert!(gone(first).await, "process {first} left");
    // The next call starts it again.
    let out = call(
        find(&l.tools, "mcp__srv__echo"),
        d.path(),
        json!({"text": "back"}),
    )
    .await;
    assert_eq!(out, Ok("back".into()));
    assert_eq!(m.running().await.len(), 1);
    m.shutdown().await;
}

#[tokio::test]
async fn failed_starts_are_explained() {
    let d = dir();
    let m = manager();
    let missing = ServerSpec::new("nope", "/nonexistent/server");
    let err = m.tools(&missing, d.path()).await.err().unwrap();
    assert!(err.contains("unavailable") && err.contains("nope"), "{err}");

    // Exits at once, saying why on stderr.
    let mut sad = ServerSpec::new("sad", "/bin/sh");
    sad.args = vec!["-c".into(), "echo bad config >&2; exit 3".into()];
    let err = m.tools(&sad, d.path()).await.err().unwrap();
    assert!(err.contains("bad config"), "{err}");

    // Never answers: stopped after the delay, and the process is not left.
    let m = Manager::new(
        Options {
            start_timeout: Duration::from_millis(500),
            ..Options::default()
        },
        |_| None,
    );
    let mut mute = ServerSpec::new("mute", "/bin/sleep");
    mute.args = vec!["30".into()];
    let err = m.tools(&mute, d.path()).await.err().unwrap();
    assert!(err.contains("no answer"), "{err}");
    // Same configuration: no new attempt right away, same message.
    let again = m.tools(&mute, d.path()).await.err().unwrap();
    assert_eq!(err, again);
}

#[tokio::test]
async fn shutdown_leaves_no_process() {
    let d = dir();
    let m = manager();
    let l = m.tools(&spec(), d.path()).await.unwrap();
    call(find(&l.tools, "mcp__srv__echo"), d.path(), json!({}))
        .await
        .unwrap();
    let pids = m.pids().await;
    assert_eq!(pids.len(), 1);
    m.shutdown().await;
    assert!(gone(pids[0]).await, "server {} still alive", pids[0]);
}

#[tokio::test]
async fn dropping_the_manager_kills_the_server() {
    let d = dir();
    let m = manager();
    m.tools(&spec(), d.path()).await.unwrap();
    let pid = m.pids().await[0];
    drop(m);
    assert!(gone(pid).await, "server {pid} still alive");
}

/// The parent of the server is killed by SIGKILL: nothing of its own can run.
/// What is guaranteed is only that the server, whose input is a pipe from the
/// parent, sees the end of its input and leaves (the test server does, as a
/// well-behaved one should). A server that ignores the end of its input would
/// stay.
#[tokio::test]
async fn server_leaves_when_parent_is_killed() {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let d = dir();
    let mut parent = Command::new(example("mcp-test-parent"))
        .arg(server())
        .arg(d.path())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(parent.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let pid: u32 = line.trim().parse().expect("pid of the server");
    assert_eq!(unsafe { libc::kill(pid as i32, 0) }, 0, "server running");
    parent.kill().unwrap(); // SIGKILL
    parent.wait().unwrap();
    assert!(gone(pid).await, "server {pid} outlived its parent");
}
