//! A fake `vibe-acp` for the tests of the `mistral-vibe` provider (a binary of the
//! package, only for them): it never talks to Mistral. Run through a symlink named `vibe-acp`, it plays the scenario
//! found next to the link and records what it receives there:
//!
//! - `scenario.json`: `{"prompts": [[action, ...], ...]}`, one list per
//!   `session/prompt` received, counted over all the processes;
//! - `received.jsonl`: every line read, `starts`: a line per process, `env`:
//!   its environment, `permissions.jsonl`: the answers given to it.
//!
//! Called as `vibe-acp mcp-bridge --socket S`, it is the bridge of the tools:
//! it copies its standard streams to the unix socket `S` (relative to its
//! folder), as `veloce` does. A `/usage` prompt gets the text of `allowance.txt`
//! if there is one. With a file `dies-on-thinking`, it exits when the thinking
//! level is set. The tools server is read from `config.toml`.
//!
//! Actions: `{"text"}`, `{"thought"}`, `{"internal"}` (a call of `search_tool_functions`),
//! `{"tool", "args"}` (announced, permission asked, then run through MCP if it
//! is allowed and ours), `{"echo"}` (the last tool result as text), `{"error"}`
//! (the prompt fails), `{"usage": [input, output, cached]}`, `{"exit"}`.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Agent {
    dir: PathBuf,
    input: std::io::StdinLock<'static>,
    server: Option<Value>,
    mcp: Option<Mcp>,
    next: u64,
    last: String,
}

struct Mcp {
    _child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

fn send(message: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{text}").unwrap();
}

impl Mcp {
    fn start(server: &Value) -> Self {
        let args: Vec<&str> = server["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut child = Command::new(server["command"].as_str().unwrap())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        let mut mcp = Mcp {
            _child: child,
            stdin,
            stdout: BufReader::new(stdout),
            next: 0,
        };
        mcp.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "fake-vibe", "version": "0"}}),
        );
        let _ = writeln!(
            mcp.stdin,
            "{}",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
        );
        mcp.request("tools/list", json!({}));
        mcp
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        writeln!(self.stdin, "{line}").unwrap();
        loop {
            let mut text = String::new();
            if self.stdout.read_line(&mut text).unwrap() == 0 {
                return json!({"error": "bridge closed"});
            }
            let Ok(answer) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            if answer["id"] == id {
                return answer["result"].clone();
            }
        }
    }
}

impl Agent {
    fn line(&mut self) -> Option<Value> {
        loop {
            let mut text = String::new();
            if self.input.read_line(&mut text).ok()? == 0 {
                return None;
            }
            append(&self.dir.join("received.jsonl"), text.trim_end());
            if let Ok(message) = serde_json::from_str(&text) {
                return Some(message);
            }
        }
    }

    fn update(&self, update: Value) {
        send(&json!({"jsonrpc": "2.0", "method": "session/update",
                     "params": {"sessionId": "fake-session", "update": update}}));
    }

    fn run(&mut self) {
        while let Some(message) = self.line() {
            let id = message["id"].clone();
            let result = match message["method"].as_str().unwrap_or_default() {
                "initialize" => json!({"protocolVersion": 1, "authMethods": [],
                    "agentInfo": {"name": "fake", "version": "0"}}),
                "session/new" => {
                    // Like Vibe: servers come from the config of its home.
                    assert_eq!(message["params"]["mcpServers"], json!([]));
                    self.server = config_server(&self.dir);
                    json!({"sessionId": "fake-session"})
                }
                "session/set_mode" => json!({}),
                "session/set_config_option" => {
                    if message["params"]["configId"] == "thinking"
                        && self.dir.join("dies-on-thinking").exists()
                    {
                        std::process::exit(3);
                    }
                    json!({"configOptions": []})
                }
                "session/prompt" => {
                    // `/usage` is answered by the program itself, from
                    // `allowance.txt`, without the scenario.
                    let asked = message["params"]["prompt"][0]["text"].as_str();
                    if let (Some("/usage"), Ok(text)) = (
                        asked,
                        std::fs::read_to_string(self.dir.join("allowance.txt")),
                    ) {
                        self.update(json!({"sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": text.trim_end()}}));
                        send(&json!({"jsonrpc": "2.0", "id": id,
                            "result": {"stopReason": "end_turn"}}));
                        continue;
                    }
                    self.prompt(&id);
                    continue;
                }
                _ => {
                    send(&json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": "method not found"}}));
                    continue;
                }
            };
            send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        }
    }

    fn scenario(&self) -> Vec<Value> {
        let count = self.dir.join("prompt_count");
        let seen: usize = std::fs::read_to_string(&count)
            .ok()
            .and_then(|t| t.trim().parse().ok())
            .unwrap_or(0);
        std::fs::write(&count, (seen + 1).to_string()).unwrap();
        let text = std::fs::read_to_string(self.dir.join("scenario.json")).unwrap();
        let all: Value = serde_json::from_str(&text).unwrap();
        all["prompts"][seen].as_array().cloned().unwrap_or_default()
    }

