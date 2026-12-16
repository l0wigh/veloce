//! The server itself: version, usage, folders.

use anyhow::{Context, Result};
use serde_json::Value;
use veloce_core::hub::Hub;
use veloce_memory::UsageFilter;
use veloce_proto::ServerInfo;

use super::rpc::{Client, Outcome, Params, reply, unknown};
use super::{bots, conv, devices};
use crate::usage;

/// Version of the protocol described in `docs/PROTOCOL.md`.
const PROTOCOL: u32 = 1;

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["server.hello", "usage.summary"];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "server.hello" => reply(hello(&hub)?),
        "usage.summary" => reply(summary(&hub, p.0)?),
        _ => unknown(method),
    }
}

fn hello(hub: &Hub) -> Result<ServerInfo> {
    let methods = [METHODS, conv::METHODS, bots::METHODS, devices::METHODS];
    Ok(ServerInfo {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        protocol: PROTOCOL,
        capabilities: methods.concat().into_iter().map(str::to_owned).collect(),
        default_folder: hub
            .team()
            .in_folder(None)?
            .folder_name()
            .unwrap_or_default(),
    })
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
