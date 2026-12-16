//! `veloce serve`: JSON-RPC 2.0 over WebSocket or over stdin/stdout.
//!
//! This server can run commands: it only listens locally by default and each
//! WebSocket connection must first present the token.

use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::{Message as Frame, protocol::WebSocketConfig};
use veloce_core::hub::Hub;
use veloce_memory::UsageFilter;
use veloce_proto::{Envelope, Event};

use crate::usage;

const MAX_REQUEST: usize = 1_000_000;

/// Access token, created on first launch and readable by the user only.
pub fn token(global: &Path) -> Result<String> {
    let path = global.join("serve.token");
    if let Ok(token) = std::fs::read_to_string(&path) {
        let token = token.trim().to_owned();
        anyhow::ensure!(token.len() >= 32, "{} is too short", path.display());
        return Ok(token);
    }
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).context("random generator unavailable")?;
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::create_dir_all(global)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(token.as_bytes())?;
    Ok(token)
}

/// Constant-time comparison.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

fn notification(method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

fn event(conversation: i64, payload: Event) -> String {
    let params = serde_json::to_value(Envelope {
        conversation,
        payload,
    })
    .unwrap_or_default();
    notification("event", params)
}

async fn relay(id: i64, mut events: broadcast::Receiver<Event>, out: mpsc::Sender<String>) {
    loop {
        let line = match events.recv().await {
            Ok(e) => event(id, e),
            // Interface too slow: it is up to it to reopen the conversation.
            Err(broadcast::error::RecvError::Lagged(_)) => {
                notification("lagged", json!({"conversation": id}))
            }
            // Conversation closed, for instance deleted from another window.
            Err(broadcast::error::RecvError::Closed) => {
                let _ = out
                    .send(notification("closed", json!({"conversation": id})))
                    .await;
                return;
            }
        };
        if out.send(line).await.is_err() {
            return;
        }
    }
}

/// `usage.summary`: the filters of `veloce usage`, all optional. A filter of
/// the wrong type is refused rather than ignored.
fn summary(hub: &Hub, p: &Value) -> Result<Value> {
    let text = |k: &str| match &p[k] {
        Value::Null => Ok(None),
        value => value
            .as_str()
            .map(Some)
            .with_context(|| format!("`{k}`: string expected")),
    };
    let conversation = match &p["conversation"] {
        Value::Null => None,
        value => Some(value.as_i64().context("`conversation`: integer expected")?),
    };
    let since = usage::parse_period(text("since")?.unwrap_or("30d")).map_err(anyhow::Error::msg)?;
    let by = text("by")?.map(usage::parse_key).transpose();
    let filter = UsageFilter {
        since,
        bot: text("bot")?.map(str::to_owned),
        room: text("room")?.map(str::to_owned),
        conversation,
    };
    let report = usage::report(&hub.usage()?, filter, by.map_err(anyhow::Error::msg)?)?;
    Ok(report.json())
}

struct Client {
    hub: Arc<Hub>,
    out: mpsc::Sender<String>,
    open: HashMap<i64, JoinHandle<()>>,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.open.values().for_each(JoinHandle::abort);
    }
}

impl Client {
    async fn call(&mut self, method: &str, p: &Value) -> Result<(Value, Option<String>)> {
        let id = || {
            p["conversation"]
                .as_i64()
                .context("`conversation` is required")
        };
        let text = |k: &str| p[k].as_str().with_context(|| format!("`{k}` is required"));
        let mut after = None;
        let result = match method {
            "bot.list" => json!(self.hub.bots()?),
            "usage.summary" => summary(&self.hub, p)?,
            "conversation.list" => json!(self.hub.conversations()?),
            "conversation.create" => {
                json!(self.hub.create(text("bot")?, p["folder"].as_str())?)
            }
            "conversation.open" => {
                let id = id()?;
                let opened = self.hub.open(id)?;
                let relay = tokio::spawn(relay(id, opened.events, self.out.clone()));
                if let Some(old) = self.open.insert(id, relay) {
                    old.abort();
                }
                after = opened.pending.map(|e| event(id, e));
                json!({"conversation": opened.conversation, "summary": opened.summary,
                       "history": opened.history})
            }
            "conversation.set_folder" => {
                let folder = match &p["folder"] {
                    Value::Null => None,
                    value => Some(value.as_str().context("`folder`: string or null")?),
                };
                json!(self.hub.set_folder(id()?, folder).await?)
            }
            "conversation.delete" => {
                self.hub.delete_conversation(id()?).await?;
                Value::Null
            }
            "bot.delete" => {
                let data = p["data"].as_bool().context("`data` is required")?;
                json!(self.hub.delete_bot(text("bot")?, data).await?)
            }
            "message.send" => {
                self.hub.send(id()?, text("text")?.to_owned()).await?;
                Value::Null
            }
            "turn.cancel" => {
                self.hub.cancel(id()?).await?;
                Value::Null
            }
            "permission.answer" => {
                let allow = p["allow"].as_bool().context("`allow` is required")?;
                let call = text("call_id")?.to_owned();
                json!(self.hub.answer(id()?, call, allow).await?)
            }
            _ => bail!("unknown method: {method}"),
        };
        Ok((result, after))
    }