    fn prompt(&mut self, id: &Value) {
        let mut usage = json!([10, 5, 3]);
        let mut exit = false;
        for action in self.scenario() {
            if let Some(text) = action["text"].as_str() {
                self.update(json!({"sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": text}}));
            } else if let Some(text) = action["thought"].as_str() {
                self.update(json!({"sessionUpdate": "agent_thought_chunk",
                    "content": {"type": "text", "text": text}}));
            } else if action["internal"].is_string() {
                self.next += 1;
                self.update(json!({"sessionUpdate": "tool_call",
                    "toolCallId": format!("effect-tool-discovery-{}", self.next),
                    "rawInput": {"mode": "best_match"},
                    "_meta": {"tool_name": action["internal"]}}));
            } else if let Some(tool) = action["tool"].as_str() {
                self.tool(tool, &action["args"]);
            } else if let Some(prefix) = action["echo"].as_str() {
                let text = format!("{prefix}{}", self.last);
                self.update(json!({"sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": text}}));
            } else if action.get("error").is_some() {
                send(&json!({"jsonrpc": "2.0", "id": id, "error": action["error"]}));
                return;
            } else if action.get("usage").is_some() {
                usage = action["usage"].clone();
            } else if action.get("exit").is_some() {
                exit = true;
            }
        }
        send(
            &json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn",
            "usage": {"inputTokens": usage[0], "outputTokens": usage[1],
                      "cachedReadTokens": usage[2], "totalTokens": 0}}}),
        );
        if exit {
            std::process::exit(0);
        }
    }

    fn tool(&mut self, tool: &str, args: &Value) {
        self.next += 1;
        let call = format!("effect-{}", self.next);
        self.update(
            json!({"sessionUpdate": "tool_call", "toolCallId": call, "title": tool,
            "status": "in_progress", "rawInput": args, "_meta": {"tool_name": tool}}),
        );
        let request = 1000 + self.next;
        send(
            &json!({"jsonrpc": "2.0", "id": request, "method": "session/request_permission",
            "params": {"sessionId": "fake-session", "toolCall": {"toolCallId": call},
                "options": [
                    {"optionId": "allow_once", "name": "Allow once", "kind": "allow_once"},
                    {"optionId": "allow_always", "name": "Allow always", "kind": "allow_always"},
                    {"optionId": "reject_once", "name": "Deny", "kind": "reject_once"}]}}),
        );
        let option = loop {
            let Some(answer) = self.line() else { return };
            if answer["id"] == request {
                break answer["result"]["outcome"]["optionId"]
                    .as_str()
                    .unwrap_or("none")
                    .to_owned();
            }
        };
        append(
            &self.dir.join("permissions.jsonl"),
            &json!({"tool": tool, "option": option}).to_string(),
        );
        let status = match (option.as_str(), tool.strip_prefix("mcp_veloce.")) {
            ("allow_once", Some(name)) => {
                let server = self.server.clone().expect("no MCP server was given");
                let mcp = self.mcp.get_or_insert_with(|| Mcp::start(&server));
                let result = mcp.request("tools/call", json!({"name": name, "arguments": args}));
                self.last = result["content"][0]["text"]
                    .as_str()
                    .unwrap_or("no text")
                    .to_owned();
                "completed"
            }
            _ => {
                self.last = "Tool execution denied by approval callback".into();
                "failed"
            }
        };
        self.update(
            json!({"sessionUpdate": "tool_call_update", "toolCallId": call,
            "status": status, "_meta": {"tool_name": tool}}),
        );
    }
}

/// The first `[[mcp_servers]]` of `$VIBE_HOME/config.toml`, as JSON (only the
/// `key = value` lines veloce writes), also kept in `server.json`. It must give
/// our tools a timeout that outlasts the longest wait for their results.
fn config_server(dir: &Path) -> Option<Value> {
    let home = std::env::var("VIBE_HOME").expect("no VIBE_HOME");
    let text = std::fs::read_to_string(Path::new(&home).join("config.toml")).unwrap();
    let (_, table) = text.split_once("[[mcp_servers]]\n")?;
    let mut server = serde_json::Map::new();
    for line in table.lines() {
        let (key, value) = line.split_once(" = ")?;
        server.insert(key.to_owned(), serde_json::from_str(value).ok()?);
    }
    let server = Value::Object(server);
    std::fs::write(dir.join("server.json"), server.to_string()).unwrap();
    Some(server)
}

/// `vibe-acp mcp-bridge --socket S`: copies bytes, nothing else.
fn bridge(path: &str) {
    let stream = UnixStream::connect(path).expect("no socket");
    let mut reader = stream.try_clone().unwrap();
    let mut writer = stream;
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = [0; 4096];
        while let Ok(n) = stdin.read(&mut buffer) {
            if n == 0 || writer.write_all(&buffer[..n]).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    let mut stdout = std::io::stdout().lock();
    let mut buffer = [0; 4096];
    while let Ok(n) = reader.read(&mut buffer) {
        if n == 0 || stdout.write_all(&buffer[..n]).is_err() || stdout.flush().is_err() {
            break;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("mcp-bridge") {
        bridge(args.get(3).expect("--socket PATH"));
        return;
    }
    let dir = Path::new(&args[0]).parent().unwrap().to_path_buf();
    append(&dir.join("starts"), &std::process::id().to_string());
    let env: String = std::env::vars()
        .map(|(k, v)| format!("{k}={v}\n"))
        .collect();
    std::fs::write(dir.join("env"), env).unwrap();
    std::fs::write(
        dir.join("cwd"),
        std::env::current_dir()
            .unwrap()
            .to_string_lossy()
            .as_bytes(),
    )
    .unwrap();
    let mut agent = Agent {
        dir,
        input: Box::leak(Box::new(std::io::stdin())).lock(),
        server: None,
        mcp: None,
        next: 0,
        last: String::new(),
    };
    agent.run();
}
