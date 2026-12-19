//! The tools of a `claude-code` bot, through the real `veloce mcp-bridge` and
//! a fake `claude`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use futures::StreamExt;
use serde_json::{Value, json};
use veloce_proto::{ContentPart, Message, Role, ToolCall, Usage};
use veloce_providers::{Chunk, ClaudeCode, Provider, Request, ToolDef};

const VELOCE: &str = env!("CARGO_BIN_EXE_veloce");

struct Fake(PathBuf);

impl Fake {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("veloce-bridge-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_claude.sh");
        std::os::unix::fs::symlink(script, dir.join("claude")).unwrap();
        Self(dir)
    }

    fn provider(&self) -> ClaudeCode {
        ClaudeCode::new(self.0.join("claude").to_str().unwrap(), self.0.join("work"))
            .with_bridge(VELOCE.into())
    }

    fn pids(&self) -> Vec<String> {
        let pids = std::fs::read_to_string(self.0.join("pids")).unwrap_or_default();
        pids.lines().map(str::to_owned).collect()
    }

    fn read(&self, name: &str, pid: &str) -> String {
        std::fs::read_to_string(self.0.join(format!("{name}.{pid}"))).unwrap()
    }

    /// Answers of the MCP server, as received by the process `pid`.
    fn answers(&self, pid: &str) -> Vec<Value> {
        let lines = self.read("mcp", pid);
        lines
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn request(messages: Vec<Message>) -> Request {
    let tool = |name: &str| ToolDef {
        name: name.into(),
        description: format!("{name} a file"),
        schema: json!({"type": "object", "properties": {"path": {"type": "string"}}}),
    };
    Request {
        model: "haiku".into(),
        system: "sys".into(),
        messages,
        max_tokens: None,
        tools: vec![tool("read"), tool("write")],
        session: None,
        reasoning: None,
    }
}

fn hello() -> Vec<Message> {
    vec![Message::text(Role::User, "go")]
}

async fn run(provider: &ClaudeCode, messages: Vec<Message>) -> Vec<Chunk> {
    let stream = provider.stream(request(messages));
    let chunks = stream.map(Result::unwrap).collect();
    tokio::time::timeout(Duration::from_secs(20), chunks)
        .await
        .expect("stuck")
}

fn calls(chunks: &[Chunk]) -> Vec<ToolCall> {
    chunks
        .iter()
        .filter_map(|c| match c {
            Chunk::ToolCall(call) => Some(call.clone()),
            _ => None,
        })
        .collect()
}

/// The history once the calls have their results, the second one refused.
fn answered(mut history: Vec<Message>, calls: &[ToolCall], tag: &str) -> Vec<Message> {
    history.push(Message {
        role: Role::Assistant,
        content: calls.iter().cloned().map(ContentPart::ToolCall).collect(),
    });
    history.push(Message {
        role: Role::Tool,
        content: calls
            .iter()
            .enumerate()
            .map(|(i, call)| ContentPart::ToolResult {
                call_id: call.id.clone(),
                content: format!("{tag} {i}"),
                is_error: i == 1,
            })
            .collect(),
    });
    history
}

fn done(chunks: &[Chunk]) -> (Usage, &str) {
    match chunks.last() {
        Some(Chunk::Done { usage, stop_reason }) => {
            (*usage, stop_reason.as_deref().unwrap_or_default())
        }
        other => panic!("unexpected {other:?}"),
    }
}

async fn gone(pid: &str) {
    let stat = format!("/proc/{pid}/stat");
    for _ in 0..200 {
        // Gone, or a zombie waiting to be reaped.
        if std::fs::read_to_string(&stat).map_or(true, |s| s.contains(") Z ")) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{pid} still running");
}

fn running(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.contains(") Z "))
}

#[tokio::test]
async fn calls_sent_at_once_and_backwards_get_their_own_result() {
    let fake = Fake::new("reverse");
    std::fs::write(fake.0.join("reverse"), "").unwrap();
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    let second = run(&provider, answered(hello(), &asked, "result")).await;
    assert_eq!(second[0], Chunk::Text("finished".into()));
    let answers = fake.answers(&fake.pids()[0]);
    for (request, expected) in [(3, "result 0"), (4, "result 1")] {
        let answer = answers.iter().find(|a| a["id"] == request).unwrap();
        assert_eq!(answer["result"]["content"][0]["text"], expected);
    }
}

#[tokio::test]
async fn two_calls_get_their_results_from_the_next_request() {
    let fake = Fake::new("two");
    let provider = fake.provider();
    let first = run(&provider, hello()).await;
    let asked = calls(&first);
    let pid = fake.pids()[0].clone();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].id, format!("toolu_{pid}_1"));
    assert_eq!(asked[0].name, "read");
    assert_eq!(
        asked[1].arguments,
        json!({"path": "b.txt", "content": "new"})
    );
    let (usage, stop) = done(&first);
    assert_eq!(stop, "tool_use");
    assert_eq!((usage.input_tokens, usage.output_tokens), (10, 5));
    assert!(running(&pid));

    let second = run(&provider, answered(hello(), &asked, "result")).await;
    assert_eq!(second[0], Chunk::Text("finished".into()));
    // What the first request reported is not counted again.
    let (usage, stop) = done(&second);
    assert_eq!(stop, "end_turn");
    assert_eq!((usage.input_tokens, usage.output_tokens), (10, 5));
    assert_eq!(fake.pids().len(), 1);

    let answers = fake.answers(&pid);
    assert_eq!(answers[0]["result"]["protocolVersion"], "2025-11-25");
    let tools = answers[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools[0]["name"], "read");
    assert_eq!(tools[1]["inputSchema"]["type"], "object");
    let result = |i: usize| answers[i]["result"].clone();
    assert_eq!(result(3)["content"][0]["text"], "result 0");
    assert_eq!(result(3)["isError"], false);
    assert_eq!(result(4)["content"][0]["text"], "result 1");
    assert_eq!(result(4)["isError"], true);
    assert_eq!(fake.read("modes", &pid), "700\n600\n");
    // Gone as soon as the bridge was connected.
    assert!(!Path::new(&fake.read("socket", &pid)).exists());

    let args = fake.read("args", &pid);
    for flag in [
        "--tools\n\n",
        "--strict-mcp-config\n",
        "--allowedTools\nmcp__veloce__*\n",
        "--permission-mode\ndontAsk\n",
    ] {
        assert!(args.contains(flag), "{flag} missing from {args}");
    }
    // It would also disable our server.
    assert!(!args.contains("--safe-mode"));
}

