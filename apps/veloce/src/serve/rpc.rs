//! One JSON-RPC connection: parsing, routing and notifications.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, anyhow};
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;
use veloce_proto::{Envelope, Event};

use super::{
    Notice, Server, bots, connections, conv, cron, devices, mcp, processes, provider_check, push,
    quotas, signin, system, updates, voice,
};

/// The first words of the methods that `conv::call` answers.
const CONV_DOMAINS: &[&str] = &[
    "conversation",
    "message",
    "turn",
    "permission",
    "activity",
    "overview",
    "plan",
    "goal",
    "question",
    "task",
];

/// The domain of the methods that `cron::call` answers.
const CRON_DOMAIN: &str = "cron";

#[cfg(test)]
mod tests {
    use super::*;

    /// A method announced by `conv::METHODS` must reach `conv::call`, not fall
    /// to the system's "unknown method" (`plan.approve` once did).
    #[test]
    fn every_conversation_method_is_routed_to_its_module() {
        for method in conv::METHODS {
            let domain = method.split_once('.').unwrap().0;
            assert!(CONV_DOMAINS.contains(&domain), "{method} is not routed");
        }
    }

    /// A method announced by `cron::METHODS` must reach `cron::call`, not fall
    /// to the system's "unknown method".
    #[test]
    fn every_cron_method_is_routed_to_its_module() {
        for method in cron::METHODS {
            let domain = method.split_once('.').unwrap().0;
            assert_eq!(domain, CRON_DOMAIN, "{method} is not routed");
        }
    }
}

const METHOD_NOT_FOUND: i64 = -32601;
const FAILED: i64 = -32000;
/// The same thing was changed elsewhere meanwhile.
pub const CONFLICT: i64 = -32001;

#[derive(Debug)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    /// What an interface needs to answer the error, beside the message.
    pub data: Option<Value>,
}

impl<E: Into<anyhow::Error>> From<E> for RpcError {
    fn from(e: E) -> Self {
        Self {
            code: FAILED,
            message: e.into().to_string(),
            data: None,
        }
    }
}

/// The result, then possibly a notification that must follow it.
pub struct Reply {
    pub result: Value,
    pub after: Vec<String>,
}

pub type Outcome = Result<Reply, RpcError>;

pub fn reply(result: impl serde::Serialize) -> Outcome {
    Ok(Reply {
        result: serde_json::to_value(result).map_err(|e| anyhow!(e))?,
        after: Vec::new(),
    })
}

/// A method of the protocol that this version does not have.
pub fn unknown(method: &str) -> Outcome {
    Err(RpcError {
        code: METHOD_NOT_FOUND,
        message: format!("unknown method: {method}"),
        data: None,
    })
}

/// Parameters of a request.
pub struct Params<'a>(pub &'a Value);

impl<'a> Params<'a> {
    pub fn text(&self, key: &str) -> anyhow::Result<&'a str> {
        self.0[key]
            .as_str()
            .with_context(|| format!("`{key}` is required"))
    }

    /// Absent or `null`: `None`; another type is refused.
    pub fn optional_text(&self, key: &str) -> anyhow::Result<Option<&'a str>> {
        match &self.0[key] {
            Value::Null => Ok(None),
            value => value
                .as_str()
                .map(Some)
                .with_context(|| format!("`{key}`: string or null")),
        }
    }

    pub fn number(&self, key: &str) -> anyhow::Result<i64> {
        self.0[key]
            .as_i64()
            .with_context(|| format!("`{key}` is required"))
    }

    /// Absent or `null`: `None`; another type is refused.
    pub fn optional_number(&self, key: &str) -> anyhow::Result<Option<i64>> {
        match &self.0[key] {
            Value::Null => Ok(None),
            value => value
                .as_i64()
                .map(Some)
                .with_context(|| format!("`{key}`: integer or null")),
        }
    }

    /// A flag that may be missing.
    pub fn optional_flag(&self, key: &str) -> anyhow::Result<bool> {
        match &self.0[key] {
            Value::Null => Ok(false),
            value => value
                .as_bool()
                .with_context(|| format!("`{key}`: boolean or null")),
        }
    }

    pub fn flag(&self, key: &str) -> anyhow::Result<bool> {
        self.0[key]
            .as_bool()
            .with_context(|| format!("`{key}` is required"))
    }

    pub fn conversation(&self) -> anyhow::Result<i64> {
        self.number("conversation")
    }

    /// A value of a protocol type; `null` or absent gives `None`.
    pub fn parsed<T: serde::de::DeserializeOwned>(&self, key: &str) -> anyhow::Result<Option<T>> {
        serde_json::from_value(self.0[key].clone()).with_context(|| format!("`{key}` is invalid"))
    }
}

pub fn notification(method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "method": method, "params": params}).to_string()
}

pub fn event(conversation: i64, payload: Event) -> String {
    let params = serde_json::to_value(Envelope {
        conversation,
        payload,
    })
    .unwrap_or_default();
    notification("event", params)
}