    async fn handle(&mut self, line: &str) -> bool {
        let request: Value = serde_json::from_str(line).unwrap_or_default();
        let id = request["id"].clone();
        let method = request["method"].as_str().unwrap_or_default();
        let (reply, after) = match self.call(method, &request["params"]).await {
            Ok((result, after)) => (json!({"jsonrpc": "2.0", "id": id, "result": result}), after),
            Err(e) => {
                let error = json!({"code": -32000, "message": e.to_string()});
                (json!({"jsonrpc": "2.0", "id": id, "error": error}), None)
            }
        };
        if self.out.send(reply.to_string()).await.is_err() {
            return false;
        }
        match after {
            Some(line) => self.out.send(line).await.is_ok(),
            None => true,
        }
    }
}

async fn connection(stream: TcpStream, hub: Arc<Hub>, token: Arc<str>) -> Result<()> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_REQUEST))
        .max_frame_size(Some(MAX_REQUEST));
    let handshake = tokio_tungstenite::accept_async_with_config(stream, Some(config));
    let socket = tokio::time::timeout(Duration::from_secs(10), handshake).await??;
    let (mut sink, mut source) = socket.split();

    // First message: {"method":"auth","params":{"token":…}}.
    let first = tokio::time::timeout(Duration::from_secs(10), source.next()).await?;
    let auth: Value = match first {
        Some(Ok(Frame::Text(text))) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Value::Null,
    };
    let given = auth["params"]["token"].as_str().unwrap_or_default();
    if auth["method"] != "auth" || !same(given, &token) {
        sink.close().await?;
        bail!("connection refused: missing or wrong token");
    }
    let ok = json!({"jsonrpc": "2.0", "id": auth["id"], "result": true});
    sink.send(Frame::text(ok.to_string())).await?;

    let (out, mut lines) = mpsc::channel::<String>(256);
    let writer = tokio::spawn(async move {
        while let Some(line) = lines.recv().await {
            if sink.send(Frame::text(line)).await.is_err() {
                break;
            }
        }
    });
    let mut client = Client {
        hub,
        out,
        open: HashMap::new(),
    };
    while let Some(frame) = source.next().await {
        match frame? {
            Frame::Text(text) => {
                if !client.handle(&text).await {
                    break;
                }
            }
            Frame::Close(_) => break,
            _ => {}
        }
    }
    drop(client);
    writer.await?;
    Ok(())
}

pub async fn listen(hub: Arc<Hub>, address: SocketAddr, token: String) -> Result<()> {
    let listener = TcpListener::bind(address).await?;
    eprintln!("veloce serve: ws://{}", listener.local_addr()?);
    if !address.ip().is_loopback() {
        eprintln!(
            "warning: listening beyond this machine, without encryption. The token and the \
             conversations travel in clear text; prefer an SSH tunnel or a TLS proxy."
        );
    }
    let token: Arc<str> = token.into();
    loop {
        let (stream, peer) = listener.accept().await?;
        let (hub, token) = (hub.clone(), token.clone());
        tokio::spawn(async move {
            if let Err(e) = connection(stream, hub, token).await {
                eprintln!("{peer}: {e}");
            }
        });
    }
}

/// For an application that runs Veloce as a subprocess: one line per message,
/// without a token, the parent already having all the user's rights.
pub async fn stdio(hub: Arc<Hub>) -> Result<()> {
    let (input, mut requests) = mpsc::channel::<std::io::Result<String>>(16);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            if input.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let (out, mut lines) = mpsc::channel::<String>(256);
    let writer = std::thread::spawn(move || {
        while let Some(line) = lines.blocking_recv() {
            if writeln!(std::io::stdout(), "{line}").is_err() {
                break;
            }
        }
    });
    let mut client = Client {
        hub,
        out,
        open: HashMap::new(),
    };
    while let Some(line) = requests.recv().await {
        if !client.handle(&line?).await {
            break;
        }
    }
    drop(client);
    let _ = tokio::task::spawn_blocking(move || writer.join()).await;
    Ok(())
}