fn answer() -> ContentPart {
    ContentPart::Answer {
        call_id: "earlier".into(),
        ticket: 1,
        bot: "orion".into(),
        content: "found".into(),
        is_error: false,
        command: None,
    }
}

#[tokio::test]
async fn an_answer_of_a_bot_goes_to_the_waiting_run_with_the_last_result() {
    let fake = Fake::new("answer");
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    let mut history = answered(hello(), &asked, "result");
    history.last_mut().unwrap().content.push(answer());
    let second = run(&provider, history).await;
    assert_eq!(second[0], Chunk::Text("finished".into()));
    // Same program: it was only given what is new.
    assert_eq!(fake.pids().len(), 1);
    let answers = fake.answers(&fake.pids()[0]);
    let text = |id: u64| {
        let answer = answers.iter().find(|a| a["id"] == id).unwrap();
        answer["result"]["content"][0]["text"].clone()
    };
    assert_eq!(text(3), "result 0");
    let last = text(4);
    let last = last.as_str().unwrap();
    assert!(
        last.starts_with("result 1\n\n<bot_answer bot=\"orion\""),
        "{last}"
    );
}

#[tokio::test]
async fn an_answer_after_a_reply_starts_a_run_from_the_history() {
    let fake = Fake::new("late-answer");
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    let mut history = answered(hello(), &asked, "result");
    run(&provider, history.clone()).await;
    history.push(Message::text(Role::Assistant, "finished"));
    history.push(Message {
        role: Role::Tool,
        content: vec![answer()],
    });
    let third = run(&provider, history).await;
    assert_eq!(third[0], Chunk::Text("from history".into()));
    let pids = fake.pids();
    assert_eq!(pids.len(), 2);
    let stdin = fake.read("stdin", &pids[1]);
    assert!(stdin.contains("veloce:tool_result"));
    assert!(stdin.contains("<bot_answer bot=\\\"orion"), "{stdin}");
}