pub async fn relay(
    id: i64,
    mut events: broadcast::Receiver<Event>,
    answered: oneshot::Receiver<()>,
    out: mpsc::Sender<String>,
) {
    // Nothing is ever sent: the drop of the sender is the signal.
    let _ = answered.await;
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

/// What a connection must do with a [`Notice`].
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    Send(String),
    /// Its device has been revoked.
    Close,
}

pub struct Client {
    pub server: Arc<Server>,
    pub out: mpsc::Sender<String>,
    /// The paired device; `None` with the token or over stdin/stdout.
    pub device: Option<i64>,
    /// One relay per open conversation.
    pub open: HashMap<i64, JoinHandle<()>>,
    /// Other background notifications, such as `activity`.
    pub tasks: Vec<JoinHandle<()>>,
    /// `activity.subscribe` already answered on this connection.
    pub watching: bool,
    /// `overview.subscribe` already answered on this connection.
    pub overviewing: bool,
    /// Dropped once the answer, and what follows it, is queued: a task waiting
    /// on it then notifies only after the result it completes.
    pub answered: Option<oneshot::Sender<()>>,
}

impl Drop for Client {
    fn drop(&mut self) {
        self.open.values().for_each(JoinHandle::abort);
        self.tasks.iter().for_each(JoinHandle::abort);
    }
}

impl Client {
    pub fn new(server: Arc<Server>, out: mpsc::Sender<String>, device: Option<i64>) -> Self {
        Self {
            server,
            out,
            device,
            open: HashMap::new(),
            tasks: Vec::new(),
            watching: false,
            overviewing: false,
            answered: None,
        }
    }

    pub fn hear(&self, notice: Notice) -> Heard {
        match notice {
            Notice::DeviceRevoked(id) if self.device == Some(id) => Heard::Close,
            Notice::DeviceRevoked(id) => {
                Heard::Send(notification("device_revoked", json!({"id": id})))
            }
            Notice::DevicePaired(device) => {
                Heard::Send(notification("device_paired", json!({"device": device})))
            }
            Notice::ConversationsDeleted(ids) => Heard::Send(notification(
                "conversations_deleted",
                json!({"conversations": ids}),
            )),
            Notice::Conversation(conversation) => Heard::Send(notification(
                "conversation_updated",
                json!({"conversation": conversation}),
            )),
            Notice::Update(status) => Heard::Send(notification("update", json!(status))),
            Notice::Presence { conversation, ask } => Heard::Send(notification(
                "presence_asked",
                json!({"conversation": conversation, "ask": ask}),
            )),
            Notice::McpState(state) => Heard::Send(notification("mcp.state", state)),
            Notice::Install(progress) => {
                Heard::Send(notification("providers.install", json!(progress)))
            }
            Notice::Processes(list) => {
                Heard::Send(notification("processes", json!({"processes": list})))
            }
            Notice::Quotas(quotas) => {
                Heard::Send(notification("quotas", json!({ "quotas": quotas })))
            }
            Notice::Voice(status) => Heard::Send(notification("voice", json!(status))),
            Notice::Call(call) => Heard::Send(notification("voice.call", json!({"call": call}))),
        }
    }

    async fn call(&mut self, method: &str, p: &Value) -> Outcome {
        let p = Params(p);
        if provider_check::METHODS.contains(&method) {
            return provider_check::call(self, method, p).await;
        }
        match method.split_once('.').map(|(domain, _)| domain) {
            Some(domain) if CONV_DOMAINS.contains(&domain) => conv::call(self, method, p).await,
            Some("providers") => connections::call(self, method, p).await,
            Some("signin") => signin::call(self, method, p).await,
            Some("quotas") => quotas::call(self, method, p).await,
            Some("bot" | "provider") => bots::call(self, method, p).await,
            Some("device" | "pairing") => devices::call(self, method, p).await,
            Some("update") => updates::call(self, method, p).await,
            Some("process") => processes::call(self, method, p).await,
            Some("voice") => voice::call(self, method, p).await,
            Some("push") => push::call(self, method, p).await,
            Some("mcp") => mcp::call(self, method, p).await,
            Some(CRON_DOMAIN) => cron::call(self, method, p).await,
            _ => system::call(self, method, p).await,
        }
    }

    /// Answers one request; `false` once the connection is gone.
    pub async fn handle(&mut self, line: &str) -> bool {
        let request: Value = serde_json::from_str(line).unwrap_or_default();
        let id = request["id"].clone();
        let method = request["method"].as_str().unwrap_or_default();
        let (answer, after) = match self.call(method, &request["params"]).await {
            Ok(r) => (
                json!({"jsonrpc": "2.0", "id": id, "result": r.result}),
                r.after,
            ),
            Err(e) => {
                let mut error = json!({"code": e.code, "message": e.message});
                if let Some(data) = e.data {
                    error["data"] = data;
                }
                (
                    json!({"jsonrpc": "2.0", "id": id, "error": error}),
                    Vec::new(),
                )
            }
        };
        if self.out.send(answer.to_string()).await.is_err() {
            return false;
        }
        for line in after {
            if self.out.send(line).await.is_err() {
                return false;
            }
        }
        self.answered = None;
        true
    }
}
