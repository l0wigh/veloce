//! The processes that outlive turns, shown to the human, who may stop, run
//! again or forget them.

use std::sync::Arc;

use anyhow::Context as _;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use veloce_core::hub::Hub;

use super::Notice;
use super::rpc::{Client, Outcome, Params, reply, unknown};

/// Lines of a log given by `process.output`.
const LINES: usize = 200;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &[
    "process.list",
    "process.output",
    "process.stop",
    "process.restart",
    "process.clear",
];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let processes = client.server.hub.processes();
    if method == "process.list" {
        return reply(processes.map(|p| p.list()).unwrap_or_default());
    }
    if !METHODS.contains(&method) {
        return unknown(method);
    }
    // Another server of this Veloce directory holds them.
    let processes = processes.context("processes are not available on this server")?;
    let number = u32::try_from(p.number("process")?).context("`process` is invalid")?;
    match method {
        "process.output" => reply(processes.tail(number, LINES)),
        "process.stop" => {
            processes.stop(number).await.map_err(anyhow::Error::msg)?;
            reply(Value::Null)
        }
        "process.restart" => {
            processes.restart(number).map_err(anyhow::Error::msg)?;
            reply(Value::Null)
        }
        "process.clear" => {
            processes.clear(number).map_err(anyhow::Error::msg)?;
            reply(Value::Null)
        }
        _ => unknown(method),
    }
}

/// Tells every connection of each change.
pub fn watch(hub: &Arc<Hub>, notices: broadcast::Sender<Notice>) {
    let Some(processes) = hub.processes().cloned() else {
        return;
    };
    let mut changes = processes.watch();
    tokio::spawn(async move {
        while changes.changed().await.is_ok() {
            let list = json!(processes.list());
            // Nobody listening is not an error.
            let _ = notices.send(Notice::Processes(list));
        }
    });
}