#[tokio::test]
async fn a_lost_run_is_replaced_from_the_history() {
    let fake = Fake::new("lost");
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    let pid = fake.pids()[0].clone();
    assert!(
        Command::new("kill")
            .args(["-9", &pid])
            .status()
            .unwrap()
            .success()
    );
    gone(&pid).await;

    let second = run(&provider, answered(hello(), &asked, "result")).await;
    assert_eq!(second[0], Chunk::Text("from history".into()));
    let pids = fake.pids();
    assert_eq!(pids.len(), 2);
    assert!(fake.read("stdin", &pids[1]).contains("veloce:tool_call"));
}

#[tokio::test]
async fn a_changed_history_kills_the_waiting_run() {
    let fake = Fake::new("changed");
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    let other = vec![Message::text(Role::User, "rewritten")];
    let second = run(&provider, answered(other, &asked, "result")).await;
    assert_eq!(second[0], Chunk::Text("from history".into()));
    gone(&fake.pids()[0]).await;
}

#[tokio::test]
async fn conversations_do_not_mix() {
    let fake = Fake::new("mix");
    let provider = fake.provider();
    let other = vec![Message::text(Role::User, "other")];
    let (a, b) = tokio::join!(run(&provider, hello()), run(&provider, other.clone()));
    let (a, b) = (calls(&a), calls(&b));
    assert_ne!(a[0].id, b[0].id);
    let (second_b, second_a) = tokio::join!(
        run(&provider, answered(other, &b, "for b")),
        run(&provider, answered(hello(), &a, "for a")),
    );
    assert_eq!(second_a[0], Chunk::Text("finished".into()));
    assert_eq!(second_b[0], Chunk::Text("finished".into()));
    assert_eq!(fake.pids().len(), 2);
    for (calls, tag) in [(a, "for a 0"), (b, "for b 0")] {
        let pid = calls[0].id.split('_').nth(1).unwrap();
        assert_eq!(fake.answers(pid)[3]["result"]["content"][0]["text"], tag);
    }
}

#[tokio::test]
async fn no_waiting_run_outlives_its_use() {
    // The turn is over.
    let fake = Fake::new("over");
    let provider = fake.provider();
    let asked = calls(&run(&provider, hello()).await);
    provider.end_turn(&["unrelated".into()]);
    assert!(running(&fake.pids()[0]));
    provider.end_turn(&[asked[1].id.clone()]);
    gone(&fake.pids()[0]).await;

    // Nothing comes for too long.
    let fake = Fake::new("expired");
    let provider = fake.provider().with_tool_wait(Duration::from_millis(200));
    run(&provider, hello()).await;
    gone(&fake.pids()[0]).await;

    // The provider is dropped.
    let fake = Fake::new("dropped");
    let provider = fake.provider();
    run(&provider, hello()).await;
    drop(provider);
    gone(&fake.pids()[0]).await;
}

/// A home with a `strict` bot on the fake `claude`, and its folder.
fn install(fake: &Fake) -> (PathBuf, PathBuf) {
    let (home, folder) = (fake.0.join("home"), fake.0.join("folder"));
    let global = home.join(".veloce");
    std::fs::create_dir_all(global.join("bots")).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("a.txt"), "content of a").unwrap();
    let claude = fake.0.join("claude");
    std::fs::write(
        global.join("config.toml"),
        format!(
            "[providers.cc]\nkind = \"claude-code\"\ncommand = \"{}\"\n",
            claude.display()
        ),
    )
    .unwrap();
    std::fs::write(
        global.join("bots/dev.toml"),
        "name = \"dev\"\nprovider = \"cc\"\nmodel = \"haiku\"\ntools = [\"read\", \"write\"]\n\
         policy = \"strict\"\n",
    )
    .unwrap();
    (home, folder)
}

fn veloce(home: &Path, folder: &Path) -> Command {
    let mut command = Command::new(VELOCE);
    command
        .env("HOME", home)
        .env_remove("VELOCE_HOME")
        .env("XDG_CACHE_HOME", home.join("cache"))
        .current_dir(folder);
    command
}

