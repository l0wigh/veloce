//! The MCP server `claude` reaches through `veloce mcp-bridge`, which only
//! copies bytes between its standard streams and our unix socket.

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio::sync::mpsc::{self, UnboundedSender};
use veloce_proto::ToolDef;

/// Name under which `claude` knows the server: its tools are `mcp__veloce__*`.
pub(crate) const SERVER: &str = "veloce";
/// Name of the socket in its folder.
pub(crate) const NAME: &str = "mcp.sock";
pub(crate) const PREFIX: &str = "mcp__veloce__";

/// A private directory holding the socket. Removed on drop.
pub(crate) struct Socket {
    dir: PathBuf,
    /// Whether the directory was made for the socket, and goes with it.
    owned: bool,
}

impl Socket {
    /// Not in the veloce directory: the path of a unix socket is limited to
    /// about a hundred bytes.
    pub fn bind() -> std::io::Result<(Self, UnixListener)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let dir = base.join(format!(
            "veloce-{}-{}-{nanos:x}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        // Not recursive: an existing directory, maybe someone else's, fails.
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        Self::listen(dir, true)
    }

    /// `mcp.sock` in a folder that is there already, and stays: a program
    /// started in it reaches the socket by its relative name.
    pub fn bind_in(dir: &Path) -> std::io::Result<(Self, UnixListener)> {
        Self::listen(dir.to_path_buf(), false)
    }

    fn listen(dir: PathBuf, owned: bool) -> std::io::Result<(Self, UnixListener)> {
        let socket = Self { dir, owned };
        let listener = UnixListener::bind(socket.path())?;
        std::fs::set_permissions(socket.path(), std::fs::Permissions::from_mode(0o600))?;
        Ok((socket, listener))
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(NAME)
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.path());
        if self.owned {
            let _ = std::fs::remove_dir(&self.dir);
        }
    }
}

/// A `tools/call` waiting for its answer.
pub(crate) struct McpCall {
    /// Identifier of the `tool_use` block, which Claude Code passes along.
    pub tool_use_id: Option<String>,
    /// Plain veloce name.
    pub name: String,
    pub arguments: Value,
    id: Value,
    out: UnboundedSender<Value>,
}

impl McpCall {
    pub fn answer(self, content: &str, is_error: bool) {
        let result = json!({"content": [{"type": "text", "text": content}], "isError": is_error});
        let _ = self
            .out
            .send(json!({"jsonrpc": "2.0", "id": self.id, "result": result}));
    }
}

/// Serves the one connection of the bridge. `socket` is removed as soon as it
/// is made: nothing else can then connect.
pub(crate) async fn serve(
    socket: Socket,
    listener: UnixListener,
    tools: Vec<ToolDef>,
    calls: UnboundedSender<McpCall>,
) {
    let Ok((stream, _)) = listener.accept().await else {
        return;
    };
    drop((listener, socket));
    connection(stream, tools, calls).await;
}

/// Serves every connection to `socket`, for Vibe: it starts the bridge once
/// to list the tools, then again to call them. The socket is in a private
/// folder of the program.
pub(crate) async fn serve_many(
    socket: Socket,
    listener: UnixListener,
    tools: Vec<ToolDef>,
    calls: UnboundedSender<McpCall>,
) {
    let _socket = socket;
    let mut connections = tokio::task::JoinSet::new();
    while let Ok((stream, _)) = listener.accept().await {
        connections.spawn(connection(stream, tools.clone(), calls.clone()));
        while connections.try_join_next().is_some() {}
    }
}

