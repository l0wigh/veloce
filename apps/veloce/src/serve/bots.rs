//! Bots and providers.

use super::rpc::{Client, Outcome, Params, reply, unknown};

/// Implemented methods of this module, announced by `server.hello`.
pub const METHODS: &[&str] = &["bot.list", "bot.delete"];

pub async fn call(client: &mut Client, method: &str, p: Params<'_>) -> Outcome {
    let hub = client.server.hub.clone();
    match method {
        "bot.list" => reply(hub.bots()?),
        "bot.delete" => {
            let data = p.flag("data")?;
            reply(hub.delete_bot(p.text("bot")?, data).await?)
        }
        _ => unknown(method),
    }
}