/// The whole chain: `veloce chat`, its agent loop and policy, the bridge.
#[test]
fn a_bot_uses_veloce_tools_under_its_policy() {
    let fake = Fake::new("chat");
    let (home, folder) = install(&fake);

    let mut child = veloce(&home, &folder)
        .args(["chat", "dev", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"go\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let events: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let of = |kind: &str| -> Vec<&Value> { events.iter().filter(|e| e["type"] == kind).collect() };
    assert_eq!(of("tool_call_requested").len(), 2);
    let results = of("tool_result");
    assert_eq!(results[0]["is_error"], false, "{results:?}");
    // Under `strict`, writing asks a human and there is none.
    assert_eq!(results[1]["is_error"], true);
    assert!(!folder.join("b.txt").exists());
    assert_eq!(of("delta")[0]["text"], "finished");
    assert_eq!(of("message_end")[0]["usage"]["input_tokens"], 20);

    let answers = fake.answers(&fake.pids()[0]);
    let read = answers[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(read.contains("content of a"), "{read}");
    assert_eq!(answers[4]["result"]["isError"], true);
}

#[tokio::test]
async fn a_cancelled_turn_kills_the_waiting_run() {
    let fake = Fake::new("cancel");
    let (home, folder) = install(&fake);
    let mut server = veloce(&home, &folder)
        .args(["serve", "--stdio"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut send = |id: u32, method: &str, params: Value| {
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(input, "{request}").unwrap();
    };
    let mut until = |wanted: &dyn Fn(&Value) -> bool| loop {
        let line = output.next().expect("server gone").unwrap();
        let message: Value = serde_json::from_str(&line).unwrap();
        if wanted(&message) {
            break message;
        }
    };
    let event = |kind: &'static str| move |m: &Value| m["params"]["type"] == kind;

    let params = json!({"bot": "dev", "folder": folder});
    send(1, "conversation.create", params);
    let conversation = until(&|m| m["id"] == 1)["result"]["id"].clone();
    send(
        2,
        "conversation.open",
        json!({"conversation": conversation}),
    );
    let message = json!({"conversation": conversation, "text": "go"});
    send(3, "message.send", message.clone());
    until(&event("permission_asked"));
    let pid = fake.pids()[0].clone();
    assert!(running(&pid));
    send(4, "turn.cancel", json!({"conversation": conversation}));
    until(&event("cancelled"));
    // The server is still there: only the end of the turn can have done it.
    gone(&pid).await;

    send(5, "message.send", message);
    let delta = until(&event("delta"));
    assert_eq!(delta["params"]["text"], "from history");
    until(&event("message_end"));
    server.kill().unwrap();
    server.wait().unwrap();
}

#[tokio::test]
async fn the_tools_of_an_mcp_server_go_through_the_bridge_under_their_own_names() {
    let fake = Fake::new("external");
    let long = format!("mcp__srv__{}_1a2b3c", "z".repeat(40));
    std::fs::write(fake.0.join("names"), format!("mcp__srv__echo {long}\n")).unwrap();
    let provider = fake.provider();
    let with_tools = |messages: Vec<Message>| {
        let mut asked = request(messages);
        asked.tools = ["mcp__srv__echo", &long, "read"]
            .iter()
            .map(|name| ToolDef {
                name: (*name).into(),
                description: format!("{name} from a server"),
                schema: json!({"type": "object", "properties": {"text": {"type": "string"}}}),
            })
            .collect();
        asked
    };
    let collect = |request: Request| {
        let stream = provider.stream(request);
        async move { stream.map(Result::unwrap).collect::<Vec<Chunk>>().await }
    };
    let asked = calls(&collect(with_tools(hello())).await);
    // Neither the prefix of the bridge nor anything else is left on the names.
    assert_eq!(asked[0].name, "mcp__srv__echo");
    assert_eq!(asked[1].name, long);
    assert_eq!(asked[0].arguments, json!({"path": "a.txt"}));
    let second = collect(with_tools(answered(hello(), &asked, "result"))).await;
    assert_eq!(second[0], Chunk::Text("finished".into()));
    let answers = fake.answers(&fake.pids()[0]);
    let listed: Vec<&str> = answers[2]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["mcp__srv__echo", long.as_str(), "read"]);
    // Both calls reached us by name and got their result.
    assert_eq!(answers[3]["result"]["content"][0]["text"], "result 0");
    assert_eq!(answers[4]["result"]["isError"], true);
}