async fn connection(
    stream: tokio::net::UnixStream,
    tools: Vec<ToolDef>,
    calls: UnboundedSender<McpCall>,
) {
    let (read, mut write) = stream.into_split();
    let (out, mut queue) = mpsc::unbounded_channel::<Value>();
    let writer = async move {
        while let Some(message) = queue.recv().await {
            let line = format!("{message}\n");
            if write.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
    };
    let reader = async move {
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let id = message["id"].take();
            let params = message["params"].take();
            // Notifications and answers need nothing.
            let Some(method) = message["method"].as_str().filter(|_| !id.is_null()) else {
                continue;
            };
            let result = match method {
                "initialize" => json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
                }),
                "ping" => json!({}),
                "tools/list" => json!({"tools": tools.iter().map(|t| json!({
                    "name": t.name, "description": t.description, "inputSchema": t.schema,
                })).collect::<Vec<_>>()}),
                "tools/call" => {
                    let name = params["name"].as_str().unwrap_or_default().to_owned();
                    let call = McpCall {
                        tool_use_id: params["_meta"]["claudecode/toolUseId"]
                            .as_str()
                            .map(str::to_owned),
                        arguments: params["arguments"].clone(),
                        id,
                        out: out.clone(),
                        name,
                    };
                    if tools.iter().any(|t| t.name == call.name) {
                        let _ = calls.send(call);
                    } else {
                        let message = format!("unknown tool: {}", call.name);
                        call.answer(&message, true);
                    }
                    continue;
                }
                _ => {
                    let error = json!({"code": -32601, "message": "method not found"});
                    let _ = out.send(json!({"jsonrpc": "2.0", "id": id, "error": error}));
                    continue;
                }
            };
            let _ = out.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
        }
    };
    // Either side closing ends the server, which closes `calls`.
    tokio::select! {
        () = writer => {}
        () = reader => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UnixStream;

    /// The socket of the bridge speaks MCP and nothing else: no `mcp.*` method
    /// of the web interface (nor any other RPC) answers there, and a tool call
    /// by such a name is only an unknown tool.
    /// Vibe lists the tools through one bridge, then calls them through
    /// another: the second connection is served too.
    #[tokio::test]
    async fn vibe_reaches_the_tools_after_listing_them() {
        let (socket, listener) = Socket::bind().unwrap();
        let path = socket.path();
        let tool = ToolDef {
            name: "read".into(),
            description: "d".into(),
            schema: json!({"type": "object"}),
        };
        let (calls, mut seen) = mpsc::unbounded_channel();
        tokio::spawn(serve_many(socket, listener, vec![tool], calls));
        let ask = async |line: &str| {
            let stream = UnixStream::connect(&path).await.unwrap();
            let (read, mut write) = stream.into_split();
            write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            (BufReader::new(read).lines(), write)
        };
        let (mut lines, write) = ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).await;
        let answer: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(answer["result"]["tools"][0]["name"], "read");
        drop((lines, write));
        let _second = ask(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read","arguments":{}}}"#,
        )
        .await;
        assert_eq!(seen.recv().await.unwrap().name, "read");
    }

    #[tokio::test]
    async fn the_bridge_exposes_no_rpc_of_the_interface() {
        let (socket, listener) = Socket::bind().unwrap();
        let path = socket.path();
        let tool = ToolDef {
            name: "read".into(),
            description: "d".into(),
            schema: json!({"type": "object"}),
        };
        let (calls, mut seen) = mpsc::unbounded_channel();
        tokio::spawn(serve(socket, listener, vec![tool], calls));
        let stream = UnixStream::connect(path).await.unwrap();
        let (read, mut write) = stream.into_split();
        let mut lines = BufReader::new(read).lines();
        let methods = [
            "mcp.list",
            "mcp.get",
            "mcp.save",
            "mcp.test",
            "mcp.delete",
            "mcp.enable",
            "mcp.oauth.start",
            "mcp.oauth.logout",
            "mcp.oauth.paste",
        ];
        for (i, method) in methods.iter().enumerate() {
            let line = json!({"jsonrpc": "2.0", "id": i, "method": method, "params": {}});
            write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            let answer: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(answer["error"]["code"], -32601, "{method}: {answer}");
            assert!(answer.get("result").is_none(), "{method}: {answer}");
        }
        for (i, name) in methods.iter().enumerate() {
            let params = json!({"name": name, "arguments": {}});
            let line = json!({"jsonrpc": "2.0", "id": 100 + i, "method": "tools/call",
                              "params": params});
            write
                .write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
            let answer: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            assert_eq!(answer["result"]["isError"], true, "{name}: {answer}");
        }
        // Nothing reached the tools.
        assert!(seen.try_recv().is_err());
        write
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"tools/list\"}\n")
            .await
            .unwrap();
        let listed: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        let names: Vec<&str> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert_eq!(names, ["read"]);
    }
}
